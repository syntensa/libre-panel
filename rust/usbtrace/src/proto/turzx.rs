//! The protocols whose commands go in DES: the TURZX USB panels' (engine/src/turzx.rs), Lian
//! Li's, which has the same packets (rust/devices' turzx_packet.rs, lianli.rs), and the
//! ZC-360's (jonsbo_zc360.rs).

use super::{said, u16be, u32be, Event, Reader, Rest, Told};
use crate::des::Des;
use crate::log::{Known, Log};
use crate::picture::{Form, Pixels};
use crate::shown::{find, hex_of};

const KEY: &[u8; 8] = b"slv3tuzx";
const PACKET: usize = 512;

/// What the TURZX panels' commands are called, and whether Libre Panel sends them (its start
/// screen's among them).
fn turzx_name(command: u8) -> (&'static str, Known) {
    use Known::{New, NotSent, Sent};
    match command {
        10 => ("sync", Sent),
        11 => ("restart the panel", Sent),
        12 => ("halt the panel", NotSent),
        13 => ("set the rotation and save the settings", NotSent),
        14 => ("brightness", Sent),
        15 => ("frame rate", Sent),
        17 => ("ask the H.264 block's size", Sent),
        38 => ("open a file to write", NotSent),
        39 => ("a file's next piece", NotSent),
        40 => ("write a file", Sent),
        41 => ("41, known to other projects", NotSent),
        42 => ("delete a file", Sent),
        98 => ("ask a file's size", Sent),
        99 => ("list a folder", Sent),
        100 => ("ask the storage", NotSent),
        101 => ("a JPEG picture", Sent),
        102 => ("a PNG picture (the layer on top)", Sent),
        110 => ("play a clip of the panel's", Sent),
        111 => ("stop the panel's clip", Sent),
        112 => ("ask whether a clip plays", Sent),
        113 => ("show a JPEG of the panel's", Sent),
        121 => ("a block of H.264 video", Sent),
        122 => ("ask how many pictures wait", Sent),
        123 => ("stop the stream", Sent),
        125 => ("save the settings", Sent),
        _ => ("", New),
    }
}

/// Lian Li's: the commands its screens are sent.
fn lianli_name(command: u8) -> (&'static str, Known) {
    match command {
        10 | 14 | 15 | 101 | 102 | 122 | 123 => turzx_name(command),
        51 => ("set the clock", Known::Sent),
        52 => ("stop the clock", Known::Sent),
        _ => ("", Known::New),
    }
}

/// Commands of 512 bytes in DES-CBC, a picture behind them in the same transfer.
pub struct Packets {
    lianli: bool,
    des: Des,
    rest: Rest,
    /// the picture under way is a video's block
    block: Option<(f64, usize)>,
    last: u8,
    /// a video's block as far as its beginning came (its units are in it)
    head: Vec<u8>,
    /// packets without the trailer looked into so far (one with another trailer is among the
    /// first, and a picture's bytes are not worth it)
    looks: u32,
}

impl Packets {
    pub fn new(lianli: bool) -> Packets {
        Packets {
            lianli,
            des: Des::new(KEY),
            rest: Rest::default(),
            block: None,
            last: 0,
            head: Vec::new(),
            looks: 0,
        }
    }

    fn name(&self, command: u8) -> (String, Known) {
        let (name, known) = match self.lianli {
            true => lianli_name(command),
            false => turzx_name(command),
        };
        match (name, turzx_name(command).0) {
            ("", "") => (String::new(), Known::New),
            ("", other) => (format!("{other} (on the TURZX panels)"), Known::New),
            (name, _) => (name.to_string(), known),
        }
    }

    /// A video's block, or what there is of it, has come.
    fn blocked(&mut self, log: &mut Log) {
        let Some((at, length)) = self.block.take() else {
            return;
        };
        let head = std::mem::take(&mut self.head);
        log.video.take(&head);
        let (width, height) = (log.video.width, log.video.height);
        let detail = match log.video.profile {
            0 => String::new(),
            _ => log.video.profile_name(),
        };
        log.count(at, (Form::H264, &detail, width, height, false), length);
    }

    fn packet(&mut self, event: &Event, log: &mut Log) -> Option<Told> {
        let data = event.data;
        let packet = data.get(..PACKET)?;
        let ends = packet[510..] == [0xA1, 0x1A];
        if !ends {
            self.looks += 1;
            if self.rest.0 > 0 || (self.looks > 64 && log.marks == 0) {
                return None;
            }
        }
        let plain = {
            let first = self.des.decrypt_cbc(KEY, &packet[..8]);
            let magic = first.get(2..4) == Some(&[0x1A, 0x6D]);
            // (in the middle of a picture both must be there: its bytes are any bytes)
            if !(ends || magic) || (self.rest.0 > 0 && !(ends && magic)) {
                return None;
            }
            if !magic {
                log.header(
                    "the command packet (its magic, in plain)",
                    2,
                    0x1A,
                    first[2],
                );
            }
            if !ends {
                log.header("the command packet (its trailer)", 510, 0xA1, packet[510]);
            }
            // (the longest arguments, a file's name, end before byte 64: the rest is zeros, and
            // a video is fifty packets a second)
            self.des.decrypt_cbc(KEY, &packet[..64])
        };
        self.blocked(log);
        let command = plain[0];
        self.last = command;
        let (name, known) = self.name(command);
        let args = &plain[8..];
        let used = args.iter().rposition(|&b| b != 0).map_or(0, |n| n + 1);
        // (the command and its arguments: the time stamp between them says nothing)
        let mut head = vec![command, plain[1]];
        head.extend_from_slice(&args[..used.min(30)]);
        log.command(event.at, &format!("{command}"), &name, known, PACKET, &head);
        let shown = match used {
            0 => String::new(),
            _ => format!(", arguments {}", hex_of(&args[..used.min(24)])),
        };
        let named = match name.as_str() {
            "" => "not known".to_string(),
            name => name.to_string(),
        };
        let note = format!("command {command} ({named}){shown}");
        match command {
            14 if self.lianli => log.light(format!("{} of 100", args[0])),
            14 => log.light(format!(
                "{} of 102 ({} %)",
                args[0],
                usize::from(args[0]) * 100 / 102
            )),
            15 => log.say(format!(
                "the panel is told {} frames a second (15)",
                args[0]
            )),
            _ => {}
        }
        let size = match command {
            101 | 102 | 121 => u32be(args, 0),
            40 => u32be(args, 4),
            _ => 0,
        };
        let behind = event.length - PACKET;
        let size = match (command, known, behind) {
            // (what follows a command nobody knows is its own)
            (_, Known::New, more) => more,
            _ => size,
        };
        if size > 0 {
            match command {
                101 => log.begin(event.at, Form::Jpeg, None, false),
                102 => log.begin(event.at, Form::Png, None, false),
                121 => self.block = Some((event.at, size)),
                _ => {}
            }
            self.rest = Rest(size);
            let mut missing = event.missing();
            self.fill(&data[PACKET..], &mut missing, log);
        } else if behind > 0 {
            log.unexplained += (data.len() - PACKET) as u64;
        }
        let rest = if behind > 0 {
            "in DES, and what comes behind it"
        } else {
            "in DES"
        };
        Some(Told::upto(0, note).rest(rest))
    }

    fn fill(&mut self, data: &[u8], missing: &mut usize, log: &mut Log) {
        if self.block.is_some() && self.head.len() < 1 << 20 {
            let here = data.len().min(self.rest.0);
            self.head.extend_from_slice(&data[..here]);
        }
        let left = self.rest.fill(data, missing, log);
        log.unexplained += left.len() as u64;
        if self.rest.0 == 0 {
            self.blocked(log);
        }
    }
}

impl Reader for Packets {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            log.answer(event.data);
            let mut note = "answer".to_string();
            if self.last == 10 && event.data.first() == Some(&10) {
                if event.data.get(1) != Some(&0xC8) && event.data.get(8) != Some(&0xC8) {
                    log.new_thing(format!(
                        "the answer to the sync (10) begins {}, where the known panels say 0A C8",
                        hex_of(&event.data[..event.data.len().min(9)])
                    ));
                }
                if let Some(at) = find(event.data, b"turzx_") {
                    let name = said(&event.data[at..]);
                    note = format!("answer: {name}");
                    log.say(format!("the panel calls itself {name}"));
                }
                self.last = 0;
            }
            return Told::all(note);
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        if let Some(told) = self.packet(event, log) {
            return told;
        }
        if self.rest.0 > 0 {
            let mut missing = event.missing();
            self.fill(event.data, &mut missing, log);
            return Told::upto(0, "more of it");
        }
        log.unexplained += event.data.len() as u64;
        Told::all("")
    }

    fn end(&mut self, log: &mut Log) {
        self.blocked(log);
        log.end();
    }
}

const ZC360_KEY: [u8; 8] = [65, 95, 217, 250, 19, 66, 88, 183];
const RECORD: usize = 512;
const PAYLOAD: usize = 480;

/// The ZC-360's: commands of 32 bytes, a frame in numbered records of 512.
pub struct Zc360 {
    des: Des,
    records: usize,
    /// the capture did not keep all of the frame's records
    gap: bool,
}

impl Default for Zc360 {
    fn default() -> Zc360 {
        Zc360 {
            des: Des::new(&ZC360_KEY),
            records: 0,
            gap: false,
        }
    }
}

impl Zc360 {
    fn plain(&self, data: &[u8]) -> [u8; 8] {
        let mut block = [0; 8];
        if let Some(cipher) = data.get(2..10) {
            block.copy_from_slice(cipher);
        }
        self.des.decrypt(&block)
    }

    fn framed(&mut self, log: &mut Log) {
        if self.records == 0 {
            return;
        }
        let bytes = self.records * PAYLOAD;
        self.records = 0;
        let gap = std::mem::take(&mut self.gap);
        if bytes != 180 * 640 * 3 && !gap {
            log.new_thing(format!(
                "a frame is {bytes} bytes of pixels, where the ZC-360's is 345600 (180 x 640, BGR888)"
            ));
        }
        log.end();
    }
}

impl Reader for Zc360 {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        let data = event.data;
        let framed = data.len() >= 32 && data[..2] == [0xAA, 0x55];
        if event.is_in_data() {
            log.answer(data);
            if !framed {
                return Told::all("answer");
            }
            let state = self.plain(data)[0];
            return Told::all(match state {
                0x60 => "answer: its first frame is in (60)".to_string(),
                0x62 => "answer: it shows (62)".to_string(),
                other => format!("answer: state {other:02X}"),
            });
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        if !framed {
            log.unexplained += event.data.len() as u64;
            return Told::all("");
        }
        if data.len() == 32 {
            self.framed(log);
            let plain = self.plain(data);
            let (name, known) = match plain[0] {
                56 => ("start the controller", Known::Sent),
                84 => ("brightness", Known::Sent),
                86 => ("rotation", Known::Sent),
                88 => ("show from now on, after the first frame", Known::Sent),
                _ => ("", Known::New),
            };
            for (at, wanted) in [(10, 0x01), (31, 0xBB)] {
                if data[at] != wanted {
                    log.header("a command", at, wanted, data[at]);
                }
            }
            match plain[0] {
                84 => log.light(format!("{}", plain[1])),
                86 => log.turn(format!("{}", plain[1])),
                _ => {}
            }
            log.command(event.at, &plain[0].to_string(), name, known, 32, &plain);
            let name = if name.is_empty() { "not known" } else { name };
            let more = hex_of(&plain[1..]);
            return Told::upto(
                0,
                format!("command {} ({name}), parameters {more}", plain[0]),
            )
            .rest("in DES");
        }
        for record in data.chunks(RECORD) {
            if record.len() < 32 || record[..2] != [0xAA, 0x55] {
                log.unexplained += record.len() as u64;
                continue;
            }
            let number = u16be(record, 11);
            if number <= 1 || number <= self.records {
                self.framed(log);
                log.begin(event.at, Form::Raw(Pixels::Bgr888), Some((180, 640)), false);
                log.command(
                    event.at,
                    "frame",
                    "a frame, in records of 512",
                    Known::Sent,
                    32,
                    &record[..32],
                );
            } else {
                log.explained += 32;
            }
            for (at, wanted) in [(10, 0x02), (31, 0xBB)] {
                if record[at] != wanted {
                    log.header("a frame's record", at, wanted, record[at]);
                }
            }
            self.records = number.max(1);
            log.bytes(&record[32..], 0);
        }
        if event.missing() > 0 {
            log.bytes(&[], event.missing() / RECORD * PAYLOAD);
            self.gap = true;
        }
        Told::upto(32, format!("a frame's records from {}", u16be(data, 11)))
    }

    fn end(&mut self, log: &mut Log) {
        self.framed(log);
    }
}
