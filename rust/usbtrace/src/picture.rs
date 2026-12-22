//! Pictures found in a panel's traffic: what kind each is and its size, by its own header
//! (JPEG, PNG, H.264), and pixels as they are turned into what a page can show.

use crate::shown::find;

/// How raw pixels lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pixels {
    Rgb565Le,
    Rgb565Be,
    Bgr565Le,
    Bgr888,
    Rgb888,
    Bgra8888,
    Rgbx8888,
    Uyvy,
}

impl Pixels {
    /// Bytes a pixel.
    pub fn bytes(self) -> usize {
        match self {
            Pixels::Rgb565Le | Pixels::Rgb565Be | Pixels::Bgr565Le | Pixels::Uyvy => 2,
            Pixels::Bgr888 | Pixels::Rgb888 => 3,
            Pixels::Bgra8888 | Pixels::Rgbx8888 => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Pixels::Rgb565Le => "RGB565, little endian",
            Pixels::Rgb565Be => "RGB565, big endian",
            Pixels::Bgr565Le => "BGR565, little endian",
            Pixels::Bgr888 => "BGR888",
            Pixels::Rgb888 => "RGB888",
            Pixels::Bgra8888 => "BGRA, 4 bytes a pixel",
            Pixels::Rgbx8888 => "RGB and a byte of 0, 4 bytes a pixel",
            Pixels::Uyvy => "UYVY (4:2:2), 2 bytes a pixel",
        }
    }

    /// One pixel (UYVY: of a pair) as red, green and blue.
    fn rgb(self, p: &[u8], second: bool) -> [u8; 3] {
        let at = |n: usize| p.get(n).copied().unwrap_or(0);
        let five = |v: u16| (v << 3 | v >> 2) as u8;
        let of_565 = |v: u16| {
            [
                five(v >> 11),
                ((v >> 5 & 63) << 2 | (v >> 5 & 63) >> 4) as u8,
                five(v & 31),
            ]
        };
        match self {
            Pixels::Rgb565Le => of_565(u16::from_le_bytes([at(0), at(1)])),
            Pixels::Rgb565Be => of_565(u16::from_be_bytes([at(0), at(1)])),
            Pixels::Bgr565Le => {
                let [r, g, b] = of_565(u16::from_le_bytes([at(0), at(1)]));
                [b, g, r]
            }
            Pixels::Bgr888 | Pixels::Bgra8888 => [at(2), at(1), at(0)],
            Pixels::Rgb888 | Pixels::Rgbx8888 => [at(0), at(1), at(2)],
            Pixels::Uyvy => {
                let (u, v) = (i32::from(at(0)) - 128, i32::from(at(2)) - 128);
                let y = 298 * (i32::from(at(if second { 3 } else { 1 })) - 16);
                let one = |x: i32| ((x + 128) >> 8).clamp(0, 255) as u8;
                [
                    one(y + 409 * v),
                    one(y - 100 * u - 208 * v),
                    one(y + 516 * u),
                ]
            }
        }
    }

    /// `data`, `width` pixels a row, as red, green, blue and full alpha.
    pub fn rgba(self, data: &[u8], width: usize, height: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(width * height * 4);
        for n in 0..width * height {
            let (at, second) = match self {
                Pixels::Uyvy => (n / 2 * 4, n % 2 == 1),
                _ => (n * self.bytes(), false),
            };
            let [r, g, b] = self.rgb(data.get(at..).unwrap_or(&[]), second);
            out.extend_from_slice(&[r, g, b, 255]);
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Form {
    Jpeg,
    Png,
    H264,
    Raw(Pixels),
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Jpeg => "JPEG",
            Form::Png => "PNG",
            Form::H264 => "H.264",
            Form::Raw(pixels) => pixels.name(),
        }
    }
}

/// A picture of the capture, for the page alone (never in the report).
#[derive(Clone, Debug)]
pub struct Picture {
    pub form: Form,
    pub width: u32,
    pub height: u32,
    /// the file (JPEG, PNG), or red, green, blue and alpha for pixels
    pub data: Vec<u8>,
}

/// What a JPEG's own header says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jpeg {
    pub width: u32,
    pub height: u32,
    /// "4:2:0", "4:4:4", "grey" ...
    pub sampling: &'static str,
    pub progressive: bool,
    /// where its segments end and its picture begins
    pub begins: usize,
}

pub const JPEG_START: [u8; 3] = [0xFF, 0xD8, 0xFF];
pub const PNG_START: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// A JPEG's header read along its segments; None where it is no JPEG, or not whole up to its
/// picture.
pub fn jpeg(data: &[u8]) -> Option<Jpeg> {
    if !data.starts_with(&JPEG_START) {
        return None;
    }
    let (mut at, mut frame) = (2usize, None);
    loop {
        while data.get(at) == Some(&0xFF) && data.get(at + 1) == Some(&0xFF) {
            at += 1; // (a marker may be filled up with FF)
        }
        if *data.get(at)? != 0xFF {
            return None;
        }
        let marker = *data.get(at + 1)?;
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            at += 2;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]));
        let segment = data.get(at + 4..at + 2 + length.max(2))?;
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let two = |n: usize| {
                Some(u32::from(u16::from_be_bytes([
                    *segment.get(n)?,
                    *segment.get(n + 1)?,
                ])))
            };
            let parts = usize::from(*segment.get(5)?);
            let sampling = match (parts, segment.get(7), segment.get(10)) {
                (1, ..) => "grey",
                (_, Some(0x11), _) => "4:4:4",
                (_, Some(0x22), Some(0x11)) => "4:2:0",
                (_, Some(0x21), Some(0x11)) => "4:2:2",
                (_, Some(0x41), Some(0x11)) => "4:1:1",
                _ => "of another sampling",
            };
            frame = Some((two(3)?, two(1)?, sampling, marker == 0xC2));
        }
        at += 2 + length.max(2);
        if marker == 0xDA {
            let (width, height, sampling, progressive) = frame?;
            return Some(Jpeg {
                width,
                height,
                sampling,
                progressive,
                begins: at,
            });
        }
        if marker == 0xD9 {
            return None;
        }
    }
}

/// Where the JPEG that begins `data` ends (after its FF D9), looked for from `from` on.
pub fn jpeg_end(data: &[u8], from: usize) -> Option<usize> {
    let rest = data.get(from..)?;
    find(rest, &[0xFF, 0xD9]).map(|at| from + at + 2)
}

/// A PNG's size and colour type.
pub fn png(data: &[u8]) -> Option<(u32, u32, u8)> {
    if !data.starts_with(&PNG_START) || data.get(12..16)? != b"IHDR" {
        return None;
    }
    let four = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    Some((four(16)?, four(20)?, *data.get(25)?))
}

/// What an H.264 stream says of itself, block by block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Video {
    pub width: u32,
    pub height: u32,
    pub profile: u8,
    pub level: u8,
    pub pictures: u64,
    pub keyframes: u64,
    pub slices: u64,
}

/// Where H.264's units begin in `data` (after their start codes).
pub fn units(data: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(next) = find(&data[at..], &[0, 0, 1]) {
        at += next + 3;
        if at < data.len() {
            found.push(at);
        }
        if found.len() >= 256 {
            break;
        }
    }
    found
}

/// Whether `data` begins as an H.264 stream does: a start code, and a unit such as begins one.
pub fn is_h264(data: &[u8]) -> bool {
    let at = match data {
        [0, 0, 0, 1, ..] => 4,
        [0, 0, 1, ..] => 3,
        _ => return false,
    };
    // (no reserved bit; a slice, SEI, SPS, PPS or an access unit's delimiter)
    data.get(at)
        .is_some_and(|b| b & 0x80 == 0 && matches!(b & 0x1F, 1 | 5 | 6 | 7 | 8 | 9) && *b != 1)
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn one(&mut self) -> Option<u32> {
        let byte = self.data.get(self.at / 8)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(u32::from(bit))
    }
    fn many(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0u32, |value, _| Some(value << 1 | self.one()?))
    }
    fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.one()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(
            (1u32 << zeros)
                .wrapping_add(self.many(zeros)?)
                .wrapping_sub(1),
        )
    }
}

/// An SPS's profile, level and picture size.
fn sps(unit: &[u8]) -> Option<(u8, u8, u32, u32)> {
    // (the emulation bytes taken out: 00 00 03)
    let mut plain = Vec::with_capacity(unit.len().min(256));
    for &byte in unit.iter().take(256) {
        if byte == 3 && plain.ends_with(&[0, 0]) {
            continue;
        }
        plain.push(byte);
    }
    let (profile, level) = (*plain.get(1)?, *plain.get(3)?);
    let mut bits = Bits {
        data: &plain,
        at: 32,
    };
    bits.golomb()?;
    let mut chroma = 1;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128) {
        chroma = bits.golomb()?;
        if chroma == 3 {
            bits.one()?;
        }
        bits.golomb()?;
        bits.golomb()?;
        bits.one()?;
        if bits.one()? == 1 {
            return None; // (scaling lists: no encoder here writes them)
        }
    }
    bits.golomb()?;
    match bits.golomb()? {
        0 => {
            bits.golomb()?;
        }
        1 => return None,
        _ => {}
    }
    bits.golomb()?;
    bits.one()?;
    let across = bits.golomb()?.checked_add(1)?;
    let down = bits.golomb()?.checked_add(1)?;
    let frames = bits.one()?;
    if frames == 0 {
        bits.one()?;
    }
    bits.one()?;
    let mut crop = [0u32; 4];
    if bits.one()? == 1 {
        for side in &mut crop {
            *side = bits.golomb()?;
        }
    }
    let (sx, sy) = match chroma {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let (fields, sy) = (2 - frames, sy * (2 - frames));
    let less = |whole: u32, a: u32, b: u32, step: u32| {
        whole.checked_sub(a.checked_add(b)?.checked_mul(step)?)
    };
    let width = less(across.checked_mul(16)?, crop[0], crop[1], sx)?;
    let height = less(
        down.checked_mul(16)?.checked_mul(fields)?,
        crop[2],
        crop[3],
        sy,
    )?;
    (width <= 16384 && height <= 16384).then_some((profile, level, width, height))
}

impl Video {
    /// A block of the stream taken in: how many pictures begin in it.
    pub fn take(&mut self, block: &[u8]) -> u64 {
        let mut pictures = 0;
        for at in units(block) {
            let unit = &block[at..];
            match unit[0] & 0x1F {
                kind @ (1 | 5) => {
                    self.slices += 1;
                    // (its first macroblock is 0: a picture begins)
                    if unit.get(1).is_some_and(|b| b & 0x80 != 0) {
                        pictures += 1;
                        self.keyframes += u64::from(kind == 5);
                    }
                }
                7 => {
                    if let Some((profile, level, width, height)) = sps(unit) {
                        (self.profile, self.level) = (profile, level);
                        (self.width, self.height) = (width, height);
                    }
                }
                _ => {}
            }
        }
        self.pictures += pictures;
        pictures
    }

    pub fn profile_name(&self) -> String {
        match self.profile {
            66 => "baseline".into(),
            77 => "main".into(),
            100 => "high".into(),
            other => format!("profile {other}"),
        }
    }
}

/// The colour's direction and endianness a run of 16-bit pixels is smoothest in: whether they
/// are big endian (neighbours in a picture are alike; read the wrong way round they jump).
pub fn is_big_endian(data: &[u8]) -> bool {
    let rough = |big: bool| -> u64 {
        let pixels = data.chunks_exact(2).take(200_000).map(|p| {
            let v = if big {
                u16::from_be_bytes([p[0], p[1]])
            } else {
                u16::from_le_bytes([p[0], p[1]])
            };
            [
                i64::from(v >> 11),
                i64::from(v >> 6 & 31),
                i64::from(v & 31),
            ]
        });
        let mut before = None;
        let mut sum = 0;
        for now in pixels {
            if let Some(before) = before.replace(now) {
                let steps = now
                    .iter()
                    .zip(before)
                    .map(|(a, b): (&i64, i64)| (a - b).unsigned_abs());
                sum += steps.sum::<u64>();
            }
        }
        sum
    };
    rough(true) < rough(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jpeg_s_header_is_read_along_its_segments() {
        let mut data = vec![0xFF, 0xD8];
        // (an APP0 that holds what looks like an end, then the frame, then the scan)
        data.extend_from_slice(&[0xFF, 0xE0, 0, 4, 0xFF, 0xD9]);
        data.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, 1, 0xE0, 2, 0x80, 3]);
        data.extend_from_slice(&[1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        data.extend_from_slice(&[0xFF, 0xDA, 0, 2]);
        assert_eq!(jpeg(&data[..data.len() - 1]), None);
        data.extend_from_slice(&[1, 2, 0xFF, 0, 3, 0xFF, 0xD9, 0, 0]);
        let said = jpeg(&data).unwrap();
        assert_eq!(
            (said.width, said.height, said.sampling),
            (640, 480, "4:2:0")
        );
        assert_eq!(jpeg_end(&data, said.begins), Some(data.len() - 2));
        assert_eq!(jpeg(b"no picture"), None);
    }

    #[test]
    fn pixels_are_turned_into_red_green_and_blue() {
        let red = [255, 0, 0, 255];
        assert_eq!(Pixels::Rgb565Le.rgba(&[0x00, 0xF8], 1, 1), red);
        assert_eq!(Pixels::Rgb565Be.rgba(&[0xF8, 0x00], 1, 1), red);
        assert_eq!(Pixels::Bgr565Le.rgba(&[0x1F, 0x00], 1, 1), red);
        assert_eq!(Pixels::Bgr888.rgba(&[0, 0, 255], 1, 1), red);
        assert_eq!(Pixels::Rgbx8888.rgba(&[255, 0, 0, 0], 1, 1), red);
        // (UYVY's white and black, and short data: black, not a panic)
        let pair = Pixels::Uyvy.rgba(&[128, 235, 128, 16], 2, 1);
        assert_eq!(pair, [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(Pixels::Bgr888.rgba(&[], 1, 1), [0, 0, 0, 255]);
    }

    #[test]
    fn sixteen_bit_pixels_are_told_little_from_big_endian() {
        let run = |big: bool| -> Vec<u8> {
            (0..4000u32)
                .flat_map(|n| {
                    let v = ((n / 130 % 32) << 11 | (n / 70 % 64) << 5 | (n / 200 % 32)) as u16;
                    if big {
                        v.to_be_bytes()
                    } else {
                        v.to_le_bytes()
                    }
                })
                .collect()
        };
        assert!(is_big_endian(&run(true)));
        assert!(!is_big_endian(&run(false)));
    }
}
