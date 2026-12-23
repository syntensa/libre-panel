//! What else is on the bus, and captures that are not whole: other devices are named by their
//! kind and never read, two panels are told both, a protocol is still named where the capture
//! begins in the middle, ends early, or holds no descriptors.

mod wire;

use lp_usbtrace::{Found, Other, Outcome, Refusal};
use wire::panels::{spoken, ALL};
use wire::{control, pause, put, read, setup, shots, told, write, File, Gadget, Kind, Shot, Tape};
use wire::{BULK, CONTROL, INTERRUPT, ISO, USBMON, USBPCAP};

const BOOT: (u8, u8, u8) = (3, 1, 1);

/// The transfers of both, in the order of their time.
fn beside(a: &[Shot], b: &[Shot]) -> Vec<Shot> {
    let mut all = [a, b].concat();
    all.sort_by_key(|s| s.at);
    all
}

fn case(name: &str) -> Option<Vec<Shot>> {
    spoken(ALL.iter().find(|c| c.name == name).unwrap(), 5)
}

/// What the report says of the panels (without its head, which counts the whole file).
fn body(outcome: &Outcome) -> &str {
    let from = outcome.report.find("\n**").unwrap();
    &outcome.report[from..]
}

/// The usage codes of a password, typed on a keyboard at address 9: each key a report of eight
/// bytes, pressed and let go.
fn typed(plugged: bool) -> Vec<Shot> {
    let tape = Tape::default();
    pause(&tape, 1); // (the panel is there first: the times are counted from it)
    let keyboard =
        Gadget::new(9, (0x046D, 0xC31C), "USB Keyboard").interface(BOOT, &[(0x81, 3, 8)]);
    if plugged {
        keyboard.plug(&tape);
    }
    for key in "correct horse battery staple 1234".bytes() {
        let code = match key {
            b'a'..=b'z' => key - b'a' + 4,
            b'1'..=b'9' => key - b'1' + 30,
            _ => 0x2C,
        };
        put(&tape, 9, 0x81, INTERRUPT, &[2, 0, code, 0, 0, 0, 0, 0]);
        pause(&tape, 5);
        put(&tape, 9, 0x81, INTERRUPT, &[0; 8]);
        pause(&tape, 5);
    }
    // (its lights: the one thing it is sent)
    control(&tape, 9, setup(0x21, 9, 0x0200, 0, 1), &[2]);
    shots(&tape)
}

#[test]
fn a_keyboard_beside_the_panel_is_named_and_none_of_its_keys_is_anywhere() {
    for case in ALL {
        let Some(panel) = spoken(case, 5) else {
            continue;
        };
        let alone = told(&panel);
        for plugged in [true, false] {
            let both = told(&beside(&panel, &typed(plugged)));
            // the text of the panel is the same to the letter as without the keyboard
            assert_eq!(body(&both), body(&alone), "{}", case.name);
            let what = if plugged {
                Other::Keyboard
            } else {
                Other::Input
            };
            assert_eq!(both.others, [(what, 1)], "{}", case.name);
        }
    }
    // and a keyboard alone is no panel; nor is it where it says of itself only that it is HID,
    // and its report descriptor that it is keys
    for plugged in [true, false] {
        let outcome = told(&typed(plugged));
        assert!(outcome.panels.is_empty());
        assert!(!outcome.report.contains("```"), "{}", outcome.report);
    }
    let tape = Tape::default();
    Gadget::new(9, (0x1234, 0x0001), "Pad")
        .interface((3, 0, 0), &[(0x81, 3, 32), (0x02, 3, 32)])
        .plug(&tape);
    let ask = setup(0x81, 6, 0x2200, 0, 64);
    control(
        &tape,
        9,
        ask,
        &[0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0xC0],
    );
    for n in 0..2000u32 {
        put(&tape, 9, 0x02, INTERRUPT, &[n as u8; 32]);
        put(&tape, 9, 0x81, INTERRUPT, &[4; 32]);
    }
    let outcome = told(&shots(&tape));
    assert_eq!(
        (outcome.panels.len(), &outcome.others[..]),
        (0, &[(Other::Keyboard, 1)][..])
    );
}

/// A device that says nothing of itself and sends short reports may be a keyboard with a
/// screen or lights: what it sends is not shown.
#[test]
fn what_could_be_keys_is_left_out_where_the_capture_has_no_descriptors() {
    let run = |described: bool| {
        let tape = Tape::default();
        let gadget = Gadget::new(7, (0x5131, 0x2007), "Thing")
            .interface((0xFF, 0, 0), &[(0x02, 2, 512), (0x81, 3, 8)]);
        if described {
            gadget.plug(&tape);
        }
        for n in 0..6u8 {
            put(&tape, 7, 0x81, INTERRUPT, &[2, 0, 0x17, 0xB3, 0, 0, 0, n]);
            put(
                &tape,
                7,
                0x02,
                BULK,
                &[&[0xA5, n][..], &[n; 40_000]].concat(),
            );
            pause(&tape, 100);
        }
        told(&shots(&tape)).report
    };
    let hidden = run(false);
    assert!(!hidden.contains("17 B3"), "{hidden}");
    assert!(hidden.contains("left out: without its descriptors it could be keys"));
    // (where the device says it is no keyboard, its answers are what a developer needs)
    assert!(run(true).contains("17 B3"));
}

#[test]
fn storage_network_and_the_like_are_named_by_kind_and_never_read() {
    // a JPEG on its way to a stick, to a phone, over a network: none of them is a panel's
    let picture = [
        &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16][..],
        b"JFIF\0",
        &[7; 60_000],
    ]
    .concat();
    // (its kind, the class its interface says, what goes over the bus)
    type Kind = (Other, Option<(u8, u8, u8)>, fn(&Tape, &[u8]));
    let kinds: Vec<Kind> = vec![
        (Other::Storage, Some((8, 6, 0x50)), |t, p| {
            (0..8).for_each(|_| put(t, 3, 2, BULK, p))
        }),
        (Other::Storage, None, |t, p| {
            for n in 0..8u8 {
                put(t, 3, 2, BULK, &[&b"USBC"[..], &[n; 27]].concat());
                put(t, 3, 2, BULK, p);
                put(t, 3, 0x81, BULK, &[&b"USBS"[..], &[0; 9]].concat());
            }
        }),
        (Other::Printer, Some((7, 1, 2)), |t, p| {
            (0..8).for_each(|_| put(t, 3, 2, BULK, p))
        }),
        (Other::Camera, Some((0x0E, 1, 0)), |t, p| {
            (0..8).for_each(|_| put(t, 3, 0x81, ISO, &p[..900]))
        }),
        (Other::Audio, Some((1, 2, 0)), |t, _| {
            (0..99).for_each(|_| put(t, 3, 1, ISO, &[5; 192]))
        }),
        (Other::Network, Some((2, 6, 0)), |t, p| {
            (0..8).for_each(|_| put(t, 3, 2, BULK, p))
        }),
        (Other::Hub, Some((9, 0, 0)), |t, _| {
            put(t, 3, 0x81, INTERRUPT, &[2])
        }),
        (Other::Phone, None, |t, p| {
            let command = [
                16u32.to_le_bytes(),
                [1, 0, 0x0D, 0x10],
                [1, 0, 0, 0],
                [0; 4],
            ]
            .concat();
            put(t, 3, 2, BULK, &command);
            (0..8).for_each(|_| put(t, 3, 2, BULK, p));
        }),
        (Other::Bluetooth, None, |t, p| {
            control(t, 3, setup(0x20, 0, 0, 0, 4), &[1, 4, 1, 0]);
            (0..8).for_each(|_| put(t, 3, 2, BULK, &p[..1000]));
        }),
        (Other::Both, None, |t, p| {
            for _ in 0..40 {
                put(t, 3, 2, BULK, &p[..20_000]);
                put(t, 3, 0x81, BULK, &p[..20_000]);
            }
        }),
        (Other::Quiet, None, |t, _| put(t, 3, 2, BULK, &[1, 2, 3])),
    ];
    for (what, class, talk) in kinds {
        let tape = Tape::default();
        if let Some(class) = class {
            let gadget = Gadget::new(3, (0x1111, 0x2222), "Its name");
            gadget
                .interface(class, &[(2, 2, 512), (0x81, 2, 512)])
                .plug(&tape);
        }
        talk(&tape, &picture);
        let outcome = told(&shots(&tape));
        assert_eq!(outcome.others, [(what, 1)], "{}", outcome.report);
        assert!(outcome.panels.is_empty());
        for word in ["Its name", "JFIF", "4A 46 49 46", "1111:2222", "```"] {
            assert!(
                !outcome.report.contains(word),
                "{what:?}: {}",
                outcome.report
            );
        }
    }
}

#[test]
fn two_panels_at_once_are_told_both() {
    let one = case("Turing 3.5\", revision A").unwrap();
    let tape = Tape::default();
    wire::panels::valkyrie(&tape, 6);
    let outcome = told(&beside(&one, &shots(&tape)));
    let protocols: Vec<&str> = outcome
        .panels
        .iter()
        .map(|p| p.protocol.unwrap().0)
        .collect();
    assert_eq!(protocols, ["usb-valkyrie", "serial-a"]);
    assert!(
        outcome.panels.iter().all(|p| p.news == 0),
        "{}",
        outcome.report
    );
    // the ZC-360's three screens are one panel, told once
    let zc360 = told(&case("JONSBO ZC-360").unwrap());
    assert_eq!(zc360.panels.len(), 1);
    assert!(zc360.report.contains("and 2 more like it on the bus"));
}

#[test]
fn a_capture_that_begins_in_the_middle_still_names_the_protocol() {
    let mut wrong = Vec::new();
    for case in ALL {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        // (from the second picture on, and without the descriptors: the maker's program ran)
        let most = shots.iter().map(|s| s.data.len()).max().unwrap();
        let large = |n: &usize| shots[*n].data.len() * 2 >= most;
        let large: Vec<usize> = (0..shots.len()).filter(large).collect();
        let from = large[large.len() / 3] + 1;
        let outcome = told(&shots[from..]);
        let named = outcome.panels.first().and_then(|p| p.protocol).map(|p| p.0);
        let fits = outcome
            .panels
            .first()
            .is_some_and(|p| p.also.iter().any(|also| also.0 == case.protocol));
        if named != Some(case.protocol) && !fits {
            wrong.push(format!("{}: {named:?}\n{}", case.name, outcome.report));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn without_descriptors_the_protocol_is_named_by_its_bytes() {
    let mut wrong = Vec::new();
    for case in ALL {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        let bare: Vec<Shot> = shots
            .into_iter()
            .filter(|s| !(s.kind == CONTROL && s.setup.unwrap()[..2] == [0x80, 6]))
            .collect();
        let outcome = told(&bare);
        let panel = &outcome.panels[0];
        let named = panel.protocol.map(|p| p.0) == Some(case.protocol);
        // (a JPEG in a TURZX packet is what Lian Li's screens take as well)
        let also: Vec<&str> = panel.also.iter().map(|p| p.0).collect();
        let more: &[&str] = match case.name {
            "TURZX 5.2\", JPEG" => &["usb-lianli"],
            _ => &[],
        };
        if panel.found != Found::Known || !named || also != more || panel.news != 0 {
            wrong.push(format!(
                "{}: {:?} {:?}\n{}",
                case.name, panel.protocol, panel.also, outcome.report
            ));
        }
        if !outcome.report.contains("its ids are not in the capture") {
            wrong.push(outcome.report);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Thermaltake's commands and AIGO's are the same bytes; only their pictures' pieces, and the
/// commands one of them has more, tell them apart.
#[test]
fn what_the_wire_does_not_tell_apart_is_said() {
    use lp_devices::thermaltake::command;
    let tape = Tape::default();
    for n in 0..30 {
        let text = command("POST conn 1", 100 + n, None, 1_795_600_000.5).unwrap();
        let mut report = text;
        report.resize(1024, 0);
        put(&tape, 4, 0x01, INTERRUPT, &report);
        pause(&tape, 100);
    }
    let outcome = told(&shots(&tape));
    let panel = &outcome.panels[0];
    let mut all = vec![panel.protocol.unwrap().0, panel.also[0].0];
    all.sort_unstable();
    assert_eq!(all, ["usb-aigo", "usb-thermaltake"]);
    assert!(
        outcome.report.contains("**This speaks one of these: "),
        "{}",
        outcome.report
    );
    assert!(outcome
        .report
        .contains("Its bytes alone do not tell them apart"));
}

#[test]
fn a_file_cut_off_anywhere_is_read_as_far_as_it_goes() {
    let shots = case("Turing 3.5\", revision A").unwrap();
    for file in [USBPCAP, USBMON] {
        let whole = write(&shots, file);
        for part in 1..40 {
            let end = whole.len() * part / 40;
            if let Ok(outcome) = read(&whole[..end]) {
                if part >= 5 {
                    assert_eq!(outcome.panels[0].protocol.unwrap().0, "serial-a", "{part}");
                }
            }
        }
        let outcome = read(&whole[..whole.len() * 2 / 3]).unwrap();
        assert!(outcome.cut_off);
        assert!(outcome
            .report
            .contains("the file ends in the middle of a packet"));
        assert!(!read(&whole).unwrap().cut_off);
    }
}

/// Wireshark keeps 65,535 bytes of a transfer unless it is told to keep more. What is not in
/// the file is neither the protocol's nor foreign to it, and after it the reader begins anew:
/// nothing in a driver's own traffic is new, and nothing is unsure, because the file ends each
/// transfer early.
#[test]
fn what_the_capture_cut_off_is_neither_known_nor_new() {
    let mut wrong = Vec::new();
    for case in ALL {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        for snap in [65_535, 16_384, 4096, 1100] {
            let outcome = read(&write(&shots, File { snap, ..USBPCAP })).unwrap();
            let panel = &outcome.panels[0];
            let named = panel.protocol.map(|p| p.0) == Some(case.protocol);
            let sure = outcome.report.contains(": sure (100.0 % of the ");
            if !named || !sure || panel.news != 0 || outcome.report.contains("(NEW)") {
                wrong.push(format!("{} at {snap}: {}", case.name, outcome.report));
            }
        }
    }
    let first: Vec<String> = wrong
        .iter()
        .map(|w| w.chars().take(3000).collect())
        .collect();
    assert!(
        wrong.is_empty(),
        "{} wrong\n{}",
        wrong.len(),
        first.join("\n\n")
    );
}

#[test]
fn every_form_of_the_file_says_the_same() {
    let shots = case("Valkyrie B360-GT VK").unwrap();
    let first = read(&write(&shots, USBPCAP)).unwrap();
    for kind in [Kind::UsbPcap, Kind::UsbMon(48), Kind::UsbMon(64)] {
        for (big, pcapng) in [(false, false), (false, true), (true, false), (true, true)] {
            let file = write(
                &shots,
                File {
                    kind,
                    big,
                    pcapng,
                    snap: 1 << 20,
                },
            );
            assert_eq!(body(&read(&file).unwrap()), body(&first));
        }
    }
    // (two files put one after the other are one pcapng with two sections)
    let twice = [
        write(&shots[..40], USBPCAP),
        write(
            &shots[40..],
            File {
                big: true,
                ..USBPCAP
            },
        ),
    ]
    .concat();
    assert_eq!(
        read(&twice).unwrap().panels[0].protocol.unwrap().0,
        "usb-valkyrie"
    );
}

#[test]
fn a_file_that_is_something_else_is_refused_by_name() {
    let mut ethernet = write(&[], USBMON);
    ethernet[20] = 1;
    let mut etl = 0x0001_0000u32.to_le_bytes().to_vec();
    etl.extend(0x4000u32.to_le_bytes());
    etl.resize(4096, 3);
    for (file, refusal) in [
        (Vec::new(), Refusal::Empty),
        (vec![0xD4, 0xC3], Refusal::Other),
        (ethernet, Refusal::Network(1)),
        (etl, Refusal::Etl),
        (
            b"PK\x03\x04and the rest of an archive".to_vec(),
            Refusal::Zip,
        ),
        (
            b"\x1f\x8b\x08\x00and the rest of a packed file".to_vec(),
            Refusal::Gzip,
        ),
        (
            b"ffff8801 1234567 S Bo:1:005:2 -115 6 = 45454545\n".to_vec(),
            Refusal::Text,
        ),
        (vec![0x91; 5000], Refusal::Other),
        (write(&[], USBMON), Refusal::NoPackets),
        (write(&[], USBPCAP), Refusal::NoPackets),
    ] {
        assert_eq!(read(&file).err(), Some(refusal), "{refusal:?}");
    }
}
