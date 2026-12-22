//! The capture's file, read as it comes in: pcap and pcapng, both byte orders, piece by piece
//! (a file of 500 MB is never in memory whole). What a packet holds is usb.rs's.

/// Why a file is no USB capture this can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// nothing in it
    Empty,
    /// a capture of a network, not of USB (its link type)
    Network(u32),
    /// Windows' own trace (ETL), which `netsh` and `logman` write
    Etl,
    Zip,
    /// packed with gzip (Wireshark can save so)
    Gzip,
    /// text: usbmon's own, or a capture exported as text
    Text,
    /// something else
    Other,
    /// a capture of USB without a packet in it
    NoPackets,
}

impl Refusal {
    /// The word a page or a program has its own sentence for.
    pub fn code(self) -> &'static str {
        match self {
            Refusal::Empty => "empty",
            Refusal::Network(_) => "network",
            Refusal::Etl => "etl",
            Refusal::Zip => "zip",
            Refusal::Gzip => "gzip",
            Refusal::Text => "text",
            Refusal::Other => "other",
            Refusal::NoPackets => "no-packets",
        }
    }
}

/// The link types that are USB's: USBPcap's, and usbmon's with its short and its long header.
pub const USBPCAP: u32 = 249;
pub const USBMON: u32 = 189;
pub const USBMON_MMAPPED: u32 = 220;

/// One packet of the file.
pub struct Packet<'a> {
    pub link: u32,
    /// nanoseconds, as the file counts them
    pub at: i64,
    pub data: &'a [u8],
    /// the numbers in `data` are big endian (usbmon writes them in the PC's own order)
    pub big: bool,
    /// which interface of the file it came over (its sections counted on)
    pub interface: u32,
}

/// The longest block that is taken for one: a USB transfer is at most a few MB.
const MOST: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
struct Interface {
    link: u32,
    /// if_tsresol, as the block has it
    resolution: u8,
    /// if_tsoffset, seconds
    offset: i64,
    snap: u32,
}

enum Form {
    /// not known yet: too little of the file is there
    Unknown,
    Pcap {
        big: bool,
        /// nanoseconds in a unit of the packets' fraction
        fraction: i64,
        link: u32,
    },
    Pcapng {
        big: bool,
        interfaces: Vec<Interface>,
        /// the interfaces of the sections before this one
        before: u32,
    },
}

/// Reads a file fed to it in pieces.
pub struct Reader {
    form: Form,
    kept: Vec<u8>,
    refusal: Option<Refusal>,
    /// a link type that is not USB's, seen on some interface
    foreign: Option<u32>,
    usb: bool,
    packets: u64,
    fed: u64,
    /// where the file stops making sense, if it does
    broken: Option<u64>,
}

fn u16_at(data: &[u8], at: usize, big: bool) -> Option<u16> {
    let two: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(if big {
        u16::from_be_bytes(two)
    } else {
        u16::from_le_bytes(two)
    })
}

fn u32_at(data: &[u8], at: usize, big: bool) -> Option<u32> {
    let four: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(if big {
        u32::from_be_bytes(four)
    } else {
        u32::from_le_bytes(four)
    })
}

/// An interface's link type taken note of: USB's, or another's.
fn see(link: u32, usb: &mut bool, foreign: &mut Option<u32>) {
    if matches!(link, USBPCAP | USBMON | USBMON_MMAPPED) {
        *usb = true;
    } else {
        foreign.get_or_insert(link);
    }
}

/// What a file that is no capture looks like, by its first bytes.
fn other(head: &[u8]) -> Refusal {
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Refusal::Zip;
    }
    if head.starts_with(&[0x1F, 0x8B]) {
        return Refusal::Gzip;
    }
    // (an ETL file begins with a buffer's header: its size, a power of two of 64 KB or so, at
    // 0, and the version of its trace's header, 0x0?0?, a page further; its logger's name
    // stands in it as UTF-16)
    let size = u32_at(head, 0, false).unwrap_or(0);
    if size.is_power_of_two()
        && (1024..=0x0100_0000).contains(&size)
        && u32_at(head, 4, false).is_some_and(|saved| saved <= size)
    {
        return Refusal::Etl;
    }
    // (text of any language; what is cut at its end may be half a letter)
    let words = match std::str::from_utf8(head) {
        Ok(_) => true,
        Err(e) => e.error_len().is_none(),
    };
    let odd = head
        .iter()
        .filter(|b| **b < 0x20 && !matches!(b, b'\t' | b'\r' | b'\n'));
    if words && !head.is_empty() && odd.count() * 50 <= head.len() {
        return Refusal::Text;
    }
    Refusal::Other
}

impl Interface {
    /// A pcapng time stamp as nanoseconds.
    fn nanos(&self, stamp: u64) -> i64 {
        let n = u32::from(self.resolution & 0x7F);
        let stamp = i128::from(stamp);
        let nanos = if self.resolution & 0x80 != 0 {
            (stamp * 1_000_000_000) >> n.min(127)
        } else if n <= 9 {
            stamp * i128::from(10u64.pow(9 - n))
        } else {
            10i128.checked_pow(n - 9).map_or(0, |unit| stamp / unit)
        };
        let offset = i128::from(self.offset) * 1_000_000_000;
        i64::try_from(nanos + offset).unwrap_or(0)
    }
}

/// An option of a block: its value; None where there is none of `code`.
fn option(mut options: &[u8], code: u16, big: bool) -> Option<&[u8]> {
    loop {
        let this = u16_at(options, 0, big)?;
        let length = usize::from(u16_at(options, 2, big)?);
        let value = options.get(4..4 + length)?;
        if this == code {
            return Some(value);
        }
        if this == 0 {
            return None;
        }
        options = options.get(4 + length.div_ceil(4) * 4..)?;
    }
}

impl Default for Reader {
    fn default() -> Reader {
        Reader::new()
    }
}

impl Reader {
    pub fn new() -> Reader {
        Reader {
            form: Form::Unknown,
            kept: Vec::new(),
            refusal: None,
            foreign: None,
            usb: false,
            packets: 0,
            fed: 0,
            broken: None,
        }
    }

    /// The next piece of the file: each whole packet in it to `take`.
    pub fn feed(&mut self, piece: &[u8], take: &mut dyn FnMut(Packet)) {
        self.fed += piece.len() as u64;
        if self.refusal.is_some() || self.broken.is_some() {
            return;
        }
        self.kept.extend_from_slice(piece);
        let kept = std::mem::take(&mut self.kept);
        let used = self.read(&kept, take);
        self.kept = kept;
        self.kept.drain(..used);
        if self.refusal.is_some() || self.broken.is_some() {
            self.kept = Vec::new();
        }
    }

    /// The whole packets of `data`; how much of it was used.
    fn read(&mut self, data: &[u8], take: &mut dyn FnMut(Packet)) -> usize {
        let mut at = 0;
        if matches!(self.form, Form::Unknown) {
            if data.len() < 24 {
                return 0; // (a file this short: finish says what it is)
            }
            match self.begin(data) {
                Some(used) => at = used,
                None => {
                    self.refusal = Some(other(&data[..data.len().min(512)]));
                    return data.len();
                }
            }
        }
        while let Some(used) = self.one(&data[at..], take) {
            at += used;
        }
        at
    }

    /// What kind of file begins with `data`: how much its header takes; None for no capture.
    fn begin(&mut self, data: &[u8]) -> Option<usize> {
        if data.starts_with(&[0x0A, 0x0D, 0x0D, 0x0A]) {
            let big = match data.get(8..12)? {
                [0x1A, 0x2B, 0x3C, 0x4D] => true,
                [0x4D, 0x3C, 0x2B, 0x1A] => false,
                _ => return None,
            };
            self.form = Form::Pcapng {
                big,
                interfaces: Vec::new(),
                before: 0,
            };
            return Some(0);
        }
        let (big, fraction) = match data.get(..4)? {
            [0xA1, 0xB2, 0xC3, 0xD4] => (true, 1000),
            [0xD4, 0xC3, 0xB2, 0xA1] => (false, 1000),
            [0xA1, 0xB2, 0x3C, 0x4D] => (true, 1),
            [0x4D, 0x3C, 0xB2, 0xA1] => (false, 1),
            _ => return None,
        };
        let link = u32_at(data, 20, big)? & 0xFFFF;
        see(link, &mut self.usb, &mut self.foreign);
        self.form = Form::Pcap {
            big,
            fraction,
            link,
        };
        Some(24)
    }

    /// The next block of `data`: how long it is; None where it is not whole, or makes no sense
    /// (broken then).
    fn one(&mut self, data: &[u8], take: &mut dyn FnMut(Packet)) -> Option<usize> {
        let here = self.fed.saturating_sub(data.len() as u64);
        match &mut self.form {
            Form::Unknown => None,
            Form::Pcap {
                big,
                fraction,
                link,
            } => {
                let (big, fraction, link) = (*big, *fraction, *link);
                let seconds = i64::from(u32_at(data, 0, big)?);
                let part = i64::from(u32_at(data, 4, big)?);
                let held = u32_at(data, 8, big)? as usize;
                if held > MOST {
                    self.broken = Some(here);
                    return None;
                }
                let packet = data.get(16..16 + held)?;
                self.packets += 1;
                take(Packet {
                    link,
                    at: seconds * 1_000_000_000 + part * fraction,
                    data: packet,
                    big,
                    interface: 0,
                });
                Some(16 + held)
            }
            Form::Pcapng {
                big,
                interfaces,
                before,
            } => {
                let kind = data.get(..4)?;
                if kind == [0x0A, 0x0D, 0x0D, 0x0A] {
                    // a section: its own byte order, its own interfaces
                    *big = match data.get(8..12)? {
                        [0x1A, 0x2B, 0x3C, 0x4D] => true,
                        [0x4D, 0x3C, 0x2B, 0x1A] => false,
                        _ => {
                            self.broken = Some(here);
                            return None;
                        }
                    };
                    *before = before.saturating_add(interfaces.len() as u32);
                    interfaces.clear();
                }
                let big = *big;
                let kind = u32_at(data, 0, big)?;
                let length = u32_at(data, 4, big)? as usize;
                if length < 12 || !length.is_multiple_of(4) || length > MOST {
                    self.broken = Some(here);
                    return None;
                }
                let block = data.get(..length)?;
                let body = &block[8..length - 4];
                let packet = match kind {
                    1 => {
                        let link = u32::from(u16_at(body, 0, big).unwrap_or(0));
                        let options = body.get(8..).unwrap_or(&[]);
                        let resolution = option(options, 9, big).and_then(|v| v.first());
                        let offset = option(options, 14, big).and_then(|v| {
                            let eight: [u8; 8] = v.try_into().ok()?;
                            Some(if big {
                                i64::from_be_bytes(eight)
                            } else {
                                i64::from_le_bytes(eight)
                            })
                        });
                        interfaces.push(Interface {
                            link,
                            resolution: resolution.copied().unwrap_or(6),
                            offset: offset.unwrap_or(0),
                            snap: u32_at(body, 4, big).unwrap_or(0),
                        });
                        see(link, &mut self.usb, &mut self.foreign);
                        None
                    }
                    // a packet; and the old form of one, its interface in two bytes
                    6 | 2 => (|| {
                        let interface = match kind {
                            6 => u32_at(body, 0, big)?,
                            _ => u32::from(u16_at(body, 0, big)?),
                        };
                        let high = u64::from(u32_at(body, 4, big)?);
                        let low = u64::from(u32_at(body, 8, big)?);
                        let held = u32_at(body, 12, big)? as usize;
                        let data = body.get(20..20usize.checked_add(held)?)?;
                        Some((interface, Some((high << 32) | low), data))
                    })(),
                    // a packet without a time, over the first interface
                    3 => (|| {
                        let length = u32_at(body, 0, big)? as usize;
                        let snap = interfaces.first()?.snap as usize;
                        let most = if snap == 0 { length } else { length.min(snap) };
                        let held = most.min(body.len() - 4);
                        Some((0, None, body.get(4..4 + held)?))
                    })(),
                    _ => None,
                };
                if let Some((number, stamp, data)) = packet {
                    if let Some(interface) = interfaces.get(number as usize) {
                        self.packets += 1;
                        take(Packet {
                            link: interface.link,
                            at: stamp.map_or(0, |stamp| interface.nanos(stamp)),
                            data,
                            big,
                            interface: before.saturating_add(number),
                        });
                    }
                }
                Some(length)
            }
        }
    }

    /// The file is read: why it cannot be used, where it cannot.
    pub fn finish(&self) -> Result<(), Refusal> {
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        if self.fed == 0 {
            return Err(Refusal::Empty);
        }
        if matches!(self.form, Form::Unknown) {
            return Err(other(&self.kept));
        }
        if !self.usb {
            return Err(self.foreign.map_or(Refusal::NoPackets, Refusal::Network));
        }
        if self.packets == 0 {
            return Err(Refusal::NoPackets);
        }
        Ok(())
    }

    /// Whether the file ends in the middle of a packet, or stops making sense.
    pub fn cut_off(&self) -> bool {
        !self.kept.is_empty() || self.broken.is_some()
    }

    pub fn packets(&self) -> u64 {
        self.packets
    }

    /// The bytes read so far.
    pub fn bytes(&self) -> u64 {
        self.fed
    }
}
