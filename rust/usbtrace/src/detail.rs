//! The second reading: a device that could be a panel, read by every protocol's reader at once
//! and taken apart as an unknown one beside them; which of them is right is known at the end.

use crate::log::{ends, Known, Log};
use crate::models::{PanelModel, MODELS};
use crate::picture::Form;
use crate::port;
use crate::proto::{Event, Protocol, Reader, Told, PROTOCOLS};
use crate::survey::Device;
use crate::unknown::Unknown;
use crate::usb::{Kind, Setup, Transfer};

/// A line of the first exchanges.
pub struct Line {
    pub at: f64,
    pub endpoint: u8,
    pub kind: Kind,
    pub setup: Option<Setup>,
    pub length: usize,
    pub head: Vec<u8>,
    /// nothing but zeros comes after them
    pub ends: bool,
    /// what each reader said of it, by the reader's number
    told: Vec<(usize, Told)>,
    /// how many like it came right after it
    pub again: u64,
    /// its bytes may be keys: they are not there at all
    pub hidden: bool,
    /// a serial port's own word, not one of what is behind it
    pub notice: bool,
}

const LINES: usize = 400;
/// How much of a transfer a line holds (a command that is text is longer than one of bytes).
const KEPT: usize = 256;

struct Reading {
    protocol: &'static Protocol,
    reader: Box<dyn Reader>,
    log: Log,
}

pub struct Detail {
    readings: Vec<Reading>,
    pub unknown: Unknown,
    pub lines: Vec<Line>,
    /// what went to the device, and in how many transfers
    pub sent: u64,
    transfers: u64,
    /// the last transfer, for one like it: endpoint, length, first byte
    before: Option<(u8, usize, u8)>,
    /// something was said to it, not only its settings
    pub spoken: bool,
    /// what the capture did not keep of what went to it
    pub lost: u64,
    /// when it was seen first and last
    pub seen: Option<(f64, f64)>,
}

/// How sure it is which protocol a device speaks.
pub enum Verdict {
    /// this one; and others that fit as well, where nothing tells them apart
    Known(&'static Protocol, Vec<&'static Protocol>),
    /// its ids are this one's, and it speaks another way
    Like(&'static Protocol),
    /// its ids are this one's, and nothing was sent to it
    Silent(&'static Protocol),
    Unknown,
}

/// A protocol is told where at least so much of what went to the panel is its.
const ENOUGH: f64 = 0.5;

impl Detail {
    pub fn new(device: &Device) -> Detail {
        let ids = device.descriptors.ids();
        let readings = PROTOCOLS.iter().map(|protocol| Reading {
            protocol,
            reader: (protocol.reader)(ids),
            log: Log::default(),
        });
        Detail {
            readings: readings.collect(),
            unknown: Unknown::default(),
            lines: Vec::new(),
            sent: 0,
            transfers: 0,
            before: None,
            spoken: false,
            lost: 0,
            seen: None,
        }
    }

    pub fn take(&mut self, at: f64, transfer: &Transfer, device: &Device) {
        self.seen = Some((self.seen.map_or(at, |(first, _)| first), at));
        if transfer.kind == Kind::Isochronous
            || transfer.setup.is_some_and(|setup| setup.is_standard())
        {
            return;
        }
        let event = Event {
            at,
            endpoint: transfer.endpoint,
            kind: transfer.kind,
            setup: transfer.setup,
            data: transfer.data,
            length: transfer.length,
        };
        let out = !transfer.is_in();
        if out {
            self.sent += transfer.length as u64;
            self.lost += event.missing() as u64;
            self.spoken |= match &transfer.setup {
                Some(setup) => !port::is_setting(setup),
                None => transfer.length > 0,
            };
            self.transfers += 1;
        }
        let keep = self.lines.len() < LINES;
        let mut told = Vec::new();
        // (what may be keys is no protocol's business but the Kraken's, whose answers are as
        // short, and whose reader takes only what answers its own question)
        let hidden = device.may_be_keys(transfer.endpoint, transfer.kind, transfer.length);
        let notice = !out && transfer.kind == Kind::Interrupt && port::is_notice(transfer.data);
        for (n, reading) in self.readings.iter_mut().enumerate() {
            if notice || (hidden && reading.protocol.id != "usb-nzxt") {
                continue;
            }
            let (marks, unexplained) = (reading.log.marks, reading.log.unexplained);
            let said = reading.reader.take(&event, &mut reading.log);
            // (before its first command a capture may be in the middle of a picture; of one that
            // the capture did not keep whole nothing can be said)
            if out && marks > 0 && event.missing() == 0 && reading.log.unexplained > unexplained {
                reading.log.stray(at, event.data, event.length);
            }
            if keep {
                told.push((n, said));
            }
        }
        // a report over the control endpoint is one of its own
        if out && (transfer.setup.is_none() || transfer.length > 0) {
            self.unknown.take(
                at,
                transfer.endpoint,
                transfer.kind,
                transfer.data,
                transfer.length,
            );
        }
        self.line(at, transfer, (hidden, notice), told, keep);
        // (once a protocol shows itself, those that found nothing of theirs go)
        if self.transfers.is_multiple_of(512) && out {
            let sure = self
                .readings
                .iter()
                .any(|r| r.log.marks > 8 && r.log.share() > 0.9);
            if sure {
                let ids = device.by_ids();
                self.drop_idle(|r| r.log.marks > 0 || ids.iter().any(|p| p.id == r.protocol.id));
            }
        }
    }

    fn drop_idle(&mut self, stays: impl Fn(&Reading) -> bool) {
        let kept: Vec<bool> = self.readings.iter().map(stays).collect();
        for line in &mut self.lines {
            line.told.retain(|(n, _)| kept[*n]);
            for (n, _) in &mut line.told {
                *n = kept[..*n].iter().filter(|k| **k).count();
            }
        }
        let mut n = 0;
        self.readings.retain(|_| {
            n += 1;
            kept[n - 1]
        });
    }

    fn line(
        &mut self,
        at: f64,
        transfer: &Transfer,
        (hidden, notice): (bool, bool),
        told: Vec<(usize, Told)>,
        keep: bool,
    ) {
        let first = transfer.data.first().copied().unwrap_or(0);
        let this = (transfer.endpoint, transfer.length, first);
        // one like the last: counted, not written down (long ones by their length alone, as a
        // picture's pieces are)
        let like = |before: (u8, usize, u8)| {
            before == this || (before.0 == this.0 && before.1 == this.1 && this.1 >= 256)
        };
        let again = match transfer.setup {
            None => self.before.is_some_and(like),
            // (a setting asked for or made again, word for word)
            Some(_) => self.lines.last().is_some_and(|last| {
                self.before == Some(this)
                    && last.setup == transfer.setup
                    && last.head == transfer.data
            }),
        };
        self.before = Some(this);
        if again {
            if let Some(last) = self.lines.last_mut().filter(|_| keep) {
                last.again += 1;
            }
            return;
        }
        if !keep {
            return;
        }
        self.lines.push(Line {
            at,
            endpoint: transfer.endpoint,
            kind: transfer.kind,
            setup: transfer.setup,
            length: transfer.length,
            head: transfer.data[..transfer.data.len().min(KEPT)].to_vec(),
            ends: ends(transfer.data, KEPT) && transfer.data.len() == transfer.length,
            told,
            again: 0,
            hidden,
            notice,
        });
    }

    /// The capture is over: which protocol it is.
    pub fn end(&mut self, device: &Device) -> Verdict {
        for reading in &mut self.readings {
            reading.reader.end(&mut reading.log);
        }
        let ids = device.by_ids();
        let by_ids = |r: &Reading| ids.iter().any(|p| p.id == r.protocol.id);
        // (a new command of its own is worth less than one that is known, and what fits
        // without a mark is no proof)
        // (two marks may be chance where most of the traffic came before them)
        let chance = |r: &Reading| r.log.marks < 3 && r.log.before > r.log.explained;
        let fit = |r: &Reading| match r.log.marks == 0 || chance(r) {
            true => 0.0,
            false => r.log.share(),
        };
        let news = |r: &Reading| {
            let unknown = r
                .log
                .commands
                .iter()
                .filter(|c| c.known == Known::New)
                .count();
            r.log.news.len() + unknown
        };
        let mut order: Vec<usize> = (0..self.readings.len())
            .filter(|&n| fit(&self.readings[n]) >= ENOUGH)
            .collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.readings[a], &self.readings[b]);
            // (its ids count, unless another explains far more)
            let worth = |r: &Reading| fit(r) + if by_ids(r) { 0.3 } else { 0.0 };
            let close = (worth(a) - worth(b)).abs() < 0.02;
            if close {
                news(a).cmp(&news(b)).then(b.log.marks.cmp(&a.log.marks))
            } else {
                worth(b).total_cmp(&worth(a))
            }
        });
        let Some(&best) = order.first() else {
            // (its log stays, for what of its ids' protocol was there after all)
            return match ids.first() {
                Some(protocol) if !self.spoken => Verdict::Silent(protocol),
                Some(protocol) => Verdict::Like(protocol),
                None => Verdict::Unknown,
            };
        };
        let chosen = &self.readings[best];
        let alike: Vec<usize> = order[1..]
            .iter()
            .copied()
            .filter(|&n| {
                let other = &self.readings[n];
                !by_ids(chosen)
                    && (fit(other) - fit(chosen)).abs() < 0.02
                    && news(other) == news(chosen)
            })
            .collect();
        let same = alike.iter().map(|&n| self.readings[n].protocol).collect();
        Verdict::Known(chosen.protocol, same)
    }

    pub fn log(&self, protocol: &Protocol) -> Option<&Log> {
        let found = self.readings.iter().find(|r| r.protocol.id == protocol.id);
        found.map(|r| &r.log)
    }

    /// What `protocol`'s reader said of a line.
    pub fn told<'a>(&self, line: &'a Line, protocol: &Protocol) -> Option<&'a Told> {
        let n = self
            .readings
            .iter()
            .position(|r| r.protocol.id == protocol.id)?;
        line.told
            .iter()
            .find(|(m, _)| *m == n)
            .map(|(_, told)| told)
    }
}

/// The catalog's models a panel can be, and whether its traffic fits them.
pub struct Models {
    pub found: Vec<&'static PanelModel>,
    /// by what they were told, for the report
    pub by: &'static str,
    /// the pictures are of a size none of them has: that size
    pub other_size: Option<(u32, u32)>,
}

fn sorted((w, h): (u32, u32)) -> (u32, u32) {
    (w.min(h), w.max(h))
}

/// Whether a picture of `size` is one for `model`: its own size, or without the strip behind
/// the bezel, made whole blocks of 16 (the 9.2"'s JPEGs).
fn fits(model: &PanelModel, size: (u32, u32)) -> bool {
    let size = sorted(size);
    // (the ZC-360 is told as one panel of its three screens, each a device of 180 x 640)
    if model.protocol == "usb-jonsbo" && size == (180, 640) {
        return true;
    }
    let own = model.size();
    let hidden: u32 = model.hidden.iter().sum::<i64>() as u32;
    let less = (own.0.saturating_sub(hidden)).div_ceil(16) * 16;
    size == own || (hidden > 8 && size == (less, own.1))
}

/// How far a model is from `size`: by its shape and its pixels.
fn distance(model: &PanelModel, size: (u32, u32)) -> u64 {
    let (own, size) = (model.size(), sorted(size));
    u64::from(own.0.abs_diff(size.0)) + u64::from(own.1.abs_diff(size.1))
}

/// The catalog's models with this device's ids that speak `protocol`.
pub fn of_ids(device: &Device, protocol: &Protocol) -> Vec<&'static PanelModel> {
    let ids = device.descriptors.ids();
    MODELS
        .iter()
        .filter(|m| m.protocol == protocol.id && ids.is_some_and(|ids| m.usb_ids.contains(&ids)))
        .collect()
}

pub fn nearest<'a>(
    models: impl Iterator<Item = &'a PanelModel>,
    size: (u32, u32),
) -> Option<&'a PanelModel> {
    models.min_by_key(|m| distance(m, size))
}

/// Which of the catalog's models speaks `protocol` as this device does.
pub fn models(device: &Device, protocol: &Protocol, log: &Log) -> Models {
    let all: Vec<&PanelModel> = MODELS
        .iter()
        .filter(|m| m.protocol == protocol.id)
        .collect();
    let ids = device.descriptors.ids();
    let of_ids = |m: &&PanelModel| ids.is_some_and(|ids| m.usb_ids.contains(&ids));
    let by_ids: Vec<&PanelModel> = all.iter().copied().filter(of_ids).collect();
    // (the serial number the catalog knows a kind by, or the two letters WeAct's begin with)
    let serial = device.descriptors.serial.as_deref().unwrap_or("");
    let by_serial: Vec<&PanelModel> = by_ids
        .iter()
        .copied()
        .filter(|m| {
            m.serial_numbers.contains(&serial)
                || (m.protocol == "serial-weact"
                    && matches!(
                        (m.id, serial.get(..2)),
                        ("weact-3.5", Some("AB")) | ("weact-0.96", Some("AD"))
                    ))
        })
        .collect();
    // (a JPEG or a video says its own size, whatever the panel says of itself; pixels are of
    // the size the commands say)
    let picture = log.main_picture().filter(|p| !p.part);
    let own = picture.map(|p| (p.width, p.height));
    let size = match picture.map(|p| p.form) {
        Some(Form::Raw(_)) | None => log.size.or(own),
        Some(_) => own,
    };
    // (what it says of itself goes over its ids: a MAJESTY can have the Hongtai family's)
    let said = log
        .model
        .and_then(|id| all.iter().find(|m| m.id == id).copied());
    let (pool, by) = match (&by_ids[..], &by_serial[..]) {
        ([], _) => (all, "its pictures' size"),
        (_, []) => (by_ids, "its USB ids and its pictures' size"),
        _ => (by_serial, "its USB ids and serial number"),
    };
    if let Some(said) = said {
        let other_size = size.filter(|size| !fits(said, *size));
        return Models {
            found: vec![said],
            by: "what the panel and its traffic say",
            other_size,
        };
    }
    let Some(size) = size else {
        return Models {
            found: pool,
            by: "its USB ids",
            other_size: None,
        };
    };
    let fitting: Vec<&PanelModel> = pool.iter().copied().filter(|m| fits(m, size)).collect();
    if fitting.is_empty() {
        return Models {
            found: nearest(pool.into_iter(), size).into_iter().collect(),
            by,
            other_size: Some(size),
        };
    }
    Models {
        found: fitting,
        by,
        other_size: None,
    }
}
