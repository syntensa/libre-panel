//! Protocols nobody knows, made up: the report must hold what a driver can be written from,
//! where a picture begins, what its header says and how large it is.

mod wire;

use lp_usbtrace::{Found, Outcome};
use wire::panels::{frame, jpegs};
use wire::{pause, put, shots, told, Gadget, Tape, BULK, INTERRUPT};

fn has(outcome: &Outcome, lines: &[&str]) {
    for line in lines {
        assert!(
            outcome.report.contains(line),
            "no \"{line}\" in\n{}",
            outcome.report
        );
    }
}

/// A JPEG in reports of 1024 bytes, each after a header: A7, the count of reports, this one's
/// number, its payload's length (big endian), the picture's length (little endian), zeros.
#[test]
fn a_jpeg_in_numbered_reports_is_taken_apart() {
    if !jpegs() {
        return;
    }
    let tape = Tape::default();
    Gadget::new(3, (0x5131, 0x2007), "Cooler LCD")
        .interface((3, 0, 0), &[(0x01, 3, 1024), (0x81, 3, 1024)])
        .plug(&tape);
    let mut hello = vec![0xA0, 0x01, 0x42];
    hello.resize(1024, 0);
    put(&tape, 3, 0x01, INTERRUPT, &hello);
    let mut said = b"\xA0\x01OK model=LX-41 sn=QQ71-22 fw=2.0".to_vec();
    said.resize(1024, 0);
    put(&tape, 3, 0x81, INTERRUPT, &said);
    for n in 0..6 {
        let jpeg = lp_decode::save_jpeg(&frame((640, 172), n), 80 + n as i64).unwrap();
        let count = jpeg.chunks(1008).count();
        for (number, piece) in jpeg.chunks(1008).enumerate() {
            let mut report = vec![0xA7, 0x10];
            report.extend((count as u16).to_be_bytes());
            report.extend((number as u16).to_be_bytes());
            report.extend((piece.len() as u16).to_be_bytes());
            report.extend((jpeg.len() as u32).to_le_bytes());
            report.extend([0; 4]);
            report.extend(piece);
            report.resize(1024, 0);
            put(&tape, 3, 0x01, INTERRUPT, &report);
        }
        pause(&tape, 30);
    }
    let outcome = told(&shots(&tape));
    let panel = &outcome.panels[0];
    assert_eq!(
        (panel.found, panel.size),
        (Found::Unknown, Some((640, 172)))
    );
    assert!(panel.pictures.len() >= 2);
    has(
        &outcome,
        &[
            "**No protocol Libre Panel knows. Here is what a developer needs.**",
            "A picture (JPEG) begins at byte 16 of the first transfer of a frame.",
            "each after the first has a header of 16 bytes",
            "- bytes 0 to 1: always A7 10",
            "- bytes 2 to 3: the count of transfers, big endian",
            "- bytes 4 to 5: counts up with each transfer of the frame, from 1, big endian",
            "- bytes 6 to 7: how much of the picture is in it, big endian",
            "- bytes 8 to 11: the picture's length, little endian",
            "JPEG (4:2:0), 640 x 172",
            // the handshake, both ways, its serial number left out
            "A0 01 42 (then zeros)",
            "OK model=LX-41 sn=······· fw=2.0",
            "about 31.",
        ],
    );
    // (nothing of a picture: its quantisation tables, its text)
    assert!(!outcome.report.contains("FF D8"), "{}", outcome.report);
    assert!(!outcome.report.contains("JFIF"));
}

/// Pixels as they are after a header of 12 bytes sent by itself, as one picture a frame.
#[test]
fn raw_pixels_are_sized_by_their_rows() {
    for (size, big) in [((480, 480), false), ((320, 240), true), ((284, 240), false)] {
        let tape = Tape::default();
        Gadget::new(3, (0x5131, 0x2008), "Round LCD")
            .interface((0xFF, 0, 0), &[(0x01, 2, 512), (0x81, 2, 512)])
            .plug(&tape);
        put(&tape, 3, 0x01, BULK, b"\x01\x00\x00\x00init");
        for n in 0..8u32 {
            let pixels = lp_devices::serial_panel::rgb565(&frame(size, n as usize), !big).unwrap();
            let mut header = vec![0xEB, 0x90, 0x02, 0x00];
            header.extend(n.to_le_bytes());
            header.extend((pixels.len() as u32).to_be_bytes());
            put(&tape, 3, 0x01, BULK, &header);
            for piece in pixels.chunks(65536) {
                put(&tape, 3, 0x01, BULK, piece);
            }
            pause(&tape, 40);
        }
        let outcome = told(&shots(&tape));
        let panel = &outcome.panels[0];
        assert_eq!(panel.found, Found::Unknown, "{}", outcome.report);
        let (w, h) = size;
        assert_eq!(panel.size, Some((w as u32, h as u32)), "{}", outcome.report);
        let endian = if big { "big" } else { "little" };
        has(
            &outcome,
            &[
                &format!("A frame repeats: {} bytes each time", w * h * 2 + 12),
                "- bytes 0 to 3: always EB 90 02 00",
                "- bytes 4 to 5: counts up with each frame, from 0, little endian",
                "the pixels' length, big endian",
                &format!("{w} x {h} at 2 bytes a pixel (RGB565, {endian} endian"),
            ],
        );
        assert_eq!(panel.pictures[0].data.len(), (w * h * 4) as usize);
    }
}

/// The ids of a panel that is known, and another protocol on them: that is said, with what a
/// developer needs all the same.
#[test]
fn a_known_id_that_speaks_another_way_is_told_as_that() {
    let tape = Tape::default();
    Gadget::new(3, (0x374A, 0xA005), "Vk-Copl-09")
        .interface((0xFF, 0, 0), &[(0x02, 2, 512), (0x81, 2, 512)])
        .plug(&tape);
    for n in 0..6 {
        let pixels = lp_devices::ms9132::frame_packet(&frame((640, 480), n), false).unwrap();
        put(&tape, 3, 0x02, BULK, &pixels[8..pixels.len() - 8]);
        pause(&tape, 40);
    }
    let outcome = told(&shots(&tape));
    let panel = &outcome.panels[0];
    assert_eq!(
        (panel.found, panel.protocol.unwrap().0),
        (Found::Like, "usb-valkyrie")
    );
    assert_eq!(panel.size, Some((640, 480)), "{}", outcome.report);
    has(
        &outcome,
        &[
            "**This has the USB ids of Valkyrie's cooler screens' protocol",
            "640 x 480 at 3 bytes a pixel",
        ],
    );
}
