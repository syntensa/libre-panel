//! Every driver of the project speaking to a panel that is made up, as its own tests have it:
//! opened, its brightness set, a real theme's picture shown, changed and shown again. What it
//! sent is on the tape.
#![allow(dead_code)]

use std::sync::OnceLock;
use std::time::Duration;

use lp_devices::driver::Driver;
use lp_devices::link::Link;
use lp_devices::models::find_model;
use lp_devices::ports::FoundPort;
use lp_devices::serial_panel::{RevA, RevB, RevD, SerialPanel, WeAct};
use lp_devices::turzx_packet;
use lp_pixels::{Filter, Image, Mode};

use super::{pause, put, Gadget, Made, Port, Says, Sent, Tape, BULK};

/// A panel as a test wants it told.
#[derive(Clone, Copy)]
pub struct Case {
    pub name: &'static str,
    /// the catalog's protocol and model
    pub protocol: &'static str,
    pub model: &'static str,
    /// a picture's kind and size, as the report says them
    pub picture: &'static str,
    pub speak: fn(&Tape, u16),
}

/// The picture of a built-in theme (Lumen v2, as the app lays it out for the 5").
fn theme() -> &'static Image {
    static THEME: OnceLock<Image> = OnceLock::new();
    THEME.get_or_init(|| {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/images/lumen-v2-five.png"
        );
        let data = std::fs::read(file).expect("the theme's picture");
        lp_decode::open(&data, Mode::RGB).expect("a PNG")
    })
}

/// The theme at a panel's size, `n` steps on: a bar in it has moved.
pub fn frame(size: (i64, i64), n: usize) -> Image {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mut frame = theme().resize(w, h, Filter::Bicubic, None, None).unwrap();
    for y in h / 2..h / 2 + 8 {
        for x in 10..20 + n * 10 {
            let at = (y * w + x) * 3;
            frame.as_bytes_mut()[at..at + 3].copy_from_slice(&[40, 220, 210]);
        }
    }
    frame
}

/// Whether this machine makes JPEGs (libjpeg; the drivers' own tests ask the same).
pub fn jpegs() -> bool {
    lp_decode::save_jpeg(&Image::new(Mode::RGB, 16, 16, &[1, 2, 3]), 90).is_ok()
}

/// The brightness, a whole picture, changed ones (a box of them where the driver sends parts),
/// the brightness again.
fn show(driver: &mut dyn Driver, tape: &Tape, size: (i64, i64)) {
    driver.set_brightness(60).unwrap();
    for n in 0..5 {
        let region = (n > 0).then_some((10, size.1 / 2, 20 + n * 10, size.1 / 2 + 8));
        driver.show(&frame(size, n as usize), region).unwrap();
        pause(tape, 40);
    }
    driver.set_brightness(30).unwrap();
}

fn landscape(model: &str) -> (i64, i64) {
    find_model(model).unwrap().size("landscape")
}

fn found(model: &str, serial: &str) -> FoundPort {
    FoundPort {
        device: "COM9".into(),
        model: find_model(model).unwrap(),
        serial_number: Some(serial.into()),
        candidates: Vec::new(),
    }
}

fn on_a_port(tape: &Tape, address: u16, model: &str, baud: u32, says: Says) -> Box<dyn Link> {
    let ids = find_model(model).unwrap().usb_ids[0];
    let gadget = Gadget::serial_port(address, ids, "UsbMonitor");
    gadget.plug(tape);
    Port::open(tape, &gadget, baud, says)
}

/// The answer `reply` to what begins with `start`.
fn answers(start: &'static [u8], endpoint: u8, reply: &'static [u8]) -> Says {
    Box::new(move |sent| match sent.data.starts_with(start) {
        true => vec![(endpoint, reply.to_vec())],
        false => Vec::new(),
    })
}

macro_rules! serial {
    ($tape:expr, $address:expr, $model:expr, $family:expr, $says:expr, $size:expr) => {{
        let link = on_a_port($tape, $address, $model, 115_200, $says);
        let mut panel = SerialPanel::new($family, find_model($model), true, "");
        panel
            .open_on(link, &found($model, ""), String::new())
            .unwrap();
        show(&mut panel, $tape, $size);
    }};
}

pub fn rev_a(tape: &Tape, address: u16) {
    // (a Turing 3.5" says nothing to HELLO)
    serial!(
        tape,
        address,
        "turing-3.5",
        RevA,
        super::nothing(),
        (480, 320)
    );
}

pub fn rev_a_5(tape: &Tape, address: u16) {
    let says = answers(&[69; 6], 0x82, &[2; 6]);
    serial!(tape, address, "usbpcmonitor-5", RevA, says, (800, 480));
}

pub fn rev_b(tape: &Tape, address: u16) {
    let says = answers(
        &[0xCA],
        0x82,
        &[0xCA, b'H', b'E', b'L', b'L', b'O', 0x0A, 0x11, 0, 0xCA],
    );
    let family = RevB {
        full_range: false,
        cooldown: Duration::ZERO,
    };
    serial!(tape, address, "xuanfang-3.5", family, says, (480, 320));
}

pub fn rev_d(tape: &Tape, address: u16) {
    serial!(
        tape,
        address,
        "kipye-3.5",
        RevD,
        super::nothing(),
        (480, 320)
    );
}

pub fn weact(tape: &Tape, address: u16) {
    let says = answers(&[0xC2], 0x82, b"\xC2V1.0\n");
    serial!(tape, address, "weact-3.5", WeAct, says, (480, 320));
}

pub fn weact_small(tape: &Tape, address: u16) {
    let says = answers(&[0xC2], 0x82, b"\xC2V1.0\n");
    serial!(tape, address, "weact-0.96", WeAct, says, (160, 80));
}

fn rev_c(tape: &Tape, address: u16, model: &'static str, hello: &'static [u8]) {
    let says: Says = Box::new(move |sent| {
        let full = |text: &[u8]| {
            let mut out = text.to_vec();
            out.resize(1024, 0);
            vec![(0x82, out)]
        };
        match sent.data[0] {
            0x01 => vec![(0x82, hello.to_vec())],
            0x96 => full(b"media_stop"),
            0xCF => full(b"needReSend:0|renderCnt:0"),
            _ if sent.data.len() > 900_000 => full(b"full_png_sucess"),
            _ => Vec::new(),
        }
    });
    let link = on_a_port(tape, address, model, 115_200, says);
    let mut panel = lp_devices::turing_rev_c::panel(find_model(model), true, "");
    panel.family.pauses = false;
    panel
        .open_on(link, &found(model, ""), String::new())
        .unwrap();
    show(&mut panel, tape, landscape(model));
}

pub fn rev_c_2(tape: &Tape, address: u16) {
    rev_c(tape, address, "turing-2.1", b"chs_5inch.dev1_rom1.87\0");
}
pub fn rev_c_5(tape: &Tape, address: u16) {
    rev_c(tape, address, "turing-5", b"chs_5inch.dev1_rom1.89\0");
}
pub fn rev_c_8(tape: &Tape, address: u16) {
    rev_c(tape, address, "turing-8", b"chs_8inch.dev1_rom1.90\0");
}
pub fn rev_c_88(tape: &Tape, address: u16) {
    rev_c(tape, address, "turing-8.8", b"chs_88inch.dev1_rom1.88\0");
}

fn ds916_of(tape: &Tape, address: u16, model: &str, said: &'static [u8]) {
    let says = answers(&[0xF0, 0xA5, 0x5A, 0x0F], 0x82, said);
    let link = on_a_port(tape, address, model, 115_200, says);
    let mut panel = lp_devices::jonsbo_ds916::Ds916::new(find_model(model), "");
    panel
        .open_on(link, &found(model, ""), String::new())
        .unwrap();
    show(&mut panel, tape, landscape(model));
}

pub fn ds916(tape: &Tape, address: u16) {
    ds916_of(tape, address, "jonsbo-ds916", b"VMAXB160462*1920S012345678");
}
pub fn ds360(tape: &Tape, address: u16) {
    ds916_of(tape, address, "jonsbo-ds360", b"VMAXC580720*1600S012345678");
}

fn hongtai_of(tape: &Tape, address: u16, model: &str, info: &'static str) {
    use lp_devices::hongtai::{HongtaiDisplay, Kind, Timing};
    let ids = find_model(model).unwrap().usb_ids[0];
    let framed = |command: u8, body: &[u8]| {
        let mut out = vec![0x55, 0xAA];
        out.extend_from_slice(&(body.len() as u16 + 7).to_le_bytes());
        out.push(command);
        out.extend_from_slice(body);
        let sum = out.iter().map(|b| u32::from(*b)).sum::<u32>() as u16;
        out.extend_from_slice(&sum.to_le_bytes());
        out
    };
    let says: Says = Box::new(move |sent| match (sent.data.get(..2), sent.data.get(4)) {
        (Some([0x55, 0xAA]), Some(6)) => vec![(0x82, framed(6, info.as_bytes()))],
        (Some([0x55, 0xAA]), Some(&c @ (0x15 | 0x26))) => vec![(0x82, framed(c, &[0]))],
        _ => Vec::new(),
    });
    let link = on_a_port(tape, address, model, 2_000_000, says);
    let short = Duration::from_millis(1);
    let timing = Timing {
        settle: short,
        live_every: Duration::from_secs(60),
        setup_answer: Duration::from_millis(200),
        first_light: short,
        first_live: short,
        rest: Duration::ZERO,
    };
    // (its own port each time: a MAJESTY's rests after it was let go)
    let port = format!("{model} at {address} {:?}", std::thread::current().id());
    let native = find_model(model).unwrap();
    let kind = Kind::of_usb(ids).unwrap();
    let size = (native.native_width, native.native_height);
    let (mut panel, _) =
        HongtaiDisplay::open(LinkBox(link), kind, Some(size), &port, timing).unwrap();
    panel.set_brightness(60).unwrap();
    for n in 0..4 {
        panel.show(&frame(size, n)).unwrap();
        pause(tape, 60);
    }
    panel.set_brightness(30).unwrap();
}

struct LinkBox(Box<dyn Link>);
impl Link for LinkBox {
    fn write(&mut self, data: &[u8]) -> lp_devices::base::Result<()> {
        self.0.write(data)
    }
    fn read(&mut self, size: usize) -> lp_devices::base::Result<Vec<u8>> {
        self.0.read(size)
    }
    fn drain_input(&mut self) {
        self.0.drain_input();
    }
    fn close(&mut self) {
        self.0.close();
    }
}

pub fn hongtai(tape: &Tape, address: u16) {
    let info =
        r#"{"width":480,"height":960,"model":"JL-Chill-480960","version":"1.4","sn":"QT55-1"}"#;
    hongtai_of(tape, address, "hongtai-480x960", info);
}
pub fn majesty(tape: &Tape, address: u16) {
    let info =
        r#"{"width":462,"height":1920,"model":"D215-NOR-FL7707N-9.16inch-hor","version":"3.1"}"#;
    hongtai_of(tape, address, "majesty-9.16", info);
}
pub fn majesty_bare(tape: &Tape, address: u16) {
    let info =
        r#"{"width":462,"height":1920,"model":"D215-NOR-FL7707N-9.16inch-hor","version":"2.7"}"#;
    hongtai_of(tape, address, "majesty-9.16", info);
}
pub fn majesty_v2(tape: &Tape, address: u16) {
    // (it says its own number first)
    let info = r#"{"cmd":"info","data":{"uid":"7316A1B2C3D4E5F60718","width":462,"height":1920,"model":"AW_F101-9.16","version":"5.3"}}"#;
    hongtai_of(tape, address, "majesty-9.16", info);
}

fn gadget(address: u16, model: &str, name: &'static str) -> Gadget {
    Gadget::new(address, find_model(model).unwrap().usb_ids[0], name)
}

const VENDOR: (u8, u8, u8) = (0xFF, 0, 0);
const HID: (u8, u8, u8) = (3, 0, 0);

pub fn lianli(tape: &Tape, address: u16) {
    let gadget = gadget(address, "lianli-universal-8.8", "LCD")
        .interface(VENDOR, &[(0x01, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    // (it takes any answer: none of what it asks here is read)
    let says: Says = Box::new(|_| {
        let mut reply = vec![10, 0xC8];
        reply.resize(512, 0);
        vec![(0x81, reply)]
    });
    let mut panel = lp_devices::lianli::LianLi::new(find_model("lianli-universal-8.8"));
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, landscape("lianli-universal-8.8"));
}

/// What Libre Panel's engine sends a TURZX panel in video mode: its packets are the drivers'
/// (turzx_packet.rs; engine/src/turzx.rs has the same, and tests/test_usb_capture.py lets the
/// engine itself speak), its video a stream whose first block says its size.
pub fn turzx_video(tape: &Tape, address: u16) {
    turzx_of(tape, address, "turing-9.2-usb", (480, 1920));
}

fn turzx_of(tape: &Tape, address: u16, model: &str, size: (u32, u32)) {
    let gadget =
        gadget(address, model, "TURZX").interface(VENDOR, &[(0x01, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    let mut stamp = 1000;
    let mut say = |command: u8, args: &[u8], payload: &[u8]| {
        stamp += 20;
        let mut data = turzx_packet::packet(command, args, stamp).unwrap().to_vec();
        data.extend_from_slice(payload);
        put(tape, address, 0x01, BULK, &data);
        let mut reply = vec![command, 0xC8];
        if command == 10 {
            reply.extend_from_slice(&[0; 6]);
            reply.extend_from_slice(b"turzx_0001_0015");
        }
        reply.resize(512, 0);
        put(tape, address, 0x81, BULK, &reply);
    };
    let png = lp_devices::turzx::transparent_layer((i64::from(size.0), i64::from(size.1))).unwrap();
    let length = |data: &[u8]| (data.len() as u32).to_be_bytes();
    say(10, &[], &[]);
    say(
        110,
        &[&[0, 0, 0, 21, 0, 0, 0, 0][..], b"usr/data/standby.h264"].concat(),
        &[],
    );
    say(111, &[], &[]);
    say(112, &[], &[]);
    say(14, &[61], &[]);
    say(102, &length(&png), &png);
    say(15, &[60], &[]);
    say(17, &[], &[]);
    for n in 0..60u32 {
        let block = block(size, n, 4000 + n as usize * 13);
        say(121, &length(&block), &block);
        if n % 2 == 1 {
            say(122, &[], &[]);
        }
        pause(tape, 19);
    }
    say(14, &[30], &[]);
    say(123, &[], &[]);
}

pub fn turzx_stills(tape: &Tape, address: u16) {
    let model = find_model("turing-5.2-usb").unwrap();
    let gadget = gadget(address, "turing-5.2-usb", "TURZX")
        .interface(VENDOR, &[(0x01, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    let say = |command: u8, args: &[u8], payload: &[u8]| {
        let mut data = turzx_packet::packet(command, args, 777).unwrap().to_vec();
        data.extend_from_slice(payload);
        put(tape, address, 0x01, BULK, &data);
        let mut reply = vec![command, 0xC8];
        reply.resize(512, 0);
        put(tape, address, 0x81, BULK, &reply);
    };
    say(10, &[], &[]);
    say(14, &[102], &[]);
    for n in 0..3 {
        let native = lp_devices::turzx::to_native(&frame((1280, 720), n));
        let jpeg = lp_devices::turzx::encode_jpeg(&native, 90, Some(model)).unwrap();
        say(101, &(jpeg.len() as u32).to_be_bytes(), &jpeg);
        pause(tape, 500);
    }
}

/// A block of H.264 as an encoder writes it, every 30th with the stream's headers: its
/// picture's bytes are any.
pub fn block(size: (u32, u32), n: u32, length: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if n.is_multiple_of(30) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend(sps(size));
        out.extend_from_slice(&[0, 0, 0, 1, 0x68, 0xCE, 0x3C, 0x80]);
        out.extend_from_slice(&[0, 0, 0, 1, 0x65]);
    } else {
        out.extend_from_slice(&[0, 0, 0, 1, 0x41]);
    }
    let mut seed = 0x9E37_79B9u32.wrapping_mul(n + 1);
    out.push(0x9A);
    while out.len() < length {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        out.push((seed >> 9) as u8 | 1);
    }
    out
}

/// An SPS of the high profile, level 4.0, for a picture of `size` (cropped to it).
fn sps((width, height): (u32, u32)) -> Vec<u8> {
    let mut bits: Vec<bool> = Vec::new();
    let golomb = |bits: &mut Vec<bool>, n: u32| {
        let n = n + 1;
        let long = 32 - n.leading_zeros();
        bits.extend((0..long - 1).map(|_| false));
        bits.extend((0..long).rev().map(|i| n >> i & 1 == 1));
    };
    let (across, down) = (width.div_ceil(16), height.div_ceil(16));
    golomb(&mut bits, 0); // its number
    golomb(&mut bits, 1); // 4:2:0
    golomb(&mut bits, 0);
    golomb(&mut bits, 0);
    bits.extend([false, false]);
    golomb(&mut bits, 0);
    golomb(&mut bits, 2);
    golomb(&mut bits, 1);
    bits.push(false);
    golomb(&mut bits, across - 1);
    golomb(&mut bits, down - 1);
    bits.extend([true, true]);
    let crop = (across * 16 - width, down * 16 - height);
    bits.push(crop != (0, 0));
    if crop != (0, 0) {
        for n in [0, crop.0 / 2, 0, crop.1 / 2] {
            golomb(&mut bits, n);
        }
    }
    bits.extend([false, true]);
    bits.resize(bits.len().div_ceil(8) * 8, false);
    let packed = bits
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |n, b| n << 1 | u8::from(*b)));
    let mut out = vec![0x67, 100, 0, 40];
    out.extend(packed);
    out
}

pub fn thermalright_686(tape: &Tape, address: u16) {
    let gadget = gadget(address, "thermalright-trofeo-6.86", "USBDISPLAY")
        .interface(HID, &[(0x01, 3, 512), (0x81, 3, 512)]);
    gadget.plug(tape);
    let says: Says = Box::new(|sent| {
        if sent.data[12] != 1 || sent.data[4] == 2 {
            return Vec::new();
        }
        let mut said = vec![0xDA, 0xDB, 0xDC, 0xDD, 1, 0x80];
        said.resize(512, 0);
        said[12] = 1;
        said[20..27].copy_from_slice(b"BP21940");
        vec![(0x81, said)]
    });
    let mut panel = lp_devices::thermalright::Trofeo::new(None);
    panel
        .open_on(Made::new(tape, &gadget, says), 0x5302)
        .unwrap();
    show(&mut panel, tape, (1280, 480));
}

fn trofeo_bar(tape: &Tape, address: u16, model: &str, kind: u8) {
    let gadget =
        gadget(address, model, "USBDISPLAY").interface(VENDOR, &[(0x01, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    let mut left = 0usize;
    let says: Says = Box::new(move |sent| {
        let mut said = vec![0x03, 0xFF];
        said.resize(512, 0);
        said[8] = 1;
        said[16..20].copy_from_slice(&[0xD1, 0x77, 0x4E, 0x9C]);
        said[20] = kind;
        said[24..28].copy_from_slice(&1920u32.to_le_bytes());
        said[28..32].copy_from_slice(&480u32.to_le_bytes());
        if sent.data[0] == 1 && left == 0 {
            let packets = usize::from(u16::from_le_bytes([sent.data[9], sent.data[10]]));
            left = packets.div_ceil(4) * 512 * 4;
        }
        left = left.saturating_sub(sent.data.len());
        match left {
            0 => vec![(0x81, said)],
            _ => Vec::new(),
        }
    });
    let mut panel = lp_devices::thermalright::Trofeo::new(None);
    panel
        .open_on(Made::new(tape, &gadget, says), 0x5408)
        .unwrap();
    show(&mut panel, tape, landscape(model));
}

pub fn thermalright_916(tape: &Tape, address: u16) {
    trofeo_bar(tape, address, "thermalright-trofeo-9.16", 1);
}
pub fn thermalright_113(tape: &Tape, address: u16) {
    trofeo_bar(tape, address, "thermalright-trofeo-11.3", 5);
}

pub fn thermaltake(tape: &Tape, address: u16) {
    let gadget = gadget(address, "thermaltake-lcd-6", "LCD")
        .interface(HID, &[(0x01, 3, 1024), (0x81, 3, 1024)]);
    gadget.plug(tape);
    let says: Says = Box::new(|sent| match sent.data[0] {
        0x5A => vec![(0x81, b"HTTP/1.1 200 OK\r\n\r\n".to_vec())],
        _ => Vec::new(),
    });
    let mut panel = lp_devices::thermaltake::Thermaltake::new(None);
    panel.pause_s = 0.0;
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, (1480, 720));
}

pub fn aigo(tape: &Tape, address: u16) {
    let gadget = gadget(address, "aigo-xingcanchen", "Aigo USB Device")
        .interface(HID, &[(0x01, 3, 1024), (0x81, 3, 1024)]);
    gadget.plug(tape);
    let says: Says = Box::new(|sent| {
        let Some(text) = lp_devices::aigo::unframed(sent.data).filter(|_| sent.data[0] == 0x5A)
        else {
            return Vec::new();
        };
        let number = text
            .lines()
            .find_map(|line| line.strip_prefix("SeqNumber="));
        let number: i64 = number.unwrap().parse().unwrap();
        let body = if text.starts_with("POST conn") {
            r#"{"sn":"ZK81-7","realtimeDisplay":0}"#
        } else {
            ""
        };
        let answer = format!("1 200\r\nAckNumber={}\r\n\r\n{body}", number + 1);
        let mut report = lp_devices::aigo::framed(&answer).unwrap();
        report.resize(1024, 0);
        vec![(0x81, report)]
    });
    let mut panel = lp_devices::aigo::Aigo::new(None);
    panel.set_clock(|| 1_795_600_000.123, 0.0);
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, (1920, 462));
}

pub fn beada(tape: &Tape, address: u16) {
    let gadget = gadget(address, "beadapanel-6", "BeadaPanel")
        .interface(VENDOR, &[(0x01, 2, 512), (0x02, 2, 512), (0x82, 2, 512)]);
    gadget.plug(tape);
    let says: Says = Box::new(|sent| {
        if !sent.data.starts_with(b"STATUS-LINK") || sent.data[12] != 1 {
            return Vec::new();
        }
        let mut said = lp_devices::beada::status_message(1, &[0; 80]);
        let info = &mut said[20..];
        info[..2].copy_from_slice(&711u16.to_le_bytes());
        (info[2], info[5], info[78]) = (2, 2, 100);
        info[6..22].copy_from_slice(b"BEADA-0077-SN-91");
        info[70..72].copy_from_slice(&1280u16.to_le_bytes());
        info[72..74].copy_from_slice(&480u16.to_le_bytes());
        vec![(0x82, said)]
    });
    let mut panel = lp_devices::beada::Beada::new(None, 100);
    panel.settle_s = 0.0;
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, (1280, 480));
}

fn kraken(tape: &Tape, address: u16, model: &str, product: u16, firmware: u8) {
    let gadget = gadget(address, model, "NZXT Kraken")
        .interface(VENDOR, &[(0x02, 2, 512)])
        .interface(HID, &[(0x01, 3, 64), (0x81, 3, 64)]);
    gadget.plug(tape);
    let side = find_model(model).unwrap().native_width as u16;
    let says: Says = Box::new(move |sent| {
        if sent.endpoint != 0x01 {
            return Vec::new();
        }
        let mut said = vec![sent.data[0] + 1, sent.data[1]];
        said.resize(64, 0);
        said[14] = u8::from(sent.data[..2] != [0x32, 0x02]);
        match sent.data[..2] {
            [0x10, 0x01] => said[17..20].copy_from_slice(&[firmware, 5, 11]),
            [0x30, 0x01] => {
                said[20..22].copy_from_slice(&side.to_le_bytes());
                said[22..24].copy_from_slice(&side.to_le_bytes());
                said[24] = 60;
            }
            _ => {}
        }
        // (the cooler's own status in between)
        let mut status = vec![0x75, 0x01, 0x22, 0x33];
        status.resize(64, 7);
        vec![(0x81, status), (0x81, said)]
    });
    let mut panel = lp_devices::nzxt::Kraken::new(None, 100);
    panel.hidraw = false;
    panel.pauses = false;
    let place = ("1".into(), address as u8);
    panel
        .open_on(Made::new(tape, &gadget, says), product, place)
        .unwrap();
    show(&mut panel, tape, (i64::from(side), i64::from(side)));
}

pub fn kraken_z(tape: &Tape, address: u16) {
    kraken(tape, address, "nzxt-kraken-z", 0x3008, 1);
}
pub fn kraken_elite(tape: &Tape, address: u16) {
    kraken(tape, address, "nzxt-kraken-elite-2024", 0x3012, 1);
}
pub fn kraken_2023(tape: &Tape, address: u16) {
    kraken(tape, address, "nzxt-kraken-2023", 0x300E, 2);
}

pub fn valkyrie(tape: &Tape, address: u16) {
    let gadget = gadget(address, "valkyrie-b360gt-vk", "Vk-Copl-08")
        .interface(VENDOR, &[(0x02, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    let mut pixels = 0usize;
    let says: Says = Box::new(move |sent| {
        if pixels > 0 {
            pixels = pixels.saturating_sub(sent.data.len());
            return Vec::new();
        }
        if sent.data.is_empty() {
            return Vec::new();
        }
        let command = u16::from_le_bytes([sent.data[0], sent.data[1]]);
        let mut body = vec![0u8; 4];
        if command == 1 {
            body.clear();
            for n in [0x0Eu32, 16, 960, 480, 480, 0x4009_0420, 460_800] {
                body.extend_from_slice(&n.to_le_bytes());
            }
        }
        if command == 0x1001 {
            pixels = 460_800;
        }
        vec![(0x81, lp_devices::valkyrie::request(command | 0x8000, &body))]
    });
    let mut panel = lp_devices::valkyrie::Valkyrie::new(None);
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, (480, 480));
}

fn udisp_of(tape: &Tape, address: u16, name: &'static str) {
    let gadget = gadget(address, "waveshare-2.8-udisp", name)
        .interface(VENDOR, &[(0x01, 2, 512), (0x81, 2, 512)]);
    gadget.plug(tape);
    let options = lp_devices::udisp::Options {
        jpeg: "4:4:4".into(),
        jpeg_quality: 90,
        fps: 60,
    };
    let mut panel = lp_devices::udisp::Udisp::new(options, None);
    panel
        .open_on(Made::new(tape, &gadget, super::nothing()))
        .unwrap();
    show(&mut panel, tape, (480, 480));
}

pub fn udisp(tape: &Tape, address: u16) {
    udisp_of(tape, address, "t113udisp1_R480x480_Ejpg5_Ergb16_Ergb32");
}
pub fn udisp_raw(tape: &Tape, address: u16) {
    udisp_of(tape, address, "esp32s3_R480x480_Ergb16_Ejpg5");
}

fn ms9132(tape: &Tape, address: u16, model: &str, serial: &'static [u8; 32]) {
    let native = find_model(model).unwrap();
    let gadget = gadget(address, model, "USB Display")
        .interface(HID, &[(0x83, 3, 8)])
        .interface(VENDOR, &[])
        .interface(VENDOR, &[])
        .interface(VENDOR, &[(0x04, 2, 512)]);
    gadget.plug(tape);
    let (w, h) = (native.native_width as u32, native.native_height as u32);
    let mut edid = [0u8; 128];
    edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    edid[12..16].copy_from_slice(b"\x91\x92\x93\x94"); // (its serial number)
    (edid[0x38], edid[0x3A]) = (w as u8, (w >> 4) as u8 & 0xF0);
    (edid[0x3B], edid[0x3D]) = (h as u8, (h >> 4) as u8 & 0xF0);
    let says: Says = Box::new(move |sent| {
        let d = sent.data;
        if sent.setup.is_none() || d.len() != 8 || matches!(d[0], 0xA6 | 0xB6 | 0xC6) {
            return Vec::new();
        }
        let answer = match d[..3] {
            [0xB5, 0xC0, at] => {
                let at = usize::from(at);
                [&d[..3], &edid[at..at + 4], &[0]].concat()
            }
            [0xF5, ..] => {
                let at = usize::from(d[3] - 0xE0);
                serial[at..at + 8].to_vec()
            }
            _ => [&d[..3], &[1, 0, 0, 0, 0]].concat(),
        };
        vec![(0x80, answer)]
    });
    let mut panel = lp_devices::ms9132::Ms9132::new(Some(native)).without_pauses();
    panel.open_on(Made::new(tape, &gadget, says)).unwrap();
    show(&mut panel, tape, native.size("landscape"));
}

pub fn ms9132_ds339(tape: &Tape, address: u16) {
    ms9132(tape, address, "jonsbo-ds339", b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF");
}
pub fn ms9132_vmax(tape: &Tape, address: u16) {
    ms9132(tape, address, "vmax-4.6", b"\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF");
}
pub fn ms9132_vk03(tape: &Tape, address: u16) {
    ms9132(
        tape,
        address,
        "valkyrie-vk03-6.2",
        b"\x5A\xA5\x1AMCVKC030360*0960SWQ7K5\0\0\0\0\0\0\0",
    );
}

/// The three screens of a ZC-360, at three addresses.
pub fn zc360(tape: &Tape, address: u16) {
    use lp_devices::jonsbo_zc360::{command_packet, Candidate, Zc360};
    let mut screens = Vec::new();
    for n in 0..3u16 {
        let gadget = gadget(address + n, "jonsbo-zc360", "TURZX-338inch-r")
            .interface(VENDOR, &[(0x02, 2, 512), (0x82, 2, 512)]);
        gadget.plug(tape);
        let mut writes = 0;
        let says: Says = Box::new(move |sent| {
            let state = match sent.data.len() {
                32 => 0x10,
                _ => {
                    writes += 1;
                    if writes % 90 != 0 {
                        return Vec::new();
                    }
                    if writes == 90 {
                        0x60
                    } else {
                        0x62
                    }
                }
            };
            // (an answer is laid out as a command is)
            vec![(0x82, command_packet(state, 0))]
        });
        screens.push(Candidate {
            io: Made::new(tape, &gadget, says),
            serial: format!("screen {n}"),
            place: format!("made-up:{address}.{n}.{:?}", std::thread::current().id()),
            position: ("1".into(), vec![1, n as u8], (address + n) as u8),
        });
    }
    let mut panel = Zc360::new(None, "", 100);
    panel.pauses = false;
    panel.open_among(screens).unwrap();
    show(&mut panel, tape, (1920, 180));
}

pub fn lianli_ring(tape: &Tape, address: u16) {
    use lp_devices::lianli_ring::{Ring, LEDS};
    let gadget = Gadget::new(address, (0x0416, 0x8050), "LianLi-LED")
        .interface(VENDOR, &[(0x01, 2, 64), (0x81, 2, 64)]);
    gadget.plug(tape);
    let says: Says = Box::new(|sent: &Sent| match sent.data[0] {
        0x10 => {
            let mut said = vec![0x10, 1, 3];
            said.resize(64, 0);
            vec![(0x81, said)]
        }
        _ => Vec::new(),
    });
    let mut ring = Ring::with(Made::new(tape, &gadget, says)).unwrap();
    for n in 0..60u8 {
        ring.show(&[[n, 80, 200]; LEDS]).unwrap();
        pause(tape, 40);
    }
}

pub fn waveshare(tape: &Tape, address: u16) {
    let gadget = Gadget::serial_port(address, (0x1D6B, 0x0104), "Virtual Serial Port");
    gadget.plug(tape);
    let mut port = Port::open(tape, &gadget, 115_200, super::nothing());
    let send = |port: &mut Port, command: u32, payload: &[u8]| {
        let mut out = b"AA551234 FIXEDCMDHEAD ".to_vec();
        for n in [0, command, payload.len() as u32, 0x1234_5678] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        out.extend_from_slice(payload);
        port.write(&out).unwrap();
    };
    send(&mut port, 0, b"");
    send(&mut port, 4, b"128");
    for _ in 0..40 {
        send(&mut port, 1, &[0; 400]);
        pause(tape, 1000);
    }
}

/// Every driver, and what must be said of it.
pub const ALL: &[Case] = &[
    Case {
        name: "Turing 3.5\", revision A",
        protocol: "serial-a",
        model: "turing-3.5",
        picture: "RGB565, little endian, 480 x 320",
        speak: rev_a,
    },
    Case {
        name: "UsbPCMonitor 5\"",
        protocol: "serial-a",
        model: "usbpcmonitor-5",
        picture: "RGB565, little endian, 800 x 480",
        speak: rev_a_5,
    },
    Case {
        name: "XuanFang, revision B",
        protocol: "serial-b",
        model: "xuanfang-3.5",
        picture: "RGB565, big endian, 480 x 320",
        speak: rev_b,
    },
    Case {
        name: "Kipye, revision D",
        protocol: "serial-d",
        model: "kipye-3.5",
        picture: "RGB565, big endian, 320 x 480",
        speak: rev_d,
    },
    Case {
        name: "WeAct 3.5\"",
        protocol: "serial-weact",
        model: "weact-3.5",
        picture: "RGB565, little endian, 480 x 320",
        speak: weact,
    },
    Case {
        name: "WeAct 0.96\"",
        protocol: "serial-weact",
        model: "weact-0.96",
        picture: "RGB565, little endian, 160 x 80",
        speak: weact_small,
    },
    Case {
        name: "Turing 2.1\", revision C",
        protocol: "serial-c",
        model: "turing-2.1",
        picture: "BGRA, 4 bytes a pixel, 480 x 480",
        speak: rev_c_2,
    },
    Case {
        name: "Turing 5\", revision C",
        protocol: "serial-c",
        model: "turing-5",
        picture: "BGRA, 4 bytes a pixel, 800 x 480",
        speak: rev_c_5,
    },
    Case {
        name: "Turing 8\", revision C",
        protocol: "serial-c",
        model: "turing-8",
        picture: "BGRA, 4 bytes a pixel, 800 x 1280",
        speak: rev_c_8,
    },
    Case {
        name: "Turing 8.8\", revision C",
        protocol: "serial-c",
        model: "turing-8.8",
        picture: "BGRA, 4 bytes a pixel, 480 x 1920",
        speak: rev_c_88,
    },
    Case {
        name: "TURZX 9.2\", video",
        protocol: "usb-turing",
        model: "turing-9.2-usb",
        picture: "H.264 (high), 480 x 1920",
        speak: turzx_video,
    },
    Case {
        name: "TURZX 5.2\", JPEG",
        protocol: "usb-turing",
        model: "turing-5.2-usb",
        picture: "JPEG (4:4:4), 720 x 1280",
        speak: turzx_stills,
    },
    Case {
        name: "Lian Li 8.8\"",
        protocol: "usb-lianli",
        model: "lianli-universal-8.8",
        picture: "480 x 1920",
        speak: lianli,
    },
    Case {
        name: "JONSBO ZC-360",
        protocol: "usb-jonsbo",
        model: "jonsbo-zc360",
        picture: "BGR888, 180 x 640",
        speak: zc360,
    },
    Case {
        name: "JONSBO DS916",
        protocol: "serial-jonsbo",
        model: "jonsbo-ds916",
        picture: "462 x 1920",
        speak: ds916,
    },
    Case {
        name: "JONSBO DS360",
        protocol: "serial-jonsbo",
        model: "jonsbo-ds360",
        picture: "720 x 1600",
        speak: ds360,
    },
    Case {
        name: "JONSBO DS339",
        protocol: "usb-ms9132",
        model: "jonsbo-ds339",
        picture: "BGR888, 376 x 960",
        speak: ms9132_ds339,
    },
    Case {
        name: "VMAX 4.6\"",
        protocol: "usb-ms9132",
        model: "vmax-4.6",
        picture: "BGR888, 320 x 960",
        speak: ms9132_vmax,
    },
    Case {
        name: "Valkyrie VK03",
        protocol: "usb-ms9132",
        model: "valkyrie-vk03-6.2",
        picture: "UYVY (4:2:2), 2 bytes a pixel, 360 x 960",
        speak: ms9132_vk03,
    },
    Case {
        name: "Hongtai",
        protocol: "serial-hongtai",
        model: "hongtai-480x960",
        picture: "480 x 960",
        speak: hongtai,
    },
    Case {
        name: "MAJESTY",
        protocol: "serial-hongtai",
        model: "majesty-9.16",
        picture: "462 x 1920",
        speak: majesty,
    },
    Case {
        name: "MAJESTY, firmware 2.7",
        protocol: "serial-hongtai",
        model: "majesty-9.16",
        picture: "462 x 1920",
        speak: majesty_bare,
    },
    Case {
        name: "9.16\" V2",
        protocol: "serial-hongtai",
        model: "majesty-9.16",
        picture: "462 x 1920",
        speak: majesty_v2,
    },
    Case {
        name: "Trofeo Vision 6.86\"",
        protocol: "usb-thermalright",
        model: "thermalright-trofeo-6.86",
        picture: "JPEG (4:2:0), 1280 x 480",
        speak: thermalright_686,
    },
    Case {
        name: "Trofeo Vision 9.16\"",
        protocol: "usb-thermalright",
        model: "thermalright-trofeo-9.16",
        picture: "JPEG (4:2:0), 1920 x 462",
        speak: thermalright_916,
    },
    Case {
        name: "Trofeo Vision 11.3\"",
        protocol: "usb-thermalright",
        model: "thermalright-trofeo-11.3",
        picture: "JPEG (4:2:0), 1920 x 440",
        speak: thermalright_113,
    },
    Case {
        name: "Thermaltake 6\"",
        protocol: "usb-thermaltake",
        model: "thermaltake-lcd-6",
        picture: "1480 x 720",
        speak: thermaltake,
    },
    Case {
        name: "AIGO",
        protocol: "usb-aigo",
        model: "aigo-xingcanchen",
        picture: "1920 x 462",
        speak: aigo,
    },
    Case {
        name: "BeadaPanel 6",
        protocol: "usb-beada",
        model: "beadapanel-6",
        picture: "RGB565, little endian, 1280 x 480",
        speak: beada,
    },
    Case {
        name: "Kraken Z",
        protocol: "usb-nzxt",
        model: "nzxt-kraken-z",
        picture: "RGB and a byte of 0, 4 bytes a pixel, 320 x 320",
        speak: kraken_z,
    },
    Case {
        name: "Kraken Elite 2024",
        protocol: "usb-nzxt",
        model: "nzxt-kraken-elite-2024",
        picture: "RGB and a byte of 0, 4 bytes a pixel, 640 x 640",
        speak: kraken_elite,
    },
    Case {
        name: "Kraken 2023, firmware 2",
        protocol: "usb-nzxt",
        model: "nzxt-kraken-2023",
        picture: "RGB565, big endian, 240 x 240",
        speak: kraken_2023,
    },
    Case {
        name: "Valkyrie B360-GT VK",
        protocol: "usb-valkyrie",
        model: "valkyrie-b360gt-vk",
        picture: "BGR565, little endian, 480 x 480",
        speak: valkyrie,
    },
    Case {
        name: "udisp, JPEG",
        protocol: "usb-udisp",
        model: "waveshare-2.8-udisp",
        picture: "JPEG (4:4:4), 480 x 480",
        speak: udisp,
    },
    Case {
        name: "udisp, RGB565",
        protocol: "usb-udisp",
        model: "waveshare-2.8-udisp",
        picture: "RGB565, little endian, 480 x 480",
        speak: udisp_raw,
    },
];

/// Whether a case needs JPEGs made.
pub fn is_jpeg(case: &Case) -> bool {
    !["RGB565", "BGR", "H.264", "UYVY", "RGB and"]
        .iter()
        .any(|raw| case.picture.contains(raw))
        || case.protocol == "usb-lianli"
}

/// The driver of a case spoken to by a panel at `address`: what went over the wire; None where
/// it needs JPEGs and none can be made here.
pub fn spoken(case: &Case, address: u16) -> Option<Vec<super::Shot>> {
    if is_jpeg(case) && !jpegs() {
        return None;
    }
    let tape = Tape::default();
    (case.speak)(&tape, address);
    Some(super::shots(&tape))
}
