//! The protocols Libre Panel drives, each read back from what goes over the wire: the other
//! way round of rust/devices' drivers (and of the engine's TURZX part), held to them by the
//! tests, which let the drivers speak.

use crate::log::{Known, Log};
use crate::usb::{Kind, Setup};

mod bulk;
mod hid;
mod rev_c;
mod serial;
mod turzx;

/// A transfer of one device as a protocol's reader sees it.
pub struct Event<'a> {
    /// seconds since the capture began
    pub at: f64,
    pub endpoint: u8,
    pub kind: Kind,
    pub setup: Option<Setup>,
    pub data: &'a [u8],
    pub length: usize,
}

impl Event<'_> {
    pub fn is_in(&self) -> bool {
        self.endpoint & 0x80 != 0
    }

    pub fn missing(&self) -> usize {
        self.length.saturating_sub(self.data.len())
    }

    /// The whole transfer is one command: into the log with its length on the wire.
    fn command(&self, log: &mut Log, key: &str, name: &str, known: Known, shown: &[u8]) {
        log.command(self.at, key, name, known, self.length, shown);
        log.explained -= (self.missing() as u64).min(log.explained);
    }

    /// What goes to the panel over an endpoint of its own (no control transfer).
    fn is_out_data(&self) -> bool {
        !self.is_in() && self.kind != Kind::Control
    }

    /// A HID report to the panel: over its endpoint, or as SET_REPORT where it has none.
    fn report(&self) -> bool {
        self.is_out_data()
            || (!self.is_in()
                && self
                    .setup
                    .is_some_and(|s| s.request_type == 0x21 && s.request == 9 && s.value >> 8 == 2))
    }

    /// What comes from the panel over an endpoint of its own.
    fn is_in_data(&self) -> bool {
        self.is_in() && self.kind != Kind::Control && !self.data.is_empty()
    }
}

/// What the report may show of a transfer: its first `upto` bytes, what the rest is, and what it
/// is as a whole, in a few words.
#[derive(Debug, Default)]
pub struct Told {
    pub upto: usize,
    pub rest: &'static str,
    pub note: String,
    /// the bytes of it that are the panel's own (a serial number)
    pub private: Vec<std::ops::Range<usize>>,
}

impl Told {
    fn all(note: impl Into<String>) -> Told {
        Told {
            upto: usize::MAX,
            rest: "",
            note: note.into(),
            private: Vec::new(),
        }
    }

    /// A picture's bytes from `upto` on.
    fn upto(upto: usize, note: impl Into<String>) -> Told {
        Told {
            upto,
            rest: "the picture",
            note: note.into(),
            private: Vec::new(),
        }
    }

    /// The rest is something else than a picture.
    fn rest(mut self, rest: &'static str) -> Told {
        self.rest = rest;
        self
    }

    fn without(mut self, private: std::ops::Range<usize>) -> Told {
        self.private.push(private);
        self
    }
}

/// Reads one protocol.
pub trait Reader {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told;
    /// The capture is over.
    fn end(&mut self, log: &mut Log) {
        log.end();
    }
}

type MakeReader = fn(Option<(u16, u16)>) -> Box<dyn Reader>;

/// A protocol Libre Panel knows.
pub struct Protocol {
    /// as the catalog names it (table.rs's PROTOCOLS), but for the two that are no panel's
    pub id: &'static str,
    /// as the report's first sentence says it ("This speaks ...")
    pub name: &'static str,
    /// ids that speak it, or its like, and are in no model of the catalog
    pub other_ids: &'static [(u16, u16)],
    /// how Libre Panel keeps the picture, for comparison with the pace seen
    pub pace: &'static str,
    /// its reader, for a device of these ids (none where the capture does not say them)
    pub reader: MakeReader,
}

pub static PROTOCOLS: &[Protocol] = &[
    Protocol {
        id: "serial-a",
        name: "the Turing 3.5\" protocol, revision A (serial)",
        other_ids: &[],
        pace: "only the boxes that changed, when they change",
        reader: |_| Box::<serial::RevA>::default(),
    },
    Protocol {
        id: "serial-b",
        name: "the XuanFang 3.5\" protocol, revision B (serial)",
        other_ids: &[],
        pace: "only the boxes that changed, 50 ms after each",
        reader: |_| Box::<serial::RevB>::default(),
    },
    Protocol {
        id: "serial-c",
        name: "the Turing protocol, revision C (serial)",
        other_ids: &[],
        pace: "a whole frame first, then the boxes that changed",
        reader: |_| Box::<rev_c::RevC>::default(),
    },
    Protocol {
        id: "serial-d",
        name: "the Kipye Qiye 3.5\" protocol, revision D (serial)",
        other_ids: &[],
        pace: "only the boxes that changed, when they change",
        reader: |_| Box::<serial::RevD>::default(),
    },
    Protocol {
        id: "serial-weact",
        name: "WeAct Studio's Display FS protocol (serial)",
        other_ids: &[],
        pace: "only the boxes that changed, when they change",
        reader: |_| Box::<serial::WeAct>::default(),
    },
    Protocol {
        id: "usb-turing",
        name: "the TURZX USB protocol (Turing V1.x hardware)",
        other_ids: &[],
        pace: "a video of one picture a block (121), or a still (101, 102) when it changes",
        reader: |_| Box::new(turzx::Packets::new(false)),
    },
    Protocol {
        id: "usb-lianli",
        name: "Lian Li's screen protocol (TURZX packets, JPEG pictures)",
        other_ids: &[],
        pace: "a JPEG (101) when the picture changes",
        reader: |_| Box::new(turzx::Packets::new(true)),
    },
    Protocol {
        id: "usb-jonsbo",
        name: "the JONSBO ZC-360 fan screens' protocol",
        other_ids: &[],
        pace: "a frame when a screen's part of the picture changed",
        reader: |_| Box::<turzx::Zc360>::default(),
    },
    Protocol {
        id: "serial-jonsbo",
        name: "the JONSBO DS916's protocol (serial, whole JPEG pictures)",
        other_ids: &[],
        pace: "the last picture again every half second while nothing changes",
        reader: |_| Box::<serial::Ds916>::default(),
    },
    Protocol {
        id: "serial-hongtai",
        name: "the Hongtai / Jungle Leopard protocol (serial, JPEG pictures)",
        other_ids: &[],
        pace: "11 every second while no picture goes",
        reader: |ids| Box::new(serial::Hongtai::new(ids)),
    },
    Protocol {
        id: "usb-ms9132",
        name: "the MacroSilicon MS9132's protocol (a USB display chip)",
        other_ids: &[],
        pace: "the last frame again after a second without one",
        reader: |_| Box::<bulk::Ms9132>::default(),
    },
    Protocol {
        id: "usb-thermalright",
        name: "the Thermalright Trofeo Vision's protocol",
        other_ids: &[(0x0416, 0x5409), (0x0416, 0x5406), (0x87AD, 0x70DB)],
        pace: "the last picture again every half second (bulk) or second (HID)",
        reader: |_| Box::<hid::Trofeo>::default(),
    },
    Protocol {
        id: "usb-beada",
        name: "BeadaPanel's protocol (Panel-Link and Status-Link)",
        other_ids: &[],
        pace: "the last picture again after a second without one",
        reader: |_| Box::<bulk::Beada>::default(),
    },
    Protocol {
        id: "usb-nzxt",
        name: "the NZXT Kraken LCD's protocol",
        other_ids: &[(0x1E71, 0x300C)],
        pace: "a picture into one of two buckets, when it changes",
        reader: |_| Box::<hid::Kraken>::default(),
    },
    Protocol {
        id: "usb-thermaltake",
        name: "Thermaltake's LCD protocol (HID, JPEG pictures)",
        other_ids: &[(0x26CE, 0x0A10)],
        pace: "the last picture again after a second without one",
        reader: |_| Box::new(hid::Posted::new(false)),
    },
    Protocol {
        id: "usb-aigo",
        name: "AIGO's case screens' protocol (HID, JPEG pictures)",
        other_ids: &[(0x1D6B, 0x0172)],
        pace: "a picture when it changes, STATE all every 5 seconds",
        reader: |_| Box::new(hid::Posted::new(true)),
    },
    Protocol {
        id: "usb-valkyrie",
        name: "Valkyrie's cooler screens' protocol (BGR565 pictures)",
        other_ids: &[(0x374A, 0xA021)],
        pace: "a heartbeat (000F) every second while no picture goes",
        reader: |_| Box::<bulk::Valkyrie>::default(),
    },
    Protocol {
        id: "usb-udisp",
        name: "udisp (the USB display protocol of Waveshare's image and ESP32 displays)",
        other_ids: &[],
        pace: "every frame, the last one again after a second without one",
        reader: |_| Box::<bulk::Udisp>::default(),
    },
    Protocol {
        id: "waveshare-values",
        name: "the protocol of Waveshare's USB monitors with their own themes (values, no pictures)",
        other_ids: &[(0x1D6B, 0x0104), (0x1234, 0x5678)],
        pace: "the values every second",
        reader: |_| Box::<serial::Waveshare>::default(),
    },
    Protocol {
        id: "lianli-ring",
        name: "the protocol of the light ring round Lian Li's Universal Screen 8.8\" (its 60 LEDs, not the screen)",
        other_ids: &[(0x0416, 0x8050)],
        pace: "a frame when the light changes",
        reader: |_| Box::<bulk::Ring>::default(),
    },
];

/// The protocols a device of these ids speaks, as far as its ids say.
pub fn by_ids(ids: (u16, u16)) -> Vec<&'static Protocol> {
    let named = |p: &&Protocol| {
        p.other_ids.contains(&ids)
            || crate::models::MODELS
                .iter()
                .any(|m| m.protocol == p.id && m.usb_ids.contains(&ids))
    };
    PROTOCOLS.iter().filter(named).collect()
}

/// What is left of a picture (or of something else that is passed over) that goes on over
/// several transfers.
#[derive(Default)]
struct Rest(usize);

impl Rest {
    /// What of the transfer's data belongs to it goes to the log's open picture; the picture
    /// ends with the last of it. What is left of the transfer after it.
    fn fill<'a>(&mut self, data: &'a [u8], missing: &mut usize, log: &mut Log) -> &'a [u8] {
        if self.0 == 0 {
            return data;
        }
        let here = self.0.min(data.len());
        let mut gone = 0;
        if here == data.len() {
            gone = (*missing).min(self.0 - here);
            *missing -= gone;
        }
        log.bytes(&data[..here], gone);
        self.0 -= here + gone;
        if self.0 == 0 {
            log.end();
        }
        &data[here..]
    }
}

fn u16le(data: &[u8], at: usize) -> usize {
    match data.get(at..at + 2) {
        Some(two) => usize::from(u16::from_le_bytes([two[0], two[1]])),
        None => 0,
    }
}

fn u16be(data: &[u8], at: usize) -> usize {
    match data.get(at..at + 2) {
        Some(two) => usize::from(u16::from_be_bytes([two[0], two[1]])),
        None => 0,
    }
}

fn u32le(data: &[u8], at: usize) -> usize {
    match data.get(at..at + 4) {
        Some(four) => u32::from_le_bytes([four[0], four[1], four[2], four[3]]) as usize,
        None => 0,
    }
}

fn u32be(data: &[u8], at: usize) -> usize {
    match data.get(at..at + 4) {
        Some(four) => u32::from_be_bytes([four[0], four[1], four[2], four[3]]) as usize,
        None => 0,
    }
}

/// The bytes as text, up to the first that is none.
fn said(data: &[u8]) -> String {
    data.iter()
        .take_while(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|b| char::from(*b))
        .collect()
}

/// A JPEG without a length before it: where it ends is found in it.
#[derive(Default)]
struct Bare {
    begins: Option<usize>,
    looked: usize,
}

impl Bare {
    /// How much of `data`, the picture as far as it came, is the picture; None while its end
    /// is not there.
    fn ended(&mut self, data: &[u8]) -> Option<usize> {
        if self.begins.is_none() {
            self.begins = crate::picture::jpeg(data).map(|said| said.begins);
            self.looked = self.begins?;
        }
        let end = crate::picture::jpeg_end(data, self.looked);
        self.looked = data.len().saturating_sub(1).max(self.looked);
        end
    }
}
