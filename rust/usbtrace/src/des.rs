//! DES, to read what two families of panels are sent in it: the TURZX command packets (CBC, a
//! key everyone knows) and the ZC-360's commands (single blocks). Only the way back, written
//! from the standard (FIPS 46-3): it needs no crate, and the tests hold it to the one the
//! drivers use.

const IP: [u8; 64] = [
    58, 50, 42, 34, 26, 18, 10, 2, 60, 52, 44, 36, 28, 20, 12, 4, 62, 54, 46, 38, 30, 22, 14, 6,
    64, 56, 48, 40, 32, 24, 16, 8, 57, 49, 41, 33, 25, 17, 9, 1, 59, 51, 43, 35, 27, 19, 11, 3, 61,
    53, 45, 37, 29, 21, 13, 5, 63, 55, 47, 39, 31, 23, 15, 7,
];
const FP: [u8; 64] = [
    40, 8, 48, 16, 56, 24, 64, 32, 39, 7, 47, 15, 55, 23, 63, 31, 38, 6, 46, 14, 54, 22, 62, 30,
    37, 5, 45, 13, 53, 21, 61, 29, 36, 4, 44, 12, 52, 20, 60, 28, 35, 3, 43, 11, 51, 19, 59, 27,
    34, 2, 42, 10, 50, 18, 58, 26, 33, 1, 41, 9, 49, 17, 57, 25,
];
const E: [u8; 48] = [
    32, 1, 2, 3, 4, 5, 4, 5, 6, 7, 8, 9, 8, 9, 10, 11, 12, 13, 12, 13, 14, 15, 16, 17, 16, 17, 18,
    19, 20, 21, 20, 21, 22, 23, 24, 25, 24, 25, 26, 27, 28, 29, 28, 29, 30, 31, 32, 1,
];
const P: [u8; 32] = [
    16, 7, 20, 21, 29, 12, 28, 17, 1, 15, 23, 26, 5, 18, 31, 10, 2, 8, 24, 14, 32, 27, 3, 9, 19,
    13, 30, 6, 22, 11, 4, 25,
];
const PC1: [u8; 56] = [
    57, 49, 41, 33, 25, 17, 9, 1, 58, 50, 42, 34, 26, 18, 10, 2, 59, 51, 43, 35, 27, 19, 11, 3, 60,
    52, 44, 36, 63, 55, 47, 39, 31, 23, 15, 7, 62, 54, 46, 38, 30, 22, 14, 6, 61, 53, 45, 37, 29,
    21, 13, 5, 28, 20, 12, 4,
];
const PC2: [u8; 48] = [
    14, 17, 11, 24, 1, 5, 3, 28, 15, 6, 21, 10, 23, 19, 12, 4, 26, 8, 16, 7, 27, 20, 13, 2, 41, 52,
    31, 37, 47, 55, 30, 40, 51, 45, 33, 48, 44, 49, 39, 56, 34, 53, 46, 42, 50, 36, 29, 32,
];
const SHIFTS: [u8; 16] = [1, 1, 2, 2, 2, 2, 2, 2, 1, 2, 2, 2, 2, 2, 2, 1];
#[rustfmt::skip]
const S: [[u8; 64]; 8] = [
    [14,4,13,1,2,15,11,8,3,10,6,12,5,9,0,7, 0,15,7,4,14,2,13,1,10,6,12,11,9,5,3,8,
     4,1,14,8,13,6,2,11,15,12,9,7,3,10,5,0, 15,12,8,2,4,9,1,7,5,11,3,14,10,0,6,13],
    [15,1,8,14,6,11,3,4,9,7,2,13,12,0,5,10, 3,13,4,7,15,2,8,14,12,0,1,10,6,9,11,5,
     0,14,7,11,10,4,13,1,5,8,12,6,9,3,2,15, 13,8,10,1,3,15,4,2,11,6,7,12,0,5,14,9],
    [10,0,9,14,6,3,15,5,1,13,12,7,11,4,2,8, 13,7,0,9,3,4,6,10,2,8,5,14,12,11,15,1,
     13,6,4,9,8,15,3,0,11,1,2,12,5,10,14,7, 1,10,13,0,6,9,8,7,4,15,14,3,11,5,2,12],
    [7,13,14,3,0,6,9,10,1,2,8,5,11,12,4,15, 13,8,11,5,6,15,0,3,4,7,2,12,1,10,14,9,
     10,6,9,0,12,11,7,13,15,1,3,14,5,2,8,4, 3,15,0,6,10,1,13,8,9,4,5,11,12,7,2,14],
    [2,12,4,1,7,10,11,6,8,5,3,15,13,0,14,9, 14,11,2,12,4,7,13,1,5,0,15,10,3,9,8,6,
     4,2,1,11,10,13,7,8,15,9,12,5,6,3,0,14, 11,8,12,7,1,14,2,13,6,15,0,9,10,4,5,3],
    [12,1,10,15,9,2,6,8,0,13,3,4,14,7,5,11, 10,15,4,2,7,12,9,5,6,1,13,14,0,11,3,8,
     9,14,15,5,2,8,12,3,7,0,4,10,1,13,11,6, 4,3,2,12,9,5,15,10,11,14,1,7,6,0,8,13],
    [4,11,2,14,15,0,8,13,3,12,9,7,5,10,6,1, 13,0,11,7,4,9,1,10,14,3,5,12,2,15,8,6,
     1,4,11,13,12,3,7,14,10,15,6,8,0,5,9,2, 6,11,13,8,1,4,10,7,9,5,0,15,14,2,3,12],
    [13,2,8,4,6,15,11,1,10,9,3,14,5,0,12,7, 1,15,13,8,10,3,7,4,12,5,6,11,0,14,9,2,
     7,11,4,1,9,12,14,2,0,6,10,13,15,3,5,8, 2,1,14,7,4,10,8,13,15,12,9,0,3,5,6,11],
];

/// The bits of `value` (of `width` of them) that `table` names, in its order.
fn permute(value: u64, width: u32, table: &[u8]) -> u64 {
    table.iter().fold(0, |out, &bit| {
        (out << 1) | ((value >> (width - u32::from(bit))) & 1)
    })
}

pub struct Des {
    /// the round keys, the last first (they undo what the first to the last did)
    keys: [u64; 16],
}

impl Des {
    pub fn new(key: &[u8; 8]) -> Des {
        let halves = permute(u64::from_be_bytes(*key), 64, &PC1);
        let (mut c, mut d) = (halves >> 28, halves & 0x0FFF_FFFF);
        let turn = |half: u64, by: u8| ((half << by) | (half >> (28 - by))) & 0x0FFF_FFFF;
        let mut keys = [0; 16];
        for (round, by) in SHIFTS.iter().enumerate() {
            (c, d) = (turn(c, *by), turn(d, *by));
            keys[15 - round] = permute((c << 28) | d, 56, &PC2);
        }
        Des { keys }
    }

    pub fn decrypt(&self, block: &[u8; 8]) -> [u8; 8] {
        let mixed = permute(u64::from_be_bytes(*block), 64, &IP);
        let (mut left, mut right) = (mixed >> 32, mixed & 0xFFFF_FFFF);
        for key in self.keys {
            let six = permute(right, 32, &E) ^ key;
            let mut four = 0u64;
            for (n, table) in S.iter().enumerate() {
                let bits = ((six >> (42 - 6 * n)) & 0x3F) as usize;
                let row = ((bits >> 4) & 2) | (bits & 1);
                four = (four << 4) | u64::from(table[row * 16 + ((bits >> 1) & 0xF)]);
            }
            (left, right) = (right, left ^ permute(four, 32, &P));
        }
        permute((right << 32) | left, 64, &FP).to_be_bytes()
    }

    /// `data`'s whole blocks in CBC, `start` the block before the first.
    pub fn decrypt_cbc(&self, start: &[u8; 8], data: &[u8]) -> Vec<u8> {
        let mut before = *start;
        let mut out = Vec::with_capacity(data.len());
        for block in data.chunks_exact(8) {
            let mut cipher = [0; 8];
            cipher.copy_from_slice(block);
            let plain = self.decrypt(&cipher);
            out.extend(plain.iter().zip(before).map(|(a, b)| a ^ b));
            before = cipher;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_undoes_the_standard_s_example() {
        // (FIPS 81's: the key 0123456789ABCDEF, "Now is t" to 3FA40E8A984D4815)
        let des = Des::new(&0x0123_4567_89AB_CDEF_u64.to_be_bytes());
        let cipher = 0x3FA4_0E8A_984D_4815_u64.to_be_bytes();
        assert_eq!(&des.decrypt(&cipher), b"Now is t");
    }

    #[test]
    fn it_reads_a_command_packet_as_the_drivers_make_them() {
        use lp_devices::turzx_packet::{packet, KEY, PACKET};
        let made = packet(121, &[0, 1, 2, 3, 1], 12_345_678).unwrap();
        let plain = Des::new(KEY).decrypt_cbc(KEY, &made[..504]);
        assert_eq!((made.len(), plain.len()), (PACKET, 504));
        assert_eq!(plain[..4], [121, 0, 0x1A, 0x6D]);
        assert_eq!(plain[4..8], 12_345_678u32.to_le_bytes());
        assert_eq!(plain[8..14], [0, 1, 2, 3, 1, 0]);
    }
}
