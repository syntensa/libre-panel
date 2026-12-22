//! USB's transfers, of the packets that USBPcap (Windows) and usbmon (Linux) write: a transfer
//! is there twice, as it was asked for and as it was done, and only one of the two has its data
//! (what goes out as it is asked for, what comes in as it is done). Control transfers are put
//! together with their setup.

use std::collections::HashMap;

use crate::file::{Packet, USBMON, USBMON_MMAPPED, USBPCAP};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Isochronous,
    Interrupt,
    Control,
    Bulk,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Isochronous => "isochronous",
            Kind::Interrupt => "interrupt",
            Kind::Control => "control",
            Kind::Bulk => "bulk",
        }
    }
}

/// A control transfer's setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    fn of(data: &[u8]) -> Option<Setup> {
        let d: &[u8; 8] = data.get(..8)?.try_into().ok()?;
        Some(Setup {
            request_type: d[0],
            request: d[1],
            value: u16::from_le_bytes([d[2], d[3]]),
            index: u16::from_le_bytes([d[4], d[5]]),
            length: u16::from_le_bytes([d[6], d[7]]),
        })
    }

    /// Whether its data comes from the device.
    pub fn is_in(&self) -> bool {
        self.request_type & 0x80 != 0
    }

    /// Whether it asks the device for a descriptor (GET_DESCRIPTOR).
    pub fn asks_descriptor(&self) -> bool {
        matches!(self.request_type, 0x80 | 0x81) && self.request == 6
    }

    /// Whether it is one of USB's own requests (not a class's or a maker's).
    pub fn is_standard(&self) -> bool {
        self.request_type & 0x60 == 0
    }
}

/// Where a device was: the file's interface, the bus and its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    pub interface: u32,
    pub bus: u16,
    pub address: u16,
}

/// One transfer, with its data as far as the capture kept it.
pub struct Transfer<'a> {
    pub place: Place,
    /// nanoseconds, as the file counts them
    pub at: i64,
    /// its endpoint, 0x80 on it for one that comes in
    pub endpoint: u8,
    pub kind: Kind,
    pub setup: Option<Setup>,
    pub data: &'a [u8],
    /// how long it was (the capture may have kept less of it)
    pub length: usize,
}

impl Transfer<'_> {
    pub fn is_in(&self) -> bool {
        self.endpoint & 0x80 != 0
    }
}

/// Control transfers asked for and not done yet, at most (a capture that lost their ends).
const MOST_OPEN: usize = 4096;

/// Puts the transfers together.
#[derive(Default)]
pub struct Bus {
    open: HashMap<(u32, u64), Setup>,
    /// transfers that ended in an error (not those called off)
    pub failed: u64,
}

struct Ends<'a> {
    data: &'a [u8],
    big: bool,
}

impl Ends<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        let mut bytes: [u8; N] = self.data.get(at..at + N)?.try_into().ok()?;
        if self.big {
            bytes.reverse();
        }
        Some(bytes)
    }
    fn u16(&self, at: usize) -> Option<u16> {
        self.bytes(at).map(u16::from_le_bytes)
    }
    fn u32(&self, at: usize) -> Option<u32> {
        self.bytes(at).map(u32::from_le_bytes)
    }
    fn u64(&self, at: usize) -> Option<u64> {
        self.bytes(at).map(u64::from_le_bytes)
    }
}

impl Bus {
    pub fn packet(&mut self, packet: &Packet, take: &mut dyn FnMut(Transfer)) {
        match packet.link {
            USBPCAP => self.usbpcap(packet, take),
            USBMON => self.usbmon(packet, 48, take),
            USBMON_MMAPPED => self.usbmon(packet, 64, take),
            _ => None,
        };
    }

    /// USBPcap's: a header of 27 bytes or more (little endian always) and the data.
    fn usbpcap(&mut self, packet: &Packet, take: &mut dyn FnMut(Transfer)) -> Option<()> {
        let head = Ends {
            data: packet.data,
            big: false,
        };
        let header = usize::from(head.u16(0)?);
        if header < 27 {
            return None;
        }
        let id = head.u64(2)?;
        let status = head.u32(10)?;
        let done = head.data.get(16)? & 1 != 0;
        let place = Place {
            interface: packet.interface,
            bus: head.u16(17)?,
            address: head.u16(19)?,
        };
        let endpoint = *head.data.get(21)?;
        let kind = match head.data.get(22)? {
            0 => Kind::Isochronous,
            1 => Kind::Interrupt,
            2 => Kind::Control,
            3 => Kind::Bulk,
            _ => return None, // (what Windows asks its own drivers)
        };
        let length = head.u32(23)? as usize;
        let data = packet.data.get(header..).unwrap_or(&[]);
        let data = &data[..data.len().min(length)];
        // (0xC001....: called off, as a read that waited in vain is)
        if done && status >> 30 == 3 && status >> 16 != 0xC001 {
            self.failed += 1;
        }
        let mut give = |endpoint: u8, setup: Option<Setup>, data: &[u8], length: usize| {
            take(Transfer {
                place,
                at: packet.at,
                endpoint,
                kind,
                setup,
                data,
                length,
            });
        };
        if kind != Kind::Control {
            // (what goes out has its data as it is asked for, what comes in as it is done; an
            // empty one that goes out counts: it ends a transfer)
            if (endpoint & 0x80 != 0) == done && (length > 0 || !done) {
                give(endpoint, None, data, length);
            }
            return Some(());
        }
        let key = (packet.interface, id);
        let stage = if header >= 28 {
            *head.data.get(27)?
        } else {
            0xFF
        };
        if stage == 0 || (stage == 0xFF && !done) {
            // its setup, and with newer versions the data that goes out behind it
            let setup = Setup::of(data)?;
            if setup.is_in() || (setup.length > 0 && length <= 8) {
                if self.open.len() >= MOST_OPEN {
                    self.open.clear();
                }
                self.open.insert(key, setup);
            } else {
                give(0, Some(setup), &data[8..], length - 8);
            }
            return Some(());
        }
        // its data, its end (stage 1: data; 2: status; 3: complete)
        let setup = *self.open.get(&key)?;
        if length > 0 || stage != 1 {
            self.open.remove(&key);
        }
        if setup.is_in() || length > 0 || stage != 1 {
            give(
                if setup.is_in() { 0x80 } else { 0 },
                Some(setup),
                data,
                length,
            );
        }
        Some(())
    }

    /// usbmon's: a header of 48 or 64 bytes, in the PC's own byte order, and the data.
    fn usbmon(
        &mut self,
        packet: &Packet,
        header: usize,
        take: &mut dyn FnMut(Transfer),
    ) -> Option<()> {
        let head = Ends {
            data: packet.data,
            big: packet.big,
        };
        let id = head.u64(0)?;
        let submitted = match head.data.get(8)? {
            b'S' => true,
            b'C' => false,
            b'E' => {
                self.failed += 1;
                return None;
            }
            _ => return None,
        };
        let kind = match head.data.get(9)? {
            0 => Kind::Isochronous,
            1 => Kind::Interrupt,
            2 => Kind::Control,
            3 => Kind::Bulk,
            _ => return None,
        };
        let endpoint = *head.data.get(10)?;
        let place = Place {
            interface: packet.interface,
            bus: head.u16(12)?,
            address: u16::from(*head.data.get(11)?),
        };
        let has_setup = *head.data.get(14)? == 0;
        let status = head.u32(28)? as i32;
        let length = head.u32(32)? as usize;
        let data = packet.data.get(header..).unwrap_or(&[]);
        let data = &data[..data.len().min(length)];
        // (-115 is "under way"; -2, -104 and -110 a transfer called off or that waited in vain)
        if !submitted && status < 0 && !matches!(status, -2 | -104 | -110 | -115 | -121) {
            self.failed += 1;
        }
        let mut give = |endpoint: u8, setup: Option<Setup>, data: &[u8], length: usize| {
            take(Transfer {
                place,
                at: packet.at,
                endpoint,
                kind,
                setup,
                data,
                length,
            });
        };
        if kind != Kind::Control {
            let comes_in = endpoint & 0x80 != 0;
            if comes_in != submitted && (length > 0 || !comes_in) {
                give(endpoint, None, data, length);
            }
            return Some(());
        }
        let key = (packet.interface, id);
        if submitted {
            let setup = has_setup
                .then(|| Setup::of(head.data.get(40..48)?))
                .flatten()?;
            if setup.is_in() {
                if self.open.len() >= MOST_OPEN {
                    self.open.clear();
                }
                self.open.insert(key, setup);
            } else {
                give(0, Some(setup), data, length);
            }
        } else if let Some(setup) = self.open.remove(&key) {
            give(0x80, Some(setup), data, length);
        }
        Some(())
    }
}
