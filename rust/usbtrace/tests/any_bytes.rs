//! Any bytes at all: strangers send these files, so nothing in one may make the reader panic,
//! hang or eat memory, and no report may grow past what an issue takes.

mod wire;

use std::time::{Duration, Instant};

use wire::panels::{spoken, ALL};
use wire::{read, write, File, Kind, Shot, USBMON, USBPCAP};

/// A small generator (xorshift): the same bytes on every run.
struct Any(u64);

impl Any {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n.max(1)
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 24) as u8).collect()
    }
}

/// How long each part goes on (a panic in it fails the test; `read` checks the length), and
/// where it begins: LP_FUZZ="60 7" for a minute from another seed.
fn how_long() -> (Duration, u64) {
    let asked = std::env::var("LP_FUZZ").unwrap_or_default();
    let mut words = asked
        .split_whitespace()
        .map(|w| w.parse::<u64>().unwrap_or(1));
    let long = words
        .next()
        .map_or(Duration::from_millis(1500), Duration::from_secs);
    (long, words.next().unwrap_or(1))
}

#[test]
fn random_bytes_are_refused_or_read() {
    let (long, seed) = how_long();
    let mut any = Any(0x5EED_CAFE_F00D_1234 ^ seed << 20);
    let until = Instant::now() + long;
    while Instant::now() < until {
        let length = any.below(3000);
        let mut file = any.bytes(length);
        // (behind a good file's beginning, so that it is not refused at the first look)
        match any.below(4) {
            0 => {}
            n => {
                let form = [
                    USBPCAP,
                    USBMON,
                    File {
                        pcapng: true,
                        big: true,
                        ..USBMON
                    },
                ][n - 1];
                let mut start = write(&[], form);
                start.extend(file);
                file = start;
            }
        }
        let _ = read(&file);
    }
}

#[test]
fn a_capture_with_bytes_changed_is_read_all_the_same() {
    let (long, seed) = how_long();
    let mut any = Any(0xBAD_C0DE ^ seed << 20);
    let mut all: Vec<Vec<Shot>> = ALL.iter().filter_map(|case| spoken(case, 5)).collect();
    all.iter_mut().for_each(|shots| {
        // (cut to a tenth of their pictures: many more tries in the same time)
        shots.iter_mut().for_each(|s| s.data.truncate(3000));
        shots.truncate(200);
    });
    let until = Instant::now() + long * 2;
    let mut tries = 0u64;
    while Instant::now() < until {
        let mut shots = all[any.below(all.len())].clone();
        // (a byte before each transfer: a protocol nobody knows)
        if any.below(4) == 0 {
            shots.iter_mut().for_each(|s| s.data.insert(0, 0xB7));
        }
        // a panel's bytes changed, dropped, twice, cut short; its times and places too
        for _ in 0..any.below(12) {
            let n = any.below(shots.len());
            let value = any.next() as u8;
            let shot = &mut shots[n];
            let at = any.below(shot.data.len().min(40));
            match any.below(8) {
                0..=2 if !shot.data.is_empty() => shot.data[at] = value,
                3 => shot.data.truncate(at),
                4 => shot.at = any.next() >> 8,
                5 => shot.endpoint = value,
                6 => shot.kind = value % 5,
                _ => {
                    let again = shot.clone();
                    let to = any.below(shots.len());
                    shots.insert(to, again);
                }
            }
        }
        let kind = [Kind::UsbPcap, Kind::UsbMon(48), Kind::UsbMon(64)][any.below(3)];
        let (big, pcapng) = (any.below(2) == 1, any.below(2) == 1);
        let snap = [1 << 20, 65_535, 300, 31][any.below(4)];
        let mut file = write(
            &shots,
            File {
                kind,
                big,
                pcapng,
                snap,
            },
        );
        // and the file's own bytes: lengths, block types, link types
        for _ in 0..any.below(6) {
            let at = any.below(file.len());
            file[at] = any.next() as u8;
        }
        if any.below(5) == 0 {
            file.truncate(any.below(file.len()));
        }
        let _ = read(&file);
        tries += 1;
    }
    assert!(tries > 50, "only {tries} tries");
}

/// Thousands of devices, of endpoints, of kinds of transfers: what is kept of them has an end.
#[test]
fn a_file_of_a_thousand_devices_is_read_in_little_time() {
    let mut any = Any(7);
    let mut shots = Vec::new();
    for n in 0..60_000u64 {
        let length = any.below(90);
        shots.push(Shot {
            at: n * 1000,
            address: any.next() as u16 % 3000 + 1,
            endpoint: any.next() as u8,
            kind: 3,
            setup: None,
            data: any.bytes(length),
        });
    }
    let began = Instant::now();
    read(&write(&shots, USBPCAP)).unwrap();
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
}
