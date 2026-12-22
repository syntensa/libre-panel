//! The panels behind a serial port: what goes over its bulk endpoint, read as the drivers of
//! rust/devices write it (serial_panel.rs, turing_rev_c.rs, hongtai.rs, jonsbo_ds916.rs,
//! waveshare.rs). A command and its pixels may come in one transfer or in many.

use super::{said, u16be, u16le, u32le, Bare, Event, Reader, Rest, Told};
use crate::log::{Known, Log};
use crate::picture::{Form, Pixels, JPEG_START};

/// The boxes of pixels a panel is sent, and how large the whole picture is by them.
#[derive(Default)]
struct Boxes {
    size: Option<(u32, u32)>,
    /// how far the boxes reach
    most: (u32, u32),
}

impl Boxes {
    /// A box from (x0, y0) to (x1, y1), the last pixel in it: its pixels follow. How many bytes.
    fn begin(&mut self, at: f64, pixels: Pixels, corners: [u32; 4], log: &mut Log) -> usize {
        let [x0, y0, x1, y1] = corners;
        let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
        self.most = (self.most.0.max(x1 + 1), self.most.1.max(y1 + 1));
        let whole = match self.size {
            Some(size) => size == (w, h),
            None => x0 == 0 && y0 == 0 && w * h >= 80 * 160 && (w, h) == self.most,
        };
        log.begin(at, Form::Raw(pixels), Some((w, h)), !whole);
        (w * h) as usize * pixels.bytes()
    }

    fn end(&self, log: &mut Log) {
        if log.size.is_none() && self.most.0 > 0 {
            log.size = self.size.or(Some(self.most));
        }
    }
}

/// Whether the corners are a box's.
fn a_box(c: [u32; 4]) -> bool {
    c[0] <= c[2] && c[1] <= c[3] && c[2] < 4096 && c[3] < 4096
}

/// What a transfer that is no command of the protocol is: a new one where it is short and the
/// traffic was in step before, else bytes nobody can place.
fn strange(event: &Event, rest: &[u8], in_step: &mut bool, log: &mut Log) -> Told {
    let length = rest.len() + event.missing();
    if *in_step && length <= 64 && !rest.is_empty() {
        let key = format!("{:02X}/{length}", rest[0]);
        log.command(event.at, &key, "", Known::New, length, rest);
        return Told::all("not known");
    }
    *in_step = false;
    log.unexplained += rest.len() as u64;
    Told::all("")
}

// -- Turing rev. A ------------------------------------------------------------------------------

#[derive(Default)]
pub struct RevA {
    boxes: Boxes,
    rest: Rest,
    in_step: bool,
    asked: bool,
}

fn rev_a_corners(d: &[u8]) -> [u32; 4] {
    let n = |i: usize| u32::from(d[i]);
    [
        n(0) << 2 | n(1) >> 6,
        (n(1) & 63) << 4 | n(2) >> 4,
        (n(2) & 15) << 6 | n(3) >> 2,
        (n(3) & 3) << 8 | n(4),
    ]
}

impl Reader for RevA {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer(event.data);
            if std::mem::take(&mut self.asked) {
                let model = match event.data {
                    [1, 1, 1, 1, 1, 1, ..] => Some("usbpcmonitor-3.5"),
                    [2, 2, 2, 2, 2, 2, ..] => Some("usbpcmonitor-5"),
                    [3, 3, 3, 3, 3, 3, ..] => Some("usbpcmonitor-7"),
                    _ => {
                        log.new_thing(
                            "the answer to HELLO is none the known panels give (six times 01, 02 \
                             or 03; a Turing 3.5\" gives none)"
                                .into(),
                        );
                        None
                    }
                };
                log.model = model.or(log.model);
            }
            return Told::all("answer");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut missing = event.missing();
        let mut data = self.rest.fill(event.data, &mut missing, log);
        if data.is_empty() {
            return Told::upto(0, "pixels");
        }
        let mut told = Told::all("");
        while !data.is_empty() {
            let at = event.data.len() - data.len();
            if data.starts_with(&[69; 6]) {
                log.command(event.at, "HELLO", "HELLO", Known::Sent, 6, &data[..6]);
                (self.in_step, self.asked) = (true, true);
                told = Told::all("HELLO");
                data = &data[6..];
                continue;
            }
            let Some(head) = data.get(..6) else {
                return strange(event, data, &mut self.in_step, log);
            };
            let corners = rev_a_corners(head);
            let pixels = a_box(corners)
                .then(|| (corners[2] - corners[0] + 1) * (corners[3] - corners[1] + 1) * 2);
            let (name, known) = match head[5] {
                101 => ("RESET", Known::NotSent),
                102 => ("CLEAR", Known::NotSent),
                103 => ("TO_BLACK", Known::NotSent),
                108 => ("SCREEN_OFF", Known::Sent),
                109 => ("SCREEN_ON", Known::Sent),
                110 => ("SET_BRIGHTNESS", Known::Sent),
                121 => ("SET_ORIENTATION", Known::Sent),
                197 => ("DISPLAY_BITMAP", Known::Sent),
                _ => ("", Known::New),
            };
            // (out of step, only what is a command and nothing else)
            let alone = event.length <= 16
                || pixels.is_some_and(|n| head[5] == 197 && event.length == 6 + n as usize);
            if known == Known::New || (!self.in_step && !alone) {
                return strange(event, data, &mut self.in_step, log);
            }
            self.in_step = true;
            let length = if head[5] == 121 {
                data.len().min(16)
            } else {
                6
            };
            log.command(event.at, name, name, known, length, &data[..length]);
            told = Told::all(name);
            match head[5] {
                110 => {
                    let level = corners[0];
                    let percent = 100 - (level.min(255) * 100 + 127) / 255;
                    log.light(format!(
                        "{level} ({percent} %: 0 is the brightest, 255 the darkest)"
                    ));
                    told.note = format!("{name} {level}");
                }
                121 if length == 16 => {
                    let size = (u16be(data, 7) as u32, u16be(data, 9) as u32);
                    self.boxes.size = Some(size);
                    let way = match data[6] {
                        100 => "portrait",
                        101 => "portrait, turned round",
                        102 => "landscape",
                        103 => "landscape, turned round",
                        _ => "a way that is not known",
                    };
                    let way = format!("{} ({way}, {} x {})", data[6], size.0, size.1);
                    told.note = format!("{name} {way}");
                    log.turn(way);
                    log.size = Some(size);
                }
                197 if a_box(corners) => {
                    let [x0, y0, x1, y1] = corners;
                    let bytes = self.boxes.begin(event.at, Pixels::Rgb565Le, corners, log);
                    self.rest = Rest(bytes);
                    let after = self.rest.fill(&data[6..], &mut missing, log);
                    return if after.is_empty() {
                        Told::upto(at + 6, format!("{name} from ({x0}, {y0}) to ({x1}, {y1})"))
                    } else {
                        // (more behind the pixels: a boundary in the middle of a transfer)
                        log.unexplained += after.len() as u64;
                        Told::upto(at + 6, name)
                    };
                }
                _ => {}
            }
            data = &data[length..];
        }
        told
    }

    fn end(&mut self, log: &mut Log) {
        // (asked, and it said nothing: as a Turing 3.5" does)
        if self.asked && log.marks > 1 {
            log.model = log.model.or(Some("turing-3.5"));
        }
        self.boxes.end(log);
        log.end();
    }
}

// -- XuanFang rev. B ----------------------------------------------------------------------------

#[derive(Default)]
pub struct RevB {
    boxes: Boxes,
    rest: Rest,
    in_step: bool,
    asked: bool,
}

impl Reader for RevB {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer(event.data);
            if std::mem::take(&mut self.asked) {
                match event.data {
                    [0xCA, .., 0xCA] if event.data.len() == 10 => {
                        let full = matches!(event.data[7], 0x11 | 0x12);
                        let light = if full { "0 to 255" } else { "on and off only" };
                        log.say(format!("its HELLO says a brightness of {light}"));
                    }
                    _ => log.new_thing(
                        "the answer to HELLO is not the ten bytes framed by CA the known panels give"
                            .into(),
                    ),
                }
            }
            return Told::all("answer");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut missing = event.missing();
        let mut data = self.rest.fill(event.data, &mut missing, log);
        if data.is_empty() {
            return Told::upto(0, "pixels");
        }
        let mut told = Told::all("");
        while !data.is_empty() {
            let at = event.data.len() - data.len();
            let framed = data.len() >= 10 && data[0] == data[9];
            let (name, known) = match data[0] {
                0xCA => ("HELLO", Known::Sent),
                0xCB => ("SET_ORIENTATION", Known::Sent),
                0xCC => ("DISPLAY_BITMAP", Known::Sent),
                0xCD => ("SET_LIGHTING (the back plate's light)", Known::NotSent),
                0xCE => ("SET_BRIGHTNESS", Known::Sent),
                _ => ("", Known::New),
            };
            if !framed || known == Known::New || (!self.in_step && event.length != 10) {
                // (another command in the same frame is one, whatever it is)
                if framed && event.length == 10 && self.in_step {
                    let key = format!("{:02X}", data[0]);
                    log.command(event.at, &key, "", Known::New, 10, data);
                    return Told::all("not known");
                }
                return strange(event, data, &mut self.in_step, log);
            }
            self.in_step = true;
            log.command(event.at, name, name, known, 10, &data[..10]);
            told = Told::all(name);
            match data[0] {
                0xCA => self.asked = true,
                0xCB => log.turn(match data[1] {
                    0 => "0 (portrait)".into(),
                    1 => "1 (landscape)".into(),
                    other => format!("{other} (not known)"),
                }),
                0xCE => log.light(format!("{}", data[1])),
                0xCC => {
                    let n = |i: usize| u16be(data, i) as u32;
                    let corners = [n(1), n(3), n(5), n(7)];
                    if a_box(corners) {
                        let bytes = self.boxes.begin(event.at, Pixels::Rgb565Be, corners, log);
                        self.rest = Rest(bytes);
                        let after = self.rest.fill(&data[10..], &mut missing, log);
                        log.unexplained += after.len() as u64;
                        let [x0, y0, x1, y1] = corners;
                        let note = format!("{name} from ({x0}, {y0}) to ({x1}, {y1})");
                        return Told::upto(at + 10, note);
                    }
                }
                _ => {}
            }
            data = &data[10..];
        }
        told
    }

    fn end(&mut self, log: &mut Log) {
        self.boxes.end(log);
        log.end();
    }
}

// -- Kipye rev. D -------------------------------------------------------------------------------

#[derive(Default)]
pub struct RevD {
    boxes: Boxes,
    corners: Option<[u32; 4]>,
    left: usize,
    in_step: bool,
}

impl Reader for RevD {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer(event.data);
            return Told::all("answer");
        }
        if !event.is_out_data() || event.data.is_empty() {
            return Told::all("");
        }
        let data = event.data;
        // the pixels: 50 and up to 63 bytes, after the box and 44
        if data[0] == 0x50 && (self.left > 0 || (self.in_step && event.length == 64)) {
            let mut all = data;
            while let [0x50, rest @ ..] = all {
                let here = rest.len().min(63);
                log.explained += 1;
                log.bytes(
                    &rest[..here],
                    if all.len() <= 64 { event.missing() } else { 0 },
                );
                self.left = self.left.saturating_sub(here + event.missing());
                all = &rest[here..];
            }
            log.unexplained += all.len() as u64;
            if self.left == 0 {
                log.end();
            }
            return Told::upto(1, "pixels");
        }
        let (name, known, length) = match data {
            [0x43, 0x41, ..] if data.len() >= 10 => ("BLOCKWRITE (the box)", Known::Sent, 10),
            [0x43, 0x43, _, _, ..] => ("SET_BRIGHTNESS", Known::Sent, 4),
            [0x43, 0x48, _, _, ..] => ("SET_ORIENTATION (as it is)", Known::Sent, 4),
            [0x44, 0, 0, 0, ..] => ("INTO_PICTURE_MODE", Known::Sent, 4),
            [0x41, 0, 0, 0, ..] => ("OUT_OF_PICTURE_MODE", Known::Sent, 4),
            [0x43, 0x42, ..] => ("DISPLAY_COLOUR", Known::NotSent, data.len()),
            [0x43, 0x46 | 0x4D, _, _, ..] => ("MIRROR", Known::NotSent, 4),
            [0x43, 0x47, _, _, ..] => ("UPSIDE_DOWN", Known::NotSent, 4),
            [0x47, 0, 0, 0, ..] => ("GET_INFO", Known::NotSent, 4),
            _ => ("", Known::New, 0),
        };
        if known == Known::New || event.length > length {
            return strange(event, data, &mut self.in_step, log);
        }
        self.in_step = true;
        log.command(event.at, name, name, known, length, data);
        match (data[0], data[1]) {
            (0x43, 0x43) => {
                let level = u16be(data, 2);
                log.light(format!("{level} of 500 ({} %)", level / 5));
            }
            (0x43, 0x41) => {
                let n = |i: usize| u16be(data, i) as u32;
                let corners = [n(2), n(6), n(4), n(8)];
                self.corners = Some(corners).filter(|c| a_box(*c));
            }
            (0x44, _) => {
                if let Some(corners) = self.corners {
                    log.end();
                    self.left = self.boxes.begin(event.at, Pixels::Rgb565Be, corners, log);
                }
            }
            (0x41, _) => {
                log.end();
                self.left = 0;
            }
            _ => {}
        }
        Told::all(name)
    }

    fn end(&mut self, log: &mut Log) {
        self.boxes.end(log);
        log.end();
    }
}

// -- WeAct ---------------------------------------------------------------------------------------

#[derive(Default)]
pub struct WeAct {
    boxes: Boxes,
    rest: Rest,
    in_step: bool,
    /// the panel's serial number was asked for
    own: bool,
}

impl Reader for WeAct {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            if std::mem::take(&mut self.own) {
                log.answer_kept();
                return Told::upto(1, "answer").rest("its serial number, left out");
            }
            log.answer(event.data);
            return Told::all("answer");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut missing = event.missing();
        let mut data = self.rest.fill(event.data, &mut missing, log);
        if data.is_empty() {
            return Told::upto(0, "pixels");
        }
        let mut told = Told::all("");
        while !data.is_empty() {
            let at = event.data.len() - data.len();
            let (name, known, length) = match data[0] {
                0x01 => ("WHO_AM_I", Known::NotSent, 2),
                0x02 => ("SET_ORIENTATION", Known::Sent, 3),
                0x03 => ("SET_BRIGHTNESS", Known::Sent, 5),
                0x04 => ("FILL", Known::NotSent, 12),
                0x05 => ("SET_BITMAP", Known::Sent, 10),
                0x06 => (
                    "SENSOR_REPORT (humidity and temperature)",
                    Known::NotSent,
                    4,
                ),
                0x07 => ("RELEASE", Known::NotSent, 2),
                0x15 => ("SET_BITMAP, packed with FastLZ", Known::NotSent, data.len()),
                0x42 | 0xC2 => ("SYSTEM_VERSION", Known::Sent, 2),
                0x43 | 0xC3 => ("SYSTEM_SERIAL_NUMBER", Known::NotSent, 2),
                0x81..=0x87 => ("a setting asked for", Known::NotSent, 2),
                _ => ("", Known::New, 0),
            };
            let ends = length > 0 && data.get(length - 1) == Some(&0x0A);
            if known == Known::New || !ends || (!self.in_step && event.length > 12) {
                return strange(event, data, &mut self.in_step, log);
            }
            self.in_step = true;
            let key = format!("{:02X}", data[0]);
            log.command(event.at, &key, name, known, length, &data[..length]);
            told = Told::all(name);
            match data[0] {
                0x02 => log.turn(match data[1] {
                    0 => "0 (portrait)".into(),
                    2 => "2 (landscape)".into(),
                    other => format!("{other}"),
                }),
                0x03 => {
                    let level = u32::from(data[1]);
                    let fade = u16le(data, 2);
                    log.light(format!(
                        "{level} of 255 ({} %), faded over {fade} ms",
                        level * 100 / 255
                    ));
                }
                0x43 | 0xC3 => self.own = true,
                0x05 => {
                    let n = |i: usize| u16le(data, i) as u32;
                    let corners = [n(1), n(3), n(5), n(7)];
                    if a_box(corners) {
                        let bytes = self.boxes.begin(event.at, Pixels::Rgb565Le, corners, log);
                        self.rest = Rest(bytes);
                        let after = self.rest.fill(&data[10..], &mut missing, log);
                        log.unexplained += after.len() as u64;
                        let [x0, y0, x1, y1] = corners;
                        let note = format!("{name} from ({x0}, {y0}) to ({x1}, {y1})");
                        return Told::upto(at + 10, note);
                    }
                }
                _ => {}
            }
            data = &data[length..];
        }
        told
    }

    fn end(&mut self, log: &mut Log) {
        self.boxes.end(log);
        log.end();
    }
}

// -- JONSBO DS916 -------------------------------------------------------------------------------

/// The largest JPEG that is waited for: one whose end the capture lost must not swallow what
/// comes after it.
const LONGEST: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Ds916 {
    bare: Bare,
    asked: bool,
}

impl Ds916 {
    /// The JPEG under way goes on with `data`; what is left after its end.
    fn more<'a>(&mut self, data: &'a [u8], missing: usize, log: &mut Log) -> &'a [u8] {
        log.bytes(data, missing);
        match self.bare.ended(log.open_data()) {
            Some(end) if missing == 0 => {
                let over = log.end_at(end);
                self.bare = Bare::default();
                &data[data.len() - over.min(data.len())..]
            }
            _ => {
                if log.so_far() > LONGEST {
                    log.drop_open();
                }
                &[]
            }
        }
    }
}

impl Reader for Ds916 {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer_kept();
            if !std::mem::take(&mut self.asked) {
                return Told::upto(0, "answer").rest("left out: it may hold its serial number");
            }
            // (its model, its framebuffer's size and its serial number: the first two)
            let text: String = said(event.data);
            let sized = text.find('*').and_then(|star| {
                let width: u32 = text.get(star.checked_sub(4)?..star)?.parse().ok()?;
                let height: u32 = text.get(star + 1..star + 5)?.parse().ok()?;
                Some((star, width, height))
            });
            let Some((star, width, height)) = sized else {
                log.new_thing(
                    "the answer to F0 A5 5A 0F is not a model, WWWW*HHHH and a serial number"
                        .into(),
                );
                return Told::all("answer");
            };
            let name = text.get(..star - 4).unwrap_or("");
            log.say(format!("the panel calls itself {name}, {width} x {height}"));
            log.size = Some((width, height));
            let told = format!("answer: {name}, {width} x {height}");
            return Told::upto(star + 5, told).rest("its serial number, left out");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut data = event.data;
        let mut told = Told::upto(0, "more of the JPEG");
        // (a picture whose end the capture lost ends where the next begins)
        let asks = log.open_has_a_gap() && data.starts_with(&[0xF0, 0xA5, 0x5A, 0x0F]);
        if log.is_open() && (asks || data.starts_with(&JPEG_START) && self.bare.begins.is_some()) {
            log.end();
            self.bare = Bare::default();
        }
        if data.is_empty() && log.is_open() {
            log.bytes(&[], event.missing()); // (none of it was kept)
        }
        while !data.is_empty() {
            if log.is_open() {
                data = self.more(data, event.missing(), log);
            } else if data.starts_with(&JPEG_START) {
                log.begin(event.at, Form::Jpeg, None, false);
                log.command(
                    event.at,
                    "JPEG",
                    "a JPEG picture, as it is",
                    Known::Sent,
                    0,
                    &[],
                );
                self.bare = Bare::default();
                told = Told::upto(event.data.len() - data.len() + 3, "a JPEG begins");
                data = self.more(data, event.missing(), log);
            } else if data.starts_with(&[0xF0, 0xA5, 0x5A, 0x0F]) {
                log.command(
                    event.at,
                    "HELLO",
                    "what are you?",
                    Known::Sent,
                    4,
                    &data[..4],
                );
                self.asked = true;
                told = Told::all("what are you?");
                data = &data[4..];
            } else {
                let mut in_step = log.marks > 0;
                return strange(event, data, &mut in_step, log);
            }
        }
        told
    }
}

// -- Hongtai / Jungle Leopard ---------------------------------------------------------------------

const END: [u8; 4] = [0xFF, 0xD9, 0xFF, 0xD9];

pub struct Hongtai {
    ids: Option<(u16, u16)>,
    rest: Rest,
    /// what is left of a picture's sum (two bytes), and its sum so far
    sum: usize,
    bare: Bare,
    is_bare: bool,
    /// bytes of a command that came in two transfers
    begun: Vec<u8>,
    /// the pictures' ends: with the marker FF D9 FF D9 or without
    marked: u64,
    unmarked: u64,
    ended: bool,
    asked: Option<u8>,
    majesty: bool,
}

impl Hongtai {
    pub fn new(ids: Option<(u16, u16)>) -> Hongtai {
        Hongtai {
            ids,
            rest: Rest::default(),
            sum: 0,
            bare: Bare::default(),
            is_bare: false,
            begun: Vec::new(),
            marked: 0,
            unmarked: 0,
            ended: false,
            asked: None,
            majesty: ids == Some((0x33C3, 0x7792)),
        }
    }

    fn name(command: u8) -> (&'static str, Known) {
        match command {
            0x01 => ("restart", Known::NotSent),
            0x03 => ("brightness", Known::Sent),
            0x06 => ("what are you?", Known::Sent),
            0x0C => ("firmware update", Known::NotSent),
            0x11 => ("the live picture goes on", Known::Sent),
            0x14 => ("14, known to its maker's program", Known::NotSent),
            0x15 => ("set up (the MAJESTY)", Known::Sent),
            0x20 => ("the region preset", Known::NotSent),
            0x21 => ("let go", Known::Sent),
            0x23 => ("the serial number", Known::NotSent),
            0x25 => ("the pump's motor", Known::NotSent),
            0x26 => ("set up (the 9.16\" V2)", Known::Sent),
            _ => ("", Known::New),
        }
    }

    /// What the panel says of itself, in JSON.
    fn heard(&mut self, data: &[u8], log: &mut Log) {
        let text = String::from_utf8_lossy(data);
        let value = |key: &str| {
            let at = text.find(&format!("\"{key}\""))? + key.len() + 2;
            let rest = text[at..].trim_start().strip_prefix(':')?.trim_start();
            let rest = rest.strip_prefix('"').unwrap_or(rest);
            let end = rest.find(['"', ',', '}']).unwrap_or(rest.len());
            Some(rest[..end].trim().to_string()).filter(|v| !v.is_empty())
        };
        let number = |key: &str| value(key)?.parse::<u32>().ok();
        if let Some(name) = value("model") {
            log.say(format!(
                "the panel calls itself {}",
                name.chars().take(48).collect::<String>()
            ));
            if name.starts_with("D215-") {
                self.majesty = true;
                log.model = Some("majesty-9.16");
            }
        }
        if let Some(version) = value("version") {
            log.say(format!(
                "its firmware is {}",
                version.chars().take(16).collect::<String>()
            ));
        }
        if let (Some(width), Some(height)) = (number("width"), number("height")) {
            log.size = Some((width, height));
        }
    }

    /// A picture's end: the sum behind it, and whether the end marker follows.
    fn marker(&mut self, there: bool) {
        if std::mem::take(&mut self.ended) {
            if there {
                self.marked += 1;
            } else {
                self.unmarked += 1;
            }
        }
    }

    fn command(&mut self, event: &Event, framed: &[u8], log: &mut Log) -> String {
        let command = framed[4];
        let (name, known) = Self::name(command);
        let body = &framed[5..framed.len() - 2];
        let sum = framed[..framed.len() - 2]
            .iter()
            .map(|&b| u32::from(b))
            .sum::<u32>() as u16;
        if usize::from(sum) != u16le(framed, framed.len() - 2) {
            log.new_thing(format!(
                "command {command:02X} ends in another sum than the known one"
            ));
        }
        let key = format!("{command:02X}");
        log.command(event.at, &key, name, known, framed.len(), framed);
        self.asked = Some(command);
        if matches!(command, 0x15 | 0x26) {
            // (only the MAJESTY and the 9.16" V2 are set up)
            self.majesty = true;
            log.model = Some("majesty-9.16");
        }
        if command == 0x03 {
            log.light(format!("{} of 100", body.first().copied().unwrap_or(0)));
        }
        let name = if name.is_empty() { "not known" } else { name };
        format!("command {command:02X} ({name})")
    }
}

impl Reader for Hongtai {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        if event.is_in_data() {
            if data.starts_with(&[0x55, 0xAA]) && data.len() > 7 {
                if data[4] == 0xFF {
                    log.say("the panel said FF: it went dark by itself".into());
                }
                if data[4] == 0x23 || self.asked == Some(0x23) {
                    log.answer_kept();
                    return Told::upto(5, "answer").rest("its serial number, left out");
                }
                self.heard(&data[5..], log);
                // (it names what it answers: a picture may have gone in between)
                log.answer_to(&format!("{:02X}", data[4]), data);
                return Told::all("answer");
            }
            log.answer(data);
            return Told::all("answer");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut missing = event.missing();
        // (a bare JPEG whose end the capture did not keep ends where something else begins)
        if self.is_bare && log.open_has_a_gap() {
            let sized = data.get(4..7) == Some(&JPEG_START) && u32le(data, 0) < LONGEST;
            let anew = [&JPEG_START[..], &END, &[0x55, 0xAA]];
            if sized || anew.iter().any(|begins| data.starts_with(begins)) {
                log.end();
                (self.is_bare, self.ended) = (false, false);
            }
        }
        let begun = std::mem::take(&mut self.begun);
        let carried = begun.len();
        let joined;
        let mut data = match begun.is_empty() {
            true => data,
            false => {
                log.explained -= (carried as u64).min(log.explained);
                joined = [&begun[..], data].concat();
                &joined[..]
            }
        };
        let whole = data.len();
        let mut told = Told::all("");
        let mut shown = usize::MAX;
        while !data.is_empty() {
            let at = whole - data.len();
            if self.rest.0 > 0 {
                shown = shown.min(at);
                data = self.rest.fill(data, &mut missing, log);
                if self.rest.0 == 0 {
                    self.sum = 2;
                }
                told.note.push_str(if told.note.is_empty() {
                    "a picture's bytes"
                } else {
                    ""
                });
                continue;
            }
            if self.is_bare {
                shown = shown.min(at);
                log.bytes(data, missing);
                match self.bare.ended(log.open_data()).filter(|_| missing == 0) {
                    Some(end) => {
                        let over = log.end_at(end).min(data.len());
                        (self.is_bare, self.ended) = (false, true);
                        data = &data[data.len() - over..];
                    }
                    None => {
                        missing = 0;
                        data = &[];
                    }
                }
                continue;
            }
            if self.sum > 0 {
                let here = self.sum.min(data.len());
                log.explained += here as u64;
                self.sum -= here;
                self.ended = self.sum == 0;
                data = &data[here..];
                continue;
            }
            if data.starts_with(&END) {
                let after_picture = self.ended;
                self.marker(true);
                let zeros = data[4..].iter().take(4).take_while(|b| **b == 0).count();
                let length = 4 + if zeros == 4 { 4 } else { 0 };
                if after_picture {
                    log.explained += 4;
                    data = &data[4..];
                } else {
                    let name = "the end marker (it clears the panel's reader)";
                    log.command(event.at, "END", name, Known::Sent, length, &data[..length]);
                    told.note.push_str("FF D9 FF D9");
                    data = &data[length..];
                }
                continue;
            }
            if data.starts_with(&[0x55, 0xAA]) {
                self.marker(false);
                let length = u16le(data, 2);
                if data.len() < 4 || (length >= 7 && data.len() < length && length < 4096) {
                    self.begun = data.to_vec();
                    log.explained += data.len() as u64;
                    break;
                }
                if length < 7 || data.len() < length {
                    log.new_thing(
                        "a frame that begins 55 AA has another length than its bytes".into(),
                    );
                    log.unexplained += data.len() as u64;
                    break;
                }
                let note = self.command(event, &data[..length], log);
                told.note = [told.note, note]
                    .into_iter()
                    .filter(|n| !n.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                data = &data[length..];
                continue;
            }
            // a picture: its size (32 bit) and a JPEG; or the JPEG alone
            let size = u32le(data, 0);
            if data.get(4..7) == Some(&JPEG_START) && size < LONGEST {
                self.marker(false);
                log.begin(event.at, Form::Jpeg, None, false);
                let name = "a JPEG after its size, its sum behind it";
                log.command(event.at, "picture", name, Known::Sent, 4, &data[..4]);
                shown = shown.min(at + 4);
                told.note.push_str(if told.note.is_empty() {
                    "a JPEG"
                } else {
                    ", a JPEG"
                });
                told.rest = "the picture";
                self.rest = Rest(size);
                data = &data[4..];
                continue;
            }
            if data.starts_with(&JPEG_START) {
                self.marker(false);
                log.begin(event.at, Form::Jpeg, None, false);
                let name = "a JPEG alone (the MAJESTY to firmware 2.8)";
                log.command(event.at, "bare", name, Known::Sent, 0, &[]);
                (self.is_bare, self.bare) = (true, Bare::default());
                continue;
            }
            // (the opening's four zeros, sent by themselves)
            if data.starts_with(&[0; 4]) && data.len() + missing <= 8 {
                log.explained += data.len() as u64;
                told.note.push_str("zeros");
                break;
            }
            let mut in_step = log.marks > 0;
            let kept = strange(event, data, &mut in_step, log);
            missing = 0;
            told.note.push_str(&kept.note);
            break;
        }
        // (what the capture did not keep of the transfer is its sum as well: the next transfer
        // begins anew)
        if missing > 0 && self.sum > 0 {
            // (whether the end marker came behind it nobody knows)
            self.ended = missing == self.sum;
            self.sum = self.sum.saturating_sub(missing);
        }
        told.upto = shown.saturating_sub(carried);
        told
    }

    fn end(&mut self, log: &mut Log) {
        log.end();
        self.marker(false);
        let family = self.ids.is_none_or(|ids| ids == (0x33C3, 0x7788)) && !self.majesty;
        if family && self.unmarked > self.marked && self.unmarked > 1 {
            log.new_thing(
                "the pictures end without FF D9 FF D9, as the MAJESTY's and the 9.16\" V2's do; the \
                 family's end with it"
                    .into(),
            );
        }
        if self.majesty && self.marked > self.unmarked && self.marked > 1 {
            log.new_thing(
                "the pictures end with FF D9 FF D9, as the family's do; the MAJESTY's stream stops \
                 with it"
                    .into(),
            );
        }
    }
}

// -- Waveshare's monitors with their own themes ---------------------------------------------------

const MAGIC: &[u8] = b"AA551234 FIXEDCMDHEAD ";
const HEAD: usize = 22 + 16;

#[derive(Default)]
pub struct Waveshare {
    left: usize,
}

impl Reader for Waveshare {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.kind == crate::usb::Kind::Control || event.data.is_empty() {
            return Told::all("");
        }
        if event.is_in() {
            log.answer(event.data);
            return Told::all("answer");
        }
        let mut data = event.data;
        let mut told = Told::all("more of it");
        while !data.is_empty() {
            if self.left > 0 {
                let here = self.left.min(data.len());
                log.explained += here as u64;
                self.left -= here;
                data = &data[here..];
                continue;
            }
            let Some(head) = data.get(..HEAD).filter(|head| head.starts_with(MAGIC)) else {
                log.unexplained += data.len() as u64;
                return Told::all("");
            };
            let command = u32le(head, 26);
            let (name, known) = match command {
                0 => ("FIND_DEVICE", Known::Sent),
                1 => ("SYSTEM_DATA (the values)", Known::Sent),
                2 => ("RELOAD_THEME", Known::Sent),
                3 => ("GET_THEME", Known::Sent),
                4 => ("SET_BRIGHTNESS", Known::Sent),
                8 => ("GET_VERSION", Known::Sent),
                9 => ("SET_CANVAS_FLIP", Known::Sent),
                10 => ("GET_SCREEN_MESSAGE", Known::Sent),
                _ => ("", Known::New),
            };
            self.left = u32le(head, 30);
            // (the bytes after the head that every message has alike)
            let after = &data[22..data.len().min(22 + 16 + 24)];
            log.command(event.at, &command.to_string(), name, known, HEAD, after);
            if command == 4 {
                log.light(said(&data[HEAD..]));
            }
            told = Told::all(if name.is_empty() { "not known" } else { name });
            data = &data[HEAD..];
        }
        told
    }
}
