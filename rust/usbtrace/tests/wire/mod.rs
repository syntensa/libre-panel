//! What the tests put on the wire: transfers as a driver makes them, on a bus with a clock of
//! its own, and the files Wireshark would write of them (USBPcap's and usbmon's, as pcap and
//! as pcapng).
#![allow(dead_code)]

pub mod panels;

use std::sync::{Arc, Mutex};

use lp_devices::usb_link::{EndpointInfo, InterfaceInfo, UsbError, UsbIo, UsbResult};
use lp_usbtrace::{Outcome, Refusal};

pub const ISO: u8 = 0;
pub const INTERRUPT: u8 = 1;
pub const CONTROL: u8 = 2;
pub const BULK: u8 = 3;

#[derive(Clone, Debug)]
pub struct Shot {
    /// nanoseconds
    pub at: u64,
    pub address: u16,
    pub endpoint: u8,
    pub kind: u8,
    pub setup: Option<[u8; 8]>,
    pub data: Vec<u8>,
}

/// The bus: what went over it, and what time it is.
#[derive(Default)]
pub struct Bus {
    pub now: u64,
    pub shots: Vec<Shot>,
}

pub type Tape = Arc<Mutex<Bus>>;

pub fn put(tape: &Tape, address: u16, endpoint: u8, kind: u8, data: &[u8]) {
    let mut bus = tape.lock().unwrap();
    // (a transfer takes its time at high speed: some 40 MB a second, and a moment)
    // (whole microseconds: usbmon has no finer ones)
    bus.now += 50_000 + data.len() as u64 / 40 * 1000;
    let at = bus.now;
    bus.shots.push(Shot {
        at,
        address,
        endpoint,
        kind,
        setup: None,
        data: data.to_vec(),
    });
}

pub fn control(tape: &Tape, address: u16, setup: [u8; 8], data: &[u8]) {
    let mut bus = tape.lock().unwrap();
    bus.now += 100_000;
    let at = bus.now;
    bus.shots.push(Shot {
        at,
        address,
        endpoint: setup[0] & 0x80,
        kind: CONTROL,
        setup: Some(setup),
        data: data.to_vec(),
    });
}

pub fn pause(tape: &Tape, ms: u64) {
    tape.lock().unwrap().now += ms * 1_000_000;
}

/// (number, class, endpoints: address, type, packet size)
type Interface = (u8, (u8, u8, u8), Vec<(u8, u8, u16)>);

/// A device as it describes itself.
#[derive(Clone)]
pub struct Gadget {
    pub address: u16,
    pub ids: (u16, u16),
    pub class: (u8, u8, u8),
    pub maker: &'static str,
    pub name: &'static str,
    pub serial: &'static str,
    pub interfaces: Vec<Interface>,
}

impl Gadget {
    pub fn new(address: u16, ids: (u16, u16), name: &'static str) -> Gadget {
        Gadget {
            address,
            ids,
            class: (0, 0, 0),
            maker: "Maker",
            name,
            serial: "XJ-93b7Q",
            interfaces: Vec::new(),
        }
    }

    pub fn interface(mut self, class: (u8, u8, u8), endpoints: &[(u8, u8, u16)]) -> Gadget {
        let number = self.interfaces.len() as u8;
        self.interfaces.push((number, class, endpoints.to_vec()));
        self
    }

    /// A serial port's two interfaces.
    pub fn serial_port(address: u16, ids: (u16, u16), name: &'static str) -> Gadget {
        Gadget::new(address, ids, name)
            .interface((2, 2, 1), &[(0x81, 3, 8)])
            .interface((10, 0, 0), &[(0x02, 2, 64), (0x82, 2, 64)])
    }

    fn string(text: &str) -> Vec<u8> {
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [&[wide.len() as u8 + 2, 3][..], &wide].concat()
    }

    /// It is plugged in: what it is asked, and what it says.
    pub fn plug(&self, tape: &Tape) {
        let (v, p) = (self.ids.0.to_le_bytes(), self.ids.1.to_le_bytes());
        let c = self.class;
        let device = [
            18, 1, 0, 2, c.0, c.1, c.2, 64, v[0], v[1], p[0], p[1], 0x34, 0x12, 1, 2, 3, 1,
        ];
        let mut config = vec![9, 2, 0, 0, self.interfaces.len() as u8, 1, 0, 0x80, 50];
        for (number, class, endpoints) in &self.interfaces {
            config.extend_from_slice(&[9, 4, *number, 0, endpoints.len() as u8]);
            config.extend_from_slice(&[class.0, class.1, class.2, 0]);
            for (address, kind, size) in endpoints {
                config.extend_from_slice(&[7, 5, *address, *kind]);
                config.extend_from_slice(&size.to_le_bytes());
                config.push(1);
            }
        }
        let total = (config.len() as u16).to_le_bytes();
        config[2..4].copy_from_slice(&total);
        let ask = |value: u16, index: u16| {
            let (v, i) = (value.to_le_bytes(), index.to_le_bytes());
            [0x80, 6, v[0], v[1], i[0], i[1], 255, 0]
        };
        control(tape, self.address, ask(0x0100, 0), &device);
        control(tape, self.address, ask(0x0200, 0), &config[..9]);
        control(tape, self.address, ask(0x0200, 0), &config);
        for (n, text) in [(1, self.maker), (2, self.name), (3, self.serial)] {
            control(
                tape,
                self.address,
                ask(0x0300 | n, 0x409),
                &Self::string(text),
            );
        }
        control(tape, self.address, [0, 9, 1, 0, 0, 0, 0, 0], &[]);
        pause(tape, 20);
    }
}

/// What a made-up panel says to what it is sent: (endpoint, answer) for each.
pub type Says = Box<dyn FnMut(&Sent) -> Vec<(u8, Vec<u8>)> + Send>;

/// What was sent to it: over an endpoint, or as a control transfer's setup and data.
pub struct Sent<'a> {
    pub endpoint: u8,
    pub setup: Option<[u8; 8]>,
    pub data: &'a [u8],
}

/// A USB panel that is made up: what it is sent goes on the tape, and its answers.
pub struct Made {
    pub tape: Tape,
    pub gadget: Gadget,
    pub says: Says,
    waiting: Vec<(u8, Vec<u8>)>,
}

impl Made {
    pub fn new(tape: &Tape, gadget: &Gadget, says: Says) -> Box<Made> {
        Box::new(Made {
            tape: Arc::clone(tape),
            gadget: gadget.clone(),
            says,
            waiting: Vec::new(),
        })
    }

    fn kind(&self, endpoint: u8) -> u8 {
        let all = self.gadget.interfaces.iter().flat_map(|i| &i.2);
        let found = all.into_iter().find(|e| e.0 == endpoint);
        found.map_or(BULK, |e| if e.1 == 3 { INTERRUPT } else { BULK })
    }
}

impl UsbIo for Made {
    fn product(&mut self) -> String {
        self.gadget.name.to_string()
    }
    fn interfaces(&self) -> Vec<InterfaceInfo> {
        let endpoint = |e: &(u8, u8, u16)| EndpointInfo {
            address: e.0,
            max_packet: usize::from(e.2),
            interrupt: e.1 == 3,
        };
        let one = |i: &Interface| InterfaceInfo {
            number: i.0,
            class: i.1 .0,
            endpoints: i.2.iter().map(endpoint).collect(),
        };
        self.gadget.interfaces.iter().map(one).collect()
    }
    fn claim(&mut self, _: &[u8]) -> UsbResult<()> {
        Ok(())
    }
    fn write(&mut self, endpoint: u8, data: &[u8], _: u64) -> UsbResult<()> {
        put(
            &self.tape,
            self.gadget.address,
            endpoint,
            self.kind(endpoint),
            data,
        );
        let answers = (self.says)(&Sent {
            endpoint,
            setup: None,
            data,
        });
        self.waiting.extend(answers);
        Ok(())
    }
    fn read(&mut self, endpoint: u8, size: usize, _: u64) -> UsbResult<Vec<u8>> {
        let at = self.waiting.iter().position(|(e, _)| *e == endpoint);
        let (_, mut data) = self.waiting.remove(at.ok_or(UsbError::Timeout)?);
        data.truncate(size);
        put(
            &self.tape,
            self.gadget.address,
            endpoint,
            self.kind(endpoint),
            &data,
        );
        Ok(data)
    }
    fn control_out(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        data: &[u8],
        _: u64,
    ) -> UsbResult<()> {
        let setup = setup(request_type, request, value, index, data.len() as u16);
        control(&self.tape, self.gadget.address, setup, data);
        let answers = (self.says)(&Sent {
            endpoint: 0,
            setup: Some(setup),
            data,
        });
        self.waiting.extend(answers);
        Ok(())
    }
    fn control_in(
        &mut self,
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        length: u16,
        _: u64,
    ) -> UsbResult<Vec<u8>> {
        let setup = setup(request_type, request, value, index, length);
        let at = self.waiting.iter().position(|(e, _)| *e == 0x80);
        let data = at.map_or(vec![0; usize::from(length)], |at| self.waiting.remove(at).1);
        control(&self.tape, self.gadget.address, setup, &data);
        Ok(data)
    }
    fn release(&mut self) {}
}

pub fn setup(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> [u8; 8] {
    let (v, i, l) = (
        value.to_le_bytes(),
        index.to_le_bytes(),
        length.to_le_bytes(),
    );
    [request_type, request, v[0], v[1], i[0], i[1], l[0], l[1]]
}

/// A panel on a serial port, made up the same way: what it says comes as soon as it is asked.
pub struct Port {
    pub tape: Tape,
    pub address: u16,
    pub says: Says,
    waiting: Vec<u8>,
}

impl Port {
    pub fn open(tape: &Tape, gadget: &Gadget, baud: u32, says: Says) -> Box<Port> {
        let mut coding = baud.to_le_bytes().to_vec();
        coding.extend_from_slice(&[0, 0, 8]);
        control(tape, gadget.address, setup(0x21, 0x20, 0, 0, 7), &coding);
        control(tape, gadget.address, setup(0x21, 0x22, 3, 0, 0), &[]);
        Box::new(Port {
            tape: Arc::clone(tape),
            address: gadget.address,
            says,
            waiting: Vec::new(),
        })
    }
}

impl lp_devices::link::Link for Port {
    fn write(&mut self, data: &[u8]) -> lp_devices::base::Result<()> {
        put(&self.tape, self.address, 0x02, BULK, data);
        let sent = Sent {
            endpoint: 0x02,
            setup: None,
            data,
        };
        for (_, answer) in (self.says)(&sent) {
            put(&self.tape, self.address, 0x82, BULK, &answer);
            self.waiting.extend(answer);
        }
        Ok(())
    }
    fn read(&mut self, size: usize) -> lp_devices::base::Result<Vec<u8>> {
        let n = size.min(self.waiting.len());
        Ok(self.waiting.drain(..n).collect())
    }
    fn drain_input(&mut self) {
        self.waiting.clear();
    }
    fn close(&mut self) {}
}

pub fn nothing() -> Says {
    Box::new(|_| Vec::new())
}

// -- the files -----------------------------------------------------------------------------------

/// A packet of a file: its time and its bytes, and how long it was before it was cut.
struct Record {
    at: u64,
    data: Vec<u8>,
    whole: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    UsbPcap,
    /// 48 or 64 bytes of header
    UsbMon(usize),
}

/// How a file is written.
#[derive(Clone, Copy)]
pub struct File {
    pub kind: Kind,
    pub big: bool,
    pub pcapng: bool,
    /// the snapshot length: what a packet is cut to
    pub snap: usize,
}

pub const USBPCAP: File = File {
    kind: Kind::UsbPcap,
    big: false,
    pcapng: true,
    snap: 1 << 24,
};
pub const USBMON: File = File {
    kind: Kind::UsbMon(64),
    big: false,
    pcapng: false,
    snap: 1 << 24,
};

fn usbpcap(shot: &Shot, id: u64) -> Vec<Vec<u8>> {
    let comes_in = shot.endpoint & 0x80 != 0;
    let packet = |done: bool, stage: Option<u8>, data: &[u8]| {
        let mut out = vec![if stage.is_some() { 28 } else { 27 }, 0];
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(if shot.kind == CONTROL { 8u16 } else { 9 }).to_le_bytes());
        out.push(u8::from(done));
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&shot.address.to_le_bytes());
        out.push(shot.endpoint);
        out.push(shot.kind);
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend(stage);
        out.extend_from_slice(data);
        out
    };
    match shot.setup {
        Some(setup) if comes_in => vec![
            packet(false, Some(0), &setup),
            packet(true, Some(3), &shot.data),
        ],
        // (as newer versions write what goes out: behind its setup)
        Some(setup) => vec![
            packet(false, Some(0), &[&setup[..], &shot.data].concat()),
            packet(true, Some(3), &[]),
        ],
        None if comes_in => vec![packet(false, None, &[]), packet(true, None, &shot.data)],
        None => vec![packet(false, None, &shot.data), packet(true, None, &[])],
    }
}

fn usbmon(shot: &Shot, id: u64, header: usize, big: bool) -> Vec<Vec<u8>> {
    let comes_in = shot.endpoint & 0x80 != 0;
    let packet = |submit: bool, data: Option<&[u8]>| {
        let mut out = Vec::new();
        let mut n = |bytes: &[u8]| {
            let mut bytes = bytes.to_vec();
            if big {
                bytes.reverse();
            }
            out.extend(bytes);
        };
        n(&id.to_le_bytes());
        n(&[if submit { b'S' } else { b'C' }]);
        n(&[shot.kind]);
        n(&[shot.endpoint]);
        n(&[shot.address as u8]);
        n(&1u16.to_le_bytes());
        n(&[if submit && shot.setup.is_some() {
            0
        } else {
            b'-'
        }]);
        n(&[if data.is_some() { 0 } else { b'<' }]);
        n(&(shot.at / 1_000_000_000).to_le_bytes());
        n(&((shot.at % 1_000_000_000 / 1000) as u32).to_le_bytes());
        n(&(if submit { -115i32 } else { 0 }).to_le_bytes());
        n(&(shot.data.len() as u32).to_le_bytes());
        n(&(data.map_or(0, <[u8]>::len) as u32).to_le_bytes());
        out.extend(shot.setup.filter(|_| submit).unwrap_or_default());
        out.resize(header, 0);
        out.extend_from_slice(data.unwrap_or(&[]));
        out
    };
    if comes_in {
        vec![packet(true, None), packet(false, Some(&shot.data))]
    } else {
        vec![packet(true, Some(&shot.data)), packet(false, None)]
    }
}

pub fn write(shots: &[Shot], file: File) -> Vec<u8> {
    let mut records = Vec::new();
    for (n, shot) in shots.iter().enumerate() {
        let id = 0xFFFF_8000_0000_0000 + n as u64 % 64 * 0x100;
        let packets = match file.kind {
            Kind::UsbPcap => usbpcap(shot, id),
            Kind::UsbMon(header) => usbmon(shot, id, header, file.big),
        };
        for (n, mut data) in packets.into_iter().enumerate() {
            let whole = data.len();
            data.truncate(file.snap);
            records.push(Record {
                at: shot.at + n as u64 * 1000,
                data,
                whole,
            });
        }
    }
    let link: u32 = match file.kind {
        Kind::UsbPcap => 249,
        Kind::UsbMon(48) => 189,
        Kind::UsbMon(_) => 220,
    };
    let four = |n: u32| {
        if file.big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let two = |n: u16| {
        if file.big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut out = Vec::new();
    // (2026-12-22, as a capture has it)
    let day = 1_797_897_600u64;
    if !file.pcapng {
        out.extend(four(0xA1B2_C3D4));
        out.extend(two(2));
        out.extend(two(4));
        out.extend([0; 8]);
        out.extend(four(file.snap as u32));
        out.extend(four(link));
        for r in records {
            out.extend(four((day + r.at / 1_000_000_000) as u32));
            out.extend(four((r.at % 1_000_000_000 / 1000) as u32));
            out.extend(four(r.data.len() as u32));
            out.extend(four(r.whole as u32));
            out.extend(r.data);
        }
        return out;
    }
    let mut block = |kind: u32, body: &[u8]| {
        let length = 12 + body.len().div_ceil(4) * 4;
        out.extend(four(kind));
        out.extend(four(length as u32));
        out.extend_from_slice(body);
        out.resize(out.len() + body.len().div_ceil(4) * 4 - body.len(), 0);
        out.extend(four(length as u32));
    };
    // a section, with an option (the program's name), an interface that is not the panel's bus,
    // and the bus itself with time stamps of 100 ns, as Windows' are
    let mut section = [&four(0x1A2B_3C4D)[..], &two(1), &two(0), &[0xFF; 8]].concat();
    section.extend([&two(4)[..], &two(9), b"Dumpcap 4\0\0\0", &[0; 4]].concat());
    block(0x0A0D_0D0A, &section);
    let interface = |resolution: u8| {
        let mut body = [&two(link as u16)[..], &two(0), &four(file.snap as u32)].concat();
        body.extend([&two(2)[..], &two(3), b"usb\0"].concat());
        body.extend([&two(9)[..], &two(1), &[resolution, 0, 0, 0], &[0; 4]].concat());
        body
    };
    block(1, &interface(6));
    block(1, &interface(7));
    for r in records {
        let stamp = day * 10_000_000 + r.at / 100;
        let mut body = [
            &four(1)[..],
            &four((stamp >> 32) as u32),
            &four(stamp as u32),
        ]
        .concat();
        body.extend(four(r.data.len() as u32));
        body.extend(four(r.whole as u32));
        body.extend(r.data);
        block(6, &body);
    }
    // (statistics at the end: a block that is passed over)
    block(5, &[0; 12]);
    out
}

pub fn shots(tape: &Tape) -> Vec<Shot> {
    tape.lock().unwrap().shots.clone()
}

/// The file read, in pieces of an odd size.
pub fn read(file: &[u8]) -> Result<Outcome, Refusal> {
    let mut trace = lp_usbtrace::Trace::new();
    for piece in file.chunks(70_001) {
        trace.feed(piece);
    }
    if trace.again()? > 0 {
        for piece in file.chunks(70_001) {
            trace.feed(piece);
        }
    }
    let outcome = trace.finish();
    assert!(
        outcome.report.chars().count() <= 55_000,
        "a report too long for an issue"
    );
    Ok(outcome)
}

/// The tape as both systems capture it, read: the two reports say the same.
pub fn told(shots: &[Shot]) -> Outcome {
    let windows = read(&write(shots, USBPCAP)).unwrap();
    let linux = read(&write(shots, USBMON)).unwrap();
    let body = |o: &Outcome| {
        let from = o.report.find("\n**").unwrap_or(0);
        o.report[from..].to_string()
    };
    assert_eq!(body(&windows), body(&linux));
    windows
}
