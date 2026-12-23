//! lp-usbtrace: a capture of USB traffic read (Wireshark's, with USBPcap on Windows or usbmon
//! on Linux), to tell which of the protocols Libre Panel drives a panel speaks, how it differs
//! from it, or what a developer needs to know of one nobody drives yet.
//!
//! A person with a panel that is not supported captures its maker's program talking to it, and
//! drops the file on the website's page, or gives it to `libre-panel usb-capture`. What comes
//! out is a short text for an issue. It never holds what is private: of a keyboard, a storage
//! stick or a network adapter on the same bus it says only that they are there, and of the
//! panel itself neither its serial number nor its pictures.
//!
//! The file is read twice, piece by piece: the first time only to see which devices there are
//! (survey.rs), the second time for those that could be panels (detail.rs). So it is never in
//! memory whole, and what is no panel's is never looked at.
#![forbid(unsafe_code)]

mod des;
mod descriptors;
mod detail;
mod file;
mod log;
mod models;
mod picture;
mod port;
mod proto;
mod report;
mod shown;
mod survey;
mod unknown;
mod usb;

use std::io::{self, Read, Seek, SeekFrom};

pub use file::Refusal;
pub use picture::{Form, Picture};
pub use report::{Found, Outcome, Panel};
pub use survey::Other;

use detail::Detail;
use file::Reader;
use survey::Devices;
use usb::Bus;

/// Panels told in full at most, and among them those of a protocol nobody knows.
const PANELS: usize = 4;
const STRANGERS: usize = 2;

/// A capture being read: feed it the file's pieces in order, once, then `again`, then once
/// more, then `finish`.
#[derive(Default)]
pub struct Trace {
    reader: Reader,
    bus: Bus,
    devices: Devices,
    /// nanoseconds: the first packet's time, and the last's
    first: Option<i64>,
    last: i64,
    second: Option<Second>,
}

/// The second reading.
struct Second {
    surveyed: Devices,
    seen: Seen,
    /// by the device's number
    details: Vec<Option<Detail>>,
}

/// What the first reading found of the file as a whole.
struct Seen {
    packets: u64,
    bytes: u64,
    seconds: f64,
    failed: u64,
    cut_off: bool,
}

impl Trace {
    pub fn new() -> Trace {
        Trace::default()
    }

    /// The file's next piece.
    pub fn feed(&mut self, piece: &[u8]) {
        let Trace {
            reader,
            bus,
            devices,
            first,
            last,
            second,
        } = self;
        reader.feed(piece, &mut |packet| {
            let start = *first.get_or_insert(packet.at);
            *last = (*last).max(packet.at);
            bus.packet(&packet, &mut |transfer| {
                let learn = second.is_none();
                let Some(n) = devices.of(&transfer, learn) else {
                    return;
                };
                let Some(second) = second.as_mut() else {
                    return;
                };
                let device = second.surveyed.all.get(n);
                let detail = second.details.get_mut(n).and_then(Option::as_mut);
                if let (Some(device), Some(detail)) = (device, detail) {
                    let at = transfer.at.saturating_sub(start) as f64 / 1e9;
                    detail.take(at.max(0.0), &transfer, device);
                }
            });
        });
    }

    /// The first reading is over: why the file is of no use, or how many panels there may be
    /// (none: no second reading is needed, `finish` says what there is).
    pub fn again(&mut self) -> Result<usize, Refusal> {
        self.reader.finish()?;
        let done = std::mem::take(self);
        let mut wanted: Vec<usize> = (0..done.devices.all.len())
            .filter(|&n| done.devices.all[n].other().is_none())
            .collect();
        // those its ids name first, then those that got the most
        wanted.sort_by_key(|&n| {
            let device = &done.devices.all[n];
            (device.by_ids().is_empty(), u64::MAX - device.sent())
        });
        let mut strangers = 0;
        wanted.retain(|&n| {
            let stranger = done.devices.all[n].by_ids().is_empty();
            strangers += usize::from(stranger);
            !stranger || strangers <= STRANGERS
        });
        // (a few more than are told, as the ZC-360's three screens are told as one)
        wanted.truncate(PANELS * 2);
        let details = (0..done.devices.all.len())
            .map(|n| {
                wanted
                    .contains(&n)
                    .then(|| Detail::new(&done.devices.all[n]))
            })
            .collect();
        let seconds = done.last.saturating_sub(done.first.unwrap_or(0)) as f64 / 1e9;
        self.second = Some(Second {
            seen: Seen {
                packets: done.reader.packets(),
                bytes: done.reader.bytes(),
                seconds: seconds.max(0.0),
                failed: done.bus.failed,
                cut_off: done.reader.cut_off(),
            },
            surveyed: done.devices,
            details,
        });
        Ok(wanted.len())
    }

    /// The second reading is over: what was found. (Without `again` before it: nothing.)
    pub fn finish(self) -> Outcome {
        match self.second {
            Some(second) => report::outcome(&second.surveyed.all, second.details, &second.seen),
            None => Outcome::default(),
        }
    }
}

/// How much of a file is read at once.
const PIECE: usize = 1 << 20;

/// A whole file read, from its beginning.
pub fn read(file: &mut (impl Read + Seek)) -> io::Result<Result<Outcome, Refusal>> {
    let mut trace = Trace::new();
    let mut piece = vec![0; PIECE];
    for reading in 0..2 {
        file.seek(SeekFrom::Start(0))?;
        loop {
            let n = match file.read(&mut piece) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            if n == 0 {
                break;
            }
            trace.feed(&piece[..n]);
        }
        if reading == 0 {
            match trace.again() {
                Ok(0) => break,
                Ok(_) => {}
                Err(refusal) => return Ok(Err(refusal)),
            }
        }
    }
    Ok(Ok(trace.finish()))
}
