//! The panels that take their pictures over bulk endpoints of their own: the MS9132 display
//! chip's, BeadaPanel, Valkyrie's screens, udisp displays, and the light ring of Lian Li's 8.8"
//! (ms9132.rs, beada.rs, valkyrie.rs, udisp.rs, lianli_ring.rs of rust/devices).

use super::{u16le, u32le, Event, Reader, Rest, Told};
use crate::log::{Known, Log};
use crate::picture::{Form, Pixels, JPEG_START};
use crate::shown::hex_of;

// -- MacroSilicon MS9132 --------------------------------------------------------------------------

const TRAILER: [u8; 8] = [0xFF, 0xC0, 0, 0, 0, 0, 0, 0];
/// The registers its start reads (B5) and writes (B6), of all the panels Libre Panel drives.
const READS: [(u8, u8); 22] = [
    (0xFF, 0x00),
    (0xF0, 0x00),
    (0x00, 0x31),
    (0x00, 0x30),
    (0xF4, 0x39),
    (0xC4, 0x54),
    (0xC5, 0x55),
    (0xF0, 0x05),
    (0xF0, 0x16),
    (0x00, 0x32),
    (0xC5, 0x58),
    (0xF0, 0x04),
    (0xC4, 0x24),
    (0xC6, 0x50),
    (0xC3, 0x0F),
    (0xF5, 0x07),
    (0xC5, 0x57),
    (0xF2, 0x42),
    (0xF2, 0x4E),
    (0xDE, 0xEE),
    (0xC0, 0x00),
    (0xC5, 0x56),
];
const WRITES: [(u8, u8); 6] = [
    (0xF0, 0x05),
    (0xF0, 0x16),
    (0xDE, 0xEE),
    (0xF0, 0x04),
    (0xF5, 0x07),
    (0xF2, 0x4E),
];

#[derive(Default)]
pub struct Ms9132 {
    /// the frame under way
    frame: Vec<u8>,
    length: usize,
    at: f64,
    /// what the mode set says of the pixels: UYVY or RGB888
    pixels: Option<Pixels>,
    /// the report whose answer is read next
    asked: [u8; 4],
    serial: Vec<u8>,
    edid: Vec<u8>,
}

impl Ms9132 {
    /// The frame's size by its header, its pixels taken as `pixels`.
    fn size(&self, pixels: Pixels) -> Option<(u32, u32)> {
        let h: &[u8; 8] = self.frame.get(..8)?.try_into().ok()?;
        let n = |i: usize| u32::from(h[i]);
        let (width, height) = match pixels {
            Pixels::Uyvy => (n(5) << 4 | n(6) >> 4, (n(6) & 0xF) << 8 | n(7)),
            _ => {
                let height = (n(6) & 0x7F) << 8 | n(7);
                let pixels = self.length.checked_sub(16)? / 3;
                (pixels as u32 / height.max(1), height)
            }
        };
        let bytes = (width as usize) * (height as usize) * pixels.bytes() + 16;
        (bytes == self.length && width > 0).then_some((width, height))
    }

    fn known_size(&self) -> Option<(Pixels, (u32, u32))> {
        let both = match self.pixels {
            Some(Pixels::Uyvy) => [Pixels::Uyvy, Pixels::Bgr888],
            _ => [Pixels::Bgr888, Pixels::Uyvy],
        };
        // (a width of BGR is 16 times byte 5, and a rest it does not say)
        both.into_iter().find_map(|pixels| {
            let size = self.size(pixels)?;
            let fits = pixels == Pixels::Uyvy || size.0 / 16 == u32::from(self.frame[5]);
            fits.then_some((pixels, size))
        })
    }

    fn framed(&mut self, log: &mut Log) {
        if self.frame.is_empty() {
            return;
        }
        let missing = self.length - self.frame.len();
        let found = self.known_size();
        if found.is_none() && missing == 0 {
            log.new_thing(format!(
                "a frame of {} bytes is not the size its header says ({})",
                self.length,
                hex_of(&self.frame[..self.frame.len().min(8)])
            ));
        }
        if missing == 0 && !self.frame.ends_with(&TRAILER) {
            let tail = &self.frame[self.frame.len().saturating_sub(8)..];
            log.new_thing(format!(
                "a frame ends {}, where the known ones end FF C0 00 00 00 00 00 00",
                hex_of(tail)
            ));
        }
        let (pixels, size) = match found {
            Some((pixels, size)) => (pixels, Some(size)),
            None => (Pixels::Bgr888, None),
        };
        log.begin(self.at, Form::Raw(pixels), size, false);
        let end = self
            .frame
            .len()
            .saturating_sub(8)
            .max(8)
            .min(self.frame.len());
        let body = self.frame.get(8..end).unwrap_or(&[]);
        log.bytes(body, missing);
        log.explained += (self.frame.len() - body.len()) as u64;
        log.end();
        log.size = size.or(log.size);
        self.frame.clear();
        self.length = 0;
    }

    fn report(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        let n = |i: usize| d.get(i).copied().unwrap_or(0);
        self.asked = [n(0), n(1), n(2), n(3)];
        let pair = (n(1), n(2));
        let (key, name, known) = match n(0) {
            0xA6 => {
                let name = match n(1) {
                    1 => "the picture's size and kind of pixels",
                    2 => "the mode and its size",
                    3 => "3 (the source, as it seems)",
                    4 => "4 (frames taken)",
                    5 => "the output off or on",
                    7 => "the power",
                    _ => "",
                };
                let known = if name.is_empty() {
                    Known::New
                } else {
                    Known::Sent
                };
                (format!("A6 {:02X}", n(1)), name, known)
            }
            0xB5 if n(1) == 0xC0 => (
                "B5 C0".into(),
                "read its EDID, four bytes at a time",
                Known::Sent,
            ),
            0xB5 if pair == (0, 0x32) => ("B5 00 32".into(), "ask its state", Known::Sent),
            0xB5 => {
                let known = if READS.contains(&pair) {
                    Known::Sent
                } else {
                    Known::New
                };
                let name = if known == Known::Sent {
                    "read a register"
                } else {
                    ""
                };
                (format!("B5 {:02X} {:02X}", n(1), n(2)), name, known)
            }
            0xB6 => {
                let known = if WRITES.contains(&pair) {
                    Known::Sent
                } else {
                    Known::New
                };
                let name = if known == Known::Sent {
                    "write a register"
                } else {
                    ""
                };
                (format!("B6 {:02X} {:02X}", n(1), n(2)), name, known)
            }
            0xC5 | 0xC6 => {
                let known = matches!(n(1), 0xA0 | 0xB0);
                let name = if known {
                    "read or write its scaler"
                } else {
                    ""
                };
                let known = if known { Known::Sent } else { Known::New };
                (format!("{:02X} {:02X}", n(0), n(1)), name, known)
            }
            0xF5 => (
                "F5".into(),
                "read its flash (its serial number)",
                Known::Sent,
            ),
            other => (format!("{other:02X}"), "", Known::New),
        };
        event.command(log, &key, name, known, d);
        if n(0) == 0xA6 && n(1) == 1 {
            self.pixels = match n(6) {
                0x22 => Some(Pixels::Uyvy),
                0x11 => Some(Pixels::Bgr888),
                other => {
                    log.new_thing(format!(
                        "the picture's kind of pixels is {other:02X}, where 11 (RGB888) and 22 (UYVY) are known"
                    ));
                    None
                }
            };
            let size = (
                u32::from(n(2)) << 8 | u32::from(n(3)),
                u32::from(n(4)) << 8 | u32::from(n(5)),
            );
            log.say(format!(
                "its input is set to {} x {}, pixels {:02X}",
                size.0,
                size.1,
                n(6)
            ));
        }
        if n(0) == 0xA6 && n(1) == 2 {
            log.say(format!("its mode is set to number {}", n(2)));
        }
        Told::all(if name.is_empty() { "not known" } else { name })
    }

    /// The answer to the last report: its serial number and its EDID are read for the size
    /// they name, and are not shown.
    fn answered(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        match self.asked {
            [0xF5, ..] => {
                log.answer_kept();
                self.serial.extend_from_slice(d);
                self.serial.truncate(64);
                let star = self.serial.iter().position(|&b| b == b'*');
                let digits = |from: Option<usize>| {
                    let text = std::str::from_utf8(self.serial.get(from?..from? + 4)?).ok()?;
                    text.parse::<u32>().ok()
                };
                let width = digits(star.and_then(|at| at.checked_sub(4)));
                let height = digits(star.map(|at| at + 1));
                if let (Some(width), Some(height)) = (width, height) {
                    log.say(format!("its flash names a screen of {width} x {height}"));
                }
                Told::upto(0, "its flash").rest("its serial number is in it: left out")
            }
            [0xB5, 0xC0, ..] => {
                log.answer_kept();
                self.edid.extend_from_slice(d.get(3..7).unwrap_or(&[]));
                if self.edid.len() == 128 {
                    let e = |i: usize| u32::from(self.edid[i]);
                    let size = (
                        (e(0x3A) & 0xF0) << 4 | e(0x38),
                        (e(0x3D) & 0xF0) << 4 | e(0x3B),
                    );
                    log.say(format!(
                        "its EDID names a screen of {} x {}",
                        size.0, size.1
                    ));
                }
                Told::upto(0, "its EDID").rest("it names this one screen: left out")
            }
            _ => {
                log.answer(d);
                Told::all("answer")
            }
        }
    }
}

impl Reader for Ms9132 {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if let Some(setup) = event.setup {
            // (SET_REPORT and GET_REPORT, feature report 0)
            return match (setup.request_type, setup.request, setup.value) {
                (0x21, 9, 0x0300) if event.length == 8 => self.report(event, log),
                (0xA1, 1, 0x0300) if event.is_in() => self.answered(event, log),
                _ => Told::all(""),
            };
        }
        if !event.is_out_data() {
            if event.is_in_data() {
                log.answer(event.data);
            }
            return Told::all("");
        }
        let data = event.data;
        if event.length == 0 {
            self.framed(log); // (an empty transfer ends a frame)
            return Told::all("the frame's end");
        }
        let begins = data.len() >= 8 && data[..5] == [0xFF, 0, 0, 0, 0];
        if self.frame.is_empty() || (begins && self.known_size().is_some()) {
            self.framed(log);
            if !begins {
                log.unexplained += event.data.len() as u64;
                return Told::all("");
            }
            log.command(
                event.at,
                "frame",
                "a frame's header",
                Known::Sent,
                0,
                &data[..8],
            );
            self.at = event.at;
        }
        if self.frame.len() == self.length && self.length + data.len() < 1 << 25 {
            self.frame.extend_from_slice(data);
        }
        let first = self.length == 0;
        self.length += event.length;
        // (whole: its size is its header's, and its last bytes are the trailer)
        let whole = self.known_size().is_some()
            && (self.frame.len() < self.length || self.frame.ends_with(&TRAILER));
        if whole || !event.length.is_multiple_of(512) {
            self.framed(log);
        }
        Told::upto(if first { 8 } else { 0 }, "a frame")
    }

    fn end(&mut self, log: &mut Log) {
        if self.known_size().is_some() {
            self.framed(log);
        }
    }
}

// -- BeadaPanel -----------------------------------------------------------------------------------

/// The vendor's codes of its models (beada.rs's CODES).
const CODES: [(u8, &str); 22] = [
    (0, "beadapanel-5"),
    (1, "beadapanel-7"),
    (2, "beadapanel-6"),
    (3, "beadapanel-3"),
    (4, "beadapanel-4"),
    (10, "beadapanel-5"),
    (11, "beadapanel-5"),
    (12, "beadapanel-7"),
    (13, "beadapanel-3"),
    (14, "beadapanel-4"),
    (15, "beadapanel-6"),
    (16, "beadapanel-6"),
    (17, "beadapanel-2"),
    (18, "beadapanel-2w"),
    (19, "beadapanel-7s"),
    (20, "beadapanel-5s"),
    (21, "beadapanel-8"),
    (22, "beadapanel-11"),
    (23, "beadapanel-9"),
    (24, "beadapanel-8"),
    (25, "beadapanel-11"),
    (26, "beadapanel-9"),
];

fn checksum(data: &[u8]) -> u16 {
    let words = data
        .chunks(2)
        .map(|w| u32::from(w[0]) | u32::from(*w.get(1).unwrap_or(&0)) << 8);
    let mut total: u32 = words.sum();
    total = (total >> 16) + (total & 0xFFFF);
    total += total >> 16;
    !(total as u16)
}

#[derive(Default)]
pub struct Beada {
    size: Option<(u32, u32)>,
    rest: Rest,
    in_step: bool,
}

impl Beada {
    fn status(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        let kind = d.get(12).copied().unwrap_or(0);
        let (name, known) = match kind {
            1 => ("Status-Link 1: the panel's information", Known::Sent),
            2 => ("Status-Link 2: reset Panel-Link", Known::Sent),
            3 => ("Status-Link 3: the backlight", Known::Sent),
            4..=8 => ("Status-Link: its storage, clock or a reset", Known::NotSent),
            _ => ("", Known::New),
        };
        let shown = if name.is_empty() {
            format!("Status-Link {kind}")
        } else {
            name.to_string()
        };
        event.command(log, &format!("S{kind}"), &shown, known, d);
        if d.len() >= 20 {
            if checksum(&d[..18]) != u16le(d, 18) as u16 {
                log.new_thing(
                    "a Status-Link message has another checksum than the known one".into(),
                );
            }
            if d[11] != 1 {
                log.header("a Status-Link message", 11, 1, d[11]);
            }
        }
        if kind == 3 {
            log.light(format!("{}", d.get(20).copied().unwrap_or(0)));
        }
        Told::all(shown)
    }

    fn tag(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        let kind = d.get(11).copied().unwrap_or(0);
        let form = d.get(12..268).unwrap_or(&[]);
        let form = super::said(form);
        let (name, known) = match (kind, form.is_empty()) {
            (1 | 5, false) => ("Panel-Link: a stream begins", Known::Sent),
            (2 | 6, true) => ("Panel-Link: the stream ends", Known::Sent),
            (3 | 4, _) => ("Panel-Link: reset or clear", Known::NotSent),
            _ => ("", Known::New),
        };
        let shown = if name.is_empty() {
            format!("Panel-Link {kind}")
        } else {
            name.to_string()
        };
        event.command(log, &format!("P{kind}"), &shown, known, d);
        if d.len() >= 270 && checksum(&d[..268]) != u16le(d, 268) as u16 {
            log.new_thing("a Panel-Link tag has another checksum than the known one".into());
        }
        if d.get(10).is_some_and(|&b| b != 1) {
            log.header("a Panel-Link tag", 10, 1, d[10]);
        }
        if form.is_empty() {
            return Told::upto(16, shown).rest("zeros");
        }
        let number = |key: &str| {
            let at = form.find(key)? + key.len();
            let digits: String = form[at..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse::<u32>().ok()
        };
        if let (Some(w), Some(h)) = (number("width="), number("height=")) {
            self.size = (w < 8192 && h < 8192).then_some((w, h));
            log.size = self.size;
        }
        log.say(format!("the stream's format is \"{form}\""));
        if !form.starts_with("video/x-raw, format=RGB16,") {
            log.new_thing(format!(
                "the stream's format is \"{form}\"; Libre Panel sends \"video/x-raw, format=RGB16, ...\""
            ));
        }
        self.in_step = true;
        Told::all(format!("{shown}: {form}"))
    }

    fn info(&mut self, d: &[u8], log: &mut Log) -> Told {
        let info = &d[20..];
        let size = (u16le(info, 70) as u32, u16le(info, 72) as u32);
        log.say(format!(
            "the panel says firmware {}, Panel-Link {}, platform {}, model code {}, {} x {}, backlight up to {}",
            u16le(info, 0),
            info[2],
            info[4],
            info[5],
            size.0,
            size.1,
            info[78]
        ));
        match CODES.iter().find(|(code, _)| *code == info[5]) {
            Some((_, model)) => log.model = Some(model),
            None => log.new_thing(format!("the model code {} is not known", info[5])),
        }
        // (its serial number: bytes 6 to 69 of the information)
        Told::upto(100, "answer: its information")
            .rest("more")
            .without(26..90)
    }
}

impl Reader for Beada {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        if event.is_in_data() {
            if d.starts_with(b"STATUS-LINK") && d.len() >= 100 && d[12] == 1 {
                log.answer_kept();
                return self.info(d, log);
            }
            log.answer(d);
            return Told::upto(20, "answer").rest("more");
        }
        if !event.is_out_data() || event.length == 0 {
            return Told::all("");
        }
        if d.starts_with(b"STATUS-LINK") {
            return self.status(event, log);
        }
        if d.starts_with(b"PANEL-LINK") {
            log.end();
            self.rest = Rest(0);
            return self.tag(event, log);
        }
        let mut missing = event.missing();
        let mut data = self.rest.fill(d, &mut missing, log);
        while !data.is_empty() {
            // (a stream that began before the capture: its pictures are known by their length)
            let fits = |m: &&crate::models::PanelModel| {
                m.protocol == "usb-beada"
                    && (m.native_width * m.native_height * 2) as usize == event.length
            };
            let size = self.size.or_else(|| {
                let model = crate::models::MODELS.iter().find(fits)?;
                Some((
                    model.native_width.max(model.native_height) as u32,
                    model.native_width.min(model.native_height) as u32,
                ))
            });
            let Some((w, h)) = size.filter(|(w, h)| w * h > 0) else {
                log.unexplained += data.len() as u64;
                return Told::upto(32, "");
            };
            log.marks += u64::from(self.in_step);
            log.begin(event.at, Form::Raw(Pixels::Rgb565Le), Some((w, h)), false);
            self.rest = Rest((w * h * 2) as usize);
            data = self.rest.fill(data, &mut missing, log);
        }
        Told::upto(0, "pixels")
    }
}

// -- Valkyrie -------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Valkyrie {
    rest: Rest,
    size: Option<(u32, u32)>,
}

impl Reader for Valkyrie {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        if event.is_in_data() {
            log.answer(d);
            let command = u16le(d, 0);
            if command == 0x8001 && d.len() >= 34 {
                let info = &d[6..];
                let (form, w, h) = (
                    u32le(info, 0),
                    u32le(info, 12) as u32,
                    u32le(info, 16) as u32,
                );
                log.say(format!(
                    "the screen says {w} x {h}, pixel format {form:02X}"
                ));
                self.size = (w > 0 && h > 0 && w < 8192 && h < 8192).then_some((w, h));
                log.size = self.size;
                if form != 0x0E {
                    log.new_thing(format!(
                        "the screen's pixel format is {form:02X}, where the known one's is 0E (BGR565)"
                    ));
                }
                return Told::all("answer: the screen's info");
            }
            if command == 0x8004 {
                return Told::upto(6, "answer: the device's attributes").rest("left out");
            }
            if d.len() == 10 && command & 0x8000 != 0 && u32le(d, 6) != 0 {
                log.new_thing(format!(
                    "the screen refuses {:04X} (status {})",
                    command & 0x7FFF,
                    u32le(d, 6)
                ));
            }
            return Told::all("answer");
        }
        if !event.is_out_data() || event.length == 0 {
            return Told::all("");
        }
        let mut missing = event.missing();
        let data = self.rest.fill(d, &mut missing, log);
        if data.is_empty() {
            return Told::upto(0, "pixels");
        }
        let (command, length) = (u16le(data, 0), u32le(data, 2));
        if data.len() < 6 || length + 6 != data.len() + missing {
            log.unexplained += data.len() as u64;
            return Told::all("");
        }
        let (name, known) = match command {
            0x0001 => ("the screen's info", Known::Sent),
            0x0002 => ("the backlight", Known::Sent),
            0x0004 => ("the device's attributes", Known::NotSent),
            0x000F => ("heartbeat", Known::Sent),
            0x0032 => ("close (it blanks the screen)", Known::NotSent),
            0x1001 => ("a picture follows", Known::Sent),
            0x1003 => ("hello", Known::Sent),
            _ => ("", Known::New),
        };
        // (the frame is a loose one: a length that fits is no mark of the protocol's by itself)
        event.command(log, &format!("{command:04X}"), name, known, data);
        match command {
            0x0002 => log.light(format!("{}", data.get(6).copied().unwrap_or(0))),
            0x1001 => {
                let bytes = u32le(data, 6);
                let fits = |(w, h): &(u32, u32)| (w * h * 2) as usize == bytes;
                let known = crate::models::MODELS.iter().map(|m| {
                    (
                        m.native_width.max(m.native_height) as u32,
                        m.native_width.min(m.native_height) as u32,
                    )
                });
                let size = self.size.filter(fits).or_else(|| {
                    // (the family's sizes first: 480 x 480, 640 x 480)
                    [(480, 480), (640, 480)].into_iter().chain(known).find(fits)
                });
                log.size = size;
                log.begin(event.at, Form::Raw(Pixels::Bgr565Le), size, false);
                self.rest = Rest(bytes);
                if bytes == 0 {
                    log.drop_open();
                }
            }
            _ => {}
        }
        let name = if name.is_empty() { "not known" } else { name };
        Told::all(format!("{command:04X} ({name})"))
    }
}

// -- udisp ----------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Udisp {
    rest: Rest,
}

impl Reader for Udisp {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let d = event.data;
        if event.is_in_data() {
            log.answer(d);
            return Told::all("answer");
        }
        if !event.is_out_data() || event.length == 0 {
            return Told::all("");
        }
        let mut missing = event.missing();
        let mut data = self.rest.fill(d, &mut missing, log);
        let mut told = Told::upto(0, "more of the picture");
        while !data.is_empty() {
            let at = d.len() - data.len();
            let head = data.get(..16).unwrap_or(&[]);
            let (w, h) = (u16le(head, 8) as u32, u16le(head, 10) as u32);
            let bytes = u32le(head, 12) >> 10;
            let kind = head.get(2).copied().unwrap_or(0x7F);
            let pixels = (w * h) as usize;
            let after = data.get(16..).unwrap_or(&[]);
            // (its header has no mark of its own: it is one where the sizes agree)
            let good = w > 0 && h > 0 && w <= 8192 && h <= 8192;
            let whole = bytes + 16 == data.len() + missing || bytes > data.len();
            let fits = head.len() == 16
                && match kind {
                    0 => good && bytes == pixels * 2 && bytes > 0,
                    1 => good && bytes == pixels * 3,
                    2 => good && bytes == pixels * 3 / 2,
                    3 => good && after.starts_with(&JPEG_START) && whole,
                    0xFF => bytes == 0 && data.len() + missing == 16,
                    _ => good && whole && bytes > 64 && u32le(head, 4) == 0,
                };
            if !fits {
                log.unexplained += data.len() as u64;
                return if at == 0 { Told::upto(32, "") } else { told };
            }
            let (form, name, known) = match kind {
                0 => (
                    Some(Form::Raw(Pixels::Rgb565Le)),
                    "a picture of RGB565",
                    Known::Sent,
                ),
                1 => (
                    Some(Form::Raw(Pixels::Rgb888)),
                    "a picture of RGB888",
                    Known::Sent,
                ),
                2 => (None, "a picture of YUV420", Known::NotSent),
                3 => (Some(Form::Jpeg), "a JPEG picture", Known::Sent),
                0xFF => (None, "the end of a picture of whole packets", Known::Sent),
                _ => (None, "", Known::New),
            };
            log.command(event.at, &format!("{kind:02X}"), name, known, 16, head);
            if head[3] != 0 {
                log.header("a picture's header (its command)", 3, 0, head[3]);
            }
            if u16le(head, 0) != 0 {
                log.say(
                    "the header carries a checksum of the picture (Libre Panel sends 0)".into(),
                );
            }
            if u32le(head, 4) != 0 {
                log.new_thing("a part of the picture is sent (its corner is not 0, 0)".into());
            }
            let name = if name.is_empty() { "not known" } else { name };
            told = Told::upto(at + 16, format!("type {kind:02X}: {name}, {w} x {h}"));
            if let Some(form) = form {
                log.size = Some((w, h));
                log.begin(event.at, form, Some((w, h)), u32le(head, 4) != 0);
            }
            self.rest = Rest(bytes);
            data = self.rest.fill(after, &mut missing, log);
            if form.is_none() && self.rest.0 == 0 {
                log.drop_open();
            }
        }
        told
    }
}

// -- Lian Li's light ring ---------------------------------------------------------------------------

#[derive(Default)]
pub struct Ring;

impl Reader for Ring {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer(event.data);
            return Told::all("answer");
        }
        if !event.is_out_data() || event.length != 64 || event.data.len() < 4 {
            if event.is_out_data() {
                log.unexplained += event.data.len() as u64;
            }
            return Told::all("");
        }
        let d = event.data;
        let (name, known) = match (d[0], d[1], d[2], d[3]) {
            (0x10, 0, 0, 0) => ("the firmware's version", Known::Sent),
            (0x11, 0 | 20 | 40, 0, 0) => ("20 LEDs' colours", Known::Sent),
            _ => ("", Known::New),
        };
        // (what is none of its two commands is a guess only where they were seen)
        if known == Known::New && log.marks == 0 {
            log.unexplained += event.data.len() as u64;
            return Told::all("");
        }
        event.command(log, &format!("{:02X}", d[0]), name, known, d);
        Told::all(if name.is_empty() { "not known" } else { name })
    }
}
