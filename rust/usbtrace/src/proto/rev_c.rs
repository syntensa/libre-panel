//! The Turing family's revision C (serial, rust/devices' turing_rev_c.rs): commands of 250
//! bytes, a whole picture as bare pixels, and boxes. A box is a list of runs of pixels, each
//! with its place in the framebuffer and its width: Libre Panel writes the rows of a rectangle
//! so, the maker's program the pixels that changed and no others.

use super::{said, u16be, u32be, Event, Reader, Told};
use crate::log::{Known, Log};
use crate::picture::{Form, Pixels};
use crate::report::{count, thousands};
use crate::shown::find;

const BLOCK: usize = 250;

/// A long message as it goes over the wire: cut into 249 bytes and a zero, the last 250 filled
/// up with zeros.
#[derive(Default)]
struct Cut {
    /// the message's own bytes
    length: usize,
    /// whether it is cut at all (a box of one block is not)
    cut: bool,
    /// its bytes on the wire, and how many of them came
    total: usize,
    at: usize,
}

impl Cut {
    fn new(length: usize, cut: bool) -> Cut {
        let zeros = if cut {
            length.saturating_sub(1) / (BLOCK - 1)
        } else {
            0
        };
        Cut {
            length,
            cut,
            total: (length + zeros).next_multiple_of(BLOCK),
            at: 0,
        }
    }

    /// How many of its first `at` bytes on the wire are the message's own.
    fn own(&self, at: usize) -> usize {
        let zeros = if self.cut { at / BLOCK } else { 0 };
        (at - zeros).min(self.length)
    }

    fn done(&self) -> bool {
        self.at >= self.total
    }

    /// The next of it in `data`: `each` gets the message's own bytes. What is left after it.
    fn take<'a>(&mut self, mut data: &'a [u8], mut each: impl FnMut(&[u8])) -> &'a [u8] {
        while !self.done() && !data.is_empty() {
            let own = self.length - self.own(self.at);
            let place = self.at % BLOCK;
            if own == 0 {
                // (what is no zero fills nothing up: the next command)
                let left = (self.total - self.at).min(data.len());
                let zeros = data[..left].iter().take_while(|b| **b == 0).count();
                self.at = if zeros < left {
                    self.total
                } else {
                    self.at + zeros
                };
                data = &data[zeros..];
                continue;
            }
            if self.cut && place == BLOCK - 1 {
                self.at += 1;
                data = &data[1..];
                continue;
            }
            let room = if self.cut { BLOCK - 1 - place } else { own };
            let here = own.min(room).min(data.len());
            each(&data[..here]);
            self.at += here;
            data = &data[here..];
        }
        data
    }

    /// `missing` bytes that the capture did not keep: how many of the message's own are among
    /// them.
    fn skip(&mut self, missing: usize) -> usize {
        let before = self.own(self.at);
        self.at = (self.at + missing).min(self.total);
        self.own(self.at) - before
    }
}

/// A box's runs, read with pixels of `bytes` each: a place of 3 bytes and a width of 2, or the
/// place with 0x80 on it and one pixel; then the pixels.
struct Runs {
    bytes: usize,
    /// how many pixels a row of the framebuffer has, where a whole picture said so
    stride: Option<usize>,
    head: Vec<u8>,
    left: usize,
    /// they are not this; or what the capture did not keep hides it
    wrong: bool,
    count: u64,
    widest: usize,
    /// every run as wide as the first and as far from the one before: a rectangle
    first: Option<(usize, usize)>,
    last: usize,
    step: Option<usize>,
    even: bool,
    columns: (usize, usize),
    rows: (usize, usize),
    blank: bool,
}

impl Runs {
    fn new(bytes: usize, stride: Option<usize>) -> Runs {
        Runs {
            bytes,
            stride,
            head: Vec::new(),
            left: 0,
            wrong: false,
            count: 0,
            widest: 0,
            first: None,
            last: 0,
            step: None,
            even: true,
            columns: (usize::MAX, 0),
            rows: (usize::MAX, 0),
            blank: true,
        }
    }

    fn feed(&mut self, mut data: &[u8]) {
        while !data.is_empty() && !self.wrong {
            if self.left > 0 {
                let here = self.left.min(data.len());
                self.blank &= data[..here].iter().all(|b| *b == 0);
                self.left -= here;
                data = &data[here..];
                continue;
            }
            self.head.push(data[0]);
            data = &data[1..];
            let alone = self.head[0] & 0x80 != 0;
            if self.head.len() < if alone { 3 } else { 5 } {
                continue;
            }
            let place = (u32be(&[&[0], &self.head[..3]].concat(), 0)) & 0x7F_FFFF;
            let width = if alone { 1 } else { u16be(&self.head, 3) };
            self.head.clear();
            self.run(place, width);
        }
    }

    fn run(&mut self, place: usize, width: usize) {
        if width == 0 || width > 4096 {
            self.wrong = true;
            return;
        }
        self.left = width * self.bytes;
        self.count += 1;
        self.widest = self.widest.max(width);
        match self.first {
            None => self.first = Some((place, width)),
            Some((_, first)) => {
                let step = place.checked_sub(self.last);
                self.even &= width == first && step.is_some();
                self.even &= self.step.is_none_or(|known| Some(known) == step);
                self.step = self.step.or(step);
            }
        }
        self.last = place;
        if let Some(stride) = self.stride {
            let (row, column) = (place / stride, place % stride);
            self.columns.0 = self.columns.0.min(column);
            self.columns.1 = self.columns.1.max(column + width);
            self.rows.0 = self.rows.0.min(row);
            self.rows.1 = self.rows.1.max(row + 1);
        }
    }

    fn skip(&mut self, bytes: usize) {
        if bytes > self.left {
            self.wrong = true;
        }
        self.left = self.left.saturating_sub(bytes);
    }

    /// Whether the box is nothing but such runs.
    fn fits(&self) -> bool {
        !self.wrong && self.left == 0 && self.head.is_empty() && self.count > 0
    }

    /// How large the box is: from its first pixel to its last where the framebuffer's rows are
    /// known.
    fn size(&self) -> (u32, u32) {
        match self.stride {
            Some(_) => (
                (self.columns.1 - self.columns.0) as u32,
                (self.rows.1 - self.rows.0) as u32,
            ),
            None => (self.widest as u32, self.count as u32),
        }
    }
}

/// A box under way: its bytes, the runs in them, and its last two bytes, EF 69.
struct Boxed {
    at: f64,
    cut: Cut,
    bytes: usize,
    fed: usize,
    ways: [Runs; 2],
    end: Vec<u8>,
    gap: bool,
}

enum Now {
    Nothing,
    Picture(Cut),
    Box(Box<Boxed>),
}

pub struct RevC {
    now: Now,
    asked: bool,
    stride: Option<usize>,
    /// the pixels of the boxes so far, for one that the capture did not keep whole
    form: Option<Pixels>,
    /// the boxes that are no rectangle: how many, the most runs and the most bytes in one
    loose: (u64, u64, usize),
    /// the boxes with nothing in them
    empty: u64,
}

impl Default for RevC {
    fn default() -> RevC {
        RevC {
            now: Now::Nothing,
            asked: false,
            stride: None,
            form: None,
            loose: (0, 0, 0),
            empty: 0,
        }
    }
}

/// The whole frames the family's panels are sent: (bytes, width, height as the pixels lie,
/// the model).
const FRAMES_C: [(usize, u32, u32, &str); 4] = [
    (921_600, 480, 480, "turing-2.1"),
    (1_536_000, 800, 480, "turing-5"),
    (3_686_400, 480, 1920, "turing-8.8"),
    (4_096_000, 800, 1280, "turing-8"),
];

fn name_of(command: u8) -> (&'static str, Known) {
    match command {
        0x01 => ("HELLO", Known::Sent),
        0x79 => ("STOP_VIDEO", Known::Sent),
        0x7B => ("SET_BRIGHTNESS", Known::Sent),
        0x7D => ("OPTIONS (it stores the panel's settings)", Known::NotSent),
        0x81 => (
            "81 (the 8\" alone gets it; what it sets is not known)",
            Known::Sent,
        ),
        0x83 => ("TURNOFF / TURNON", Known::NotSent),
        0x84 => ("RESTART", Known::NotSent),
        0x86 => ("PRE_UPDATE_BITMAP", Known::Sent),
        0x96 => ("STOP_MEDIA", Known::Sent),
        0xC8 => ("DISPLAY_BITMAP", Known::Sent),
        0xCC => ("UPDATE_BITMAP", Known::Sent),
        0xCF => ("QUERY_STATUS", Known::Sent),
        _ => ("", Known::New),
    }
}

impl RevC {
    /// The box is whole: what was in it.
    fn boxed(&mut self, whole: &Boxed, log: &mut Log) {
        let found = whole.ways.iter().find(|way| way.fits());
        let mut part = |pixels: Pixels, (w, h): (u32, u32)| {
            log.count(whole.at, (Form::Raw(pixels), "", w, h, true), whole.bytes);
        };
        let Some(runs) = found else {
            if whole.gap {
                part(self.form.unwrap_or(Pixels::Bgra8888), (0, 0));
            } else {
                log.new_thing(
                    "a box is not made of runs of an offset, a width and pixels of 3 or 4 bytes, \
                     as the known panels take it"
                        .into(),
                );
            }
            return;
        };
        if runs.count == 1 && runs.widest == 1 && runs.last == 0 && runs.blank {
            self.empty += 1;
            return;
        }
        let pixels = if runs.bytes == 4 {
            Pixels::Bgra8888
        } else {
            Pixels::Bgr888
        };
        self.form = Some(pixels);
        part(pixels, runs.size());
        if !runs.even {
            let (n, most, bytes) = self.loose;
            self.loose = (n + 1, most.max(runs.count), bytes.max(whole.bytes));
        }
        if whole.end != [0xEF, 0x69] && !whole.gap {
            log.new_thing("a box does not end with EF 69".into());
        }
    }

    /// The next bytes of the picture or the box under way; what is left after it.
    fn more<'a>(&mut self, data: &'a [u8], missing: &mut usize, log: &mut Log) -> &'a [u8] {
        let mut now = std::mem::replace(&mut self.now, Now::Nothing);
        let explained = log.explained;
        let rest = match &mut now {
            Now::Nothing => return data,
            Now::Picture(cut) => {
                let rest = cut.take(data, |own| log.bytes(own, 0));
                if !cut.done() && *missing > 0 {
                    let gone = cut.skip(std::mem::take(missing));
                    log.bytes(&[], gone);
                }
                rest
            }
            Now::Box(boxed) => {
                let Boxed {
                    cut,
                    bytes,
                    fed,
                    ways,
                    end,
                    gap,
                    ..
                } = &mut **boxed;
                let rows = *bytes - 2;
                let rest = cut.take(data, |own| {
                    let here = rows.saturating_sub(*fed).min(own.len());
                    ways.iter_mut().for_each(|way| way.feed(&own[..here]));
                    end.extend_from_slice(&own[here..]);
                    *fed += own.len();
                });
                if !cut.done() && *missing > 0 {
                    let gone = cut.skip(std::mem::take(missing));
                    let here = rows.saturating_sub(*fed).min(gone);
                    ways.iter_mut().for_each(|way| way.skip(here));
                    *fed += gone;
                    *gap = true;
                }
                rest
            }
        };
        log.explained = explained + (data.len() - rest.len()) as u64;
        match now {
            Now::Picture(cut) if cut.done() => log.end(),
            Now::Box(whole) if whole.cut.done() => self.boxed(&whole, log),
            under_way => self.now = under_way,
        }
        rest
    }
}

impl Reader for RevC {
    fn take(&mut self, event: &Event, log: &mut Log) -> Told {
        if event.is_in_data() {
            if let Some(at) = find(event.data, b"chs_").filter(|_| self.asked) {
                self.asked = false;
                let name = said(&event.data[at..]);
                log.say(format!("the panel calls itself {name}"));
                let named = [("chs_8inch.", "turing-8"), ("chs_88inch", "turing-8.8")];
                let model = named.iter().find(|(start, _)| name.starts_with(start));
                log.model = model.map(|(_, id)| *id).or(log.model);
            }
            log.answer(event.data);
            return Told::all("answer");
        }
        if !event.is_out_data() {
            return Told::all("");
        }
        let mut missing = event.missing();
        let mut data = self.more(event.data, &mut missing, log);
        let mut told = Told::upto(0, "pixels");
        while !data.is_empty() {
            let at = event.data.len() - data.len();
            let here = data.len().min(BLOCK);
            if data[0] == 0x2C && data[..here].iter().all(|&b| b == 0x2C) {
                let name = "START_DISPLAY_BITMAP";
                log.command(event.at, name, name, Known::Sent, here, &data[..here]);
                told = Told::all(name);
                data = &data[here..];
                continue;
            }
            if data.get(1..3) != Some(&[0xEF, 0x69]) {
                log.unexplained += data.len() as u64;
                return if at == 0 { Told::all("") } else { told };
            }
            let (name, known) = name_of(data[0]);
            let key = format!("{:02X}", data[0]);
            log.command(event.at, &key, name, known, here, &data[..here]);
            told = Told::all(if name.is_empty() { "not known" } else { name });
            match data[0] {
                0x01 => self.asked = true,
                0x7B => log.light(format!("{} of 255", data.get(10).copied().unwrap_or(0))),
                0xC8 => {
                    let bytes = (u32be(data, 2) & 0xFF_FFFF) * 256;
                    let known = FRAMES_C.iter().find(|frame| frame.0 == bytes);
                    let size = known.map(|frame| (frame.1, frame.2));
                    if let Some(frame) = known {
                        log.model = Some(frame.3);
                        log.size = size;
                        self.stride = Some(frame.1 as usize);
                    } else {
                        log.new_thing(format!(
                            "a whole picture is {bytes} bytes ({} pixels of 4 bytes), a size no \
                             panel of the family has",
                            bytes / 4
                        ));
                    }
                    if bytes > 0 {
                        log.begin(event.at, Form::Raw(Pixels::Bgra8888), size, false);
                        self.now = Now::Picture(Cut::new(bytes, true));
                    }
                }
                0xCC => {
                    let bytes = u32be(data, 3) & 0xFF_FFFF;
                    if bytes > 2 {
                        self.now = Now::Box(Box::new(Boxed {
                            at: event.at,
                            cut: Cut::new(bytes, bytes - 2 > BLOCK),
                            bytes,
                            fed: 0,
                            ways: [Runs::new(4, self.stride), Runs::new(3, self.stride)],
                            end: Vec::new(),
                            gap: false,
                        }));
                    }
                }
                _ => {}
            }
            data = &data[here..];
            if !matches!(self.now, Now::Nothing) && !data.is_empty() {
                let note = match data {
                    _ if matches!(self.now, Now::Picture(_)) => name.to_string(),
                    _ => format!("{name}, its runs"),
                };
                told = Told::upto(event.data.len() - data.len(), note);
                data = self.more(data, &mut missing, log);
            }
        }
        // (the command alone was kept, and what follows it was not)
        self.more(&[], &mut missing, log);
        told
    }

    fn end(&mut self, log: &mut Log) {
        log.end();
        let (boxes, most, bytes) = self.loose;
        let (most, bytes) = (thousands(most), thousands(bytes as u64));
        if boxes > 0 {
            log.new_thing(format!(
                "its boxes are no rectangles: {boxes} of them hold only the pixels that changed, \
                 as runs of their own widths (up to {most} runs, {bytes} bytes). A run is written \
                 as Libre Panel writes a row: its offset, its width, its pixels; one pixel alone \
                 has 80 on its offset and no width"
            ));
        }
        if self.empty > 0 {
            log.new_thing(format!(
                "where nothing changed, a box goes all the same: 80 and zeros in place of its \
                 runs, {}",
                count(self.empty, "time")
            ));
        }
    }
}
