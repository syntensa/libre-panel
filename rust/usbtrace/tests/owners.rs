//! What captures of owners' panels had that no driver's own traffic has: the maker's program at
//! work, a port that is opened and closed and nothing else, a panel that comes twice. Each made
//! up here anew.

mod wire;

use lp_usbtrace::{Found, Outcome};
use wire::panels::{spoken, ALL};
use wire::{
    control, pause, put, read, setup, shots, told, write, File, Gadget, Shot, Tape, BULK,
    INTERRUPT, USBPCAP,
};

const ASLEEP: (u16, u16) = (0x1A86, 0xCA21);
const AWAKE: (u16, u16) = (0x1D6B, 0xA080);
/// What a port of the family answers for its speed, whatever it was set to.
const OWN: u32 = 0x0600_0000;

fn coding(baud: u32) -> Vec<u8> {
    [&baud.to_le_bytes()[..], &[0, 0, 8]].concat()
}

fn set_speed(tape: &Tape, address: u16, baud: u32) {
    control(tape, address, setup(0x21, 0x20, 0, 0, 7), &coding(baud));
}

/// A serial port opened as Windows does it (what it says is asked, its speed set, its lines
/// raised, and what it said before given back), and closed.
fn opened(tape: &Tape, address: u16) {
    let ask = || control(tape, address, setup(0xA1, 0x21, 0, 0, 7), &coding(OWN));
    ask();
    ask();
    set_speed(tape, address, 115_200);
    ask();
    control(tape, address, setup(0x21, 0x22, 1, 0, 0), &[]);
    set_speed(tape, address, OWN);
    ask();
    control(tape, address, setup(0x21, 0x22, 0, 0, 0), &[]);
}

/// The Turing 8" as its driver speaks to it, awake: at `address`, from `after` ms on.
fn turing_8(address: u16, after: u64) -> Vec<Shot> {
    let case = ALL.iter().find(|c| c.name == "Turing 8\", revision C");
    let mut shots = spoken(case.unwrap(), address).unwrap();
    for shot in &mut shots {
        shot.at += after * 1_000_000;
        if shot.setup.is_some() && shot.data.len() == 18 && shot.data[..2] == [18, 1] {
            shot.data[8..10].copy_from_slice(&AWAKE.0.to_le_bytes());
            shot.data[10..12].copy_from_slice(&AWAKE.1.to_le_bytes());
        }
    }
    shots
}

fn beside(all: &[&[Shot]]) -> Vec<Shot> {
    let mut all = all.concat();
    all.sort_by_key(|s| s.at);
    all
}

/// The shots, and after them what `more` does (the panel's address is 5).
fn and_then(shots_before: &[Shot], more: impl FnOnce(&Tape)) -> Vec<Shot> {
    let tape = Tape::default();
    {
        let mut bus = tape.lock().unwrap();
        bus.now = shots_before.last().unwrap().at;
        bus.shots = shots_before.to_vec();
    }
    pause(&tape, 300);
    more(&tape);
    shots(&tape)
}

fn row<'a>(outcome: &'a Outcome, name: &str) -> &'a str {
    let start = format!("| {name} | ");
    let line = outcome.report.lines().find(|l| l.starts_with(&start));
    line.unwrap_or_else(|| panic!("no {name} in\n{}", outcome.report))
}

#[test]
fn a_port_that_is_only_opened_and_closed_is_told_as_that() {
    let tape = Tape::default();
    Gadget::serial_port(5, ASLEEP, "").plug(&tape);
    for _ in 0..12 {
        opened(&tape, 5);
        pause(&tape, 1000);
    }
    let outcome = told(&shots(&tape));
    let [panel] = &outcome.panels[..] else {
        panic!("one panel in\n{}", outcome.report);
    };
    assert_eq!(panel.found, Found::Silent);
    assert_eq!(panel.protocol.map(|p| p.0), Some("serial-c"));
    assert!(panel.models.is_empty() && panel.nearest.is_none());
    let report = &outcome.report;
    for said in [
        "**This has the USB ids of the Turing protocol, revision C (serial), but nothing was sent \
         to it.** Its serial port was opened and closed 12 times, about every 1.0 s, and not a \
         byte went over it.",
        "For a better capture: quit every other program",
        "set to 115,200 baud, 8N1, then to 100,663,296 baud, 8N1 (what the port itself answers)",
        "Turing 8\" (`turing-8`)",
        "[the port's speed is set: 115,200 baud, 8N1]",
    ] {
        assert!(report.contains(said), "no {said} in\n{report}");
    }
    for wrong in [
        "another way",
        "another protocol",
        "Nearest",
        "What a frame is made of",
    ] {
        assert!(!report.contains(wrong), "{wrong} in\n{report}");
    }
    // (enough to see how it is opened, not every second of it)
    assert!(report.lines().count() < 70, "{report}");
}

#[test]
fn the_speed_told_is_the_one_that_held_when_data_went() {
    // (the port is closed at the end, and what it said before given back)
    let shots = and_then(&turing_8(5, 0), |tape| {
        set_speed(tape, 5, OWN);
        control(tape, 5, setup(0x21, 0x22, 0, 0, 0), &[]);
    });
    let outcome = told(&shots);
    assert_eq!(
        row(&outcome, "Serial port"),
        "| Serial port | 115,200 baud, 8N1, DTR 1, RTS 1 |"
    );
}

#[test]
fn a_panel_that_comes_again_is_told_once() {
    // its port at another address before, opened once; beside it the family's port of a panel
    // asleep, opened every second
    let first = Tape::default();
    Gadget::serial_port(4, AWAKE, "").plug(&first);
    opened(&first, 4);
    let port = Tape::default();
    pause(&port, 40);
    Gadget::serial_port(3, ASLEEP, "").plug(&port);
    for _ in 0..6 {
        opened(&port, 3);
        pause(&port, 100);
    }
    let outcome = told(&beside(&[&shots(&first), &shots(&port), &turing_8(5, 200)]));
    assert_eq!(outcome.panels.len(), 1, "{}", outcome.report);
    assert_eq!(outcome.panels[0].news, 0, "{}", outcome.report);
    let line = row(&outcome, "The same panel");
    for said in [
        "the same ids at another address, at 0.0 s: opened once; set to",
        "it comes with a second port, `1a86:ca21`: opened and closed 6 times",
        "nothing was sent to it",
    ] {
        assert!(line.contains(said), "no {said} in {line}");
    }

    // plugged in again: all of it twice
    let twice = beside(&[&turing_8(5, 0), &turing_8(7, 60_000)]);
    let outcome = told(&twice);
    assert_eq!(outcome.panels.len(), 1, "{}", outcome.report);
    assert_eq!(outcome.panels[0].news, 0, "{}", outcome.report);
    let line = row(&outcome, "The same panel");
    assert!(
        line.contains(
            "at another address too, from 60.0 s to 60.4 s (plugged in again in between): 8,236 KB"
        ),
        "{line}"
    );
    assert!(!outcome.report.contains("more like it on the bus"));

    // and what was new there is not lost
    let command = |number: u8| {
        let mut out = vec![number, 0xEF, 0x69, 0, 0, 0, 1];
        out.resize(250, 0);
        out
    };
    let first = and_then(&turing_8(5, 0), |tape| {
        put(tape, 5, 0x02, BULK, &command(0x8F))
    });
    let second = and_then(&turing_8(7, 60_000), |tape| {
        (0..3).for_each(|_| put(tape, 7, 0x02, BULK, &command(0xCF)));
    });
    let outcome = told(&beside(&[&first, &second]));
    assert_eq!(outcome.panels.len(), 1);
    assert_eq!(outcome.panels[0].news, 1, "{}", outcome.report);
    let said = "- at its other address: 8F";
    assert!(outcome.report.contains(said), "{}", outcome.report);
}

/// A box of revision C as the maker's program sends it: (offset, width) of each run, cut into
/// 249 bytes and a zero where it is long.
fn a_box(number: u32, runs: &[(u32, usize)]) -> Vec<u8> {
    let mut rows = Vec::new();
    for &(offset, width) in runs {
        if width == 1 {
            rows.extend_from_slice(&(offset | 0x80_0000).to_be_bytes()[1..]);
        } else {
            rows.extend_from_slice(&offset.to_be_bytes()[1..]);
            rows.extend_from_slice(&(width as u16).to_be_bytes());
        }
        rows.extend([0x24, 0x1D, 0x01, 0xFF].repeat(width));
    }
    boxed(number, &rows)
}

fn boxed(number: u32, rows: &[u8]) -> Vec<u8> {
    let mut out = vec![0xCC, 0xEF, 0x69, 0];
    out.extend_from_slice(&(rows.len() as u32 + 2).to_be_bytes()[1..]);
    out.extend_from_slice(&[0, 0, 0]);
    out.extend_from_slice(&number.to_be_bytes());
    out.resize(250, 0);
    let whole = [rows, &[0xEF, 0x69]].concat();
    let cut: Vec<u8> = if rows.len() > 250 {
        whole.chunks(249).collect::<Vec<_>>().join(&0)
    } else {
        whole
    };
    out.extend(cut);
    out.resize(out.len().next_multiple_of(250), 0);
    out
}

/// The changed pixels alone: twelve rows of 800 pixels, in each a wide run, a narrow one and one
/// of a single pixel, none as wide as the one above it.
fn changed_pixels() -> Vec<(u32, usize)> {
    let row = |y: u32| {
        let at = (300 + y) * 800;
        [
            (at + 100, 9 + y as usize),
            (at + 300, 2 + y as usize % 3),
            (at + 420, 1),
        ]
    };
    (0..12).flat_map(row).collect()
}

#[test]
fn the_maker_s_boxes_of_changed_pixels_are_read_run_by_run() {
    let shots = and_then(&turing_8(5, 0), |tape| {
        put(tape, 5, 0x02, BULK, &a_box(5, &changed_pixels()));
        pause(tape, 500);
        // (a short one, uncut; then what goes where nothing changed)
        put(tape, 5, 0x02, BULK, &a_box(6, &[(8000, 7), (8020, 3)]));
        pause(tape, 500);
        put(tape, 5, 0x02, BULK, &boxed(7, &[0x80, 0, 0, 0, 0, 0]));
    });
    let outcome = told(&shots);
    let report = &outcome.report;
    assert_eq!(outcome.panels[0].news, 2, "{report}");
    for said in [
        "its boxes are no rectangles: 2 of them hold only the pixels that changed, as runs of their \
         own widths (up to 36 runs, ",
        "one pixel alone has 80 on its offset and no width",
        "where nothing changed, a box goes all the same: 80 and zeros in place of its runs, 1 time",
        "BGRA, 4 bytes a pixel, parts of up to 321 x 12: ",
    ] {
        assert!(report.contains(said), "no {said} in\n{report}");
    }
    assert!(
        !report.contains(" x 0") && !report.contains("not made of runs"),
        "{report}"
    );

    // cut off in the middle of a box: nothing to complain of, and the rest is read
    let last = shots.len() - 3;
    let mut wide = changed_pixels();
    wide.extend((0..200).map(|y| ((400 + y) * 800 + 7, 90 + y as usize % 5)));
    let mut cut = shots.clone();
    cut[last].data = a_box(5, &wide);
    let file = write(
        &cut,
        File {
            snap: 65_535,
            ..USBPCAP
        },
    );
    let outcome = read(&file).unwrap();
    assert_eq!(outcome.panels[0].news, 2, "{}", outcome.report);
    assert!(outcome.report.contains(": sure (100.0 % of the "));

    // and one that is made otherwise is told as that
    let other: Vec<u8> = (0..900u32).map(|n| (n * 7 % 251) as u8 & 0x7F).collect();
    let outcome = told(&and_then(&turing_8(5, 0), |tape| {
        put(tape, 5, 0x02, BULK, &boxed(5, &other));
    }));
    assert!(outcome
        .report
        .contains("a box is not made of runs of an offset"));
}

#[test]
fn after_a_picture_that_was_cut_off_the_next_command_is_read() {
    let case = ALL.iter().find(|c| c.name == "9.16\" V2").unwrap();
    let Some(shots) = spoken(case, 5) else {
        return; // (no JPEGs here)
    };
    let live = [0x55, 0xAA, 7, 0, 0x11, 0x17, 1];
    let shots = and_then(&shots, |tape| put(tape, 5, 0x02, BULK, &live));
    // (the command right behind a picture)
    let picture = shots
        .iter()
        .rposition(|s| s.data.len() > 4096 && s.endpoint == 2);
    let mut order = shots.clone();
    let mut moved = order.pop().unwrap();
    moved.at = order[picture.unwrap()].at + 1000;
    order.insert(picture.unwrap() + 1, moved);
    let outcome = read(&write(
        &order,
        File {
            snap: 4096,
            ..USBPCAP
        },
    ))
    .unwrap();
    let report = &outcome.report;
    assert_eq!(outcome.panels[0].news, 0, "{report}");
    assert!(
        !report.contains("07/5") && !report.contains("[not known]"),
        "{report}"
    );
    assert!(report.contains("the live picture goes on"), "{report}");
    assert!(report.contains(": sure (100.0 % of the "), "{report}");
    // the panel's own number, which its first answer begins with: not a sign of it
    assert!(report.contains("\"uid\":\"····"), "{report}");
    for part in ["7316", "A1B2", "C3D4", "0718"] {
        assert!(!report.contains(part), "{part} in\n{report}");
    }
}

#[test]
fn a_port_s_word_on_its_lines_is_no_answer_of_the_panel_s() {
    let mut command = vec![0x8F, 0xEF, 0x69, 0, 0, 0, 1];
    command.resize(250, 0);
    let outcome = told(&and_then(&turing_8(5, 0), |tape| {
        put(tape, 5, 0x02, BULK, &command);
        put(
            tape,
            5,
            0x81,
            INTERRUPT,
            &[0xA1, 0x20, 0, 0, 0, 0, 2, 0, 3, 0],
        );
    }));
    let report = &outcome.report;
    assert!(
        report.contains("a command Libre Panel does not know: `8F`"),
        "{report}"
    );
    assert!(
        !report.contains("answered") && !report.contains("<- A1 20"),
        "{report}"
    );
    let line = "A1 20 00 00 00 00 02 00 03 00   [the serial port's word on its lines]";
    assert!(report.contains(line), "{report}");
}

#[test]
fn the_same_picture_sent_again_and_again_is_told_as_that() {
    // a Turing 3.5", revision A: the same whole picture ten times, then another
    let tape = Tape::default();
    Gadget::serial_port(5, (0x1A86, 0x5722), "UsbMonitor").plug(&tape);
    put(&tape, 5, 2, BULK, &[69; 6]);
    for n in 0..11u8 {
        // (from 0, 0 to 319, 479)
        put(&tape, 5, 2, BULK, &[0, 0, 4, 0xFD, 0xDF, 197]);
        put(&tape, 5, 2, BULK, &vec![n / 10 + 1; 320 * 480 * 2]);
        pause(&tape, 100);
    }
    let outcome = told(&shots(&tape));
    let line = row(&outcome, "Pictures");
    assert!(
        line.contains("320 x 480: 11 of 307,200 bytes, 9 of them the one before once more"),
        "{line}"
    );
}
