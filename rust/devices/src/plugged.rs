//! What is plugged in on USB, told well enough to see what kind of panel an unknown one is: the
//! block of `libre-panel devices --report`, for an issue about a panel Libre Panel does not know.
//!
//! It only reads what the system noted when a device was plugged in. Nothing goes to a device: no
//! command, no report, no transfer; no serial port is opened. On Linux that is a folder of files
//! the kernel answers from its memory (/sys/bus/usb/devices: [`from_sysfs`]); on Windows the
//! records of its device manager (plugged_windows.rs), put together here ([`from_windows`]).
//!
//! What a device says of itself is not trusted: its texts are cut and cleaned, its descriptors
//! read with an end to everything, and a serial number is shown whole only where the catalogue
//! has it (one that is the same on every panel of a model).

use std::collections::BTreeMap;
use std::path::Path;

use crate::models::{models_for_usb, PanelModel, MODELS};
use crate::ports::GADGET_IDS;

// How much is looked at and told, so that no odd device makes the report endless: far more than a
// panel has. What is over is counted, not listed.
const MAX_LOOKED: usize = 512;
const MAX_LISTED: usize = 32;
const MAX_INTERFACES: usize = 16;
const MAX_ENDPOINTS: usize = 16;
const MAX_REPORTS: usize = 12;
const MAX_COLLECTIONS: usize = 8;
const MAX_PORTS: usize = 4;
/// characters of a name a device gives itself
const MAX_NAME: usize = 60;
/// (the kernel keeps a device's descriptors up to 64 KiB, a HID report descriptor up to 4 KiB)
const MAX_DESCRIPTORS: usize = 65536;
const MAX_HID: usize = 4096;
/// from this many characters on a serial number is looked for in the names too (a shorter one
/// says nothing of one device alone, and "7" is in many a name)
const SERIAL_IN_NAMES: usize = 4;

/// One endpoint of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub address: u8,
    /// bmAttributes: 0 control, 1 isochronous, 2 bulk, 3 interrupt
    pub kind: u8,
    pub size: u16,
}

impl Endpoint {
    fn read(address: u8, attributes: u8, size: u16) -> Endpoint {
        Endpoint {
            address,
            kind: attributes & 3,
            size: size & 0x7FF, // (above it: how many in a microframe)
        }
    }

    /// Whether pictures could go out through it.
    fn takes(self) -> bool {
        self.address & 0x80 == 0 && matches!(self.kind, 2 | 3)
    }

    fn text(self) -> String {
        let kind = ["control", "isochronous", "bulk", "interrupt"][usize::from(self.kind & 3)];
        let way = if self.address & 0x80 == 0 { "out" } else { "in" };
        format!("0x{:02x} {kind} {way} {} bytes", self.address, self.size)
    }
}

/// A report of a HID interface: what kind, its id where it has one, its size without the id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HidReport {
    /// 0 input, 1 output, 2 feature
    pub kind: u8,
    pub id: Option<u8>,
    pub bytes: u32,
}

/// What a HID interface's report descriptor says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hid {
    /// usage page and usage of each top-level collection
    pub collections: Vec<(u16, u16)>,
    pub reports: Vec<HidReport>,
    /// Windows has the longest report of each kind, not each report
    pub longest: bool,
}

/// One interface of a device, in one of its settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub setting: u8,
    /// class, subclass, protocol
    pub class: [u8; 3],
    pub name: String,
    /// the driver the system bound to it; "" for none
    pub driver: String,
    pub endpoints: Vec<Endpoint>,
    pub hid: Option<Hid>,
    /// serial ports: "/dev/ttyACM0", "COM5"
    pub ports: Vec<String>,
    /// what the system made of it, where its class alone does not say
    pub made: Option<Kind>,
}

/// One USB device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub vid: u16,
    pub pid: u16,
    pub revision: Option<u16>,
    /// class, subclass, protocol of the device itself (0: its interfaces say)
    pub class: [u8; 3],
    pub speed: String,
    /// as it says them itself; None for a maker the system did not keep (Windows)
    pub maker: Option<String>,
    pub product: String,
    pub serial: Option<String>,
    pub interfaces: Vec<Interface>,
    /// whether each interface has its endpoints here (its descriptors were read)
    pub described: bool,
    /// Windows: the endpoints its hub driver holds open, of whichever interface
    pub endpoints: Vec<Endpoint>,
    /// what could not be read, in words
    pub notes: Vec<String>,
}

/// What a device is that is no panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Hub,
    Keyboard,
    Mouse,
    GameController,
    Audio,
    Camera,
    Storage,
    Phone,
    Bluetooth,
    Network,
    Printer,
    SecurityKey,
    CardReader,
    Fingerprint,
    Ups,
}

impl Kind {
    /// In words: one, and several.
    fn words(self) -> (&'static str, &'static str) {
        match self {
            Kind::Hub => ("hub", "hubs"),
            Kind::Keyboard => ("keyboard", "keyboards"),
            Kind::Mouse => ("mouse", "mice"),
            Kind::GameController => ("game controller", "game controllers"),
            Kind::Audio => ("audio device", "audio devices"),
            Kind::Camera => ("camera", "cameras"),
            Kind::Storage => ("storage device", "storage devices"),
            Kind::Phone => ("phone or photo camera", "phones or photo cameras"),
            Kind::Bluetooth => ("Bluetooth adapter", "Bluetooth adapters"),
            Kind::Network => ("network adapter", "network adapters"),
            Kind::Printer => ("printer", "printers"),
            Kind::SecurityKey => ("security key", "security keys"),
            Kind::CardReader => ("card reader", "card readers"),
            Kind::Fingerprint => ("fingerprint reader", "fingerprint readers"),
            Kind::Ups => ("power supply (UPS)", "power supplies (UPS)"),
        }
    }
}

const COMMUNICATIONS: u8 = 0x02;
const HID: u8 = 0x03;
const VENDOR: u8 = 0xFF;

impl Hid {
    /// What its top-level collections are used for, where that is no panel's.
    fn kind(&self) -> Option<Kind> {
        self.collections
            .iter()
            .find_map(|collection| match *collection {
                (0x01, 0x01 | 0x02) | (0x0D, 0x05) => Some(Kind::Mouse),
                (0x01, 0x06 | 0x07) => Some(Kind::Keyboard),
                (0x01, 0x04 | 0x05 | 0x08) | (0x02 | 0x05, _) => Some(Kind::GameController),
                (0x0B, _) => Some(Kind::Audio),
                (0x84 | 0x85, _) => Some(Kind::Ups),
                (0xF1D0, _) => Some(Kind::SecurityKey),
                _ => None,
            })
    }
}

impl Interface {
    /// What it is, by what the system made of it, its class, its HID usages; None where a panel
    /// could have it.
    fn kind(&self) -> Option<Kind> {
        if self.made.is_some() {
            return self.made;
        }
        match self.class {
            [0x01, ..] => Some(Kind::Audio),
            // (a serial port, or a network adapter by its subclass)
            [COMMUNICATIONS, 0x06 | 0x0A | 0x0C | 0x0D | 0x0E, _] => Some(Kind::Network),
            [HID, 0x01, 0x01] => Some(Kind::Keyboard),
            [HID, 0x01, 0x02] => Some(Kind::Mouse),
            [HID, ..] => self.hid.as_ref().and_then(Hid::kind),
            [0x06, ..] => Some(Kind::Phone),
            [0x0E, ..] | [0x10, ..] => Some(Kind::Camera),
            [0x07, ..] => Some(Kind::Printer),
            [0x08, ..] => Some(Kind::Storage),
            [0x09, ..] => Some(Kind::Hub),
            [0x0B, ..] => Some(Kind::CardReader),
            [0xE0, 0x01, 0x03] => Some(Kind::Network), // (RNDIS)
            [0xE0, ..] => Some(Kind::Bluetooth),
            // (Xbox controllers, wired and wireless; Android's adb and an iPhone's own)
            [VENDOR, 0x5D, _] | [VENDOR, 0x47, 0xD0] => Some(Kind::GameController),
            [VENDOR, 0x42, _] | [VENDOR, 0xFE, 0x02] => Some(Kind::Phone),
            [VENDOR, ..] if self.name == "MTP" => Some(Kind::Phone),
            _ => None,
        }
    }

    /// Whether it gives a person's pictures (a phone, a photo camera), not adb alone, which a
    /// panel may have too.
    fn gives_pictures(&self) -> bool {
        self.kind() == Some(Kind::Phone) && !matches!(self.class, [VENDOR, 0x42, _])
    }
}

impl Device {
    /// The models of the catalogue its ids (and serial number) fit.
    pub fn models(&self) -> Vec<&'static PanelModel> {
        models_for_usb(self.vid, self.pid, self.serial.as_deref())
    }

    /// Whether it may be a Waveshare USB monitor, which draws the themes on its own card: no
    /// panel of the catalogue, but a service sends it the readings (waveshare.rs). By ids that
    /// other devices have too, so it is told as a guess.
    fn may_be_waveshares(&self) -> bool {
        let serial = |interface: &Interface| matches!(interface.class, [COMMUNICATIONS, 0x02, _]);
        crate::waveshare::is_display(Some(self.vid), Some(self.pid), Some(&self.product))
            && self.interfaces.iter().any(serial)
    }

    /// Whether something in it could take a panel's pictures: a serial port, or an interface of
    /// the maker's own with an endpoint that takes data (or where the endpoints are not known).
    fn takes_pictures(&self) -> bool {
        self.interfaces.iter().any(|interface| {
            let known = match self.described {
                true => &interface.endpoints,
                false => &self.endpoints,
            };
            match interface.class {
                _ if interface.kind().is_some() => false,
                [COMMUNICATIONS, 0x02, _] => true,
                [VENDOR, ..] if known.is_empty() => !self.described,
                [VENDOR, ..] => known.iter().any(|endpoint| endpoint.takes()),
                _ => false,
            }
        })
    }

    fn is_named_a_screen(&self) -> bool {
        const WORDS: [&str; 5] = ["lcd", "display", "screen", "panel", "photo frame"];
        let maker = self.maker.as_deref().unwrap_or_default();
        let names = format!("{} {maker}", self.product).to_lowercase();
        WORDS.iter().any(|word| names.contains(word))
    }

    /// What it is where it is no panel; None where it could be one. What the catalogue knows is
    /// one, whatever it looks like. A camera or a printer is none whatever else it has; sound,
    /// storage or keys may be a part of a panel (a USB display chip has sound): such a device is
    /// one of those only where nothing in it could take a panel's pictures.
    pub fn kind(&self) -> Option<Kind> {
        const ALWAYS: [Kind; 6] = [
            Kind::Hub,
            Kind::Camera,
            Kind::Printer,
            Kind::Bluetooth,
            Kind::SecurityKey,
            Kind::CardReader,
        ];
        const ELSE: [Kind; 8] = [
            Kind::Fingerprint,
            Kind::GameController,
            Kind::Keyboard,
            Kind::Mouse,
            Kind::Audio,
            Kind::Phone,
            Kind::Network,
            Kind::Ups,
        ];
        if !self.models().is_empty() {
            return None;
        }
        if self.class[0] == 0x09 {
            return Some(Kind::Hub);
        }
        if self.interfaces.iter().any(Interface::gives_pictures) {
            return Some(Kind::Phone);
        }
        let kinds: Vec<Option<Kind>> = self.interfaces.iter().map(Interface::kind).collect();
        let has = |kind: &Kind| kinds.contains(&Some(*kind));
        if let Some(kind) = ALWAYS.into_iter().find(has) {
            return Some(kind);
        }
        if self.takes_pictures() {
            return None;
        }
        if let Some(kind) = ELSE.into_iter().find(has) {
            return Some(kind);
        }
        // (storage beside something else, a HID of the maker's own for one, may be a panel; so
        // may be storage alone: some take their pictures as a USB stick takes its files, and
        // only their names tell them from one)
        let storage = !kinds.is_empty() && kinds.iter().all(|k| *k == Some(Kind::Storage));
        (storage && !self.is_named_a_screen()).then_some(Kind::Storage)
    }
}

// -- in words ------------------------------------------------------------------------------------

/// The word for an interface's class.
fn class_word(class: [u8; 3]) -> &'static str {
    match class {
        [0x01, ..] => "audio",
        [COMMUNICATIONS, 0x02, _] => "serial port (CDC)",
        [COMMUNICATIONS, ..] => "communications (CDC)",
        [HID, 0x01, 0x01] => "HID, keyboard",
        [HID, 0x01, 0x02] => "HID, mouse",
        [HID, ..] => "HID",
        [0x05, ..] => "physical",
        [0x06, ..] => "pictures (camera or phone)",
        [0x07, ..] => "printer",
        [0x08, ..] => "storage",
        [0x09, ..] => "hub",
        [0x0A, ..] => "serial data (CDC)",
        [0x0B, ..] => "smart card",
        [0x0D, ..] => "content security",
        [0x0E, ..] => "video",
        [0x0F, ..] => "health",
        [0x10, ..] => "audio and video",
        [0x11, ..] => "billboard",
        [0xDC, ..] => "diagnostic",
        [0xE0, ..] => "wireless",
        [0xEF, ..] => "miscellaneous",
        [0xFE, 0x01, _] => "firmware update (DFU)",
        [0xFE, ..] => "application's own",
        [VENDOR, ..] => "vendor",
        [0x00, ..] => "not said",
        _ => "unknown",
    }
}

/// Whether the catalogue has this serial number: one that every panel of a model has.
fn in_catalogue(serial: &str) -> bool {
    MODELS
        .iter()
        .any(|model| model.serial_numbers.contains(&serial))
}

fn many(count: usize, one: &str, more: &str) -> String {
    let word = if count == 1 { one } else { more };
    format!("{count} {word}")
}

/// What an unknown serial number looks like, without a character of it: its length and its kinds
/// of characters in turn.
pub fn serial_shape(serial: &str) -> String {
    let chars: Vec<char> = serial.chars().collect();
    let kind = |c: &char| match c {
        c if c.is_ascii_digit() => 0,
        c if c.is_alphabetic() => 1,
        _ => 2,
    };
    let mut runs: Vec<(u8, usize)> = Vec::new();
    for c in &chars {
        match runs.last_mut() {
            Some((last, count)) if *last == kind(c) => *count += 1,
            _ => runs.push((kind(c), 1)),
        }
    }
    let said = if runs.len() > 1 && chars.iter().all(char::is_ascii_hexdigit) {
        "hexadecimal digits".to_string()
    } else if runs.len() <= 5 {
        let part = |(kind, count): &(u8, usize)| match kind {
            0 => many(*count, "digit", "digits"),
            1 => many(*count, "letter", "letters"),
            _ => many(*count, "other sign", "other signs"),
        };
        runs.iter().map(part).collect::<Vec<_>>().join(", ")
    } else if runs.iter().any(|(kind, _)| *kind == 2) {
        "letters, digits and other signs mixed".to_string()
    } else {
        "letters and digits mixed".to_string()
    };
    let length = many(chars.len(), "character", "characters");
    format!("{length} ({said})")
}

/// A text a device gives, for a report others read: one line without control characters or the
/// sign that ends a code block, not too long.
fn clean(text: &str) -> String {
    let plain: String = (text.chars())
        .map(|c| match c {
            '`' => '\'',
            c if c.is_control() || ('\u{200b}'..='\u{206f}').contains(&c) => ' ',
            c => c,
        })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    let plain = words.join(" ");
    match plain.char_indices().nth(MAX_NAME) {
        Some((end, _)) => format!("{}…", &plain[..end]),
        None => plain,
    }
}

/// [`clean`], and a serial number that is not to be told whole taken out of it.
fn name_of(text: &str, serial: Option<&str>) -> String {
    let hidden = serial.filter(|s| s.chars().count() >= SERIAL_IN_NAMES && !in_catalogue(s));
    let Some(hidden) = hidden else {
        return clean(text);
    };
    // (whichever way it is written: what is compared are both in lower case, letter by letter)
    let low = |text: &str| -> Vec<char> {
        let one = |c: char| c.to_lowercase().next().unwrap_or(c);
        text.chars().map(one).collect()
    };
    let (chars, given) = (text.chars().collect::<Vec<_>>(), low(text));
    let hidden = low(hidden);
    let mut out = String::new();
    let mut at = 0;
    while at < chars.len() {
        if given[at..].starts_with(&hidden) {
            out.push_str("(serial number)");
            at += hidden.len();
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    clean(&out)
}

fn quoted(text: &str) -> String {
    match text {
        "" => "none".to_string(),
        text => format!("\"{text}\""),
    }
}

/// So many of a list, and how many more there are.
fn some<T>(items: &[T], most: usize, text: impl Fn(&T) -> String) -> String {
    let mut said: Vec<String> = items.iter().take(most).map(text).collect();
    if items.len() > most {
        said.push(format!("and {} more", items.len() - most));
    }
    said.join(", ")
}

fn hid_lines(hid: &Hid, lines: &mut Vec<String>) {
    let usage = |(page, usage): &(u16, u16)| {
        let own = if *page >= 0xFF00 {
            " (the maker's own)"
        } else {
            ""
        };
        format!("page {page:04x}{own}, usage {usage:04x}")
    };
    if !hid.collections.is_empty() {
        let said = some(&hid.collections, MAX_COLLECTIONS, usage);
        lines.push(format!("     HID usage: {said}"));
    }
    if !hid.reports.is_empty() {
        let report = |report: &HidReport| {
            let kind = ["input", "output", "feature"][usize::from(report.kind.min(2))];
            let id = report.id.map_or(String::new(), |id| format!(" (id {id})"));
            format!("{kind} {} bytes{id}", report.bytes)
        };
        let said = some(&hid.reports, MAX_REPORTS, report);
        let longest = if hid.longest { "longest " } else { "" };
        lines.push(format!("     {longest}HID reports: {said}"));
    }
}

/// A device's lines, the first with its `number` in the list.
fn device_lines(number: usize, device: &Device, lines: &mut Vec<String>) {
    let models = device.models();
    let ids = (device.vid, device.pid);
    let known = if !models.is_empty() {
        let names: Vec<&str> = models.iter().map(|model| model.id).collect();
        let shared = GADGET_IDS.contains(&ids) && !device.serial.as_deref().is_some_and(in_catalogue);
        let shared = if shared {
            " (or another device: others have these ids too)"
        } else {
            ""
        };
        format!("  -> {}{shared}", names.join(" / "))
    } else if let Some(kind) = device.kind() {
        format!("  ({})", kind.words().0)
    } else if device.may_be_waveshares() {
        "  (perhaps a Waveshare USB monitor)".to_string()
    } else {
        "  (unknown to Libre Panel)".to_string()
    };
    lines.push(format!("{number}. {:04x}:{:04x}{known}", ids.0, ids.1));
    if device.may_be_waveshares() {
        lines.push(
            "   if so, it shows the themes on its own card: Settings -> Game mode and more -> \
             Waveshare USB monitor sends them the readings"
                .to_string(),
        );
    }
    let name = |text: &str| name_of(text, device.serial.as_deref());
    lines.push(format!(
        "   product {}, maker {}",
        quoted(&name(&device.product)),
        (device.maker.as_deref()).map_or("not known".to_string(), |maker| quoted(&name(maker)))
    ));
    let revision = device.revision.map_or("not known".to_string(), |bcd| {
        format!("{:x}.{:02x}", bcd >> 8, bcd & 0xFF)
    });
    let speed = match device.speed.as_str() {
        "" => "not known",
        speed => speed,
    };
    let serial = match device.serial.as_deref().filter(|serial| !serial.is_empty()) {
        None => "none".to_string(),
        Some(serial) if in_catalogue(serial) => serial.to_string(),
        Some(serial) => serial_shape(serial),
    };
    lines.push(format!(
        "   revision {revision}, speed {speed}, serial number: {serial}"
    ));
    for interface in device.interfaces.iter().take(MAX_INTERFACES) {
        let [class, subclass, protocol] = interface.class;
        let setting = match interface.setting {
            0 => String::new(),
            setting => format!(", setting {setting}"),
        };
        let called = match name(&interface.name) {
            called if called.is_empty() => String::new(),
            called => format!(" \"{called}\""),
        };
        let driver = match interface.driver.as_str() {
            "" => "none".to_string(),
            driver => name(driver),
        };
        let ports = match interface.ports.is_empty() {
            true => String::new(),
            false => format!(
                ", port {}",
                some(&interface.ports, MAX_PORTS, |port| clean(port))
            ),
        };
        lines.push(format!(
            "   interface {}{setting}: {} ({class:02x}/{subclass:02x}/{protocol:02x}){called}, \
             driver {driver}{ports}",
            interface.number,
            class_word(interface.class),
        ));
        if !interface.endpoints.is_empty() {
            let said = some(&interface.endpoints, MAX_ENDPOINTS, |e| e.text());
            lines.push(format!("     endpoints: {said}"));
        }
        if let Some(hid) = &interface.hid {
            hid_lines(hid, lines);
        }
    }
    if device.interfaces.len() > MAX_INTERFACES {
        let more = device.interfaces.len() - MAX_INTERFACES;
        lines.push(format!("   and {more} more interfaces or settings"));
    }
    if !device.endpoints.is_empty() {
        let said = some(&device.endpoints, 2 * MAX_ENDPOINTS, |e| e.text());
        lines.push(format!("   endpoints in use: {said}"));
    }
    lines.extend(device.notes.iter().map(|note| format!("   ({note})")));
}

/// What is plugged in, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub text: String,
    /// how many devices it lists, and how many it left out as no panels
    pub listed: usize,
    pub left_out: usize,
    /// whether one of them is a panel the catalogue knows
    pub known: bool,
}

/// The devices as lines for an issue: those that could be a panel, or `all`; what is left out
/// is counted by its kind.
pub fn block(devices: &[Device], all: bool) -> Block {
    let mut left: BTreeMap<Kind, usize> = BTreeMap::new();
    let mut listed: Vec<&Device> = Vec::new();
    for device in devices {
        match device.kind() {
            Some(kind) if !all => *left.entry(kind).or_default() += 1,
            _ => listed.push(device),
        }
    }
    // (the panels the catalogue knows first, then what is not known, then what is no panel)
    listed.sort_by_key(|device| (device.models().is_empty(), device.kind().is_some()));
    let mut lines = Vec::new();
    for (index, device) in listed.iter().take(MAX_LISTED).enumerate() {
        device_lines(index + 1, device, &mut lines);
    }
    if listed.len() > MAX_LISTED {
        lines.push(format!(
            "and {} more devices, not listed",
            listed.len() - MAX_LISTED
        ));
    }
    if listed.is_empty() {
        lines.push(match all {
            true => "Nothing is plugged in on USB.".to_string(),
            false => "Nothing plugged in on USB could be a panel.".to_string(),
        });
    }
    let left_out: usize = left.values().sum();
    if left_out > 0 {
        let kinds: Vec<String> = (left.iter())
            .map(|(kind, count)| many(*count, kind.words().0, kind.words().1))
            .collect();
        lines.push(format!(
            "Left out as no panels: {} (libre-panel devices --report --all lists them).",
            kinds.join(", ")
        ));
    }
    Block {
        text: lines.join("\n") + "\n",
        listed: listed.len(),
        left_out,
        known: devices.iter().any(|device| !device.models().is_empty()),
    }
}

// -- descriptors ---------------------------------------------------------------------------------

/// What the bytes of a device's descriptors say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Described {
    pub class: [u8; 3],
    /// the interfaces of the configuration in use, each setting one
    pub interfaces: Vec<Interface>,
    pub configurations: usize,
    /// how many bytes could be read, where they end in the middle
    pub cut: Option<usize>,
}

/// The descriptors as the kernel keeps them: the device's, then each configuration's with its
/// interfaces and endpoints. `active` is the configuration in use (none: the first).
pub fn parse_descriptors(raw: &[u8], active: Option<u8>) -> Described {
    let raw = &raw[..raw.len().min(MAX_DESCRIPTORS)];
    let mut found = Described::default();
    let mut wanted = active;
    let mut inside = false;
    let mut at = 0;
    while at < raw.len() {
        let length = usize::from(raw[at]);
        let Some(item) = raw.get(at..at + length).filter(|item| item.len() >= 2) else {
            found.cut = Some(at);
            break;
        };
        match item[1] {
            0x01 if item.len() >= 18 => found.class = [item[4], item[5], item[6]],
            0x02 if item.len() >= 6 => {
                found.configurations += 1;
                inside = *wanted.get_or_insert(item[5]) == item[5];
            }
            // (one interface has up to 256 settings: far more than are told are not kept)
            0x04 if item.len() >= 9 && inside && found.interfaces.len() < 4 * MAX_INTERFACES => {
                found.interfaces.push(Interface {
                    number: item[2],
                    setting: item[3],
                    class: [item[5], item[6], item[7]],
                    ..Interface::default()
                });
            }
            0x05 if item.len() >= 7 && inside => {
                if let Some(interface) = found.interfaces.last_mut() {
                    let size = u16::from_le_bytes([item[4], item[5]]);
                    let endpoint = Endpoint::read(item[2], item[3], size);
                    if interface.endpoints.len() < 2 * MAX_ENDPOINTS {
                        interface.endpoints.push(endpoint);
                    }
                }
            }
            _ => {}
        }
        at += length;
    }
    found
}

/// A HID report descriptor: its top-level collections and the size of each report.
pub fn parse_hid(raw: &[u8]) -> Hid {
    // (what "push" keeps: usage page, a field's bits, its count, the report's id)
    #[derive(Clone, Copy, Default)]
    struct Global {
        page: u16,
        bits: u32,
        count: u32,
        id: Option<u8>,
    }
    let raw = &raw[..raw.len().min(MAX_HID)];
    let mut hid = Hid::default();
    let mut sizes: BTreeMap<(u8, Option<u8>), u64> = BTreeMap::new();
    let (mut now, mut kept) = (Global::default(), Vec::new());
    let mut usage: Option<u32> = None;
    let mut depth = 0usize;
    let mut at = 0;
    while at < raw.len() {
        let head = raw[at];
        if head == 0xFE {
            // (a long item: none is defined)
            at += 3 + raw.get(at + 1).map_or(0, |size| usize::from(*size));
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(head & 3)];
        let Some(data) = raw.get(at + 1..at + 1 + size) else {
            break;
        };
        at += 1 + size;
        let value = (data.iter().rev()).fold(0u32, |value, byte| value << 8 | u32::from(*byte));
        match head & 0xFC {
            // input, output, feature
            main @ (0x80 | 0x90 | 0xB0) => {
                let kind = match main {
                    0x80 => 0,
                    0x90 => 1,
                    _ => 2,
                };
                let bits = u64::from(now.bits) * u64::from(now.count);
                let size = sizes.entry((kind, now.id)).or_default();
                *size = size.saturating_add(bits);
                usage = None;
            }
            0xA0 => {
                if depth == 0 && hid.collections.len() < 4 * MAX_COLLECTIONS {
                    let usage = usage.unwrap_or(0);
                    // (a usage of four bytes has its page in front)
                    let page = match usage >> 16 {
                        0 => now.page,
                        page => page as u16,
                    };
                    hid.collections.push((page, usage as u16));
                }
                depth += 1;
                usage = None;
            }
            0xC0 => depth = depth.saturating_sub(1),
            0x04 => now.page = value as u16,
            0x74 => now.bits = value,
            0x94 => now.count = value,
            0x84 => now.id = Some(value as u8),
            0xA4 if kept.len() < 16 => kept.push(now),
            0xB4 => now = kept.pop().unwrap_or(now),
            0x08 => usage = usage.or(Some(value)),
            _ => {}
        }
    }
    hid.reports = (sizes.into_iter())
        .filter(|(_, bits)| *bits > 0)
        .map(|((kind, id), bits)| HidReport {
            kind,
            id,
            bytes: u32::try_from(bits.div_ceil(8)).unwrap_or(u32::MAX),
        })
        .collect();
    hid
}

// -- Linux ---------------------------------------------------------------------------------------

/// The first bytes of a file, `most` of them.
fn bytes_of(path: &Path, most: usize) -> Option<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut raw = Vec::new();
    file.take(most as u64).read_to_end(&mut raw).ok()?;
    Some(raw)
}

fn line_of(path: &Path) -> Option<String> {
    let raw = bytes_of(path, 1024)?;
    let text = String::from_utf8_lossy(&raw).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The names in a folder, in order, as many as are looked at.
fn names_in(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .take(MAX_LOOKED)
        .collect();
    names.sort();
    names
}

/// An interface's folder: its driver, its ports, its report descriptor, what became of it.
fn from_folder(folder: &Path, interface: &mut Interface) {
    interface.driver = std::fs::read_link(folder.join("driver"))
        .ok()
        .and_then(|driver| Some(driver.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default();
    interface.name = line_of(&folder.join("interface")).unwrap_or_default();
    for name in names_in(folder) {
        match name.as_str() {
            // (cdc_acm's ports; those of a bridge chip have a folder of their own above "tty")
            "tty" => interface.ports.extend(names_in(&folder.join("tty"))),
            "net" => interface.made = Some(Kind::Network),
            "bluetooth" => interface.made = Some(Kind::Bluetooth),
            "video4linux" => interface.made = Some(Kind::Camera),
            name if name.starts_with("ttyUSB") => interface.ports.push(name.to_string()),
            // (a HID device: bus:vendor:product.number)
            name if name.matches(':').count() == 2 && interface.class[0] == HID => {
                let file = folder.join(name).join("report_descriptor");
                if let Some(raw) = bytes_of(&file, MAX_HID) {
                    interface.hid = Some(parse_hid(&raw));
                }
            }
            _ => {}
        }
    }
    for port in &mut interface.ports {
        *port = format!("/dev/{port}");
    }
}

/// One device's folder; None where it is no device (no ids).
fn from_device_folder(folder: &Path, name: &str) -> Option<Device> {
    let line = |file: &str| line_of(&folder.join(file));
    let hex = |file: &str| u16::from_str_radix(&line(file)?, 16).ok();
    let mut device = Device {
        vid: hex("idVendor")?,
        pid: hex("idProduct")?,
        revision: hex("bcdDevice"),
        speed: line("speed").map_or(String::new(), |speed| format!("{speed} Mbit/s")),
        maker: Some(line("manufacturer").unwrap_or_default()),
        product: line("product").unwrap_or_default(),
        serial: line("serial"),
        ..Device::default()
    };
    let byte = |folder: &Path, file: &str| {
        let text = line_of(&folder.join(file))?;
        u8::from_str_radix(&text, 16).ok()
    };
    let active: Option<u8> = line("bConfigurationValue").and_then(|value| value.parse().ok());
    match bytes_of(&folder.join("descriptors"), MAX_DESCRIPTORS) {
        Some(raw) => {
            let described = parse_descriptors(&raw, active);
            device.class = described.class;
            device.interfaces = described.interfaces;
            device.described = described.cut.is_none();
            if let Some(cut) = described.cut {
                device.notes.push(format!(
                    "its descriptors are broken after {cut} of {} bytes",
                    raw.len()
                ));
            }
            if described.configurations > 1 {
                let more = described.configurations;
                device.notes.push(format!(
                    "it has {more} configurations; the interfaces are those of the one in use"
                ));
            }
        }
        None => device
            .notes
            .push("its descriptors could not be read".into()),
    }
    if active.is_none() {
        device.notes.push("the system does not use it".into());
    }
    // (each interface's folder, "1-6:1.0": configuration and number)
    for entry in names_in(folder) {
        let Some(rest) = entry.strip_prefix(name).and_then(|r| r.strip_prefix(':')) else {
            continue;
        };
        let Some(number) = rest.split_once('.').and_then(|(_, n)| n.parse::<u8>().ok()) else {
            continue;
        };
        let inside = folder.join(&entry);
        if !(device.interfaces.iter()).any(|interface| interface.number == number) {
            // (no descriptors: its class at least)
            let class = ["bInterfaceClass", "bInterfaceSubClass", "bInterfaceProtocol"];
            device.interfaces.push(Interface {
                number,
                class: class.map(|file| byte(&inside, file).unwrap_or(0)),
                ..Interface::default()
            });
        }
        // (its settings share the folder: the ports and the reports are told with the first)
        let mut settings = (device.interfaces.iter_mut()).filter(|i| i.number == number);
        if let Some(first) = settings.next() {
            from_folder(&inside, first);
            for setting in settings {
                setting.driver.clone_from(&first.driver);
                setting.name.clone_from(&first.name);
                setting.made = first.made;
            }
        }
    }
    (device.interfaces).sort_by_key(|interface| (interface.number, interface.setting));
    Some(device)
}

/// The USB devices of a folder made as the kernel makes /sys/bus/usb/devices; None where it
/// cannot be read. Only files are read, and each of them the kernel answers from its memory.
pub fn from_sysfs(folder: &Path) -> Option<Vec<Device>> {
    std::fs::read_dir(folder).ok()?;
    // ("1-6.4" is a device; "1-6:1.0" one of its interfaces, "usb1" the computer's own hub)
    let is_device = |name: &String| {
        name.contains('-') && (name.bytes()).all(|b| b.is_ascii_digit() || b"-.".contains(&b))
    };
    let found = names_in(folder)
        .iter()
        .filter(|name| is_device(name))
        .filter_map(|name| from_device_folder(&folder.join(name), name))
        .collect();
    Some(found)
}

// -- Windows -------------------------------------------------------------------------------------

/// One entry of Windows' device manager, as plugged_windows.rs reads it: a USB device, one of its
/// interfaces, or a HID device or serial port below one.
#[derive(Clone, Debug, Default)]
pub struct Record {
    /// `USB\VID_1234&PID_5678&MI_00\6&2f...`
    pub id: String,
    pub parent: String,
    pub hardware: Vec<String>,
    pub compatible: Vec<String>,
    /// the name the device gave as it was plugged in
    pub name: String,
    /// who made its driver, as the driver's file says it
    pub maker: String,
    /// the kind of device it is set up as ("Ports", "Net", "HIDClass")
    pub setup: String,
    /// the driver ("WINUSB", "usbser", "HidUsb"); "" for none
    pub service: String,
    /// "COM5"
    pub port: String,
    /// what the hub's driver has noted of the device in its port (USB_NODE_CONNECTION_...)
    pub hub: Vec<u8>,
}

/// Two or four hexadecimal digits after `key` in one of Windows' ids.
fn digits_after(id: &str, key: &str, count: usize) -> Option<u16> {
    let upper = id.to_ascii_uppercase();
    let at = upper.find(key)? + key.len();
    u16::from_str_radix(upper.get(at..at + count)?, 16).ok()
}

/// `USB\VID_1234&PID_5678\...`: the ids and the last part of a whole device's entry; None for
/// one of its interfaces (`...&MI_00\...`) and for the computer's own hubs.
fn whole(id: &str) -> Option<(u16, u16, &str)> {
    let upper = id.to_ascii_uppercase();
    let (ids, last) = (upper.strip_prefix("USB\\")?).split_once('\\')?;
    if ids.len() != "VID_1234&PID_5678".len() {
        return None;
    }
    let (vid, pid) = (digits_after(ids, "VID_", 4)?, digits_after(ids, "PID_", 4)?);
    Some((vid, pid, &id[id.len() - last.len()..]))
}

/// `USB\Class_03&SubClass_01&Prot_02` among the compatible ids.
fn class_in(compatible: &[String]) -> Option<[u8; 3]> {
    compatible.iter().find_map(|id| {
        let upper = id.to_ascii_uppercase();
        let rest = upper.strip_prefix("USB\\CLASS_")?;
        let part = |key: &str| digits_after(&upper, key, 2).map(|value| value as u8);
        Some([
            u8::from_str_radix(rest.get(..2)?, 16).ok()?,
            part("&SUBCLASS_")?,
            part("&PROT_")?,
        ])
    })
}

/// The usage page and usage among a HID entry's hardware ids (`HID_DEVICE_UP:FF00_U:0001`), or
/// those of the names Windows has for the usual ones.
fn usage_in(hardware: &[String]) -> Option<(u16, u16)> {
    let told = hardware.iter().find_map(|id| {
        let page = digits_after(id, "UP:", 4)?;
        Some((page, digits_after(id, "_U:", 4)?))
    });
    told.or_else(|| {
        hardware.iter().find_map(|id| {
            Some(match id.to_ascii_uppercase().as_str() {
                "HID_DEVICE_SYSTEM_MOUSE" => (0x01, 0x02),
                "HID_DEVICE_SYSTEM_GAME" => (0x01, 0x05),
                "HID_DEVICE_SYSTEM_KEYBOARD" => (0x01, 0x06),
                "HID_DEVICE_SYSTEM_CONTROL" => (0x01, 0x80),
                "HID_DEVICE_SYSTEM_CONSUMER" => (0x0C, 0x01),
                _ => return None,
            })
        })
    })
}

/// What a kind of set-up device is, where that is no panel.
fn made_of(record: &Record) -> Option<Kind> {
    let setup = record.setup.to_ascii_lowercase();
    match setup.as_str() {
        "net" => Some(Kind::Network),
        "bluetooth" => Some(Kind::Bluetooth),
        "camera" | "image" => Some(Kind::Camera),
        "printer" => Some(Kind::Printer),
        "media" => Some(Kind::Audio),
        "wpd" => Some(Kind::Phone),
        "smartcardreader" => Some(Kind::CardReader),
        "biometric" => Some(Kind::Fingerprint),
        "xnacomposite" | "xboxcomposite" => Some(Kind::GameController),
        _ => None,
    }
}

/// What the hub's driver has noted of a device: USB_NODE_CONNECTION_INFORMATION_EX with its list
/// of open pipes. Nothing where it is of another device than `ids` or of none.
fn from_hub(raw: &[u8], ids: (u16, u16), device: &mut Device) {
    let word = |at: usize| Some(u16::from_le_bytes(raw.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?));
    // (the port's number, 4 bytes; the device's descriptor, 18; its configuration, its speed;
    // whether it is a hub; its address, 2; the open pipes, 4; whether one is there, 4)
    const DESCRIPTOR: usize = 4;
    const PIPES: usize = 35;
    let there = (word(DESCRIPTOR + 8).zip(word(DESCRIPTOR + 10)), long(31));
    if there != (Some(ids), Some(1)) {
        return;
    }
    device.class = [raw[DESCRIPTOR + 4], raw[DESCRIPTOR + 5], raw[DESCRIPTOR + 6]];
    device.revision = word(DESCRIPTOR + 12);
    device.speed = match raw[23] {
        0 => "1.5 Mbit/s",
        1 => "12 Mbit/s",
        2 => "480 Mbit/s or more", // (the hub's driver says no faster one here)
        3 => "5000 Mbit/s or more",
        _ => "",
    }
    .to_string();
    let count = long(27).map_or(0, |count| count as usize);
    // (each an endpoint descriptor, 7 bytes, and a number of the schedule, 4)
    for pipe in raw[PIPES..].chunks_exact(11).take(count) {
        if pipe[..2] == [7, 5] {
            let size = u16::from_le_bytes([pipe[4], pipe[5]]);
            device
                .endpoints
                .push(Endpoint::read(pipe[2], pipe[3], size));
        }
    }
}

/// The longest input, output and feature report of a HID entry, the id's byte counted.
pub type Lengths = [u16; 3];

/// The devices behind Windows' entries. `lengths` is asked for the reports' lengths of a HID
/// entry with a usage page of the maker's own, only of a device that could be a panel.
pub fn from_windows(
    records: &[Record],
    lengths: &dyn Fn(&Record) -> Option<Lengths>,
) -> Vec<Device> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let below = |id: &str| -> Vec<&Record> {
        (records.iter())
            .filter(|record| same(&record.parent, id))
            .collect()
    };
    let interface_of = |record: &Record, number: u8| {
        let mut interface = Interface {
            number,
            class: class_in(&record.compatible).unwrap_or_default(),
            driver: record.service.clone(),
            made: made_of(record),
            ..Interface::default()
        };
        if !record.port.is_empty() {
            interface.ports.push(record.port.clone());
        }
        let mut entries = Vec::new();
        for child in below(&record.id) {
            if let Some(usage) = usage_in(&child.hardware) {
                let hid = interface.hid.get_or_insert_with(Hid::default);
                hid.collections.push(usage);
                hid.longest = true;
                entries.push(child);
            }
            if !child.port.is_empty() {
                interface.ports.push(child.port.clone());
            }
        }
        (interface, entries)
    };
    let mut found = Vec::new();
    for record in records.iter().take(MAX_LOOKED) {
        let Some((vid, pid, last)) = whole(&record.id) else {
            continue;
        };
        let mut device = Device {
            vid,
            pid,
            revision: (record.hardware.iter()).find_map(|id| digits_after(id, "&REV_", 4)),
            product: record.name.clone(),
            // (one with an "&" Windows made up from the port)
            serial: (!last.contains('&')).then(|| last.to_string()),
            ..Device::default()
        };
        from_hub(&record.hub, (vid, pid), &mut device);
        // a device of several interfaces has an entry for each below it
        let mut parts: Vec<(Interface, Vec<&Record>)> = (below(&record.id).into_iter())
            .filter_map(|child| {
                let number = digits_after(&child.id, "&MI_", 2)? as u8;
                let (mut interface, entries) = interface_of(child, number);
                interface.name.clone_from(&child.name);
                Some((interface, entries))
            })
            .collect();
        parts.sort_by_key(|(interface, _)| interface.number);
        if parts.is_empty() {
            let (interface, entries) = interface_of(record, 0);
            if class_in(&record.compatible).is_none() {
                device
                    .notes
                    .push("Windows does not say its interfaces' classes".into());
            }
            parts.push((interface, entries));
        }
        let entries: Vec<Vec<&Record>>;
        (device.interfaces, entries) = parts.into_iter().unzip();
        if device.kind().is_none() {
            for (interface, entries) in device.interfaces.iter_mut().zip(entries) {
                if let Some(hid) = &mut interface.hid {
                    let mut longest = [0; 3];
                    for (entry, (page, _)) in entries.iter().zip(&hid.collections) {
                        let told = (*page >= 0xFF00).then(|| lengths(entry)).flatten();
                        for (most, one) in longest.iter_mut().zip(told.unwrap_or_default()) {
                            *most = one.max(*most);
                        }
                    }
                    for (kind, length) in longest.into_iter().enumerate() {
                        if length > 1 {
                            hid.reports.push(HidReport {
                                kind: kind as u8,
                                id: None,
                                bytes: u32::from(length) - 1,
                            });
                        }
                    }
                }
            }
        }
        if vid == 0 {
            // (Windows' own ids for a device whose descriptor did not come: 0000:0002)
            let failed = "Windows could not read it as it was plugged in: try another port or cable";
            device.notes.push(failed.into());
        }
        if !record.maker.is_empty() {
            let maker = name_of(&record.maker, device.serial.as_deref());
            device
                .notes
                .push(format!("its driver is by {}", quoted(&maker)));
        }
        device.notes.push(match device.endpoints.is_empty() {
            true => "Windows holds none of its endpoints open: only the device could tell them",
            false => "Windows tells the endpoints a driver holds open, not the others",
        }
        .to_string());
        found.push(device);
    }
    found
}

// -- what there is -------------------------------------------------------------------------------

/// What is plugged in on USB, as the system has it, from below `root` on Linux (`/`); None where
/// it does not say. Nothing is sent to a device.
pub fn plugged(root: &Path) -> Option<Vec<Device>> {
    if let Some(found) = crate::testbus::devices() {
        return Some(found);
    }
    #[cfg(windows)]
    {
        let _ = root;
        crate::plugged_windows::devices()
    }
    #[cfg(not(windows))]
    from_sysfs(&root.join("sys/bus/usb/devices"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device descriptor and one configuration of `parts`, each a descriptor.
    fn descriptors(class: u8, parts: &[&[u8]]) -> Vec<u8> {
        let mut raw = vec![18, 1, 0, 2, class, 0, 0, 64];
        raw.extend_from_slice(&[0; 10]);
        let length = 9 + parts.iter().map(|part| part.len()).sum::<usize>();
        raw.extend_from_slice(&[9, 2, length as u8, (length >> 8) as u8, 1, 1, 0, 0x80, 50]);
        for part in parts {
            raw.extend_from_slice(part);
        }
        raw
    }

    const fn interface(number: u8, setting: u8, class: [u8; 3]) -> [u8; 9] {
        [9, 4, number, setting, 0, class[0], class[1], class[2], 0]
    }

    const fn endpoint(address: u8, kind: u8, size: u16) -> [u8; 7] {
        let size = size.to_le_bytes();
        [7, 5, address, kind, size[0], size[1], 1]
    }

    /// The report descriptor of a HID panel: the maker's own page, 64 bytes in, 1024 out.
    const PANEL_REPORTS: [u8; 29] = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, // the page, the usage, a collection
        0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, // fields of 8 bits
        0x95, 0x40, 0x09, 0x01, 0x81, 0x02, // 64 in
        0x96, 0x00, 0x04, 0x09, 0x01, 0x91, 0x02, // 1024 out
        0xC0, 0x00,
    ];

    #[test]
    fn a_report_descriptor_says_its_usages_and_the_size_of_each_report() {
        let hid = parse_hid(&PANEL_REPORTS[..28]);
        assert_eq!(hid.collections, [(0xFF00, 0x0001)]);
        let report = |kind, id, bytes| HidReport { kind, id, bytes };
        assert_eq!(
            hid.reports,
            [report(0, None, 64), report(1, None, 1024)],
            "{hid:?}"
        );
        // a keyboard's (its usual boot descriptor: 8 bytes in, 5 bits and 3 of LEDs out)
        let keyboard = [
            0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00,
            0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x03,
            0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01,
            0x75, 0x03, 0x91, 0x03, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07,
            0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xC0,
        ];
        let hid = parse_hid(&keyboard);
        assert_eq!(hid.collections, [(0x01, 0x06)]);
        assert_eq!(hid.reports, [report(0, None, 8), report(1, None, 1)]);
        assert_eq!(hid.kind(), Some(Kind::Keyboard));
        // two reports with an id each, in two collections; a usage with its page in front; a
        // state kept and taken back
        let two = [
            0x0B, 0x02, 0x00, 0x01, 0xFF, 0xA1, 0x01, 0x85, 0x02, 0x75, 0x08, 0x95, 0x10, 0x91,
            0x02, 0xC0, 0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0xA4, 0x85, 0x03, 0x95, 0x07, 0xB1,
            0x02, 0xB4, 0x81, 0x02, 0xC0,
        ];
        let hid = parse_hid(&two);
        assert_eq!(hid.collections, [(0xFF01, 0x0002), (0x0C, 0x01)]);
        let ids = [
            report(0, Some(2), 16),
            report(1, Some(2), 16),
            report(2, Some(3), 7),
        ];
        assert_eq!(hid.reports, ids);
        assert_eq!(hid.kind(), None);
    }

    #[test]
    fn a_report_descriptor_that_is_cut_or_nonsense_ends() {
        for end in 0..PANEL_REPORTS.len() {
            parse_hid(&PANEL_REPORTS[..end]);
        }
        // (a long item over the end; sizes that would overflow; collections without an end)
        parse_hid(&[0xFE, 0xFF, 0x00]);
        let huge = [
            0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x91, 0x02, 0x91, 0x02,
            0x91, 0x02,
        ];
        assert_eq!(parse_hid(&huge).reports[0].bytes, u32::MAX);
        let open = parse_hid(&[0xA1, 0x01].repeat(100_000));
        assert_eq!(open.collections.len(), 1);
        let many = parse_hid(&[0xA1, 0x01, 0xC0].repeat(1000));
        assert_eq!(many.collections.len(), 4 * MAX_COLLECTIONS);
    }

    #[test]
    fn descriptors_say_the_interfaces_and_their_endpoints() {
        let raw = descriptors(
            0,
            &[
                &interface(0, 0, [0xFF, 0, 0]),
                &endpoint(0x81, 2, 512),
                &endpoint(0x01, 2, 512),
                &interface(1, 0, [3, 0, 0]),
                &[9, 0x21, 0x11, 1, 0, 1, 0x22, 28, 0],
                &endpoint(0x82, 3, 64),
                &interface(1, 1, [3, 0, 0]),
                // (three in a microframe: the size alone is told)
                &endpoint(0x82, 3, 0x1400),
            ],
        );
        let found = parse_descriptors(&raw, Some(1));
        assert_eq!((found.configurations, found.cut), (1, None));
        let said: Vec<(u8, u8, [u8; 3], Vec<String>)> = (found.interfaces.iter())
            .map(|i| {
                let endpoints = i.endpoints.iter().map(|e| e.text()).collect();
                (i.number, i.setting, i.class, endpoints)
            })
            .collect();
        let texts = |texts: &[&str]| texts.iter().map(|t| (*t).to_string()).collect::<Vec<_>>();
        assert_eq!(
            said,
            [
                (
                    0,
                    0,
                    [0xFF, 0, 0],
                    texts(&["0x81 bulk in 512 bytes", "0x01 bulk out 512 bytes"])
                ),
                (1, 0, [3, 0, 0], texts(&["0x82 interrupt in 64 bytes"])),
                (1, 1, [3, 0, 0], texts(&["0x82 interrupt in 1024 bytes"])),
            ]
        );
        // (a second configuration, not in use: counted alone; none in use: the first)
        let mut two = raw.clone();
        two.extend_from_slice(&[9, 2, 18, 0, 1, 2, 0, 0x80, 50]);
        two.extend_from_slice(&interface(0, 0, [8, 6, 0x50]));
        for active in [Some(1), None] {
            let found = parse_descriptors(&two, active);
            assert_eq!((found.configurations, found.interfaces.len()), (2, 3));
        }
        assert_eq!(parse_descriptors(&two, Some(2)).interfaces.len(), 1);
    }

    #[test]
    fn descriptors_that_are_cut_or_nonsense_end() {
        let raw = descriptors(
            0,
            &[&interface(0, 0, [0xFF, 0, 0]), &endpoint(0x01, 2, 512)],
        );
        for end in 0..raw.len() {
            let found = parse_descriptors(&raw[..end], Some(1));
            assert_eq!(found.cut.is_some(), ![0, 18, 27, 36].contains(&end), "{end}");
        }
        // (a length of nothing would never move on)
        assert_eq!(parse_descriptors(&[0; 64], None).cut, Some(0));
        assert_eq!(parse_descriptors(&[1; 64], None).cut, Some(0));
        let many = interface(0, 0, [0xFF, 0, 0]).repeat(20_000);
        let found = parse_descriptors(&descriptors(0, &[&many]), None);
        assert_eq!(found.interfaces.len(), 4 * MAX_INTERFACES);
        let device = Device {
            interfaces: found.interfaces,
            ..Device::default()
        };
        let text = block(&vec![device; 100], false).text;
        assert!(text.contains("and 48 more interfaces or settings"), "{text}");
        assert!(text.contains("and 68 more devices, not listed"), "{text}");
    }

    #[test]
    fn a_serial_number_is_told_by_its_shape() {
        for (serial, said) in [
            ("20080412", "8 characters (8 digits)"),
            (
                "USB35INCHIPSV3",
                "14 characters (3 letters, 2 digits, 8 letters, 1 digit)",
            ),
            (
                "0A1B2C3D4E5F",
                "12 characters (hexadecimal digits)",
            ),
            (
                "K1L2M3N4",
                "8 characters (letters and digits mixed)",
            ),
            ("A-12", "4 characters (1 letter, 1 other sign, 2 digits)"),
            ("7", "1 character (1 digit)"),
        ] {
            assert_eq!(serial_shape(serial), said);
        }
    }

    #[test]
    fn a_name_is_cleaned_and_does_not_tell_the_serial_number() {
        assert_eq!(clean("a\u{0}b\n```\u{202e}x"), "a b ''' x");
        assert_eq!(clean(&"x".repeat(500)).chars().count(), MAX_NAME + 1);
        let serial = Some("ab12cd34");
        assert_eq!(
            name_of("Panel AB12CD34 (ab12cd34)", serial),
            "Panel (serial number) ((serial number))"
        );
        assert_eq!(name_of("Panel 12", Some("12")), "Panel 12");
        // (one every panel of a model has is no secret)
        assert_eq!(name_of("USB35INCHIPS", Some("USB35INCHIPS")), "USB35INCHIPS");
    }

    fn device(interfaces: &[Interface]) -> Device {
        Device {
            vid: 0x1234,
            pid: 0x5678,
            described: true,
            interfaces: interfaces.to_vec(),
            ..Device::default()
        }
    }

    fn of(class: [u8; 3], endpoints: &[Endpoint]) -> Interface {
        Interface {
            class,
            endpoints: endpoints.to_vec(),
            ..Interface::default()
        }
    }

    fn used(class: [u8; 3], page: u16, usage: u16) -> Interface {
        Interface {
            hid: Some(Hid {
                collections: vec![(page, usage)],
                ..Hid::default()
            }),
            ..of(class, &[])
        }
    }

    const OUT: Endpoint = Endpoint {
        address: 1,
        kind: 2,
        size: 512,
    };

    #[test]
    fn a_waveshare_usb_monitor_is_told_with_its_service() {
        // (1234:5678 alone says nothing: the serial port must be there, #99)
        let port = of([2, 2, 1], &[]);
        let told = |device: Device| block(&[device], false).text;
        let text = told(device(std::slice::from_ref(&port)));
        assert!(
            text.starts_with(
                "1. 1234:5678  (perhaps a Waveshare USB monitor)\n   if so, it shows the themes \
                 on its own card: Settings -> Game mode and more -> Waveshare USB monitor sends \
                 them the readings\n   product none"
            ),
            "{text}"
        );
        let text = told(device(&[of([0xFF, 0, 0], &[OUT])]));
        assert!(text.contains("1234:5678  (unknown to Libre Panel)"), "{text}");
        let named = |product: &str| Device {
            vid: 0x1D6B,
            pid: 0x0104,
            product: product.to_string(),
            ..device(std::slice::from_ref(&port))
        };
        assert!(told(named("Virtual Serial Port")).contains("Waveshare"));
        assert!(!told(named("Composite Gadget")).contains("Waveshare"));
    }

    #[test]
    fn what_is_no_panel_is_told_by_its_class_and_its_use() {
        let vendor = of([0xFF, 0, 0], &[OUT]);
        let own = used([3, 0, 0], 0xFF00, 1);
        let none: [(&str, Vec<Interface>); 9] = [
            ("the maker's own", vec![vendor.clone()]),
            ("HID of the maker's own", vec![own.clone()]),
            (
                "a serial port",
                vec![of([2, 2, 1], &[]), of([10, 0, 0], &[OUT])],
            ),
            (
                "a display chip with sound",
                vec![vendor.clone(), of([1, 1, 0], &[])],
            ),
            (
                "a panel with adb",
                vec![of([0xFF, 0x42, 1], &[OUT]), of([2, 2, 1], &[])],
            ),
            (
                "storage and HID",
                vec![of([8, 6, 0x50], &[OUT]), own.clone()],
            ),
            ("buttons alone", vec![used([3, 0, 0], 0x0C, 1)]),
            ("nothing known", vec![]),
            ("a touch screen", vec![used([3, 0, 0], 0x0D, 4)]),
        ];
        for (what, interfaces) in none {
            assert_eq!(device(&interfaces).kind(), None, "{what}");
        }
        let network = Interface {
            made: Some(Kind::Network),
            ..vendor.clone()
        };
        let some = [
            (Kind::Hub, vec![of([9, 0, 0], &[])]),
            (Kind::Keyboard, vec![of([3, 1, 1], &[]), own.clone()]),
            (Kind::Mouse, vec![of([3, 1, 2], &[]), own.clone()]),
            (Kind::Keyboard, vec![own.clone(), used([3, 0, 0], 1, 6)]),
            (Kind::GameController, vec![used([3, 0, 0], 1, 5)]),
            (Kind::GameController, vec![of([0xFF, 0x5D, 1], &[OUT])]),
            (Kind::Audio, vec![of([1, 1, 0], &[]), own.clone()]),
            // (a sound card's own interface without an endpoint that takes data)
            (
                Kind::Audio,
                vec![of([1, 1, 0], &[]), of([0xFF, 0, 0], &[Endpoint { address: 0x81, ..OUT }])],
            ),
            (Kind::Audio, vec![of([1, 1, 0], &[]), of([0xFF, 0, 0], &[])]),
            (Kind::Camera, vec![of([14, 1, 0], &[]), vendor.clone()]),
            (Kind::Storage, vec![of([8, 6, 0x50], &[OUT])]),
            (Kind::Phone, vec![of([6, 1, 1], &[]), of([0xFF, 0x42, 1], &[OUT])]),
            (Kind::Phone, vec![of([6, 1, 1], &[]), of([2, 2, 1], &[])]),
            (Kind::Phone, vec![of([0xFF, 0x42, 1], &[OUT])]),
            (Kind::Bluetooth, vec![of([0xE0, 1, 1], &[]), vendor.clone()]),
            (Kind::Network, vec![network]),
            (Kind::Network, vec![of([2, 6, 0], &[]), of([10, 0, 0], &[OUT])]),
            (Kind::Printer, vec![of([7, 1, 2], &[]), vendor.clone()]),
            (Kind::SecurityKey, vec![of([3, 1, 1], &[]), used([3, 0, 0], 0xF1D0, 1)]),
            (Kind::CardReader, vec![of([11, 0, 0], &[])]),
            (Kind::Ups, vec![used([3, 0, 0], 0x84, 4)]),
        ];
        for (kind, interfaces) in some {
            assert_eq!(device(&interfaces).kind(), Some(kind), "{interfaces:?}");
        }
        // (a panel that takes its pictures as storage, told by its name)
        let mut stick = device(&[of([8, 6, 0x50], &[OUT])]);
        stick.product = "USB LCD".into();
        assert_eq!(stick.kind(), None);
        // (endpoints that are not known are no reason to leave it out)
        let sound = [of([1, 1, 0], &[]), of([0xFF, 0, 0], &[])];
        let mut unsure = device(&sound);
        unsure.described = false;
        assert_eq!(unsure.kind(), None);
        unsure.endpoints = vec![Endpoint { kind: 1, ..OUT }];
        assert_eq!(unsure.kind(), Some(Kind::Audio));
        // (what the catalogue knows is a panel, whatever it looks like)
        let known = Device {
            vid: 0x1CBE,
            pid: 0x0092,
            ..device(&[of([8, 6, 0x50], &[])])
        };
        assert_eq!(known.kind(), None);
    }

    // -- Linux: folders as the kernel makes them (their names have a colon: not on Windows) -------

    #[cfg(unix)]
    mod sysfs {
        use super::*;
        use std::path::PathBuf;

        struct Tree(PathBuf);

        impl Tree {
            fn new(name: &str) -> Tree {
                let folder =
                    std::env::temp_dir().join(format!("lp-plugged-{}-{name}", std::process::id()));
                let _ = std::fs::remove_dir_all(&folder);
                std::fs::create_dir_all(&folder).unwrap();
                Tree(folder)
            }

            fn file(&self, path: &str, data: &[u8]) {
                let path = self.0.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, data).unwrap();
            }

            fn device(&self, name: &str, ids: (&str, &str), files: &[(&str, &str)], raw: &[u8]) {
                self.file(&format!("{name}/idVendor"), format!("{}\n", ids.0).as_bytes());
                self.file(&format!("{name}/idProduct"), format!("{}\n", ids.1).as_bytes());
                self.file(&format!("{name}/bcdDevice"), b"0100\n");
                self.file(&format!("{name}/speed"), b"480\n");
                self.file(&format!("{name}/bConfigurationValue"), b"1\n");
                self.file(&format!("{name}/descriptors"), raw);
                for (file, text) in files {
                    self.file(&format!("{name}/{file}"), format!("{text}\n").as_bytes());
                }
            }

            fn driver(&self, interface: &str, driver: &str) {
                let folder = self.0.join(interface);
                std::fs::create_dir_all(&folder).unwrap();
                let to = format!("../../../bus/usb/drivers/{driver}");
                std::os::unix::fs::symlink(to, folder.join("driver")).unwrap();
            }

            fn block(&self, all: bool) -> Block {
                block(&from_sysfs(&self.0).unwrap(), all)
            }
        }

        impl Drop for Tree {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        const SERIAL: &str = "XK47201938ABQ";

        /// Three panels no one knows (the maker's own bulk, HID, a serial port), one known, and
        /// what a desk has beside them.
        fn desk(name: &str) -> Tree {
            let tree = Tree::new(name);
            let bulk = descriptors(
                0,
                &[
                    &interface(0, 0, [0xFF, 0, 0]),
                    &endpoint(0x81, 2, 512),
                    &endpoint(0x01, 2, 512),
                ],
            );
            let named = [
                ("product", "Smart Display XK47201938ABQ"),
                ("manufacturer", "ACME"),
                ("serial", SERIAL),
            ];
            tree.device("1-2", ("ab12", "0c01"), &named, &bulk);
            tree.file("1-2/1-2:1.0/bInterfaceClass", b"ff\n");
            let hid = descriptors(
                0,
                &[
                    &interface(0, 0, [3, 0, 0]),
                    &[9, 0x21, 0x11, 1, 0, 1, 0x22, 28, 0],
                    &endpoint(0x82, 3, 64),
                    &endpoint(0x02, 3, 1024),
                ],
            );
            tree.device("1-3", ("ab12", "0c02"), &[("product", "HID LCD")], &hid);
            tree.driver("1-3/1-3:1.0", "usbhid");
            tree.file(
                "1-3/1-3:1.0/0003:AB12:0C02.0004/report_descriptor",
                &PANEL_REPORTS[..28],
            );
            let serial = descriptors(
                2,
                &[
                    &interface(0, 0, [2, 2, 1]),
                    &[5, 0x24, 0, 0x10, 1],
                    &endpoint(0x83, 3, 8),
                    &interface(1, 0, [10, 0, 0]),
                    &endpoint(0x84, 2, 64),
                    &endpoint(0x04, 2, 64),
                ],
            );
            tree.device("1-4.1", ("ab12", "0c03"), &[("serial", "0001")], &serial);
            tree.driver("1-4.1/1-4.1:1.0", "cdc_acm");
            tree.driver("1-4.1/1-4.1:1.1", "cdc_acm");
            tree.file("1-4.1/1-4.1:1.0/tty/ttyACM0/dev", b"166:0\n");
            tree.device("1-5", ("1a86", "5722"), &[("serial", "USB35INCHIPSV2")], &serial);
            // the desk's others
            let hub = descriptors(9, &[&interface(0, 0, [9, 0, 0]), &endpoint(0x81, 3, 1)]);
            tree.device("usb1", ("1d6b", "0002"), &[("serial", "0000:00:14.0")], &hub);
            tree.device("1-4", ("05e3", "0610"), &[("product", "USB2.1 Hub")], &hub);
            let keyboard = descriptors(
                0,
                &[
                    &interface(0, 0, [3, 1, 1]),
                    &endpoint(0x81, 3, 8),
                    &interface(1, 0, [3, 0, 0]),
                ],
            );
            let secret = [("product", "Keys"), ("serial", "KEYBOARDSECRET1")];
            tree.device("1-6", ("046d", "c31c"), &secret, &keyboard);
            let stick = descriptors(
                0,
                &[
                    &interface(0, 0, [8, 6, 0x50]),
                    &endpoint(0x81, 2, 512),
                    &endpoint(0x02, 2, 512),
                ],
            );
            tree.device("1-7", ("0781", "5567"), &[("serial", "4C530001")], &stick);
            let phone = descriptors(
                0,
                &[
                    &interface(0, 0, [6, 1, 1]),
                    &interface(1, 0, [0xFF, 0x42, 1]),
                    &endpoint(0x01, 2, 512),
                ],
            );
            tree.device("1-8", ("18d1", "4ee2"), &[("product", "Pixel")], &phone);
            tree
        }

        #[test]
        fn unknown_panels_are_told_and_the_rest_of_the_desk_is_counted() {
            let tree = desk("desk");
            let told = tree.block(false);
            assert_eq!(
                told.text,
                "\
1. 1a86:5722  -> turing-3.5
   product none, maker none
   revision 1.00, speed 480 Mbit/s, serial number: USB35INCHIPSV2
   interface 0: serial port (CDC) (02/02/01), driver none
     endpoints: 0x83 interrupt in 8 bytes
   interface 1: serial data (CDC) (0a/00/00), driver none
     endpoints: 0x84 bulk in 64 bytes, 0x04 bulk out 64 bytes
2. ab12:0c01  (unknown to Libre Panel)
   product \"Smart Display (serial number)\", maker \"ACME\"
   revision 1.00, speed 480 Mbit/s, serial number: 13 characters (2 letters, 8 digits, 3 letters)
   interface 0: vendor (ff/00/00), driver none
     endpoints: 0x81 bulk in 512 bytes, 0x01 bulk out 512 bytes
3. ab12:0c02  (unknown to Libre Panel)
   product \"HID LCD\", maker none
   revision 1.00, speed 480 Mbit/s, serial number: none
   interface 0: HID (03/00/00), driver usbhid
     endpoints: 0x82 interrupt in 64 bytes, 0x02 interrupt out 1024 bytes
     HID usage: page ff00 (the maker's own), usage 0001
     HID reports: input 64 bytes, output 1024 bytes
4. ab12:0c03  (unknown to Libre Panel)
   product none, maker none
   revision 1.00, speed 480 Mbit/s, serial number: 4 characters (4 digits)
   interface 0: serial port (CDC) (02/02/01), driver cdc_acm, port /dev/ttyACM0
     endpoints: 0x83 interrupt in 8 bytes
   interface 1: serial data (CDC) (0a/00/00), driver cdc_acm
     endpoints: 0x84 bulk in 64 bytes, 0x04 bulk out 64 bytes
Left out as no panels: 1 hub, 1 keyboard, 1 storage device, 1 phone or photo camera (libre-panel devices --report --all lists them).
"
            );
            assert_eq!((told.listed, told.left_out, told.known), (4, 4, true));
        }

        #[test]
        fn all_lists_the_rest_too_and_no_serial_number_whole() {
            let tree = desk("all");
            let told = tree.block(true);
            assert_eq!((told.listed, told.left_out), (8, 0));
            for said in [
                "05e3:0610  (hub)",
                "046d:c31c  (keyboard)",
                "0781:5567  (storage device)",
                "18d1:4ee2  (phone or photo camera)",
            ] {
                assert!(told.text.contains(said), "{said}: {}", told.text);
            }
            assert!(!told.text.contains("Left out"), "{}", told.text);
            assert!(!told.text.contains("1d6b:0002"), "{}", told.text); // (the computer's own)
            for text in [told.text, tree.block(false).text] {
                for serial in [SERIAL, "KEYBOARDSECRET1", "4C530001", "0000:00:14.0"] {
                    let (text, serial) = (text.to_lowercase(), serial.to_lowercase());
                    assert!(!text.contains(&serial), "{serial}: {text}");
                }
                assert!(!text.contains(&*tree.0.to_string_lossy()));
            }
        }

        #[test]
        fn broken_descriptors_are_said_and_the_interfaces_folders_tell_their_class() {
            let tree = Tree::new("broken");
            let raw = descriptors(0, &[&interface(0, 0, [0xFF, 1, 2]), &endpoint(0x01, 2, 512)]);
            tree.device("2-1", ("ab12", "0001"), &[], &raw[..40]);
            tree.device("2-2", ("ab12", "0002"), &[], b"");
            std::fs::remove_file(tree.0.join("2-2/descriptors")).unwrap();
            tree.file("2-2/2-2:1.3/bInterfaceClass", b"ff\n");
            tree.file("2-2/2-2:1.3/bInterfaceSubClass", b"05\n");
            // (no ids, nonsense for ids: no device)
            tree.file("2-3/speed", b"480\n");
            tree.device("2-4", ("zz", "zz"), &[], &raw);
            let told = tree.block(false);
            assert_eq!(told.listed, 2, "{}", told.text);
            assert!(told
                .text
                .contains("interface 0: vendor (ff/01/02), driver none\n   (its descriptors are broken after 36 of 40 bytes)"));
            assert!(told
                .text
                .contains("interface 3: vendor (ff/05/00), driver none"));
            assert!(told.text.contains("(its descriptors could not be read)"));
        }

        #[test]
        fn a_folder_without_devices_and_none_at_all() {
            let tree = Tree::new("empty");
            let told = tree.block(false);
            assert_eq!(told.text, "Nothing plugged in on USB could be a panel.\n");
            assert_eq!(tree.block(true).text, "Nothing is plugged in on USB.\n");
            assert!(from_sysfs(&tree.0.join("none")).is_none());
        }
    }

    // -- Windows' records ------------------------------------------------------------------------

    fn record(id: &str, parent: &str, service: &str, compatible: &str) -> Record {
        Record {
            id: id.into(),
            parent: parent.into(),
            service: service.into(),
            compatible: vec![compatible.into()],
            ..Record::default()
        }
    }

    /// What the hub's driver answers for a device with two open pipes.
    fn hub(vid: u16, pid: u16) -> Vec<u8> {
        let mut raw = vec![3, 0, 0, 0, 18, 1, 0, 2, 0, 0, 0, 64];
        raw.extend_from_slice(&vid.to_le_bytes());
        raw.extend_from_slice(&pid.to_le_bytes());
        raw.extend_from_slice(&[0x07, 0x02, 1, 2, 3, 1]); // revision, texts, configurations
        raw.extend_from_slice(&[1, 2, 0, 9, 0]); // configuration, speed, no hub, address
        raw.extend_from_slice(&[2, 0, 0, 0, 1, 0, 0, 0]); // two pipes, connected
        for pipe in [endpoint(0x81, 2, 512), endpoint(0x01, 2, 512)] {
            raw.extend_from_slice(&pipe);
            raw.extend_from_slice(&[0; 4]);
        }
        raw.extend_from_slice(&[0; 22]); // (room that was not used)
        raw
    }

    #[test]
    fn windows_records_are_told_as_the_same_kind_of_lines() {
        const HUB: &str = r"USB\ROOT_HUB30\4&1A2B3C&0&0";
        let bulk = Record {
            hub: hub(0xAB12, 0x0C01),
            name: "Smart Display XK47201938ABQ".into(),
            maker: "WinUsb Device".into(),
            setup: "USBDevice".into(),
            ..record(
                r"USB\VID_AB12&PID_0C01\XK47201938ABQ",
                HUB,
                "WINUSB",
                r"USB\Class_FF&SubClass_00&Prot_00",
            )
        };
        // a HID panel with a serial port beside it: an entry for each interface, HID below one
        let both = r"USB\VID_AB12&PID_0C02\6&2F3A1B&0&3";
        let hid = r"USB\VID_AB12&PID_0C02&MI_00\7&11AA&0&0000";
        let collection = Record {
            hardware: vec![
                r"HID\VID_AB12&PID_0C02&REV_0100&MI_00".into(),
                "HID_DEVICE_UP:FF00_U:0001".into(),
                "HID_DEVICE".into(),
            ],
            ..record(r"HID\VID_AB12&PID_0C02&MI_00\8&5&0&0000", hid, "", "")
        };
        let records = [
            bulk,
            Record {
                hardware: vec![r"USB\VID_AB12&PID_0C02&REV_0100".into()],
                ..record(both, HUB, "usbccgp", r"USB\COMPOSITE")
            },
            Record {
                port: "COM5".into(),
                setup: "Ports".into(),
                name: "LCD serial".into(),
                ..record(
                    r"USB\VID_AB12&PID_0C02&MI_01\7&11AA&0&0001",
                    both,
                    "usbser",
                    r"USB\Class_02&SubClass_02&Prot_01",
                )
            },
            record(hid, both, "HidUsb", r"USB\Class_03&SubClass_00&Prot_00"),
            collection,
            // a keyboard, by its interface alone; its HID entry is not asked
            record(
                r"USB\VID_046D&PID_C31C\5&77&0&1",
                HUB,
                "HidUsb",
                r"USB\Class_03&SubClass_01&Prot_01",
            ),
            Record {
                hardware: vec!["HID_DEVICE_UP:FF43_U:0202".into()],
                ..record(r"HID\VID_046D&PID_C31C\6&9&0&0000", r"USB\VID_046D&PID_C31C\5&77&0&1", "", "")
            },
            Record {
                setup: "Net".into(),
                ..record(
                    r"USB\VID_0BDA&PID_8153\001000001",
                    HUB,
                    "rtu53cx22x64",
                    r"USB\Class_FF&SubClass_FF&Prot_00",
                )
            },
            record(HUB, r"PCI\VEN_8086", "USBHUB3", ""),
        ];
        let asked = std::cell::RefCell::new(Vec::new());
        let lengths = |record: &Record| {
            asked.borrow_mut().push(record.id.clone());
            Some([65, 1025, 0])
        };
        let told = block(&from_windows(&records, &lengths), false);
        assert_eq!(
            told.text,
            "\
1. ab12:0c01  (unknown to Libre Panel)
   product \"Smart Display (serial number)\", maker not known
   revision 2.07, speed 480 Mbit/s or more, serial number: 13 characters (2 letters, 8 digits, 3 letters)
   interface 0: vendor (ff/00/00), driver WINUSB
   endpoints in use: 0x81 bulk in 512 bytes, 0x01 bulk out 512 bytes
   (its driver is by \"WinUsb Device\")
   (Windows tells the endpoints a driver holds open, not the others)
2. ab12:0c02  (unknown to Libre Panel)
   product none, maker not known
   revision 1.00, speed not known, serial number: none
   interface 0: HID (03/00/00), driver HidUsb
     HID usage: page ff00 (the maker's own), usage 0001
     longest HID reports: input 64 bytes, output 1024 bytes
   interface 1: serial port (CDC) (02/02/01) \"LCD serial\", driver usbser, port COM5
   (Windows holds none of its endpoints open: only the device could tell them)
Left out as no panels: 1 keyboard, 1 network adapter (libre-panel devices --report --all lists them).
"
        );
        // (the lengths of what could be a panel alone)
        assert_eq!(*asked.borrow(), [r"HID\VID_AB12&PID_0C02&MI_00\8&5&0&0000"]);
    }

    #[test]
    fn a_device_windows_could_not_read_is_said_so() {
        let failed = record(r"USB\VID_0000&PID_0002\5&2A&0&7", r"USB\ROOT_HUB30\4&1", "", "");
        let told = block(&from_windows(&[failed], &|_| None), false).text;
        assert!(told.contains("0000:0002  (unknown to Libre Panel)"), "{told}");
        assert!(told.contains("Windows could not read it"), "{told}");
    }

    #[test]
    fn a_hub_s_answer_about_another_device_or_none_or_a_short_one_says_nothing() {
        let mut away = hub(1, 2);
        away[31] = 0;
        for raw in [hub(1, 3), away, hub(1, 2)[..34].to_vec(), Vec::new()] {
            let mut device = Device::default();
            from_hub(&raw, (1, 2), &mut device);
            assert_eq!(device, Device::default());
        }
        // (more pipes said than there are: those there are)
        let mut many = hub(1, 2);
        many[27] = 200;
        let mut device = Device::default();
        from_hub(&many[..46], (1, 2), &mut device);
        assert_eq!(device.endpoints.len(), 1);
    }
}
