//! Traffic changed on purpose: another size, a command nobody knows, another header. The reader
//! must still name the nearest protocol, and say what is new.

mod wire;

use lp_pixels::Image;
use lp_usbtrace::{Found, Outcome};
use wire::panels::{block, frame, jpegs, spoken, Case, ALL};
use wire::{setup, told, Shot, BULK, CONTROL, INTERRUPT};

fn case(name: &str) -> &'static Case {
    ALL.iter()
        .find(|c| c.name == name)
        .expect("a case of that name")
}

/// The case's traffic, or None where it wants JPEGs and none can be made.
fn traffic(name: &str) -> Option<Vec<Shot>> {
    spoken(case(name), 5)
}

/// The report's lines of what is new.
fn news(outcome: &Outcome) -> String {
    let report = &outcome.report;
    let from = report
        .find("**What is new")
        .unwrap_or_else(|| panic!("no news in\n{report}"));
    let part = &report[from..];
    part[..part.find("<details>").unwrap_or(part.len())].to_string()
}

/// The traffic with one more transfer, a while before the end; the panel's clock goes on.
fn with(shots: &[Shot], kind: u8, endpoint: u8, data: &[u8]) -> Vec<Shot> {
    let mut out = shots.to_vec();
    let last = out.last().unwrap();
    let extra = Shot {
        at: last.at + 1_000_000,
        address: last.address,
        endpoint,
        kind,
        setup: None,
        data: data.to_vec(),
    };
    out.push(extra);
    out
}

fn padded(data: &[u8], length: usize) -> Vec<u8> {
    let mut out = data.to_vec();
    out.resize(length, 0);
    out
}

#[test]
fn a_command_nobody_knows_is_told_and_the_protocol_still_named() {
    let report = |data: &[u8]| padded(data, 64);
    let text = "POST newThing 1\r\nSeqNumber=9\r\n\r\n";
    let new: Vec<(&str, u8, u8, Vec<u8>, &str)> = vec![
        (
            "Turing 3.5\", revision A",
            BULK,
            2,
            vec![0, 0, 0, 0, 0, 130],
            "00 00 00 00 00 82",
        ),
        (
            "XuanFang, revision B",
            BULK,
            2,
            vec![0xD1, 7, 0, 0, 0, 0, 0, 0, 0, 0xD1],
            "`D1 07",
        ),
        (
            "Kipye, revision D",
            BULK,
            2,
            vec![0x43, 0x5A, 0, 1],
            "`43 5A 00 01`",
        ),
        ("WeAct 3.5\"", BULK, 2, vec![0x09, 0x02, 0x0A], "`09 02 0A`"),
        (
            "Turing 5\", revision C",
            BULK,
            2,
            padded(&[0x99, 0xEF, 0x69, 0, 0, 0, 1], 250),
            "`99 EF 69",
        ),
        (
            "TURZX 9.2\", video",
            BULK,
            1,
            lp_devices::turzx_packet::packet(77, &[3, 4], 9)
                .unwrap()
                .to_vec(),
            "`4D 00 03 04`",
        ),
        (
            "Lian Li 8.8\"",
            BULK,
            1,
            lp_devices::turzx_packet::packet(77, &[3, 4], 9)
                .unwrap()
                .to_vec(),
            "`4D 00 03 04`",
        ),
        (
            "JONSBO ZC-360",
            BULK,
            2,
            lp_devices::jonsbo_zc360::command_packet(91, 3),
            "`5B 03`",
        ),
        (
            "JONSBO DS916",
            BULK,
            2,
            vec![0xF0, 0xA5, 0x5A, 0x1E],
            "`F0 A5 5A 1E`",
        ),
        (
            "Hongtai",
            BULK,
            2,
            vec![0x55, 0xAA, 8, 0, 0x31, 1, 0x39, 1],
            "`55 AA 08 00 31",
        ),
        (
            "Trofeo Vision 6.86\"",
            INTERRUPT,
            1,
            padded(&[0xDA, 0xDB, 0xDC, 0xDD, 7], 512),
            "`DA DB DC DD 07`",
        ),
        (
            "Trofeo Vision 9.16\"",
            BULK,
            1,
            padded(&[5, 0xFF, 1], 512),
            "`05 FF 01`",
        ),
        (
            "Thermaltake 6\"",
            INTERRUPT,
            1,
            padded(&lp_devices::thermaltake::framed(text).unwrap(), 1024),
            "`POST newThing 1`",
        ),
        (
            "AIGO",
            INTERRUPT,
            1,
            padded(&lp_devices::aigo::framed(text).unwrap(), 1024),
            "`POST newThing 1`",
        ),
        (
            "BeadaPanel 6",
            BULK,
            2,
            lp_devices::beada::status_message(11, &[5]),
            "Status-Link 11",
        ),
        (
            "Kraken Z",
            INTERRUPT,
            1,
            report(&[0x3A, 5, 1]),
            "`3A 05 01`",
        ),
        (
            "Valkyrie B360-GT VK",
            BULK,
            2,
            lp_devices::valkyrie::request(0x55, &[1, 2]),
            "`55 00 02 00 00 00 01 02`",
        ),
        (
            "udisp, RGB565",
            BULK,
            1,
            padded(
                &lp_devices::udisp::header(9, (480, 480), 100, 0, (0, 0)).unwrap(),
                116,
            ),
            "`00 00 09",
        ),
    ];
    let mut wrong = Vec::new();
    for (name, kind, endpoint, data, shown) in new {
        let Some(shots) = traffic(name) else {
            continue;
        };
        let outcome = told(&with(&shots, kind, endpoint, &data));
        // (of the ZC-360's three screens one is sent it: that one is told by itself)
        let panel = outcome.panels.iter().max_by_key(|p| p.news).unwrap();
        let named = panel.protocol.map(|p| p.0) == Some(case(name).protocol);
        let news = match name {
            "JONSBO ZC-360" => outcome.report.clone(),
            _ => news(&outcome),
        };
        let said = news.contains("a command Libre Panel does not know") && news.contains(shown);
        if !named || panel.found != Found::Known || !said || panel.news != 1 {
            wrong.push(format!(
                "{name}: {:?}, {} new\n{news}",
                panel.protocol, panel.news
            ));
        }
    }
    // the MS9132's commands are reports over the control endpoint
    let mut shots = traffic("JONSBO DS339").unwrap();
    let mut extra = shots.last().unwrap().clone();
    (extra.kind, extra.endpoint) = (CONTROL, 0);
    extra.setup = Some(setup(0x21, 9, 0x0300, 0, 8));
    extra.data = vec![0xA6, 9, 1, 0, 0, 0, 0, 0];
    shots.push(extra);
    let outcome = told(&shots);
    if outcome.panels[0].news != 1 || !news(&outcome).contains("`A6 09 01`") {
        wrong.push(news(&outcome));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Every transfer the change applies to, changed.
fn changed(shots: &[Shot], change: impl Fn(&mut Shot)) -> Vec<Shot> {
    let mut out = shots.to_vec();
    out.iter_mut().for_each(change);
    out
}

#[test]
fn another_header_is_told_and_the_protocol_still_named() {
    type Change = Box<dyn Fn(&mut Shot)>;
    let to = |endpoint: u8, start: &'static [u8], at: usize, value: u8| -> Change {
        Box::new(move |s: &mut Shot| {
            if s.setup.is_none() && s.endpoint == endpoint && s.data.starts_with(start) {
                s.data[at] = value;
            }
        })
    };
    let changes: Vec<(&str, Change, &str)> = vec![
        (
            "TURZX 9.2\", video",
            Box::new(|s: &mut Shot| {
                if s.endpoint == 1 && s.data.len() >= 512 {
                    s.data[510..512].copy_from_slice(&[0xA2, 0x1A]);
                }
            }),
            "byte 510 is A2, where Libre Panel's is A1",
        ),
        (
            "JONSBO ZC-360",
            Box::new(|s: &mut Shot| {
                if s.data.len() == 4096 {
                    s.data.chunks_mut(512).for_each(|record| record[31] = 0xBC);
                }
            }),
            "a frame's record: byte 31 is BC, where Libre Panel's is BB",
        ),
        (
            "JONSBO DS339",
            Box::new(|s: &mut Shot| {
                if let Some(at) = s
                    .data
                    .len()
                    .checked_sub(8)
                    .filter(|_| s.data.len() == 34320)
                {
                    s.data[at + 1] = 0xC1;
                }
            }),
            "a frame ends FF C1 00 00 00 00 00 00",
        ),
        (
            "Trofeo Vision 9.16\"",
            Box::new(|s: &mut Shot| {
                if s.endpoint == 1 && s.data.starts_with(&[1, 0xFF]) {
                    s.data
                        .chunks_mut(512)
                        .filter(|p| p[0] == 1)
                        .for_each(|p| p[8] = 2);
                }
            }),
            "a picture's packet: byte 8 is 02, where Libre Panel's is 01",
        ),
        (
            "Thermaltake 6\"",
            to(1, &[0x5C], 3, 1),
            "a picture's piece: byte 3 is 01, where Libre Panel's is 00",
        ),
        (
            "AIGO",
            to(1, &[0x5C], 9, 7),
            "a picture's piece: byte 9 is 07, where Libre Panel's is 00",
        ),
        (
            "BeadaPanel 6",
            to(1, b"PANEL-LINK", 10, 2),
            "a Panel-Link tag: byte 10 is 02, where Libre Panel's is 01",
        ),
        (
            "Kraken Z",
            to(2, &[0x12, 0xFA], 12, 3),
            "the pictures are of kind 03, which is not known",
        ),
        (
            "Valkyrie B360-GT VK",
            to(0x81, &[1, 0x80], 6, 0x0D),
            "pixel format is 0D, where the known one's is 0E",
        ),
        (
            "udisp, RGB565",
            to(1, &[0, 0, 0, 0, 0, 0, 0, 0], 3, 1),
            "byte 3 is 01, where Libre Panel's is 00",
        ),
        (
            "Trofeo Vision 6.86\"",
            to(1, &[0xDA, 0xDB, 0xDC, 0xDD, 2], 12, 1),
            "of kind 01, where the known 6.86\" takes 02 (JPEG)",
        ),
        (
            "Trofeo Vision 6.86\"",
            to(0x81, &[0xDA], 5, 0x65),
            "the panel says it is of kind 65",
        ),
        (
            "TURZX 9.2\", video",
            to(0x81, &[10, 0xC8], 1, 0),
            "the answer to the sync (10) begins 0A 00",
        ),
        ("Turing 3.5\", revision A", to(2, &[69, 69], 0, 69), ""),
    ];
    let mut wrong = Vec::new();
    for (name, change, said) in changes {
        let Some(shots) = traffic(name) else {
            continue;
        };
        let outcome = told(&changed(&shots, change));
        let panel = &outcome.panels[0];
        let news = news(&outcome);
        let right = panel.protocol.map(|p| p.0) == Some(case(name).protocol)
            && panel.found == Found::Known
            && news.contains(said)
            && (panel.news > 0) != said.is_empty();
        if !right {
            wrong.push(format!("{name}, \"{said}\": {:?}\n{news}", panel.protocol));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn the_family_s_pictures_without_their_end_marker_are_told() {
    let Some(shots) = traffic("Hongtai") else {
        return;
    };
    let shots = changed(&shots, |s| {
        if s.data.len() > 1000 {
            s.data.truncate(s.data.len() - 4);
        }
    });
    let outcome = told(&shots);
    assert_eq!(outcome.panels[0].protocol.unwrap().0, "serial-hongtai");
    assert!(
        news(&outcome).contains("the pictures end without FF D9 FF D9"),
        "{}",
        news(&outcome)
    );
}

/// The case's opening (all before its first picture), and pictures of `pictures` after it.
fn opened_with(
    name: &str,
    first: impl Fn(&Shot) -> bool,
    pictures: Vec<(u8, u8, Vec<u8>)>,
) -> Option<Vec<Shot>> {
    let mut shots = traffic(name)?;
    let at = shots.iter().position(first).expect("a picture");
    shots.truncate(at);
    for (kind, endpoint, data) in pictures {
        shots = with(&shots, kind, endpoint, &data);
    }
    Some(shots)
}

fn jpeg(size: (i64, i64)) -> Vec<Vec<u8>> {
    let made = |n| lp_decode::save_jpeg(&frame(size, n), 85).unwrap();
    (0..3).map(made).collect()
}

fn each(
    kind: u8,
    endpoint: u8,
    pictures: impl IntoIterator<Item = Vec<u8>>,
) -> Vec<(u8, u8, Vec<u8>)> {
    pictures.into_iter().map(|p| (kind, endpoint, p)).collect()
}

#[test]
fn another_size_is_told_with_the_nearest_model() {
    use lp_devices::{
        aigo, beada, hongtai, ms9132, nzxt, serial_panel, thermaltake, turing_rev_c, turzx_packet,
        udisp, valkyrie,
    };
    if !jpegs() {
        return;
    }
    let begins =
        |start: &'static [u8]| move |s: &Shot| s.setup.is_none() && s.data.starts_with(start);
    let large = |s: &Shot| s.setup.is_none() && s.data.len() > 1000;
    let raw = |size: (i64, i64), n: usize| -> Image { frame(size, n) };
    let frames = |size: (i64, i64)| (0..3).map(move |n| raw(size, n));
    let mut wrong = Vec::new();
    let tries: Vec<(&str, Option<Vec<Shot>>, &str)> = vec![
        (
            "Turing 3.5\", revision A",
            {
                // (its orientation command says the size)
                let mut out = Vec::new();
                for f in frames((400, 240)) {
                    out.push(serial_panel::rev_a_header(197, 0, 0, 399, 239).to_vec());
                    out.push(serial_panel::rgb565(&f, true).unwrap());
                }
                let turn = [
                    &serial_panel::rev_a_header(121, 0, 0, 0, 0)[..],
                    &[102, 1, 0x90, 0, 240],
                    &[0; 5],
                ]
                .concat();
                out.insert(0, turn);
                opened_with(
                    "Turing 3.5\", revision A",
                    |s| s.data.len() == 16,
                    each(BULK, 2, out),
                )
            },
            "400 x 240",
        ),
        (
            "Turing 5\", revision C",
            {
                let mut out = Vec::new();
                for f in frames((800, 320)) {
                    // (800 x 320 x 4 bytes are 0x0FA000)
                    out.push(turing_rev_c::padded(&[0xC8, 0xEF, 0x69, 0, 0x0F, 0xA0], 0));
                    out.push(turing_rev_c::padded(
                        &turing_rev_c::cut(&turing_rev_c::bgra(&f).unwrap()),
                        0,
                    ));
                }
                opened_with(
                    "Turing 5\", revision C",
                    begins(&[0xC8]),
                    each(BULK, 2, out),
                )
            },
            "a whole picture is 1024000 bytes (256000 pixels of 4 bytes)",
        ),
        (
            "TURZX 9.2\", video",
            {
                let out = (0..40).map(|n| {
                    let block = block((540, 1200), n, 5000);
                    let mut data =
                        turzx_packet::packet(121, &(block.len() as u32).to_be_bytes(), 5)
                            .unwrap()
                            .to_vec();
                    data.extend(block);
                    data
                });
                opened_with(
                    "TURZX 9.2\", video",
                    |s| s.data.len() > 4000,
                    each(BULK, 1, out),
                )
            },
            "540 x 1200",
        ),
        (
            "JONSBO DS916",
            opened_with("JONSBO DS916", large, each(BULK, 2, jpeg((480, 1000)))),
            "480 x 1000",
        ),
        (
            "JONSBO DS339",
            {
                let out = frames((400, 960)).flat_map(|f| {
                    let packet = ms9132::frame_packet(&f, false).unwrap();
                    packet
                        .chunks(65536)
                        .map(<[u8]>::to_vec)
                        .chain([Vec::new()])
                        .collect::<Vec<_>>()
                });
                opened_with("JONSBO DS339", large, each(BULK, 4, out))
            },
            "400 x 960",
        ),
        (
            "Hongtai",
            {
                let out = jpeg((600, 1024)).into_iter().map(|j| {
                    [
                        hongtai::frame(0x11, &[]).unwrap(),
                        hongtai::picture(&j).unwrap(),
                    ]
                    .concat()
                });
                opened_with("Hongtai", large, each(BULK, 2, out))
            },
            "600 x 1024",
        ),
        (
            "Trofeo Vision 6.86\"",
            {
                let out = jpeg((1600, 600))
                    .into_iter()
                    .flat_map(|j| lp_devices::thermalright::hid_reports(&j, 1600, 600));
                opened_with(
                    "Trofeo Vision 6.86\"",
                    begins(&[0xDA, 0xDB, 0xDC, 0xDD, 2]),
                    each(INTERRUPT, 1, out),
                )
            },
            "1600 x 600",
        ),
        (
            "Trofeo Vision 9.16\"",
            {
                let out = jpeg((1920, 480))
                    .into_iter()
                    .flat_map(|j| lp_devices::thermalright::bulk_writes(&j));
                opened_with(
                    "Trofeo Vision 9.16\"",
                    begins(&[1, 0xFF]),
                    each(BULK, 1, out),
                )
            },
            "1920 x 480",
        ),
        (
            "Thermaltake 6\"",
            {
                let out = jpeg((480, 480))
                    .into_iter()
                    .flat_map(|j| thermaltake::pieces(&j));
                opened_with("Thermaltake 6\"", begins(&[0x5C]), each(INTERRUPT, 1, out))
            },
            "480 x 480",
        ),
        (
            "AIGO",
            {
                let out = jpeg((1480, 720)).into_iter().flat_map(|j| aigo::pieces(&j));
                opened_with("AIGO", begins(&[0x5C]), each(INTERRUPT, 1, out))
            },
            "1480 x 720",
        ),
        (
            "BeadaPanel 6",
            {
                let mut out = vec![beada::panel_tag(5, &beada::stream_format(960, 540))];
                out.extend(frames((960, 540)).map(|f| serial_panel::rgb565(&f, true).unwrap()));
                opened_with("BeadaPanel 6", begins(b"PANEL-LINK"), each(BULK, 1, out))
            },
            "960 x 540",
        ),
        (
            "Kraken Z",
            {
                let out = frames((400, 400)).flat_map(|f| {
                    let pixels = nzxt::rgba(&f).unwrap();
                    [nzxt::header(2, pixels.len()), pixels]
                });
                opened_with("Kraken Z", begins(&[0x12, 0xFA]), each(BULK, 2, out))
            },
            "400 x 400",
        ),
        (
            "Valkyrie B360-GT VK",
            {
                let out = frames((640, 480)).flat_map(|f| {
                    let pixels = valkyrie::bgr565(&f);
                    [
                        valkyrie::request(0x1001, &(pixels.len() as u32).to_le_bytes()),
                        pixels,
                    ]
                });
                opened_with(
                    "Valkyrie B360-GT VK",
                    begins(&[0x01, 0x10]),
                    each(BULK, 2, out),
                )
            },
            "640 x 480",
        ),
        (
            "udisp, JPEG",
            {
                let out = jpeg((320, 240)).into_iter().map(|j| {
                    [udisp::header(3, (320, 240), j.len(), 1, (0, 0)).unwrap(), j].concat()
                });
                opened_with("udisp, JPEG", large, each(BULK, 1, out))
            },
            "320 x 240",
        ),
    ];
    for (name, shots, size) in tries {
        let outcome = told(&shots.unwrap());
        let panel = &outcome.panels[0];
        let news = news(&outcome);
        let right = panel.protocol.map(|p| p.0) == Some(case(name).protocol)
            && panel.found == Found::Known
            && news.contains(size);
        if !right {
            wrong.push(format!("{name}, {size}: {:?}\n{news}", panel.protocol));
        }
        // the nearest of the protocol's, not a model it is
        if name != "Turing 5\", revision C" {
            let near = panel.nearest.as_deref().unwrap_or("");
            let models: Vec<String> = lp_devices::models::MODELS
                .iter()
                .filter(|m| m.protocol == case(name).protocol)
                .map(|m| m.label())
                .collect();
            if !models.iter().any(|m| m == near) || !panel.models.is_empty() {
                wrong.push(format!(
                    "{name}: nearest {near:?}, models {:?}",
                    panel.models
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Bytes that are no command of the protocol's, not even one that looks like it: after each
/// driver's own traffic a transfer nobody can place is told, however small beside the rest.
/// (But for the BeadaPanel's: its stream is bare pixels, any bytes begin a picture there.)
#[test]
fn a_transfer_that_is_no_command_is_told_whatever_the_protocol() {
    let mut wrong = Vec::new();
    for case in ALL.iter().filter(|case| case.protocol != "usb-beada") {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        let own = |s: &&Shot| s.setup.is_none() && s.endpoint < 0x80 && !s.data.is_empty();
        let Some(like) = shots.iter().rev().find(own) else {
            wrong.push(format!("{}: nothing is sent to it", case.name));
            continue;
        };
        let stray: Vec<u8> = (0..100u32).map(|n| (0x7E + n * 37) as u8).collect();
        let outcome = told(&with(&shots, like.kind, like.endpoint, &stray));
        // (the ZC-360 has three screens, each a device: it went to one of them)
        let panel = outcome.panels.iter().find(|panel| panel.news > 0);
        let named = panel.and_then(|panel| panel.protocol).map(|p| p.0);
        let report = &outcome.report;
        let shown = report.contains("7E A3 C8") || report.contains("could not be placed");
        if named != Some(case.protocol) || !shown {
            wrong.push(format!("{}: told as {named:?} in\n{report}", case.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
