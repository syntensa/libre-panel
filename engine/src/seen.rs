//! The frames of a stream somebody watches (live.rs), and what is new in each: the blocks of 16
//! x 16 pixels that changed, how much there is to see in them, and how far a text was scrolled.
//!
//! A frame is gone through once, block row by block row, so that what is looked at is still in
//! the processor's caches when it is converted: a screen of 1920 x 1200 is nine megabytes, and
//! going through it again for each question took longer than x264.

use std::sync::Arc;

/// What a block (a macroblock) is, in pixels.
pub const MB: usize = 16;
/// Where a text was scrolled to is found by the rows of strips so many blocks wide, one of
/// every three.
const STRIP: usize = 4;
const STRIPS: usize = 3;
/// So many blocks changed are looked at for a scroll, and so many rows must agree on it.
const SCROLL_BLOCKS: usize = 24;
const SCROLL_ROWS: usize = 24;
/// The farthest scroll looked for, in rows.
const SCROLL_MOST: usize = 480;

/// The frame's size, and its blocks across and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub w: usize,
    pub h: usize,
    pub cols: usize,
    pub rows: usize,
}

/// A block's part of a plane: where its first pixel is, the plane's stride, its columns, rows.
pub struct Part {
    pub at: usize,
    pub stride: usize,
    pub w: usize,
    pub h: usize,
}

impl Shape {
    pub fn new(w: usize, h: usize) -> Result<Shape, String> {
        if w < 32 || h < 32 || !w.is_multiple_of(2) || !h.is_multiple_of(2) {
            return Err(format!("no stream of {w}x{h}: even sizes from 32x32 on"));
        }
        Ok(Shape {
            w,
            h,
            cols: w.div_ceil(MB),
            rows: h.div_ceil(MB),
        })
    }

    /// The length of a frame as x264 takes it: I420, its light, then its blue, then its red.
    pub fn bytes(&self) -> usize {
        self.w * self.h * 3 / 2
    }

    pub fn blocks(&self) -> usize {
        self.cols * self.rows
    }

    /// Where a block's first pixel is.
    pub fn place(&self, block: usize) -> (usize, usize) {
        (block % self.cols * MB, block / self.cols * MB)
    }

    /// The block's part of the light (0), the blue (1) or the red (2) of an I420 frame.
    pub fn part(&self, block: usize, plane: usize) -> Part {
        let (x, y) = self.place(block);
        let (w, h) = (MB.min(self.w - x), MB.min(self.h - y));
        if plane == 0 {
            return Part {
                at: y * self.w + x,
                stride: self.w,
                w,
                h,
            };
        }
        let before = self.w * self.h + (plane - 1) * (self.w / 2) * (self.h / 2);
        Part {
            at: before + y / 2 * (self.w / 2) + x / 2,
            stride: self.w / 2,
            w: w / 2,
            h: h / 2,
        }
    }

    /// A block of `from` to the same place of `to` (I420 both).
    pub fn copy(&self, block: usize, from: &[u8], to: &mut [u8]) {
        for plane in 0..3 {
            for row in self.part(block, plane).rows() {
                to[row.clone()].copy_from_slice(&from[row]);
            }
        }
    }
}

impl Part {
    pub fn rows(&self) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        (0..self.h).map(|r| self.at + r * self.stride..self.at + r * self.stride + self.w)
    }
}

/// How a frame's pixels lie as it comes: the light alone and then its colours, or each whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixels {
    /// I420, BT.709 in limited range: as x264 takes them (a video's own, a picture scaled)
    I420,
    /// blue, green, red and nothing, a byte each: as a screen is captured. Made x264's only
    /// where they changed: ffmpeg took ten times as long for a whole frame as to capture it.
    Bgrx,
}

impl Pixels {
    /// A frame's length.
    pub fn bytes(self, shape: &Shape) -> usize {
        match self {
            Pixels::I420 => shape.bytes(),
            Pixels::Bgrx => shape.w * shape.h * 4,
        }
    }
}

/// A frame as it came.
#[derive(Clone, Debug)]
pub struct Frame {
    pub data: Arc<Vec<u8>>,
    pub pixels: Pixels,
}

/// A block that changed: how much there is to see in it, and how far it is from what was there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Changed {
    pub block: usize,
    /// how far its pixels are from those beside them or those above, whichever is less: what
    /// an encoder that knows their neighbours has to send
    pub texture: u32,
    pub apart: u32,
}

/// A block's pixels as x264 takes them.
struct Tile {
    light: [u8; MB * MB],
    blue: [u8; MB * MB / 4],
    red: [u8; MB * MB / 4],
}

/// The newest frame, and what is new in it.
pub struct Seen {
    pub shape: Shape,
    last: Option<Frame>,
    /// the frame as x264 takes it (I420)
    pub now: Vec<u8>,
    /// each strip's rows as numbers, row after row, strip after strip, as they are and as they
    /// were before the newest frame (0: a row of one colour, which says nothing of where it was)
    prints: Vec<u64>,
    were: Vec<u64>,
    pub changed: Vec<Changed>,
    /// how many rows further down (below 0: up) most of what changed was before
    pub scroll: Option<i64>,
}

impl Seen {
    pub fn new(shape: Shape) -> Seen {
        Seen {
            shape,
            last: None,
            now: vec![128; shape.bytes()],
            prints: vec![0; shape.cols / STRIP / STRIPS * shape.h],
            were: vec![0; shape.cols / STRIP / STRIPS * shape.h],
            changed: Vec::new(),
            scroll: None,
        }
    }

    /// Whether there was a frame yet.
    pub fn any(&self) -> bool {
        self.last.is_some()
    }

    /// A new frame: whether anything in it changed.
    pub fn take(&mut self, frame: Frame) -> bool {
        self.changed.clear();
        self.scroll = None;
        // (one whose pixels lie otherwise is new all over)
        let old = self.last.take().filter(|old| old.pixels == frame.pixels);
        let mut differs = vec![true; self.shape.cols];
        // (each strip's rows that changed: from the first block to the last)
        let mut rows = vec![0..0; self.shape.cols / STRIP / STRIPS];
        for r in 0..self.shape.rows {
            if let Some(old) = &old {
                differing(&self.shape, &frame, old, r, &mut differs);
                if !differs.contains(&true) {
                    continue;
                }
            }
            for (c, _) in differs.iter().enumerate().filter(|(_, differs)| **differs) {
                let block = r * self.shape.cols + c;
                let tile = tile_of(&self.shape, &frame, block);
                let apart = lay(&self.shape, &tile, block, &mut self.now);
                self.changed.push(Changed {
                    block,
                    texture: texture(&tile.light),
                    apart,
                });
            }
            self.print(r, &differs, &mut rows);
        }
        if old.is_some() && self.changed.len() >= SCROLL_BLOCKS {
            if let Some((down, share)) = self.scrolled(&rows) {
                self.scroll = Some(down);
                // (what was there before costs next to nothing)
                for changed in &mut self.changed {
                    changed.apart = (f64::from(changed.apart) * (1.0 - share)) as u32;
                }
            }
        }
        for (strip, rows) in rows.into_iter().enumerate() {
            let rows = strip * self.shape.h + rows.start..strip * self.shape.h + rows.end;
            self.were[rows.clone()].copy_from_slice(&self.prints[rows]);
        }
        self.last = Some(frame);
        !self.changed.is_empty()
    }

    /// The rows of the strips that changed in block row `r`, as numbers.
    fn print(&mut self, r: usize, differs: &[bool], rows: &mut [std::ops::Range<usize>]) {
        let strips = differs.chunks_exact(STRIP).step_by(STRIPS).zip(rows);
        for (strip, (differs, rows)) in strips.enumerate() {
            if !differs.contains(&true) {
                continue;
            }
            let here = r * MB..((r + 1) * MB).min(self.shape.h);
            for y in here.clone() {
                let at = y * self.shape.w + strip * STRIPS * STRIP * MB;
                let print = fingerprint(&self.now[at..at + STRIP * MB]);
                self.prints[strip * self.shape.h + y] = print;
            }
            if rows.start == rows.end {
                rows.start = here.start; // (the first of this strip's that changed)
            }
            rows.end = here.end;
        }
    }

    /// How many rows further down (below 0: up) most of what changed was before, and the share
    /// of the rows it is true of. `rows`: those that changed, in each strip.
    fn scrolled(&self, rows: &[std::ops::Range<usize>]) -> Option<(i64, f64)> {
        let mut votes = vec![0usize; 2 * SCROLL_MOST + 1];
        let mut told = 0;
        let mut were: Vec<(u64, usize)> = Vec::new();
        for (strip, rows) in rows.iter().enumerate() {
            let at = strip * self.shape.h;
            were.clear();
            were.extend(rows.clone().map(|y| (self.were[at + y], y)));
            were.retain(|(print, _)| *print != 0);
            were.sort_unstable();
            for y in rows.clone() {
                let print = self.prints[at + y];
                if print == 0 {
                    continue;
                }
                told += 1;
                let at = were.partition_point(|(was, _)| *was < print);
                // (it was in one place alone: a row that is there twice says nothing)
                let there = |at: usize| were.get(at).is_some_and(|(was, _)| *was == print);
                if there(at) && !there(at + 1) {
                    let vote = (were[at].1 + SCROLL_MOST).checked_sub(y);
                    if let Some(votes) = vote.and_then(|vote| votes.get_mut(vote)) {
                        *votes += 1;
                    }
                }
            }
        }
        let (vote, count) = votes.into_iter().enumerate().max_by_key(|(_, n)| *n)?;
        let down = vote as i64 - SCROLL_MOST as i64;
        let agreed = down != 0 && count >= SCROLL_ROWS && count * 4 >= told;
        agreed.then(|| (down, count as f64 / told as f64))
    }
}

/// Which blocks of block row `r` differ between two frames of the same kind.
fn differing(shape: &Shape, new: &Frame, old: &Frame, r: usize, differs: &mut [bool]) {
    differs.fill(false);
    let mut look = |at: usize, wide: usize, of_block: usize| {
        let (a, b) = (&new.data[at..at + wide], &old.data[at..at + wide]);
        if a == b {
            return; // (most of a desktop's rows, most of the time)
        }
        let blocks = a.chunks(of_block).zip(b.chunks(of_block));
        for (differs, (a, b)) in differs.iter_mut().zip(blocks) {
            *differs = *differs || a != b;
        }
    };
    let first = r * shape.cols;
    match new.pixels {
        Pixels::Bgrx => {
            for y in r * MB..((r + 1) * MB).min(shape.h) {
                look(y * shape.w * 4, shape.w * 4, MB * 4);
            }
        }
        Pixels::I420 => {
            for plane in 0..3 {
                let part = shape.part(first, plane);
                let of_block = if plane == 0 { MB } else { MB / 2 };
                for line in 0..part.h {
                    look(part.at + line * part.stride, part.stride, of_block);
                }
            }
        }
    }
}

/// A block of a frame as x264 takes it.
fn tile_of(shape: &Shape, frame: &Frame, block: usize) -> Tile {
    let mut tile = Tile {
        light: [0; MB * MB],
        blue: [0; MB * MB / 4],
        red: [0; MB * MB / 4],
    };
    match frame.pixels {
        Pixels::I420 => {
            let planes = [&mut tile.light[..], &mut tile.blue, &mut tile.red];
            for (plane, to) in planes.into_iter().enumerate() {
                let part = shape.part(block, plane);
                let wide = if plane == 0 { MB } else { MB / 2 };
                for (to, row) in to.chunks_exact_mut(wide).zip(part.rows()) {
                    to[..part.w].copy_from_slice(&frame.data[row]);
                }
            }
        }
        Pixels::Bgrx => {
            let part = shape.part(block, 0);
            // (a block over the frame's edge: black beyond it, and not taken from there)
            let mut edge = [[0u8; MB * 4]; MB];
            let mut pixels = [&[0u8; MB * 4]; MB];
            let rows = part
                .rows()
                .map(|row| &frame.data[row.start * 4..row.end * 4]);
            if part.w < MB {
                for (to, row) in edge.iter_mut().zip(rows) {
                    to[..part.w * 4].copy_from_slice(row);
                }
                pixels = std::array::from_fn(|n| &edge[n]);
            } else {
                for (to, row) in pixels.iter_mut().zip(rows) {
                    if let Ok(row) = row.try_into() {
                        *to = row;
                    }
                }
            }
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: the processor has AVX2 (asked just now), all it takes
                unsafe { convert_avx2(&pixels, &mut tile) };
                return tile;
            }
            convert(&pixels, &mut tile);
        }
    }
    tile
}

/// What a pixel's blue, green and red give its light, and four pixels' together their blue and
/// their red: BT.709 in limited range, in 32768ths (what light) and in quarters of them.
const LIGHT: [i32; 3] = [2032, 20127, 5983];
const BLUE: [i32; 3] = [14392, -11094, -3298];
const RED: [i32; 3] = [-1320, -13072, 14392];
/// 16 and 128, the least light and no colour, and a half to round with.
const LEAST_LIGHT: i32 = (16 << 15) + (1 << 14);
const NO_COLOUR: i32 = (128 << 17) + (1 << 16);

/// A block's pixels (blue, green, red, nothing) as x264 takes them, the colours of each two by
/// two pixels their average.
fn convert(pixels: &[&[u8; MB * 4]; MB], tile: &mut Tile) {
    let of = |p: &[u8], by: [i32; 3]| -> i32 { (0..3).map(|i| i32::from(p[i]) * by[i]).sum() };
    for (to, row) in tile.light.chunks_exact_mut(MB).zip(pixels) {
        for (y, p) in to.iter_mut().zip(row.chunks_exact(4)) {
            *y = ((of(p, LIGHT) + LEAST_LIGHT) >> 15) as u8;
        }
    }
    let colours = tile.blue.iter_mut().zip(&mut tile.red);
    for (n, (blue, red)) in colours.enumerate() {
        let (row, at) = (n / (MB / 2) * 2, n % (MB / 2) * 8);
        let two = |row: usize, by| {
            of(&pixels[row][at..at + 4], by) + of(&pixels[row][at + 4..at + 8], by)
        };
        *blue = ((two(row, BLUE) + two(row + 1, BLUE) + NO_COLOUR) >> 17) as u8;
        *red = ((two(row, RED) + two(row + 1, RED) + NO_COLOUR) >> 17) as u8;
    }
}

/// [`convert`] with AVX2, eight pixels at a time: the same numbers.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn convert_avx2(pixels: &[&[u8; MB * 4]; MB], tile: &mut Tile) {
    use std::arch::x86_64::*;
    // (each pixel's three numbers and nothing, as sixteen bits each)
    let by = |c: [i32; 3]| {
        let c = c.map(|c| c as i16);
        _mm256_setr_epi16(
            c[0], c[1], c[2], 0, c[0], c[1], c[2], 0, c[0], c[1], c[2], 0, c[0], c[1], c[2], 0,
        )
    };
    let (light, blue, red) = (by(LIGHT), by(BLUE), by(RED));
    let least = _mm256_set1_epi32(LEAST_LIGHT);
    let none = _mm256_set1_epi32(NO_COLOUR);
    let zero = _mm256_setzero_si256();
    for (n, two) in pixels.chunks_exact(2).enumerate() {
        // (the sums of each two pixels side by side, of both rows, for the colours)
        let mut sums = [[zero; 2]; 2];
        for (line, row) in two.iter().enumerate() {
            let mut lit = [zero; 2];
            for half in 0..2 {
                let px = _mm256_loadu_si256(row[half * 32..].as_ptr().cast());
                let low = _mm256_unpacklo_epi8(px, zero);
                let high = _mm256_unpackhi_epi8(px, zero);
                let sum = _mm256_hadd_epi32(
                    _mm256_madd_epi16(low, light),
                    _mm256_madd_epi16(high, light),
                );
                lit[half] = _mm256_srai_epi32(_mm256_add_epi32(sum, least), 15);
                sums[line][half] = _mm256_add_epi16(
                    _mm256_unpacklo_epi64(low, high),
                    _mm256_unpackhi_epi64(low, high),
                );
            }
            // (packed lane by lane, then the lanes put in order)
            let words = _mm256_permute4x64_epi64(_mm256_packs_epi32(lit[0], lit[1]), 0b11_01_10_00);
            let bytes = _mm256_permute4x64_epi64(_mm256_packus_epi16(words, words), 0b00_00_10_00);
            let to = tile.light[(2 * n + line) * MB..][..MB].as_mut_ptr();
            _mm_storeu_si128(to.cast(), _mm256_castsi256_si128(bytes));
        }
        let left = _mm256_add_epi16(sums[0][0], sums[1][0]);
        let right = _mm256_add_epi16(sums[0][1], sums[1][1]);
        for (by, to) in [(blue, &mut tile.blue), (red, &mut tile.red)] {
            // (left's four and right's four, lane by lane: 0 1, 4 5, 2 3, 6 7)
            let four = _mm256_hadd_epi32(_mm256_madd_epi16(left, by), _mm256_madd_epi16(right, by));
            let four = _mm256_srai_epi32(_mm256_add_epi32(four, none), 17);
            let eight = _mm256_permute4x64_epi64(four, 0b11_01_10_00);
            let words = _mm256_packs_epi32(eight, eight);
            let words = _mm256_permute4x64_epi64(words, 0b00_00_10_00);
            let bytes = _mm256_packus_epi16(words, words);
            let to = to[n * MB / 2..][..MB / 2].as_mut_ptr();
            _mm_storel_epi64(to.cast(), _mm256_castsi256_si128(bytes));
        }
    }
}

/// A block laid into a frame: how far its light is from what was there.
fn lay(shape: &Shape, tile: &Tile, block: usize, now: &mut [u8]) -> u32 {
    let mut sum = 0;
    for (plane, from) in [&tile.light[..], &tile.blue, &tile.red]
        .into_iter()
        .enumerate()
    {
        let part = shape.part(block, plane);
        let wide = if plane == 0 { MB } else { MB / 2 };
        for (from, row) in from.chunks_exact(wide).zip(part.rows()) {
            let to = &mut now[row];
            if plane == 0 {
                sum += apart(&from[..part.w], to);
            }
            to.copy_from_slice(&from[..part.w]);
        }
    }
    sum
}

/// How far two rows are apart, byte by byte.
fn apart(a: &[u8], b: &[u8]) -> u32 {
    let (a, b) = (&a[..a.len().min(b.len())], &b[..a.len().min(b.len())]);
    #[cfg(target_arch = "x86_64")]
    let (sum, a, b) = {
        use std::arch::x86_64::*;
        let (sixteens_a, rest_a) = a.split_at(a.len() & !15);
        let (sixteens_b, rest_b) = b.split_at(b.len() & !15);
        // SAFETY: SSE2, which every x86-64 has; sixteen bytes read from chunks of sixteen
        let sum = unsafe {
            let mut sum = _mm_setzero_si128();
            for (a, b) in sixteens_a.chunks_exact(16).zip(sixteens_b.chunks_exact(16)) {
                let a = _mm_loadu_si128(a.as_ptr().cast());
                let b = _mm_loadu_si128(b.as_ptr().cast());
                sum = _mm_add_epi64(sum, _mm_sad_epu8(a, b));
            }
            _mm_cvtsi128_si32(_mm_add_epi64(sum, _mm_srli_si128(sum, 8))) as u32
        };
        (sum, rest_a, rest_b)
    };
    #[cfg(not(target_arch = "x86_64"))]
    let sum = 0;
    let rest = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(*b)));
    sum + rest.sum::<u32>()
}

fn texture(light: &[u8; MB * MB]) -> u32 {
    let across = light
        .chunks_exact(MB)
        .map(|row| apart(&row[1..], &row[..MB - 1]));
    let down = apart(&light[MB..], &light[..MB * MB - MB]);
    down.min(across.sum())
}

/// A row's light as one number; 0 for a row of one colour.
fn fingerprint(row: &[u8]) -> u64 {
    if row[1..] == row[..row.len() - 1] {
        return 0;
    }
    let mut hash = 0x9e37_79b9_7f4a_7c15_u64;
    for eight in row.chunks_exact(8) {
        let v = u64::from_le_bytes(eight.try_into().unwrap_or_default());
        hash = (hash ^ v).wrapping_mul(0xff51_afd7_ed55_8ccd);
        hash ^= hash >> 32;
    }
    hash | 1
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Numbers that look like any (xorshift), the same each time.
    pub struct Any(pub u32);

    impl Any {
        pub fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0
        }
    }

    /// A screen's frame of `shape`, each pixel as `of` says (red, green, blue).
    pub fn frame(shape: &Shape, mut of: impl FnMut(usize, usize) -> [u8; 3]) -> Frame {
        let mut data = Vec::with_capacity(shape.w * shape.h * 4);
        for y in 0..shape.h {
            for x in 0..shape.w {
                let [r, g, b] = of(x, y);
                data.extend([b, g, r, 0]);
            }
        }
        Frame {
            data: Arc::new(data),
            pixels: Pixels::Bgrx,
        }
    }

    /// Rows of something like letters on white, `down` rows further down than they were.
    pub fn text(shape: &Shape, down: usize) -> Frame {
        frame(shape, |x, y| {
            let (line, row) = ((y + down) / 20, (y + down) % 20);
            let mut any = Any((line * 7919 + x / 3 * 31 + row * 977 + 1) as u32);
            let number = (0..5).map(|_| any.next()).last().unwrap_or(0);
            match row < 14 && number.is_multiple_of(3) {
                true => [20, 20, 30],
                false => [255, 255, 255],
            }
        })
    }

    #[test]
    fn colours_become_bt_709_in_limited_range() {
        let shape = Shape::new(48, 32).unwrap();
        for (rgb, yuv) in [
            ([0, 0, 0], [16, 128, 128]),
            ([255, 255, 255], [235, 128, 128]),
            ([255, 0, 0], [63, 102, 240]),
            ([0, 255, 0], [173, 42, 26]),
            ([0, 0, 255], [32, 240, 118]),
        ] {
            let mut seen = Seen::new(shape);
            assert!(seen.take(frame(&shape, |_, _| rgb)));
            let (light, colours) = seen.now.split_at(48 * 32);
            let (blue, red) = colours.split_at(24 * 16);
            for (plane, value) in [light, blue, red].into_iter().zip(yuv) {
                assert!(plane.iter().all(|v| *v == value), "{rgb:?}: {}", plane[0]);
            }
        }
    }

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn eight_pixels_at_a_time_are_the_same_numbers() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let mut any = Any(1);
        for n in 0..2000 {
            let mut rows = [[0u8; MB * 4]; MB];
            for p in rows.iter_mut().flatten() {
                let v = (any.next() >> 24) as u8;
                *p = if n % 2 == 0 { v } else { (v >> 7) * 255 };
            }
            let pixels = std::array::from_fn(|n| &rows[n]);
            let new = || Tile {
                light: [0; 256],
                blue: [0; 64],
                red: [0; 64],
            };
            let (mut one, mut eight) = (new(), new());
            convert(&pixels, &mut one);
            // SAFETY: the processor has AVX2 (asked above)
            unsafe { convert_avx2(&pixels, &mut eight) };
            assert_eq!(one.light, eight.light);
            assert_eq!((one.blue, one.red), (eight.blue, eight.red));
        }
    }

    #[test]
    fn only_what_changed_is_found_also_at_the_edge() {
        // (72 x 56: four and a half blocks across, three and a half down)
        let shape = Shape::new(72, 56).unwrap();
        let mut seen = Seen::new(shape);
        let plain = |x: usize, y: usize| [(x * 3) as u8, (y * 4) as u8, 90];
        assert!(seen.take(frame(&shape, plain)));
        assert_eq!(seen.changed.len(), 5 * 4);
        assert!(!seen.take(frame(&shape, plain)));
        assert!(seen.changed.is_empty());
        for (x, y, block) in [(17, 3, 1), (71, 55, 19), (0, 48, 15)] {
            let mut seen = Seen::new(shape);
            seen.take(frame(&shape, plain));
            let was = seen.now.clone();
            let other = move |a, b| match (a, b) == (x, y) {
                true => [255, 255, 255],
                false => plain(a, b),
            };
            assert!(seen.take(frame(&shape, other)));
            let blocks: Vec<usize> = seen.changed.iter().map(|c| c.block).collect();
            assert_eq!(blocks, [block]);
            assert!(seen.changed[0].apart > 0);
            // (nothing of the frame is another's than that block's)
            let mut whole = Seen::new(shape);
            whole.take(frame(&shape, other));
            assert_eq!(seen.now, whole.now);
            let differ = seen.now[..72 * 56].iter().zip(&was).filter(|(a, b)| a != b);
            assert_eq!(differ.count(), 1);
        }
        // (a frame whose pixels lie otherwise is new all over)
        let light = Frame {
            data: Arc::new(vec![90; shape.bytes()]),
            pixels: Pixels::I420,
        };
        assert!(seen.take(light.clone()));
        assert_eq!(seen.changed.len(), 20);
        // (one pixel of the red plane alone)
        let mut data = light.data.to_vec();
        *data.last_mut().unwrap() = 91;
        assert!(seen.take(Frame {
            data: Arc::new(data),
            pixels: Pixels::I420,
        }));
        assert_eq!(seen.changed.len(), 1);
        assert_eq!(seen.changed[0].block, 19);
    }

    #[test]
    fn a_text_that_was_scrolled_is_found_again() {
        let shape = Shape::new(640, 400).unwrap();
        for (from, to) in [(0, 37), (200, 137), (50, 170)] {
            let mut seen = Seen::new(shape);
            seen.take(text(&shape, from));
            assert_eq!(seen.scroll, None);
            assert!(seen.take(text(&shape, to)));
            assert_eq!(seen.scroll, Some(to as i64 - from as i64));
        }
        // (another picture altogether is none)
        let mut seen = Seen::new(shape);
        seen.take(text(&shape, 0));
        let mut any = Any(9);
        assert!(seen.take(frame(&shape, |_, _| [(any.next() >> 24) as u8; 3])));
        assert_eq!(seen.scroll, None);
    }
}
