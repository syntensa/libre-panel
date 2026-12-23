//! The first reading: which devices are in the capture, what each is, and which could be a
//! panel. It keeps what a device says of itself and how much went where, never a byte of its
//! data: a keyboard's keys are not looked at, let alone kept.

use std::collections::HashMap;

use crate::descriptors::Descriptors;
use crate::port::Port;
use crate::proto::{self, Protocol};
use crate::usb::{Kind, Place, Transfer};

/// How much went over one endpoint.
#[derive(Clone, Debug)]
pub struct Traffic {
    pub endpoint: u8,
    pub kind: Kind,
    pub count: u64,
    pub bytes: u64,
    pub most: usize,
    /// the lengths that came, each with how often (the first few kinds)
    pub lengths: Vec<(usize, u64)>,
}

/// What a device that is no panel is, as far as it can be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Other {
    Keyboard,
    Mouse,
    Input,
    Storage,
    Audio,
    Camera,
    Network,
    Hub,
    Bluetooth,
    Printer,
    CardReader,
    Phone,
    Display,
    /// it only sends
    Sends,
    /// much data both ways
    Both,
    /// hardly any data to it
    Quiet,
}

impl Other {
    /// The word a page has its own name for.
    pub fn code(self) -> &'static str {
        match self {
            Other::Keyboard => "keyboard",
            Other::Mouse => "mouse",
            Other::Input => "input",
            Other::Storage => "storage",
            Other::Audio => "audio",
            Other::Camera => "camera",
            Other::Network => "network",
            Other::Hub => "hub",
            Other::Bluetooth => "bluetooth",
            Other::Printer => "printer",
            Other::CardReader => "card-reader",
            Other::Phone => "phone",
            Other::Display => "display",
            Other::Sends => "sends",
            Other::Both => "both",
            Other::Quiet => "quiet",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Other::Keyboard => "a keyboard",
            Other::Mouse => "a mouse or another pointer",
            Other::Input => "a keyboard, mouse or controller",
            Other::Storage => "a storage device",
            Other::Audio => "an audio device",
            Other::Camera => "a camera or video device",
            Other::Network => "a network adapter",
            Other::Hub => "a hub",
            Other::Bluetooth => "a Bluetooth adapter",
            Other::Printer => "a printer",
            Other::CardReader => "a card reader",
            Other::Phone => "a phone or camera with files",
            Other::Display => "a display adapter (it carries the desktop's picture)",
            Other::Sends => "a device that only sends",
            Other::Both => "a device with much data both ways (a network adapter or the like)",
            Other::Quiet => "a device that got hardly any data",
        }
    }
}

/// What the traffic shows a device to be, where it does not say what it is.
#[derive(Clone, Copy, Debug, Default)]
struct Signs {
    storage: bool,
    bluetooth: bool,
    phone: bool,
    printer: bool,
}

/// A device of the capture.
#[derive(Default)]
pub struct Device {
    pub descriptors: Descriptors,
    pub traffic: Vec<Traffic>,
    /// how a serial port on it was set
    pub port: Port,
    signs: Signs,
}

/// Vendor-specific adapters whose traffic must not be taken for a panel's: (vendor, products
/// from, to, what it is). (Their class says nothing; the many others are told by data going
/// both ways.)
const ADAPTERS: [(u16, u16, u16, Other); 8] = [
    (0x17E9, 0x0000, 0xFFFF, Other::Display),   // DisplayLink
    (0x0BDA, 0x8000, 0xBFFF, Other::Network),   // Realtek
    (0x0B95, 0x0000, 0xFFFF, Other::Network),   // ASIX
    (0x148F, 0x0000, 0xFFFF, Other::Network),   // Ralink
    (0x0E8D, 0x7000, 0x7FFF, Other::Network),   // MediaTek
    (0x0CF3, 0x0000, 0xFFFF, Other::Network),   // Atheros
    (0x0A5C, 0x0000, 0xFFFF, Other::Bluetooth), // Broadcom
    (0x8087, 0x0000, 0xFFFF, Other::Bluetooth), // Intel
];

/// The vendors of Linux' own gadgets and of placeholders: their ids alone name nothing.
const ANYONE: [u16; 3] = [0x1D6B, 0x0525, 0x1234];

/// What a panel gets at least: one whose protocol is known (changed boxes alone may be so
/// little), and one of a protocol nobody knows.
const LEAST: u64 = 2 * 1024;
pub const LEAST_UNKNOWN: u64 = 8 * 1024;

impl Device {
    fn count(&mut self, transfer: &Transfer) {
        let (endpoint, kind) = (transfer.endpoint, transfer.kind);
        let known = self
            .traffic
            .iter()
            .position(|t| t.endpoint == endpoint && t.kind == kind);
        let n = known.unwrap_or_else(|| {
            self.traffic.push(Traffic {
                endpoint,
                kind,
                count: 0,
                bytes: 0,
                most: 0,
                lengths: Vec::new(),
            });
            self.traffic.len() - 1
        });
        let traffic = &mut self.traffic[n];
        traffic.count += 1;
        traffic.bytes += transfer.length as u64;
        traffic.most = traffic.most.max(transfer.length);
        let length = transfer.length;
        if let Some(known) = traffic.lengths.iter_mut().find(|(l, _)| *l == length) {
            known.1 += 1;
        } else if traffic.lengths.len() < 24 {
            traffic.lengths.push((length, 1));
        }
    }

    /// What its traffic shows it to be, by marks that are no panel's.
    fn look(&mut self, transfer: &Transfer) {
        let data = transfer.data;
        self.port.take(transfer);
        if let Some(setup) = transfer.setup {
            match (setup.request_type, setup.request) {
                // (a Bluetooth adapter's commands go to it so)
                (0x20, 0) if transfer.length >= 3 => self.signs.bluetooth = true,
                _ => {}
            }
            return;
        }
        let four = |at: usize| -> Option<usize> {
            Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
        };
        if transfer.kind != Kind::Bulk {
            return;
        }
        if transfer.is_in() {
            // (a status of SCSI over USB, and of its newer form)
            let uas = transfer.length == 16 && data.first() == Some(&3) && data.get(1) == Some(&0);
            self.signs.storage |= (data.starts_with(b"USBS") && transfer.length == 13) || uas;
            return;
        }
        self.signs.storage |= data.starts_with(b"USBC") && transfer.length == 31;
        self.signs.phone |= [&b"CNXN"[..], b"OPEN", b"WRTE", b"AUTH"]
            .iter()
            .any(|word| data.starts_with(word) && transfer.length == 24)
            || (four(0) == Some(transfer.length)
                && (12..=32).contains(&transfer.length)
                && data.get(4..6) == Some(&[1, 0])
                && data.get(7).is_some_and(|b| *b == 0x10 || *b == 0x90));
        self.signs.printer |= [&b"%PDF-"[..], b"%!PS", b"\x1b%-12345X", b"@PJL"]
            .iter()
            .any(|word| data.starts_with(word));
    }

    fn sum(&self, wanted: impl Fn(&Traffic) -> bool) -> u64 {
        self.traffic
            .iter()
            .filter(|t| wanted(t))
            .map(|t| t.bytes)
            .sum()
    }

    /// The bytes that went to it, but for what sets it up.
    pub fn sent(&self) -> u64 {
        self.sum(|t| t.endpoint & 0x80 == 0)
    }

    pub fn received(&self) -> u64 {
        self.sum(|t| t.endpoint & 0x80 != 0 && t.kind != Kind::Control)
    }

    /// The protocols its ids name.
    pub fn by_ids(&self) -> Vec<&'static Protocol> {
        self.descriptors
            .ids()
            .map(proto::by_ids)
            .unwrap_or_default()
    }

    /// What it is where it is no panel; None where it could be one.
    pub fn other(&self) -> Option<Other> {
        let ids = self.descriptors.ids();
        let named = !self.by_ids().is_empty();
        if named && ids.is_some_and(|(vendor, _)| !ANYONE.contains(&vendor)) {
            return None;
        }
        let device = self.descriptors.device.as_ref().map(|d| d.class);
        let classes: Vec<(u8, u8, u8)> = self
            .descriptors
            .interfaces
            .iter()
            .map(|i| i.class)
            .chain(device)
            .collect();
        let has = |class: u8| classes.iter().any(|c| c.0 == class);
        let hid = |protocol: u8| classes.iter().any(|c| c.0 == 3 && c.2 == protocol);
        let usages = &self.descriptors.usages;
        if hid(1) || usages.iter().any(|(_, u)| u.keys) {
            return Some(Other::Keyboard);
        }
        if hid(2) || usages.iter().any(|(_, u)| u.pointer) {
            return Some(Other::Mouse);
        }
        // (what Windows and Linux call a network adapter among these classes)
        let network = classes.iter().any(|c| {
            matches!(
                c,
                (2, 6 | 0x0C | 0x0D | 0x0E, _) | (0xE0, 1, 3) | (0xEF, 4, _)
            )
        });
        for (is, what) in [
            (has(9), Other::Hub),
            (has(8) || self.signs.storage, Other::Storage),
            (network, Other::Network),
            (has(7) || self.signs.printer, Other::Printer),
            (has(0x0E), Other::Camera),
            (has(0x0B), Other::CardReader),
            (has(0xE0) || self.signs.bluetooth, Other::Bluetooth),
            (has(6) || self.signs.phone, Other::Phone),
        ] {
            if is {
                return Some(what);
            }
        }
        if let Some((vendor, product)) = ids {
            let adapter = ADAPTERS
                .iter()
                .find(|(v, from, to, _)| *v == vendor && (*from..=*to).contains(&product));
            if let Some((.., what)) = adapter {
                return Some(*what);
            }
        }
        let flows = self.traffic.iter().any(|t| t.kind == Kind::Isochronous);
        let sent = self.sum(|t| t.endpoint & 0x80 == 0 && t.kind != Kind::Isochronous);
        if (has(1) || flows) && sent < 64 * 1024 {
            return Some(if has(1) { Other::Audio } else { Other::Camera });
        }
        if named && sent > 0 {
            return None;
        }
        let received = self.received();
        if sent < LEAST {
            let only = self.traffic.iter().all(|t| {
                t.kind != Kind::Bulk && (t.kind != Kind::Interrupt || t.endpoint & 0x80 != 0)
            });
            return Some(match (received > 0 && sent < 256, only) {
                (true, true) => Other::Input,
                (true, false) => Other::Sends,
                _ => Other::Quiet,
            });
        }
        if received > 256 * 1024 && received > sent / 4 {
            return Some(Other::Both);
        }
        None
    }

    /// Whether what comes in over `endpoint` may be keys, by what the device says of itself; a
    /// device that says nothing (its descriptors are not in the capture) may be anything whose
    /// reports are as short as a keyboard's.
    pub fn may_be_keys(&self, endpoint: u8, kind: Kind, length: usize) -> bool {
        if endpoint & 0x80 == 0 || kind != Kind::Interrupt {
            return false;
        }
        let descriptors = &self.descriptors;
        match descriptors.interface_of(endpoint) {
            Some(interface) => {
                let input = descriptors
                    .interfaces
                    .iter()
                    .any(|i| descriptors.sends_input(i.number));
                let said = descriptors
                    .usages
                    .iter()
                    .any(|(n, _)| *n == interface.number);
                descriptors.sends_input(interface.number)
                    || (input && interface.class.0 == 3 && !said)
            }
            None => length <= 64,
        }
    }
}

/// The devices, as the transfers name them: the same place again is another device where
/// another was plugged in there. The two readings must agree on them, so both go through this.
#[derive(Default)]
pub struct Devices {
    now: HashMap<Place, usize>,
    pub all: Vec<Device>,
}

/// Devices at most (a file of nonsense names one with every packet).
const MOST: usize = 512;

impl Devices {
    /// The device a transfer belongs to; None for what is not one's (an address being given).
    /// `learn`: the first reading, which counts and reads the descriptors.
    pub fn of(&mut self, transfer: &Transfer, learn: bool) -> Option<usize> {
        let place = transfer.place;
        if place.address == 0 {
            // SET_ADDRESS: whoever had that address is gone
            if let Some(setup) = transfer
                .setup
                .filter(|s| (s.request_type, s.request) == (0, 5))
            {
                let address = setup.value;
                self.now.remove(&Place { address, ..place });
            }
            return None;
        }
        // (it says it is another than the one that was there)
        let mut said = Descriptors::default();
        if transfer.length == 18 && said.take(transfer) {
            let old = self.now.get(&place).and_then(|&n| self.all.get(n));
            let ids = old.and_then(|old| old.descriptors.ids());
            if ids.is_some() && said.ids().is_some() && ids != said.ids() {
                self.now.remove(&place);
            }
        }
        let n = match self.now.get(&place) {
            Some(&n) => n,
            None => {
                if self.all.len() >= MOST {
                    return None;
                }
                self.all.push(Device::default());
                self.now.insert(place, self.all.len() - 1);
                self.all.len() - 1
            }
        };
        let device = &mut self.all[n];
        if learn {
            if !device.descriptors.take(transfer) {
                device.look(transfer);
            }
            device.count(transfer);
        } else if device.descriptors.device.is_none() && transfer.length == 18 {
            device.descriptors.take(transfer);
        }
        Some(n)
    }
}
