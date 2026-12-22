//! The panels that take HID reports: Thermalright's Trofeo Vision (and its bars, which take the
//! same maker's packets over bulk), Thermaltake's LCD and AIGO's screens (text like HTTP and
//! numbered pieces of a JPEG), the NZXT Krakens (thermalright.rs, thermaltake.rs, aigo.rs,
//! nzxt.rs of rust/devices).

use super::{u16be, u16le, u32le, Bare, Event, Reader, Rest, Told};
use crate::log::{Known, Log};
use crate::picture::{Form, Pixels};

// -- Thermalright -------------------------------------------------------------------------------

const MAGIC: [u8; 4] = [0xDA, 0xDB, 0xDC, 0xDD];
const PACKET: usize = 512;
const PART: usize = 496;

#[derive(Default)]
pub struct Trofeo {
    /// the 6.86"'s: what is left of a JPEG, in reports filled up at the end
    rest: Rest,
    /// a bar's: the packet that comes next, of how many
    next: usize,
    of: usize,
    /// the capture did not keep all of them
    gap: bool,
    asked: bool,
}

/// How a picture of the family is packed, by a header's byte (2 is JPEG on all it drives).
fn packed(kind: u8, log: &mut Log) -> Option<Form> {
    if kind == 2 {
        return Some(Form::Jpeg);
    }
    log.new_thing(format!(
        "the pictures are of kind {kind:02X}, where the known 6.86\" takes 02 (JPEG)"
    ));
    None
}

impl Trofeo {
    fn hid(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        let (kind, asks) = (
            data.get(4).copied().unwrap_or(0),
            data.get(12).copied().unwrap_or(0),
        );
        if kind == 0 && asks == 1 {
            self.asked = true;
            event.command(log, "ask", "what are you?", Known::Sent, data);
            return Told::all("what are you?");
        }
        if kind != 2 {
            let key = format!("{kind:02X}/{asks:02X}");
            event.command(log, &key, "", Known::New, data);
            return Told::upto(64, "not known").rest("more");
        }
        log.command(
            event.at,
            "picture",
            "a picture begins",
            Known::Sent,
            20,
            &data[..data.len().min(20)],
        );
        let (width, height) = (u16le(data, 8) as u32, u16le(data, 10) as u32);
        log.size = Some((width, height));
        let form = packed(asks, log);
        log.begin(
            event.at,
            form.unwrap_or(Form::Raw(Pixels::Rgb565Le)),
            Some((width, height)),
            false,
        );
        self.rest = Rest(u32le(data, 16));
        self.more(data.get(20..).unwrap_or(&[]), event.missing(), log);
        Told::upto(20, format!("a picture, {width} x {height}"))
    }

    fn more(&mut self, data: &[u8], mut missing: usize, log: &mut Log) {
        let left = self.rest.fill(data, &mut missing, log);
        // (the last report is filled up)
        log.explained += left.len() as u64;
    }

    fn packet(&mut self, event: &Event, packet: &[u8], log: &mut Log) {
        log.explained += 16;
        let (length, part) = (u32le(packet, 2), u16le(packet, 6));
        let (of, number) = (u16le(packet, 9), u16le(packet, 11));
        if number == 0 {
            log.end();
            log.command(
                event.at,
                "picture",
                "a JPEG in packets of 512",
                Known::Sent,
                0,
                &packet[..16],
            );
            log.begin(event.at, Form::Jpeg, None, false);
            self.of = of;
            self.next = 0;
            if of != length.div_ceil(PART).max(1) && of != length / PART + 1 {
                log.new_thing(format!(
                    "a picture of {length} bytes is in {of} packets, where Libre Panel makes {}",
                    length.div_ceil(PART)
                ));
            }
        }
        for (at, wanted) in [(0, 0x01), (1, 0xFF), (8, 0x01)] {
            if packet[at] != wanted {
                log.header("a picture's packet", at, wanted, packet[at]);
            }
        }
        let gap = std::mem::take(&mut self.gap);
        if number != self.next && log.is_open() && !gap {
            log.new_thing("a picture's packets do not come in the order of their numbers".into());
        }
        self.next = number + 1;
        let data = packet.get(16..).unwrap_or(&[]);
        let here = part.min(data.len());
        log.bytes(&data[..here], 0);
        log.explained += (data.len() - here) as u64;
        if self.next >= self.of {
            log.end();
        }
    }

    /// What a bar or the 6.86" says it is.
    fn answered(&mut self, data: &[u8], log: &mut Log) -> Option<Told> {
        if !std::mem::take(&mut self.asked) {
            return None;
        }
        if data.len() > 20 && data.starts_with(&MAGIC) && data[12] == 1 {
            let kind = data[5];
            log.say(format!(
                "the panel says kind {kind:02X}, variant {}",
                data[4]
            ));
            match kind {
                0x80 => log.model = Some("thermalright-trofeo-6.86"),
                _ => log.new_thing(format!(
                    "the panel says it is of kind {kind:02X}; Libre Panel drives 80 (the 6.86\") alone"
                )),
            }
            return Some(Told::upto(64, "answer").rest("more").without(20..28));
        }
        if data.len() > 32 && data[..2] == [0x03, 0xFF] {
            let (kind, variant) = (data[20], data[22]);
            let (w, h) = (u32le(data, 24), u32le(data, 28));
            log.say(format!(
                "the panel says kind {kind}, variant {variant}, {w} x {h}"
            ));
            log.model = match kind {
                0..=3 => Some("thermalright-trofeo-9.16"),
                4 => Some("thermalright-trofeo-6.86"),
                5 => Some("thermalright-trofeo-11.3"),
                _ => {
                    log.new_thing(format!(
                        "the panel says it is of kind {kind}, which is not known"
                    ));
                    None
                }
            };
            return Some(Told::upto(64, "answer").rest("more").without(16..20));
        }
        log.new_thing(
            "the answer to the question what it is is not laid out as the known one".into(),
        );
        None
    }
}

impl Reader for Trofeo {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        if event.is_in_data() {
            if let Some(told) = self.answered(data, log) {
                log.answer_kept();
                return told;
            }
            log.answer(data);
            return Told::upto(64, "answer").rest("more");
        }
        if !event.report() || data.is_empty() {
            return Told::all("");
        }
        if data.starts_with(&MAGIC) {
            return self.hid(event, log);
        }
        if self.rest.0 > 0 {
            self.more(data, event.missing(), log);
            return Told::upto(0, "more of the picture");
        }
        if data.len() >= 16 && data[..2] == [0x02, 0xFF] {
            self.asked = true;
            event.command(log, "ask", "what are you?", Known::Sent, data);
            if data[8] != 1 {
                log.header("the question what it is", 8, 1, data[8]);
            }
            return Told::all("what are you?");
        }
        // a bar's packets: a header of 16 and 496 of the JPEG, empty ones behind the last
        let mut told = Told::all("");
        for (n, packet) in data.chunks(PACKET).enumerate() {
            let begins = packet.len() >= 16
                && packet[0] == 0x01
                && u16le(packet, 6) <= PART
                && u16le(packet, 9) > u16le(packet, 11);
            if begins {
                self.packet(event, packet, log);
                if n == 0 {
                    let (number, of) = (u16le(packet, 11), u16le(packet, 9));
                    told = Told::upto(16, format!("packets of a JPEG from {number} of {of}"));
                }
            } else if packet.iter().all(|&b| b == 0) && self.of > 0 {
                log.explained += packet.len() as u64;
            } else if packet.len() == PACKET && packet[1] == 0xFF && packet[0] < 0x10 && self.of > 0
            {
                let key = format!("{:02X} FF", packet[0]);
                log.command(event.at, &key, "", Known::New, packet.len(), packet);
                told = Told::upto(16, "not known").rest("more");
            } else {
                log.unexplained += packet.len() as u64;
            }
        }
        if event.missing() > 0 && self.of > 0 {
            log.bytes(&[], event.missing() / PACKET * PART);
            self.gap = true;
        }
        told
    }
}

// -- Thermaltake and AIGO -------------------------------------------------------------------------

const PIECE: usize = 1000;
const HEADER: usize = 24;

/// Commands as text in the manner of HTTP, framed by 5A, and a JPEG in pieces after headers of
/// 24 bytes that begin with 5C: Thermaltake's LCD, and AIGO's screens, which add escapes and
/// the piece's own length.
pub struct Posted {
    aigo: bool,
    next: usize,
    bare: Bare,
    /// something was theirs: what comes after may be a new command of it
    in_step: bool,
}

impl Posted {
    pub fn new(aigo: bool) -> Posted {
        Posted {
            aigo,
            next: 0,
            bare: Bare::default(),
            in_step: false,
        }
    }

    /// The text of a framed command or answer, and whether its sum is right.
    fn text(&self, data: &[u8]) -> Option<(String, bool)> {
        let start = data.iter().position(|&b| b == 0x5A)?;
        let data = &data[start + 1..];
        let mut inner = Vec::new();
        if self.aigo {
            let end = data.iter().position(|&b| b == 0x5A)?;
            let mut bytes = data[..end].iter().copied().peekable();
            while let Some(byte) = bytes.next() {
                inner.push(match (byte, bytes.peek()) {
                    (0x5B, Some(1)) => bytes.next().map(|_| 0x5A)?,
                    (0x5B, Some(2)) => bytes.next().map(|_| 0x5B)?,
                    _ => byte,
                });
            }
        } else {
            // 00, the length (the text's + 5), the text, the sum
            let length = usize::from(*data.get(1)?).checked_sub(5)?;
            inner = data.get(..length + 3)?.to_vec();
        }
        let (sum, body) = inner.split_last()?;
        let text = body.get(2..)?;
        let right = body.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) == *sum;
        let good = text
            .iter()
            .all(|b| b.is_ascii_graphic() || b" \r\n\t".contains(b) || *b > 0x7F);
        (good && text.len() >= 4).then(|| (String::from_utf8_lossy(text).into_owned(), right))
    }

    fn known(&self, name: &str) -> Known {
        let verb: String = name.split(' ').take(2).collect::<Vec<_>>().join(" ");
        match (verb.as_str(), self.aigo) {
            ("POST conn" | "POST realtimeDisplay", _) => Known::Sent,
            ("POST power" | "STATE all", true) => Known::Sent,
            ("POST brightness", false) => Known::NotSent,
            _ => Known::New,
        }
    }

    fn piece(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        let (of, number) = (u16be(data, 4), u16be(data, 6));
        let whole = if self.aigo {
            u16be(data, 1).saturating_sub(21)
        } else {
            PIECE
        };
        log.explained += HEADER as u64;
        if number == 0 {
            self.done(log);
            let head = &data[..HEADER];
            log.command(
                event.at,
                "picture",
                "a JPEG in pieces of 1000",
                Known::Sent,
                0,
                head,
            );
            log.begin(event.at, Form::Jpeg, None, false);
            self.next = 0;
        }
        if self.next != number && log.is_open() && !log.open_data().is_empty() {
            log.new_thing("a picture's pieces do not come in the order of their numbers".into());
        }
        self.next = number + 1;
        // the header as the driver writes it (AIGO's program varies byte 3)
        let length = [data[1], data[2]];
        if !self.aigo {
            for (at, wanted) in [(1, 0x03), (2, 0xFD), (3, 0x00)] {
                if data[at] != wanted {
                    log.header("a picture's piece", at, wanted, data[at]);
                }
            }
        } else if whole > PIECE || (number + 1 < of && whole != PIECE) {
            log.new_thing(format!(
                "a picture's piece says {:02X} {:02X} for its length, where 1000 bytes and 21 are 03 FD",
                length[0], length[1]
            ));
        }
        if data[8] != 1 {
            log.header("a picture's piece", 8, 1, data[8]);
        }
        if data[9..HEADER].iter().any(|&b| b != 0) {
            let at = 9 + data[9..HEADER].iter().position(|&b| b != 0).unwrap_or(0);
            log.header("a picture's piece", at, 0, data[at]);
        }
        let body = &data[HEADER..];
        let here = whole.min(body.len());
        log.bytes(&body[..here], 0);
        log.explained += (body.len() - here) as u64;
        if number + 1 == of {
            if self.aigo && whole == PIECE && body.ends_with(&[0; 16]) {
                log.new_thing(
                    "the last piece's length counts what fills it up (Thermaltake's way)".into(),
                );
            }
            self.done(log);
        }
        Told::upto(HEADER, format!("piece {number} of {of} of a JPEG"))
    }

    fn done(&mut self, log: &mut Log) {
        // (the last piece is filled up with zeros: the picture ends with its end marker)
        let mut bare = std::mem::take(&mut self.bare);
        match bare.ended(log.open_data()) {
            Some(end) => log.explained += log.end_at(end) as u64,
            None => log.end(),
        }
    }
}

impl Reader for Posted {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        if event.is_in_data() {
            log.answer(data);
            return match self.text(data) {
                Some((text, _)) => {
                    Told::all(format!("answer: {}", text.lines().next().unwrap_or("")))
                }
                None => Told::all("answer"),
            };
        }
        if !event.report() || data.is_empty() {
            return Told::all("");
        }
        if data[0] == 0x5C && data.len() > HEADER && u16be(data, 4) > u16be(data, 6) {
            self.in_step = true;
            return self.piece(event, log);
        }
        if data[0] == 0x5A {
            if let Some((text, right)) = self.text(data) {
                self.in_step = true;
                let name = text.lines().next().unwrap_or("").trim().to_string();
                let known = self.known(&name);
                event.command(log, &name, &name, known, data);
                if !right {
                    log.new_thing(format!(
                        "{name}: its sum is not that of its length and text"
                    ));
                }
                if name.starts_with("POST brightness") {
                    if let Some(at) = text.find("\"value\"") {
                        let value = text[at + 7..].trim_start_matches([':', ' ', '"']);
                        log.light(value.chars().take_while(char::is_ascii_digit).collect());
                    }
                }
                return Told::all(name);
            }
        }
        if self.in_step && data[0] != 0 && event.length <= 1025 {
            let key = format!("{:02X}", data[0]);
            event.command(log, &key, "", Known::New, data);
            return Told::upto(48, "not known").rest("more");
        }
        log.unexplained += data.len() as u64;
        Told::all("")
    }

    fn end(&mut self, log: &mut Log) {
        self.done(log);
    }
}

// -- NZXT Kraken ----------------------------------------------------------------------------------

const HEADER_NZXT: [u8; 12] = [
    0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10,
];

#[derive(Default)]
pub struct Kraken {
    rest: Rest,
    size: Option<(u32, u32)>,
    asked: Option<(u8, u8)>,
}

impl Kraken {
    fn name(report: &[u8]) -> (&'static str, Known) {
        let sub = report.get(1).copied().unwrap_or(0);
        let third = report.get(2).copied().unwrap_or(0);
        match (report[0], sub) {
            (0x10, 0x01) => ("the firmware's version", Known::Sent),
            (0x30, 0x01) => ("the screen's state", Known::Sent),
            (0x30, 0x02) => ("brightness and turn", Known::Sent),
            (0x30, 0x04) => ("a bucket's state", Known::NotSent),
            (0x32, 0x01) => ("set a bucket up", Known::Sent),
            (0x32, 0x02) => ("delete a bucket", Known::Sent),
            (0x36, 0x01) => ("arm a bucket", Known::Sent),
            (0x36, 0x02) => ("the transfer's end", Known::Sent),
            (0x36, 0x03) => ("before a transfer", Known::Sent),
            (0x38, 0x01) if third == 2 => ("the firmware's own screen", Known::Sent),
            (0x38, 0x01) if third == 4 => ("show a bucket", Known::Sent),
            (0x70..=0x73, _) => ("the pump, the fans or the cooler's status", Known::NotSent),
            (0x20 | 0x22 | 0x2A, _) => ("the lights", Known::NotSent),
            _ => ("", Known::New),
        }
    }
}

impl Reader for Kraken {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        if event.is_in_data() {
            let head = (data[0], data.get(1).copied().unwrap_or(0));
            let answers = self
                .asked
                .is_some_and(|(id, sub)| head == (id.wrapping_add(1), sub));
            if !answers {
                // (the cooler's own status, and what other programs asked)
                return Told::upto(2, "a report of the cooler's own").rest("its status");
            }
            self.asked = None;
            log.answer(data);
            let at = |n: usize| data.get(n).copied().unwrap_or(0);
            match head {
                (0x11, 0x01) => {
                    log.say(format!("its firmware is {}.{}.{}", at(17), at(18), at(19)));
                }
                (0x31, 0x01) => {
                    let (w, h) = (u16le(data, 20) as u32, u16le(data, 22) as u32);
                    log.say(format!(
                        "its screen says {w} x {h}, brightness {}, {} quarter turns",
                        at(24),
                        at(26)
                    ));
                    if w > 0 && h > 0 {
                        self.size = Some((w, h));
                    }
                }
                _ => {}
            }
            return Told::all("answer");
        }
        if event.kind == crate::usb::Kind::Bulk {
            let mut missing = event.missing();
            if data.starts_with(&HEADER_NZXT) && data.len() >= 20 {
                log.end();
                let length = u32le(data, 16);
                log.command(
                    event.at,
                    "header",
                    "a picture's header",
                    Known::Sent,
                    20,
                    &data[..20],
                );
                let form = match data[12] {
                    2 => Some(Pixels::Rgbx8888),
                    6 => Some(Pixels::Rgb565Be),
                    1 => {
                        log.new_thing(
                            "the pictures are GIF files (kind 01), which Libre Panel does not send"
                                .into(),
                        );
                        None
                    }
                    other => {
                        log.new_thing(format!(
                            "the pictures are of kind {other:02X}, which is not known"
                        ));
                        None
                    }
                };
                if let Some(pixels) = form {
                    // (its screens are square)
                    let side = (length / pixels.bytes()).isqrt() as u32;
                    let square = (side * side) as usize * pixels.bytes() == length;
                    let said = self
                        .size
                        .filter(|(w, h)| (w * h) as usize * pixels.bytes() == length);
                    let size = said.or(square.then_some((side, side)));
                    log.size = size;
                    log.begin(event.at, Form::Raw(pixels), size, false);
                }
                self.rest = Rest(length);
                let left = self.rest.fill(&data[20..], &mut missing, log);
                log.unexplained += left.len() as u64;
                return Told::upto(20, "a picture's header");
            }
            let left = self.rest.fill(data, &mut missing, log);
            log.unexplained += left.len() as u64;
            return Told::upto(
                if left.len() == data.len() {
                    usize::MAX
                } else {
                    0
                },
                "pixels",
            );
        }
        if !event.report() || data.is_empty() {
            return Told::all("");
        }
        let (name, known) = Self::name(data);
        let used = data.iter().rposition(|&b| b != 0).map_or(1, |n| n + 1);
        let sub = data.get(1).copied().unwrap_or(0);
        let key = match (data[0], sub) {
            (0x38, 0x01) => format!("38 01 {:02X}", data.get(2).copied().unwrap_or(0)),
            (id, sub) => format!("{id:02X} {sub:02X}"),
        };
        event.command(log, &key, name, known, &data[..used]);
        self.asked = Some((data[0], sub));
        if (data[0], sub) == (0x30, 0x02) && data.len() >= 8 {
            log.light(format!("{} of 100", data[3]));
            log.turn(format!("{} quarter turns", data[7]));
        }
        Told::all(if name.is_empty() { "not known" } else { name })
    }
}
