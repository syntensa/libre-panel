//! A QR code (ISO/IEC 18004) of a short text, for the address a phone opens (phones.rs):
//! bytes, versions 1 to 6 (up to 106 of them) at error correction M, which stands a
//! reflection or a smudge on the monitor. An address in the home network has some forty.

/// What each version has at level M: its codewords for error correction a block, and its
/// blocks with their data codewords (all of one version alike up to version 7).
const VERSIONS: [(usize, usize, usize); 6] = [
    (10, 1, 16),
    (16, 1, 28),
    (26, 1, 44),
    (18, 2, 32),
    (24, 2, 43),
    (16, 4, 27),
];
/// The light edge a reader needs round the code, in modules.
const QUIET: usize = 4;

/// A code's modules: `dark[y * size + x]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub size: usize,
    dark: Vec<bool>,
}

/// A product in GF(256) as the codes use it (0x11D).
fn times(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b != 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a = a << 1 ^ if a & 0x80 != 0 { 0x1D } else { 0 };
        b >>= 1;
    }
    out
}

/// The Reed-Solomon codewords of a block's data: `count` of them.
fn correction(data: &[u8], count: usize) -> Vec<u8> {
    // the generator's coefficients, the highest (1) left out
    let mut generator = vec![0u8; count];
    generator[count - 1] = 1;
    let mut root = 1u8;
    for _ in 0..count {
        for at in 0..count {
            generator[at] = times(generator[at], root);
            if at + 1 < count {
                generator[at] ^= generator[at + 1];
            }
        }
        root = times(root, 2);
    }
    let mut rest = vec![0u8; count];
    for byte in data {
        let factor = byte ^ rest.remove(0);
        rest.push(0);
        for (left, coefficient) in rest.iter_mut().zip(&generator) {
            *left ^= times(*coefficient, factor);
        }
    }
    rest
}

/// The text's codewords, data and correction, in the order they are placed.
fn codewords(text: &[u8], version: usize) -> Vec<u8> {
    let (corrections, blocks, each) = VERSIONS[version - 1];
    let mut bits: Vec<bool> = Vec::new();
    let mut put = |value: usize, count: usize| {
        bits.extend((0..count).rev().map(|n| value >> n & 1 != 0));
    };
    put(0b0100, 4); // (bytes)
    put(text.len(), 8);
    text.iter().for_each(|byte| put(usize::from(*byte), 8));
    let room = blocks * each * 8;
    let end = (bits.len() + 4).min(room).next_multiple_of(8);
    bits.resize(end, false);
    let mut data: Vec<u8> = (bits.chunks(8))
        .map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
        .collect();
    let mut fill = [0xEC, 0x11].into_iter().cycle();
    data.resize_with(blocks * each, || fill.next().unwrap_or(0));
    // (a codeword of each block in turn, then their corrections so)
    let data: Vec<&[u8]> = data.chunks(each).collect();
    let checks: Vec<Vec<u8>> = (data.iter())
        .map(|block| correction(block, corrections))
        .collect();
    let mut out = Vec::new();
    for n in 0..each {
        out.extend(data.iter().map(|block| block[n]));
    }
    for n in 0..corrections {
        out.extend(checks.iter().map(|block| block[n]));
    }
    out
}

/// The 15 bits that say level M and the mask, the highest first.
fn format_bits(mask: usize) -> usize {
    let mut rest = mask << 10; // (level M is 00)
    for bit in (10..15).rev() {
        if rest >> bit & 1 != 0 {
            rest ^= 0x537 << (bit - 10);
        }
    }
    (mask << 10 | rest) ^ 0x5412
}

fn masked(mask: usize, x: usize, y: usize) -> bool {
    let sum = match mask {
        0 => (y + x) % 2,
        1 => y % 2,
        2 => x % 3,
        3 => (y + x) % 3,
        4 => (y / 2 + x / 3) % 2,
        5 => y * x % 2 + y * x % 3,
        6 => (y * x % 2 + y * x % 3) % 2,
        _ => ((y + x) % 2 + y * x % 3) % 2,
    };
    sum == 0
}

/// A code being drawn: its modules, and which of them are no data.
struct Drawing {
    code: Code,
    fixed: Vec<bool>,
}

impl Drawing {
    fn set(&mut self, x: usize, y: usize, dark: bool) {
        let at = y * self.code.size + x;
        self.code.dark[at] = dark;
        self.fixed[at] = true;
    }

    /// A pattern of squares in one another round (cx, cy); what is outside the code left out.
    fn target(&mut self, cx: usize, cy: usize, reach: usize, light: &[usize]) {
        let size = self.code.size;
        for y in cy.saturating_sub(reach)..=(cy + reach).min(size - 1) {
            for x in cx.saturating_sub(reach)..=(cx + reach).min(size - 1) {
                let ring = x.abs_diff(cx).max(y.abs_diff(cy));
                self.set(x, y, !light.contains(&ring));
            }
        }
    }

    /// Everything that is no data: the finders with their light edges, the timing, the one
    /// alignment pattern of versions 2 to 6, and the format of `mask`, twice.
    fn patterns(&mut self, version: usize, mask: usize) {
        let size = self.code.size;
        for n in 0..size {
            self.set(n, 6, n % 2 == 0);
            self.set(6, n, n % 2 == 0);
        }
        for (x, y) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            self.target(x, y, 4, &[2, 4]);
        }
        if version > 1 {
            self.target(size - 7, size - 7, 2, &[1]);
        }
        self.format(mask);
    }

    fn format(&mut self, mask: usize) {
        let size = self.code.size;
        let bits = format_bits(mask);
        for n in 0..15 {
            let dark = bits >> n & 1 != 0;
            // (round the finder at the top left, past the timing)
            match n {
                0..=5 => self.set(8, n, dark),
                6 => self.set(8, 7, dark),
                7 => self.set(8, 8, dark),
                8 => self.set(7, 8, dark),
                _ => self.set(14 - n, 8, dark),
            }
            // (and beside the two others)
            match n {
                0..=7 => self.set(size - 1 - n, 8, dark),
                _ => self.set(8, size - 15 + n, dark),
            }
        }
        self.set(8, size - 8, true);
    }

    /// The codewords' bits, in columns of two from the right, up and down in turn.
    fn data(&mut self, words: &[u8]) {
        let size = self.code.size;
        let mut bits =
            (words.iter()).flat_map(|word| (0..8).rev().map(move |n| word >> n & 1 != 0));
        let mut up = true;
        let mut right = size - 1;
        while right > 0 {
            if right == 6 {
                right = 5; // (the timing's column)
            }
            for n in 0..size {
                let y = if up { size - 1 - n } else { n };
                for x in [right, right - 1] {
                    if !self.fixed[y * size + x] {
                        self.code.dark[y * size + x] = bits.next().unwrap_or(false);
                    }
                }
            }
            up = !up;
            right = right.saturating_sub(2);
        }
    }

    fn mask(&mut self, mask: usize) {
        let size = self.code.size;
        for y in 0..size {
            for x in 0..size {
                let at = y * size + x;
                self.code.dark[at] ^= !self.fixed[at] && masked(mask, x, y);
            }
        }
    }
}

impl Code {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    /// How badly a reader takes it (the standard's four rules): the mask with the least wins.
    fn penalty(&self) -> usize {
        let size = self.size;
        let mut sum = 0;
        for turned in [false, true] {
            let at = |line: usize, n: usize| match turned {
                false => self.dark(n, line),
                true => self.dark(line, n),
            };
            for line in 0..size {
                let mut run = 1;
                for n in 1..=size {
                    if n < size && at(line, n) == at(line, n - 1) {
                        run += 1;
                        continue;
                    }
                    if run >= 5 {
                        sum += run - 2;
                    }
                    run = 1;
                }
                // (what looks like a finder, with its light edge on one side)
                for n in 0..size.saturating_sub(10) {
                    let bits = (n..n + 11).fold(0, |bits, n| bits << 1 | usize::from(at(line, n)));
                    if bits == 0b101_1101_0000 || bits == 0b000_0101_1101 {
                        sum += 40;
                    }
                }
            }
        }
        for y in 1..size {
            for x in 1..size {
                let dark = self.dark(x, y);
                let alike = [(x - 1, y), (x, y - 1), (x - 1, y - 1)];
                if alike.iter().all(|(x, y)| self.dark(*x, *y) == dark) {
                    sum += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|dark| **dark).count();
        sum + (dark * 20).abs_diff(size * size * 10) / (size * size) * 10
    }

    /// The code as an SVG path of its dark modules, in modules, its light edge included: for a
    /// picture `side()` wide and high.
    pub fn path(&self) -> String {
        let mut path = String::new();
        for y in 0..self.size {
            let mut x = 0;
            while x < self.size {
                let run = (x..self.size).take_while(|x| self.dark(*x, y)).count();
                if run > 0 {
                    let (left, top) = (x + QUIET, y + QUIET);
                    path.push_str(&format!("M{left} {top}h{run}v1h-{run}z"));
                }
                x += run.max(1);
            }
        }
        path
    }

    pub fn side(&self) -> usize {
        self.size + 2 * QUIET
    }
}

/// The code of `text` with `mask`; None where it is too long.
fn drawn(text: &str, mask: usize) -> Option<Code> {
    let fits = |(_, blocks, each): &(usize, usize, usize)| text.len() + 2 <= blocks * each;
    let version = VERSIONS.iter().position(fits)? + 1;
    let size = 17 + 4 * version;
    let mut drawing = Drawing {
        code: Code {
            size,
            dark: vec![false; size * size],
        },
        fixed: vec![false; size * size],
    };
    drawing.patterns(version, mask);
    drawing.data(&codewords(text.as_bytes(), version));
    drawing.mask(mask);
    Some(drawing.code)
}

/// The QR code of `text`; None where it is longer than 106 bytes.
pub fn encode(text: &str) -> Option<Code> {
    (0..8)
        .filter_map(|mask| drawn(text, mask))
        .min_by_key(Code::penalty)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader of a clean code, written from the standard and not from the writer above: the
    /// format, the codewords as they lie, their correction checked, the text.
    fn read(code: &Code) -> String {
        let size = code.size;
        let version = (size - 17) / 4;
        let mut first = 0;
        // (row 8 from the left, then column 8 upwards: the highest bit first)
        for x in [0, 1, 2, 3, 4, 5, 7, 8] {
            first = first << 1 | usize::from(code.dark(x, 8));
        }
        for y in [7, 5, 4, 3, 2, 1, 0] {
            first = first << 1 | usize::from(code.dark(8, y));
        }
        let mut second = 0;
        for y in (size - 7..size).rev() {
            second = second << 1 | usize::from(code.dark(8, y));
        }
        for x in size - 8..size {
            second = second << 1 | usize::from(code.dark(x, 8));
        }
        assert_eq!(first, second, "the format is there twice");
        assert!(code.dark(8, size - 8));
        let told = first ^ 0b10101_0000010010;
        assert_eq!(told >> 13, 0b00, "level M");
        let mask = told >> 10 & 7;
        let a_pattern = |x: usize, y: usize| {
            let corner = (x < 9 && y < 9) || (x < 9 && y >= size - 8) || (x >= size - 8 && y < 9);
            let middle = 4 * version + 10;
            let near = version > 1 && x.abs_diff(middle) <= 2 && y.abs_diff(middle) <= 2;
            corner || x == 6 || y == 6 || near
        };
        let mut bits = Vec::new();
        let columns: Vec<usize> = (0..size).rev().filter(|x| *x != 6).collect();
        for (n, pair) in columns.chunks(2).enumerate() {
            let rows: Vec<usize> = match n % 2 {
                0 => (0..size).rev().collect(),
                _ => (0..size).collect(),
            };
            for y in rows {
                for x in pair {
                    if a_pattern(*x, y) {
                        continue;
                    }
                    let (i, j) = (y, *x);
                    let turned = match mask {
                        0b000 => (i + j) % 2 == 0,
                        0b001 => i % 2 == 0,
                        0b010 => j % 3 == 0,
                        0b011 => (i + j) % 3 == 0,
                        0b100 => (i / 2 + j / 3) % 2 == 0,
                        0b101 => (i * j) % 2 + (i * j) % 3 == 0,
                        0b110 => ((i * j) % 2 + (i * j) % 3) % 2 == 0,
                        _ => ((i + j) % 2 + (i * j) % 3) % 2 == 0,
                    };
                    bits.push(code.dark(*x, y) != turned);
                }
            }
        }
        let words: Vec<u8> = (bits.chunks_exact(8))
            .map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
            .collect();
        let (corrections, blocks) =
            [(10, 1), (16, 1), (26, 1), (18, 2), (24, 2), (16, 4)][version - 1];
        let mut data = Vec::new();
        for block in 0..blocks {
            let own: Vec<u8> = words.iter().skip(block).step_by(blocks).copied().collect();
            // (every root of the generator is one of the block's: no error in it)
            let mut root = 1u8;
            for _ in 0..corrections {
                let value = own.iter().fold(0, |sum, word| times(sum, root) ^ word);
                assert_eq!(value, 0, "a block's correction");
                root = times(root, 2);
            }
            data.extend_from_slice(&own[..own.len() - corrections]);
        }
        assert_eq!(data[0] >> 4, 0b0100, "bytes");
        let nibbles: Vec<u8> = data
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .collect();
        let length = usize::from(nibbles[1] << 4 | nibbles[2]);
        let text: Vec<u8> = (nibbles[3..3 + 2 * length].chunks(2))
            .map(|pair| pair[0] << 4 | pair[1])
            .collect();
        String::from_utf8(text).unwrap()
    }

    #[test]
    fn what_is_written_is_read_back_at_every_length_and_mask() {
        for text in [
            "http://10.0.0.2:8766/#ABCDEFGH",
            "http://192.168.178.123:8766/#K7MPQ2XW",
            "http://255.255.255.255:65535/#ZZZZ9999",
            "http://a-computer-with-a-long-name.local:8766/#ABCDEFGH",
        ] {
            assert_eq!(read(&encode(text).unwrap()), text);
        }
        for length in 0..=106 {
            let text: String = "http://192.168.0.1:8766/#"
                .chars()
                .cycle()
                .take(length)
                .collect();
            for mask in 0..8 {
                assert_eq!(
                    read(&drawn(&text, mask).unwrap()),
                    text,
                    "{length}, mask {mask}"
                );
            }
        }
        assert_eq!(encode(&"x".repeat(107)), None);
    }

    /// Numbers the standard's readers know: the correction of the well-known "HELLO WORLD" at
    /// 1-M, and the format bits of level M.
    #[test]
    fn the_correction_and_the_format_are_the_standards() {
        let data = [
            32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17,
        ];
        let checks = [196, 35, 39, 119, 235, 215, 231, 226, 93, 23];
        assert_eq!(correction(&data, 10), checks);
        let formats = [
            0b101010000010010,
            0b101000100100101,
            0b101111001111100,
            0b101101101001011,
            0b100010111111001,
            0b100000011001110,
            0b100111110010111,
            0b100101010100000,
        ];
        assert_eq!((0..8).map(format_bits).collect::<Vec<_>>(), formats);
    }

    #[test]
    fn the_path_draws_the_dark_modules_inside_a_light_edge() {
        let code = encode("http://10.0.0.2:8766/#ABCDEFGH").unwrap();
        assert_eq!((code.size, code.side()), (29, 37));
        let mut dark = 0;
        for run in code.path().split_terminator('z') {
            let run = run.strip_prefix('M').unwrap();
            let (at, run) = run.split_once('h').unwrap();
            let (x, y) = at.split_once(' ').unwrap();
            let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
            let run: usize = run.split_once('v').unwrap().0.parse().unwrap();
            assert!(x >= 4 && y >= 4 && x + run <= 33 && y < 33);
            assert!((x..x + run).all(|x| code.dark(x - 4, y - 4)));
            dark += run;
        }
        assert_eq!(dark, code.dark.iter().filter(|dark| **dark).count());
    }
}
