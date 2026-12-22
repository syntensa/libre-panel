//! What a protocol's reader finds in the traffic of one device: the commands in the order of
//! their first use, the pictures, what differs from what is known. Every reader writes into one
//! of these; the report is made of it.

use std::collections::BTreeMap;

use crate::picture::{Form, Picture, Video};

/// How a command is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    /// Libre Panel sends it too
    Sent,
    /// it is known, and Libre Panel never sends it
    NotSent,
    /// nobody told of it yet
    New,
}

/// The bytes of a command shown at most.
pub const HEAD: usize = 32;

#[derive(Clone, Debug)]
pub struct Command {
    pub key: String,
    pub name: String,
    pub known: Known,
    pub count: u64,
    pub least: usize,
    pub most: usize,
    /// seconds since the capture began
    pub first: f64,
    pub last: f64,
    /// the times between one and the next, squared and summed: whether they are a beat
    squares: f64,
    pub head: Vec<u8>,
    /// nothing but zeros comes after them
    pub ends: bool,
    /// what came back after the first, and whether that is all but for zeros
    pub answer: Option<(Vec<u8>, bool)>,
}

impl Command {
    /// The time from one to the next, where they come at a steady beat.
    pub fn beat(&self) -> Option<f64> {
        beat(self.count, self.last - self.first, self.squares)
    }
}

/// The usual time between `count` things that took `whole` seconds, where the times between
/// them (their squares summed) hardly differ.
pub fn beat(count: u64, whole: f64, squares: f64) -> Option<f64> {
    if count < 5 {
        return None;
    }
    let n = (count - 1) as f64;
    let usual = whole / n;
    let spread = (squares / n - usual * usual).max(0.0).sqrt();
    (usual > 0.0 && spread < usual * 0.35).then_some(usual)
}

/// A transfer to the panel that holds bytes the protocol does not explain.
#[derive(Clone, Debug)]
pub struct Stray {
    pub at: f64,
    pub length: usize,
    pub head: Vec<u8>,
    pub ends: bool,
}

/// How many of them are shown.
const STRAYS: usize = 4;

/// Whether nothing but zeros comes after the first `most` bytes.
pub fn ends(data: &[u8], most: usize) -> bool {
    data.iter().skip(most).all(|b| *b == 0)
}

/// The pictures of one kind and size.
#[derive(Clone, Debug)]
pub struct Pictures {
    pub form: Form,
    /// what its header says beside the size ("4:2:0")
    pub detail: String,
    pub width: u32,
    pub height: u32,
    /// a part of the picture only (a changed box)
    pub part: bool,
    pub count: u64,
    pub least: usize,
    pub most: usize,
    pub bytes: u64,
    /// how many were the one before them once more
    pub again: u64,
    last: f64,
    /// the time from one to the next, the first few thousand
    gaps: Vec<f32>,
}

impl Pictures {
    /// How many come a second, by the usual gap between two (None where there is none).
    pub fn rate(&self) -> Option<f64> {
        let mut gaps = self.gaps.clone();
        if gaps.is_empty() {
            return None;
        }
        gaps.sort_by(f32::total_cmp);
        let usual = f64::from(gaps[gaps.len() / 2]);
        // (a few that came by twos, or at two starts of a program, are no pace)
        if gaps.len() < 8 && self.longest() > usual * 3.0 {
            return None;
        }
        (usual > 0.0).then(|| 1.0 / usual)
    }

    /// The longest pause between two, in seconds.
    pub fn longest(&self) -> f64 {
        self.gaps
            .iter()
            .fold(0.0, |most, gap| f64::from(*gap).max(most))
    }
}

/// A picture as it comes in, in pieces.
struct Open {
    at: f64,
    form: Form,
    detail: String,
    size: Option<(u32, u32)>,
    part: bool,
    data: Vec<u8>,
    length: usize,
    /// bytes the capture did not keep
    missing: usize,
}

/// What a page is shown at most, and the largest picture kept for it.
const PICTURES: usize = 4;
const LARGEST: usize = 12 * 1024 * 1024;
/// Kinds of commands, of news and of pictures' sizes told apart at most (a protocol taken for
/// one it is not makes one of every transfer).
const KINDS: usize = 80;

#[derive(Default)]
pub struct Log {
    pub commands: Vec<Command>,
    by_key: BTreeMap<String, usize>,
    last: Option<usize>,
    pub pictures: Vec<Pictures>,
    open: Option<Open>,
    pub shown: Vec<Picture>,
    counted: u64,
    pub video: Video,
    /// what is new against the known protocol: (what, how often)
    pub news: Vec<(String, u64)>,
    /// what the panel said of itself, and what else is worth a line
    pub said: Vec<String>,
    /// the brightness commands' values, each once, in order
    pub brightness: Vec<String>,
    pub orientation: Vec<String>,
    /// bytes to the panel that are the protocol's, and those that are not (what the capture did
    /// not keep of a transfer is neither)
    pub explained: u64,
    pub unexplained: u64,
    /// those of them that came before the first mark: a capture may begin in the middle of a
    /// picture
    pub before: u64,
    /// the transfers that hold what is neither a command nor a picture's: how many, how many
    /// bytes, and the first few
    pub astray: (u64, u64),
    pub strays: Vec<Stray>,
    /// the model the panel said it is
    pub model: Option<&'static str>,
    /// the size the traffic names for the whole picture
    pub size: Option<(u32, u32)>,
    /// commands with this protocol's own marks seen (not only bytes that fit)
    pub marks: u64,
    /// the last whole picture's sum
    picture: Option<u64>,
    /// pictures the capture did not keep whole
    pub cut: u64,
}

fn once(list: &mut Vec<String>, what: String, most: usize) {
    if list.len() < most && !list.contains(&what) {
        list.push(what);
    }
}

impl Log {
    /// A command: `key` tells one from another, `data` is the whole of it as far as it is there.
    pub fn command(
        &mut self,
        at: f64,
        key: &str,
        name: &str,
        known: Known,
        length: usize,
        data: &[u8],
    ) {
        self.explained += length as u64;
        if known != Known::New {
            if self.marks == 0 {
                self.before = self.unexplained;
            }
            self.marks += 1;
        }
        if let Some(&n) = self.by_key.get(key) {
            let command = &mut self.commands[n];
            command.count += 1;
            command.least = command.least.min(length);
            command.most = command.most.max(length);
            command.squares += (at - command.last).powi(2);
            command.last = at;
            self.last = Some(n);
            return;
        }
        if self.commands.len() >= KINDS {
            self.last = None;
            return;
        }
        self.by_key.insert(key.to_string(), self.commands.len());
        self.last = Some(self.commands.len());
        self.commands.push(Command {
            key: key.to_string(),
            name: name.to_string(),
            known,
            count: 1,
            least: length,
            most: length,
            first: at,
            last: at,
            squares: 0.0,
            head: data[..data.len().min(HEAD)].to_vec(),
            ends: ends(data, HEAD),
            answer: None,
        });
    }

    /// What came back: the first after the last command's first is its answer.
    pub fn answer(&mut self, data: &[u8]) {
        if let Some(command) = self.last.take().and_then(|n| self.commands.get_mut(n)) {
            if command.answer.is_none() {
                command.answer = Some((data[..data.len().min(HEAD)].to_vec(), ends(data, HEAD)));
            }
        }
    }

    /// An answer that names the command it is for: the first of it is that command's.
    pub fn answer_to(&mut self, key: &str, data: &[u8]) {
        match self.by_key.get(key) {
            Some(&n) => {
                self.last = None;
                self.commands[n].answer.get_or_insert_with(|| {
                    (data[..data.len().min(HEAD)].to_vec(), ends(data, HEAD))
                });
            }
            None => self.answer(data),
        }
    }

    /// An answer that holds what is the panel's own: that it came, not what it says.
    pub fn answer_kept(&mut self) {
        if let Some(command) = self.last.take().and_then(|n| self.commands.get_mut(n)) {
            command.answer.get_or_insert((Vec::new(), true));
        }
    }

    /// A transfer the protocol does not explain, `length` bytes long.
    pub fn stray(&mut self, at: f64, data: &[u8], length: usize) {
        self.astray.0 += 1;
        self.astray.1 += length as u64;
        let alike = |s: &Stray| s.length == length && s.head.first() == data.first();
        if self.strays.len() < STRAYS && !self.strays.iter().any(alike) {
            self.strays.push(Stray {
                at,
                length,
                head: data[..data.len().min(HEAD)].to_vec(),
                ends: ends(data, HEAD),
            });
        }
    }

    pub fn new_thing(&mut self, what: String) {
        if let Some(known) = self.news.iter_mut().find(|(said, _)| *said == what) {
            known.1 += 1;
        } else if self.news.len() < KINDS {
            self.news.push((what, 1));
        }
    }

    /// A byte of a header that is always the same in the known protocol, and is not here.
    pub fn header(&mut self, what: &str, at: usize, wanted: u8, got: u8) {
        self.new_thing(format!(
            "{what}: byte {at} is {got:02X}, where Libre Panel's is {wanted:02X}"
        ));
    }

    pub fn say(&mut self, what: String) {
        once(&mut self.said, what, 24);
    }

    pub fn light(&mut self, what: String) {
        once(&mut self.brightness, what, 12);
    }

    pub fn turn(&mut self, what: String) {
        once(&mut self.orientation, what, 12);
    }

    /// A picture begins. `size` where it is known before the picture says it.
    pub fn begin(&mut self, at: f64, form: Form, size: Option<(u32, u32)>, part: bool) {
        self.open = Some(Open {
            at,
            form,
            detail: String::new(),
            size,
            part,
            data: Vec::new(),
            length: 0,
            missing: 0,
        });
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The bytes of the open picture that came so far.
    pub fn so_far(&self) -> usize {
        self.open.as_ref().map_or(0, |open| open.length)
    }

    /// The next of the open picture's bytes: `data`, `missing` more that were not kept.
    pub fn bytes(&mut self, data: &[u8], missing: usize) {
        self.explained += data.len() as u64;
        if let Some(open) = &mut self.open {
            open.length += data.len() + missing;
            if open.missing == 0 && open.data.len() + data.len() <= LARGEST {
                open.data.extend_from_slice(data);
            }
            open.missing += missing;
        }
    }

    /// The open picture's bytes, as far as they are there.
    pub fn open_data(&self) -> &[u8] {
        self.open.as_ref().map_or(&[], |open| &open.data)
    }

    /// Whether the capture did not keep some of the open picture.
    pub fn open_has_a_gap(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.missing > 0)
    }

    pub fn drop_open(&mut self) {
        self.open = None;
    }

    /// The open picture is whole with its first `end` bytes: how many came after them (they
    /// are not the picture's).
    pub fn end_at(&mut self, end: usize) -> usize {
        let Some(open) = &mut self.open else {
            return 0;
        };
        let over = open.data.len().saturating_sub(end);
        open.data.truncate(end);
        open.length -= over.min(open.length);
        self.explained -= (over as u64).min(self.explained);
        self.end();
        over
    }

    /// The open picture is whole.
    pub fn end(&mut self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        match open.form {
            Form::Jpeg => match crate::picture::jpeg(&open.data) {
                Some(said) => {
                    open.size = Some((said.width, said.height));
                    open.detail = said.sampling.to_string();
                    if said.progressive {
                        open.detail.push_str(", progressive");
                    }
                }
                None => {
                    open.detail = "its header not whole in the capture".into();
                }
            },
            Form::Png => {
                if let Some((width, height, colour)) = crate::picture::png(&open.data) {
                    open.size = Some((width, height));
                    open.detail = match colour {
                        6 => "RGBA".into(),
                        2 => "RGB, without alpha".into(),
                        other => format!("colour type {other}"),
                    };
                }
            }
            _ => {}
        }
        self.cut += u64::from(open.missing > 0);
        let again = self.is_the_last(&open);
        let (width, height) = open.size.unwrap_or((0, 0));
        self.count(
            open.at,
            (open.form, &open.detail, width, height, open.part),
            open.length,
        );
        if again {
            let same = |p: &&mut Pictures| {
                p.form == open.form
                    && !p.part
                    && p.detail == open.detail
                    && (p.width, p.height) == (width, height)
            };
            if let Some(known) = self.pictures.iter_mut().find(same) {
                known.again += 1;
            }
        }
        if open.part || open.missing > 0 || width == 0 || open.data.is_empty() {
            return;
        }
        // for the page: the first, and then ever later ones in place of those between
        self.counted += 1;
        if !self.counted.is_power_of_two() {
            return;
        }
        let data = match open.form {
            Form::Raw(pixels) => {
                if (width as usize) * (height as usize) > LARGEST / 4 {
                    return;
                }
                pixels.rgba(&open.data, width as usize, height as usize)
            }
            _ => open.data,
        };
        if self.shown.len() >= PICTURES {
            self.shown.remove(1);
        }
        self.shown.push(Picture {
            form: open.form,
            width,
            height,
            data,
        });
    }

    /// A picture counted that is not kept (a block of a video).
    pub fn count(&mut self, at: f64, what: (Form, &str, u32, u32, bool), length: usize) {
        let (form, detail, width, height, part) = what;
        let same = |p: &&mut Pictures| {
            p.form == form
                && p.part == part
                && p.detail == detail
                && (part || (p.width, p.height) == (width, height))
        };
        if let Some(known) = self.pictures.iter_mut().find(same) {
            known.count += 1;
            known.least = known.least.min(length);
            known.most = known.most.max(length);
            known.bytes += length as u64;
            if known.gaps.len() < 4096 {
                known.gaps.push((at - known.last).max(0.0) as f32);
            }
            known.last = at;
            // (parts: the largest of them)
            if part && width * height > known.width * known.height {
                (known.width, known.height) = (width, height);
            }
            return;
        }
        if self.pictures.len() < KINDS {
            self.pictures.push(Pictures {
                form,
                detail: detail.to_string(),
                width,
                height,
                part,
                count: 1,
                least: length,
                most: length,
                bytes: length as u64,
                again: 0,
                last: at,
                gaps: Vec::new(),
            });
        }
    }

    /// Whether the picture is the one before once more, as far as the capture kept them.
    fn is_the_last(&mut self, open: &Open) -> bool {
        let mut sum = open.data.len() as u64 ^ (open.length as u64) << 32;
        let mut mix = |word: u64| {
            sum = (sum ^ word)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .rotate_left(29)
        };
        let mut words = open.data.chunks_exact(8);
        for word in &mut words {
            mix(u64::from_le_bytes(word.try_into().unwrap_or_default()));
        }
        words.remainder().iter().for_each(|b| mix(u64::from(*b)));
        let whole = !open.part && !open.data.is_empty();
        let same = whole && self.picture == Some(sum);
        self.picture = whole.then_some(sum).or(self.picture);
        same
    }

    /// The picture that takes the most of the traffic, whole ones first.
    pub fn main_picture(&self) -> Option<&Pictures> {
        self.pictures
            .iter()
            .filter(|p| p.width > 0)
            .max_by_key(|p| (!p.part, p.form != Form::Png || p.count > 2, p.bytes))
    }

    /// How much of what went to the panel the protocol explains, 0 to 1, from its first mark
    /// on.
    pub fn share(&self) -> f64 {
        let all = self.explained + self.unexplained - self.before;
        if all == 0 {
            0.0
        } else {
            self.explained as f64 / all as f64
        }
    }
}
