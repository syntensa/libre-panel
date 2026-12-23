//! A phone or a tablet as a wireless monitor: the computer's own pictures (a monitor or a window
//! of mirror.rs, the Player's videos) as a stream of H.264 that its browser plays (data/phone/
//! video.js). The theme a phone draws by itself; these it cannot.
//!
//! - **Who does what.** ffmpeg (or on Wayland the capture program) captures the screen; its
//!   frames go straight into Libre Panel's engine (`libre-panel-engine encode --live`,
//!   engine/src/live.rs), which encodes what changed. Not one pixel comes through this process:
//!   it starts and stops them, asks for the next picture and passes it on.
//! - **When.** A stream begins as a phone asks for it (`GET /video`: [`answer`]) and ends as
//!   soon as its panel shows neither a monitor nor the Player, or as the phone goes.
//! - **The size.** The phone's own pixels, as its page says them: a picture that fits is never
//!   scaled ([`Fitted`]), so that a letter stays a letter. A larger one is made smaller here, a
//!   smaller one larger by the phone, and black round it costs nothing.
//! - **The delay** is what all of it is made for ([`Pace`]). A picture is asked for only while
//!   nearly all of those before it were seen: the page says which it has shown
//!   (`POST /video`: [`seen`]). So a slow network, a slow phone or one that is busy never lets
//!   pictures queue up anywhere: frames are left out before they are encoded, and the next is
//!   always of the newest one. From how fast they are seen it is known how much the network
//!   takes; each picture gets the bytes that go over in a few hundredths of a second, and what
//!   is at rest becomes fine with what is left.
//!
//! What `GET /video?width=&height=&fps=&way=` answers (`width`, `height`: the room for it on the
//! phone, in the phone's own pixels; `fps`: the most frames a second it wants; `way=file`: for a
//! player that cannot let go of pictures but with a new keyframe). Numbers are little endian:
//!
//! ```text
//! "LPV1", then a picture after the other as they are made, nothing while nothing changes:
//! u32  the length of its H.264
//! u32  its number: 1, 2, 3 ...
//! u64  when its frame was captured, in microseconds since 1970 by this computer's clock
//! u8   what it is: 1 a keyframe (needs no picture before it), 2 its size follows (with the
//!      first, and wherever it changes: always a keyframe), 4 one of a video, whose pictures
//!      are to follow each other as evenly as they were made
//! u8   nothing, three times
//! u16  its width, u16 its height: only with 2
//! its H.264: NAL units (Annex B); a keyframe brings its SPS and PPS
//! ```
//!
//! `POST /video` says of the newest picture that was shown `{"seen": its number, "since": how
//! many milliseconds ago it had come, "took": how many it then took until it was shown}`, after
//! every picture, or after some where one word is still on its way.
//!
//! The stream is constrained baseline, one reference frame, no picture out of order; BT.709 in
//! limited range, and it says so. It ends where the answer ends; a page that is still to show it
//! asks again.
//!
//! (Nothing calls it before the phone's server, its page and the panel's loop are joined with
//! it; the next line goes then.)
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use lp_pixels::Image;
use lp_py::{Dict, Value};

use crate::capture;
use crate::mirror::{self, MirrorError, Source};
use crate::player::{self, Showing};

/// The largest picture: the most a phone's decoder is asked for, whatever its screen.
const MOST: (i64, i64) = (1920, 1200);
const LEAST: i64 = 128;
const MOST_FPS: i64 = 60;
/// How often it is looked whether the panel shows something else, and whether the phone is
/// still there.
const LOOKS: Duration = Duration::from_millis(200);
const ASKS: Duration = Duration::from_secs(1);
/// A capture that ended by itself (a window closed, a monitor gone) begins again after so long.
const RETRY: Duration = Duration::from_secs(3);
/// No picture seen for so long though some were sent: the phone is gone.
const UNSEEN_S: f64 = 8.0;
/// So many bytes after a keyframe a player that keeps them all (`way=file`) gets another; each
/// picture costs it some more than its own.
const KEPT_BYTES: usize = 16 << 20;
const KEPT_EACH: usize = 400;

fn say(message: &str) {
    crate::logs::log(crate::logs::Level::Info, "libre_panel.phone_video", message);
}

fn warn(message: &str) {
    crate::logs::log(
        crate::logs::Level::Warning,
        "libre_panel.phone_video",
        message,
    );
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// -- how much, and when ----------------------------------------------------------------------

/// A picture gets the bytes that go over in this time ...
const PICTURE_S: f64 = 0.018;
/// ... the first of a stream, which has to bring all of the screen, more.
const FIRST_S: f64 = 0.12;
/// So much more than what is on its way anyhow may be sent and not yet seen.
const AHEAD_S: f64 = 0.015;
/// However small they are, only so many pictures are on their way: a phone may need longer to
/// show one than the network to bring it. More while each is shown as soon as ever, fewer where
/// one waits longer than this for those before it.
const PICTURES: (f64, f64) = (1.0, 8.0);
const QUEUES_S: f64 = 0.012;
/// The same for a player of films (`way=file`), which shows each picture for a sixtieth of a
/// second: of two that come together the second waits so long anyhow.
const FILM_QUEUES_S: f64 = 0.025;
/// A picture not seen so long after it might have been gets another after it, which brings it
/// out; so many times, then the phone has to find its own way.
const KEPT_BACK_S: f64 = 0.06;
const NUDGES: u32 = 5;
/// What a network is taken for until it was measured, and the least and the most it is taken
/// for (bytes a second).
const RATE: f64 = 4e6;
const RATES: (f64, f64) = (60e3, 40e6);
const BYTES: (f64, f64) = (3e3, 400e3);
/// The shortest way, and the quickest showing, of the last so many seconds count.
const LATELY_S: f64 = 10.0;
/// A network is full where pictures take longer than they should all through so many seconds (a
/// wireless one holds things up for a moment now and then: that is something else). What came
/// through in that time is then how fast it is.
const FULL_S: f64 = 0.2;
/// Where it is not full, and the pictures would be larger, it is taken for so much faster each
/// second: it is found out again that it can do more.
const RISES: f64 = 0.8;
/// A full one gets a little less than it takes, so that it empties.
const DRAINS: f64 = 0.9;
/// What a wireless network holds up from one picture to the next is believed up to so much.
const WANDERS_S: f64 = 0.015;
/// A picture at least this large tells by itself how fast the network is at the least.
const LARGE: f64 = 20e3;

/// The least of the numbers of the last so many seconds.
#[derive(Clone, Debug)]
struct Least {
    of: f64,
    numbers: VecDeque<(f64, f64)>,
}

impl Least {
    fn of(seconds: f64) -> Least {
        Least {
            of: seconds,
            numbers: VecDeque::new(),
        }
    }

    fn take(&mut self, now: f64, number: f64) {
        // (the least first, then the least since that one, and so on)
        while self
            .numbers
            .back()
            .is_some_and(|(_, other)| *other >= number)
        {
            self.numbers.pop_back();
        }
        self.numbers.push_back((now, number));
        while self
            .numbers
            .front()
            .is_some_and(|(at, _)| now - at > self.of)
        {
            self.numbers.pop_front();
        }
    }

    fn get(&self) -> Option<f64> {
        self.numbers.front().map(|(_, least)| *least)
    }
}

/// A picture on its way: its number, its bytes, the bytes sent with it, when it went, and
/// whether another had to wait since, and whether for the bytes on their way.
#[derive(Clone, Copy, Debug)]
struct Sent {
    number: u32,
    bytes: f64,
    upto: u64,
    at: f64,
    held: bool,
    full: bool,
}

/// How fast the network and the phone take the pictures, from which the phone has seen and
/// when; and from that how many bytes the next may have and whether it is to be asked for yet.
#[derive(Clone, Debug)]
struct Pace {
    /// bytes a second; whether that was ever measured
    rate: f64,
    known: bool,
    /// what came through lately: when, how many bytes; and how much longer than it should
    /// each picture took
    through: VecDeque<(f64, f64)>,
    longer: Least,
    /// how much that differs from one picture to the next, about; and when the rate was lowered
    wanders: f64,
    before: f64,
    lowered: f64,
    /// the way there and back, without the time the bytes themselves take
    way: Least,
    /// how long the phone takes to show a picture it has
    shows: Least,
    /// how many pictures may be on their way, and how long one may wait on the phone for those
    /// before it
    most: f64,
    queues: f64,
    sent: VecDeque<Sent>,
    upto: u64,
    seen: u64,
    /// when a picture was seen last, or the first on its way sent; and when that one had come
    heard: f64,
    came: f64,
    /// how many pictures went only to bring out the one before, since one was seen
    nudges: u32,
}

impl Pace {
    /// `film`: for a player of films (`way=file`).
    fn new(rate: Option<f64>, film: bool) -> Pace {
        Pace {
            rate: rate.unwrap_or(RATE),
            known: rate.is_some(),
            through: VecDeque::new(),
            longer: Least::of(FULL_S),
            wanders: 0.0,
            before: 0.0,
            lowered: 0.0,
            way: Least::of(LATELY_S),
            shows: Least::of(LATELY_S),
            most: 3.0,
            queues: if film { FILM_QUEUES_S } else { QUEUES_S },
            sent: VecDeque::new(),
            upto: 0,
            seen: 0,
            heard: 0.0,
            came: 0.0,
            nudges: 0,
        }
    }

    /// From a small picture's start to the word that it was seen, at the least: until one is
    /// known, a home network's.
    fn trip(&self) -> f64 {
        let (way, shows) = (self.way.get(), self.shows.get());
        (way.unwrap_or(0.01) + shows.unwrap_or(0.01)).clamp(0.005, 0.5)
    }

    /// The bytes on their way.
    fn waiting(&self) -> f64 {
        (self.upto - self.seen) as f64
    }

    /// Whether the next picture may be asked for: what is on its way is about what the way
    /// there and back holds.
    fn may(&mut self) -> bool {
        let few = (self.sent.len() as f64) < self.most.floor();
        let room = self.rate * (self.trip() + AHEAD_S + 2.0 * self.wanders);
        let full = self.waiting() > room;
        let may = self.sent.is_empty() || few && !full;
        if !may {
            for sent in &mut self.sent {
                sent.held = true;
                sent.full |= full;
            }
        }
        may
    }

    /// The bytes the next picture may have.
    fn bytes(&self) -> u32 {
        let seconds = if self.upto == 0 { FIRST_S } else { PICTURE_S };
        (self.rate * seconds).clamp(BYTES.0, BYTES.1) as u32
    }

    fn sent(&mut self, number: u32, bytes: usize, now: f64) {
        if self.sent.is_empty() {
            self.heard = now;
        }
        self.upto += bytes as u64;
        self.sent.push_back(Sent {
            number,
            bytes: bytes as f64,
            upto: self.upto,
            at: now,
            held: false,
            full: false,
        });
    }

    /// The phone has shown picture `number`, and so all before it: `since` seconds ago it had
    /// come, `showing` seconds later it was shown.
    fn seen(&mut self, number: u32, since: f64, showing: f64, now: f64) {
        let mut last = None;
        let mut bytes = 0.0;
        while self.sent.front().is_some_and(|sent| sent.number <= number) {
            last = self.sent.pop_front();
            bytes += last.map_or(0.0, |sent| sent.bytes);
        }
        let Some(sent) = last else {
            return; // (said twice, or never sent)
        };
        (self.heard, self.nudges, self.seen) = (now, 0, sent.upto);
        // the network: what it brought, and how much longer than it should that took
        let came = (now - since.clamp(0.0, now - sent.at)).max(sent.at + 0.0005);
        let took = came - sent.at;
        let since = (came - self.came).clamp(0.0, 0.1);
        self.came = came;
        self.way
            .take(now, (took - sent.bytes / self.rate).max(0.2 * took));
        let alone = (took - self.way.get().unwrap_or(took)).max(0.0005);
        let longer = alone - sent.bytes / self.rate;
        self.wanders += 0.06 * ((longer - self.before).abs().min(WANDERS_S) - self.wanders);
        self.before = longer;
        self.longer.take(came, longer);
        self.through.push_back((came, bytes));
        while self
            .through
            .front()
            .is_some_and(|(at, _)| came - at > 1.5 * FULL_S)
        {
            self.through.pop_front();
        }
        let first = self.through.front().map_or(came, |(at, _)| *at);
        let longer = self.longer.get().filter(|_| came - first >= FULL_S);
        let longer = longer.unwrap_or(0.0) - 4.0 * self.wanders;
        if sent.full && longer > QUEUES_S || longer > 0.1 {
            // (the first of them came at the start of that time, not in it)
            let through: f64 = self.through.iter().skip(1).map(|(_, bytes)| bytes).sum();
            let through = DRAINS * through / (came - first);
            if through > self.rate || came - self.lowered > FULL_S {
                self.lowered = came;
                self.rate = through.max(0.5 * self.rate);
            }
            self.known = true;
        } else if sent.bytes >= LARGE && (!self.known || sent.bytes / alone > self.rate) {
            let most = if self.known { 1.3 * self.rate } else { RATES.1 };
            self.rate = (sent.bytes / alone).min(most);
            self.known = true;
        } else if self.known && sent.bytes > 0.5 * self.rate * PICTURE_S {
            self.rate *= (RISES * since).exp();
        }
        self.rate = self.rate.clamp(RATES.0, RATES.1);
        // the phone: whether this one had to wait for those before it
        self.shows.take(now, showing);
        let queued = showing - self.shows.get().unwrap_or(showing);
        if queued > self.queues {
            self.most *= 0.85;
        } else if sent.held {
            self.most += 0.15;
        }
        self.most = self.most.clamp(PICTURES.0, PICTURES.1);
    }

    /// Whether the last picture sent is not seen though it should have been: the phone's player
    /// may keep it back until there is another.
    fn kept_back(&self, now: f64) -> bool {
        self.kept_back_at().is_some_and(|at| now >= at)
    }

    fn kept_back_at(&self) -> Option<f64> {
        let last = self.sent.back().filter(|_| self.nudges < NUDGES)?;
        let way = self.trip() + self.waiting() / self.rate;
        Some(last.at.max(self.heard) + way + KEPT_BACK_S)
    }

    /// Whether pictures were sent and none of them is seen any more.
    fn lost(&self, now: f64) -> bool {
        !self.sent.is_empty() && now - self.heard > UNSEEN_S
    }
}

// -- what is shown ---------------------------------------------------------------------------

/// What a phone asks for: the room there is for the picture, and how it plays it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    room: (i64, i64),
    fps: i64,
    /// its player keeps every picture until a new keyframe comes
    keeps: bool,
}

impl Asked {
    fn of(query: &str) -> Asked {
        let query = crate::http::parse_qs(query);
        let number = |key: &str, otherwise: i64| {
            let said: Option<f64> = crate::http::first(&query, key).parse().ok();
            let said = said.filter(|said| said.is_finite() && *said >= 1.0);
            said.map_or(otherwise, |said| said.min(16384.0) as i64)
        };
        Asked {
            room: room((number("width", 1280), number("height", 800))),
            fps: number("fps", MOST_FPS).clamp(10, MOST_FPS),
            keeps: crate::http::first(&query, "way") == "file",
        }
    }
}

/// The room for a picture on a screen of `screen` pixels: all of it, or as large as a stream
/// is made, in its proportions; even both ways.
pub fn room(screen: (i64, i64)) -> (i64, i64) {
    let (w, h) = (screen.0.max(LEAST), screen.1.max(LEAST));
    let (long, short) = (w.max(h) as f64, w.min(h) as f64);
    let scale = (MOST.0 as f64 / long).min(MOST.1 as f64 / short).min(1.0);
    let even = |side: i64| ((side as f64 * scale) as i64 / 2 * 2).max(LEAST);
    (even(w), even(h))
}

/// How a picture of the computer's becomes one of the stream's: what of it is taken, from its
/// middle, and how large that is then made.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fitted {
    part: (i64, i64),
    size: (i64, i64),
}

impl Fitted {
    /// A picture of `from` pixels for `room`, as mirror.rs's and the Player's `fit` says. Never
    /// larger than it is: the phone enlarges it, as it lays it into the room.
    fn of(from: (i64, i64), room: (i64, i64), fit: &str) -> Fitted {
        let (w, h) = (from.0.max(2), from.1.max(2));
        let even = |(w, h): (f64, f64)| {
            let even = |side: f64| ((side / 2.0).round() as i64 * 2).max(LEAST);
            (
                even(w).min(room.0.max(LEAST)),
                even(h).min(room.1.max(LEAST)),
            )
        };
        if fit == "stretch" {
            return Fitted {
                part: (w, h),
                size: room,
            };
        }
        let (across, down) = (room.0 as f64 / w as f64, room.1 as f64 / h as f64);
        let part = if fit == "cover" {
            let scale = across.max(down);
            let side = |room: i64, side: i64| ((room as f64 / scale).round() as i64).min(side);
            (side(room.0, w), side(room.1, h))
        } else {
            (w, h)
        };
        let part = (part.0 / 2 * 2, part.1 / 2 * 2);
        let (pw, ph) = (part.0 as f64, part.1 as f64);
        let scale = (room.0 as f64 / pw).min(room.1 as f64 / ph);
        let size = if scale >= 1.0 && part.0.min(part.1) >= LEAST {
            part
        } else {
            even((pw * scale, ph * scale))
        };
        Fitted { part, size }
    }

    fn scales(&self) -> bool {
        self.part != self.size
    }

    /// ffmpeg's filters for it, of a picture of `from` pixels.
    fn filters(&self, from: (i64, i64)) -> Vec<String> {
        let mut filters = Vec::new();
        if self.part != from {
            filters.push(format!("crop={}:{}", self.part.0, self.part.1));
        }
        if self.scales() {
            filters.push(scaled(self.size));
        }
        filters
    }
}

/// ffmpeg's filter that makes a picture `size` large, in the stream's colours.
fn scaled(size: (i64, i64)) -> String {
    format!(
        "scale={}:{}:out_color_matrix=bt709:out_range=tv",
        size.0, size.1
    )
}

/// The programs a stream's frames come from (engine/src/wire.rs's kind 29).
#[derive(Clone, Debug, PartialEq)]
struct Programs {
    lines: Vec<Vec<String>>,
    /// they give four bytes a pixel, not I420
    whole: bool,
    /// they show a screen, not a video
    screen: bool,
    size: (i64, i64),
}

fn texts(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

/// ffmpeg with an input and filters, its frames raw on its output: each as it comes, at once.
fn frames(ffmpeg: &str, inputs: &[String], filters: &[String], pixels: &str) -> Vec<String> {
    let mut command = vec![ffmpeg.to_string()];
    command.extend(texts(&["-v", "error", "-nostdin"]));
    command.extend(inputs.iter().cloned());
    command.extend(texts(&["-an", "-sn"]));
    if !filters.is_empty() {
        command.extend(["-vf".into(), filters.join(",")]);
    }
    command.extend(texts(&["-pix_fmt", pixels, "-f", "rawvideo", "pipe:1"]));
    command
}

/// Whether the X11 screen's pixels are four bytes each, blue first, as nearly every one's are:
/// they may then go on as they are.
fn plain_screen() -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::ImageOrder;
        let Ok((connection, screen)) = x11rb::connect(None) else {
            return false;
        };
        let setup = connection.setup();
        let depth = setup.roots.get(screen).map(|screen| screen.root_depth);
        depth == Some(24)
            && setup.image_byte_order == ImageOrder::LSB_FIRST
            && (setup.pixmap_formats.iter())
                .any(|format| format.depth == 24 && format.bits_per_pixel == 32)
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    false
}

/// The programs that capture `source` for `asked`; `from`: how large it is on the desktop,
/// where that is known (a monitor or a part of one; a window's is not).
fn capture_programs(
    ffmpeg: &str,
    found: &capture::Capture,
    source: &Source,
    from: Option<(i64, i64)>,
    plain: impl Fn() -> bool,
    asked: Asked,
) -> Programs {
    if !found.feeder.is_empty() {
        // (Wayland: the capture program fits the pictures itself, to the size it was given)
        return Programs {
            lines: vec![found.feeder.clone()],
            whole: true,
            screen: true,
            size: asked.room,
        };
    }
    let fitted = from.map(|from| (from, Fitted::of(from, asked.room, &source.fit)));
    let as_it_is = fitted.is_some_and(|(from, fitted)| fitted.part == from && !fitted.scales());
    if as_it_is && found.inputs.iter().any(|input| input == "x11grab") && plain() {
        // (nothing of it decoded, filtered or encoded: a frame later each time through ffmpeg)
        let mut line = vec![ffmpeg.to_string()];
        line.extend(texts(&["-v", "error", "-nostdin"]));
        line.extend(found.inputs.iter().cloned());
        line.extend(texts(&["-c", "copy", "-f", "rawvideo", "pipe:1"]));
        return Programs {
            lines: vec![line],
            whole: true,
            screen: true,
            size: from.unwrap_or(asked.room),
        };
    }
    let before: Vec<String> = [found.prefilter.clone()]
        .into_iter()
        .filter(|filter| !filter.is_empty())
        .collect();
    let native = if before.is_empty() { "bgr0" } else { "bgra" };
    let steady = if found
        .inputs
        .iter()
        .any(|input| input.starts_with("gfxcapture"))
    {
        // (Windows gives a frame when something changed: each as it comes, none made up for
        // the time between. ffmpeg has the capture from 8.1 on, the option from 5.1)
        None
    } else {
        // (frames that come late would be made up for: numbered as they come, none is late)
        Some(format!("setpts=N/{}/TB", asked.fps))
    };
    let mut filters = before;
    filters.extend(steady.clone());
    let (size, whole, pixels) = match fitted {
        Some((from, fitted)) => {
            filters.extend(fitted.filters(from));
            match fitted.scales() {
                true => (fitted.size, false, "yuv420p"),
                false => (fitted.size, true, native),
            }
        }
        None => {
            let (w, h) = (asked.room.0 as usize, asked.room.1 as usize);
            filters.push(mirror::fitted(&source.fit, w, h));
            filters.push("scale=out_color_matrix=bt709:out_range=tv".into());
            (asked.room, false, "yuv420p")
        }
    };
    let mut line = frames(ffmpeg, &found.inputs, &filters, pixels);
    if steady.is_none() {
        let at = line.len() - 5;
        line.splice(at..at, texts(&["-fps_mode", "passthrough"]));
    }
    Programs {
        lines: vec![line],
        whole,
        screen: true,
        size,
    }
}

/// The programs of a monitor or a window, as it is on the desktop now.
fn programs_of(ffmpeg: &str, source: &Source, asked: Asked) -> Result<Programs, MirrorError> {
    let size = (asked.room.0 as usize, asked.room.1 as usize);
    let found = mirror::capture_of(ffmpeg, source, asked.fps, Some(size))?;
    let from = mirror::size_of(source);
    Ok(capture_programs(
        ffmpeg,
        &found,
        source,
        from,
        plain_screen,
        asked,
    ))
}

/// ffmpeg playing a video of the Player from where it stands, each frame at its time; paused:
/// the frame there alone.
fn video_programs(ffmpeg: &str, showing: &Showing, from: (i64, i64), asked: Asked) -> Programs {
    let mut inputs = Vec::new();
    if showing.position > 0.05 {
        inputs.extend(["-ss".into(), format!("{:.3}", showing.position)]);
    }
    inputs.extend(["-i".into(), showing.path.to_string_lossy().into_owned()]);
    if showing.paused {
        inputs.extend(texts(&["-frames:v", "1"]));
    }
    let fitted = Fitted::of(from, asked.room, &showing.fit);
    let mut filters = fitted.filters(from);
    if !fitted.scales() {
        filters.push("scale=out_color_matrix=bt709:out_range=tv".into());
    }
    if showing.fps.is_none_or(|fps| fps > asked.fps as f64 + 0.5) {
        filters.push(format!("fps={}", asked.fps));
    }
    filters.push("format=yuv420p".into());
    if !showing.paused {
        filters.push("realtime".into()); // (as ffmpeg's -re, but from its first frame on)
    }
    Programs {
        lines: vec![frames(ffmpeg, &inputs, &filters, "yuv420p")],
        whole: false,
        screen: false,
        size: fitted.size,
    }
}

/// What a phone's panel shows instead of its theme.
#[derive(Clone, Debug)]
enum Shown {
    Monitor(Source),
    Player(Showing),
}

impl Shown {
    /// What panel `number` shows now; None: its theme.
    fn now(number: i64) -> Option<Shown> {
        mirror::now(number)
            .map(Shown::Monitor)
            .or_else(|| player::now(number).map(Shown::Player))
    }

    /// Whether `next` is the same going on.
    fn goes_on_as(&self, next: &Shown) -> bool {
        match (self, next) {
            (Shown::Monitor(a), Shown::Monitor(b)) => a == b,
            (Shown::Player(a), Shown::Player(b)) => {
                (&a.path, a.kind, &a.fit, a.jump, a.paused)
                    == (&b.path, b.kind, &b.fit, b.jump, b.paused)
            }
            _ => false,
        }
    }

    /// Whether its pictures are to follow each other evenly, rather than each at once.
    fn even(&self) -> bool {
        matches!(self, Shown::Player(_))
    }
}

// -- the engine ------------------------------------------------------------------------------

/// what the engine is told and says (engine/src/wire.rs)
const FRAME: u8 = 1;
const RATE_OF_CARD: u8 = 2;
const KEYFRAME: u8 = 3;
const PROGRAMS: u8 = 29;
const NEXT: u8 = 30;
const FAILED: u8 = 67;
const MADE: u8 = 69;
const MADE_HEAD: usize = 16;

/// A picture as the engine made it.
struct Picture {
    captured: u64,
    key: bool,
    data: Vec<u8>,
}

/// What a phone says of a picture it has shown: its number, how long ago it came and how long
/// it then took to show it (seconds), and when it said so.
#[derive(Clone, Copy, Debug)]
struct Shot {
    number: u32,
    since: f64,
    took: f64,
    at: Instant,
}

#[derive(Default)]
struct Heard {
    /// which engine's process is heard (one before it says nothing any more)
    run: u64,
    picture: Option<Picture>,
    /// the programs of the frames ended, or did not start: why
    stopped: Option<String>,
    ended: bool,
    /// the last picture the phone says it has shown
    seen: Option<Shot>,
    /// another stream took this one's place
    replaced: bool,
}

/// Where a stream hears of the engine's pictures and of what the phone has seen.
#[derive(Default)]
struct Ear {
    heard: Mutex<Heard>,
    news: Condvar,
}

impl Ear {
    fn hears(&self, what: impl FnOnce(&mut Heard)) {
        what(&mut lock(&self.heard));
        self.news.notify_all();
    }

    /// The same, of an engine's process: heard while it is the newest.
    fn hears_of(&self, run: u64, what: impl FnOnce(&mut Heard)) {
        self.hears(|heard| {
            if heard.run == run {
                what(heard);
            }
        });
    }

    /// Another engine's process from here on: its number.
    fn begins(&self) -> u64 {
        let mut heard = lock(&self.heard);
        heard.run += 1;
        (heard.picture, heard.stopped, heard.ended) = (None, None, false);
        heard.run
    }
}

/// The engine's process that makes one stream's pictures.
struct Maker {
    child: Child,
    input: Option<ChildStdin>,
    size: (i64, i64),
}

impl Maker {
    fn start(
        engine: &Path,
        size: (i64, i64),
        asked: Asked,
        ear: &Arc<Ear>,
    ) -> Result<Maker, String> {
        // (two threads share a picture of a large screen, where there are threads to share it)
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = if threads >= 4 && size.0 * size.1 > 1280 * 720 {
            2
        } else {
            1
        };
        let mut command = Command::new(engine);
        command
            .args(["encode", "--live", "--encoder", "auto"])
            .args(["--preset", "ultrafast", "--profile", "baseline"])
            .args(["--size", &format!("{}x{}", size.0, size.1)])
            .args(["--fps", &asked.fps.to_string()])
            .args(["--kbit", &kbit(RATE).to_string()])
            .args(["--x264", &format!("threads={threads}:sliced-threads=1")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = capture::quiet(&mut command)
            .spawn()
            .map_err(|why| why.to_string())?;
        let input = child.stdin.take();
        if let Some(out) = child.stdout.take() {
            let (ear, run) = (Arc::clone(ear), ear.begins());
            spawn("phone-video", move || {
                listen(BufReader::with_capacity(1 << 16, out), &ear, run);
                ear.hears_of(run, |heard| heard.ended = true);
            });
        }
        if let Some(said) = child.stderr.take() {
            spawn("phone-video-log", move || {
                for line in BufReader::new(said).lines().map_while(Result::ok) {
                    match line.strip_prefix(lp_devices::engine::ENGINE_NOTE) {
                        Some(note) => say(&format!("engine: {note}")),
                        None if line.trim().is_empty() => {}
                        None => warn(&format!("engine: {line}")),
                    }
                }
            });
        }
        Ok(Maker { child, input, size })
    }

    fn tell(&mut self, kind: u8, a: u32, data: &[u8]) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("the engine is over")?;
        let head = record(kind, a, data.len() as u32);
        input
            .write_all(&head)
            .and_then(|()| input.write_all(data))
            .and_then(|()| input.flush())
            .map_err(|why| why.to_string())
    }

    /// The frames of these programs from now on.
    fn show(&mut self, programs: &Programs) -> Result<(), String> {
        let mut text = Vec::new();
        for line in &programs.lines {
            for part in line {
                text.extend(part.as_bytes());
                text.push(0);
            }
            text.push(0);
        }
        let kind = u32::from(programs.whole) | u32::from(programs.screen) << 1;
        self.tell(PROGRAMS, kind, &text)
    }

    /// The next picture (kind 30).
    fn next(&mut self, bytes: u32, anyway: bool) -> Result<(), String> {
        let input = self.input.as_mut().ok_or("the engine is over")?;
        let head = record(NEXT, bytes, u32::from(anyway));
        let told = input.write_all(&head).and_then(|()| input.flush());
        told.map_err(|why| why.to_string())
    }

    /// One frame drawn here (the Player's pictures).
    fn draw(&mut self, frame: &Image) -> Result<(), String> {
        let (w, h) = frame.size();
        let mut data = Vec::with_capacity(8 + w * h * 3);
        for edge in [0, 0, w, h] {
            data.extend((edge as u16).to_le_bytes());
        }
        data.extend(frame.as_bytes());
        let input = self.input.as_mut().ok_or("the engine is over")?;
        input
            .write_all(&record(FRAME, 0, 1))
            .and_then(|()| input.write_all(&data))
            .and_then(|()| input.flush())
            .map_err(|why| why.to_string())
    }
}

impl Drop for Maker {
    /// Its input ends: it ends what it started, then itself.
    fn drop(&mut self) {
        self.input = None;
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The head of a record for the engine.
fn record(kind: u8, a: u32, b: u32) -> Vec<u8> {
    let mut head = lp_devices::engine::MAGIC.to_vec();
    head.extend([kind, 0, 0, 0]);
    head.extend(a.to_le_bytes());
    head.extend(b.to_le_bytes());
    head
}

/// The bit rate the graphics card's encoder is held to where the network takes `rate`: x264 is
/// told each picture's bytes instead.
fn kbit(rate: f64) -> u32 {
    (rate * 8.0 / 1000.0 * 0.8).clamp(500.0, 30_000.0) as u32
}

fn spawn(name: &str, what: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name(name.into()).spawn(what);
}

/// What the engine says, until it ends.
fn listen(mut out: impl Read, ear: &Ear, run: u64) {
    loop {
        let mut head = [0u8; 16];
        if out.read_exact(&mut head).is_err() || &head[..4] != lp_devices::engine::MAGIC {
            return;
        }
        let length = u32::from_le_bytes([head[12], head[13], head[14], head[15]]) as usize;
        let mut data = vec![0u8; length];
        if out.read_exact(&mut data).is_err() {
            return;
        }
        match head[4] {
            MADE if length > MADE_HEAD => {
                let picture = Picture {
                    captured: u64::from_le_bytes(data[..8].try_into().unwrap_or_default()),
                    key: data[13] & 1 != 0,
                    data: data.split_off(MADE_HEAD),
                };
                ear.hears_of(run, |heard| heard.picture = Some(picture));
            }
            FAILED => {
                let why = String::from_utf8_lossy(&data).into_owned();
                ear.hears_of(run, |heard| heard.stopped = Some(why));
            }
            _ => {}
        }
    }
}

/// The engine where it is there and can do this: one of before cannot.
fn engine() -> Option<PathBuf> {
    let engine = lp_devices::engine::find_engine()?;
    let can = lp_devices::engine::capabilities(&engine);
    can.contains("live").then_some(engine)
}

/// Whether streams can be made on this computer: Libre Panel's engine is there, and one that
/// can. (Without it a phone gets single pictures.)
pub fn can() -> bool {
    static CAN: OnceLock<bool> = OnceLock::new();
    *CAN.get_or_init(|| engine().is_some())
}

// -- the streams -----------------------------------------------------------------------------

/// What is known of a phone: which panel it is, its stream now, and how fast its network was.
#[derive(Default)]
struct Known {
    panel: Option<i64>,
    ear: Option<Arc<Ear>>,
    rate: Option<f64>,
}

fn phones() -> MutexGuard<'static, HashMap<String, Known>> {
    static PHONES: OnceLock<Mutex<HashMap<String, Known>>> = OnceLock::new();
    lock(PHONES.get_or_init(Mutex::default))
}

/// The phone `phone` is panel `number` (1 the first): its stream shows what that panel does.
/// Said by the panel's loop.
pub fn is_panel(phone: &str, number: i64) {
    let mut phones = phones();
    match phones.get_mut(phone) {
        Some(known) => known.panel = Some(number),
        None => {
            let panel = Some(number);
            phones.insert(
                phone.into(),
                Known {
                    panel,
                    ..Known::default()
                },
            );
        }
    }
}

/// `POST /video`: the phone has shown a picture of its stream (`told`: the request's JSON; what
/// is wrong with it is passed over).
pub fn seen(phone: &str, told: &Dict) {
    let number = |key: &str| {
        let number = told.get(key).and_then(Value::to_f64);
        number.filter(|number| (0.0..4e9).contains(number))
    };
    let Some(shown) = number("seen") else {
        return;
    };
    let seconds = |key: &str| number(key).unwrap_or(0.0).min(60_000.0) / 1000.0;
    let shot = Shot {
        number: shown as u32,
        since: seconds("since"),
        took: seconds("took"),
        at: Instant::now(),
    };
    let ear = phones().get(phone).and_then(|known| known.ear.clone());
    if let Some(ear) = ear {
        ear.hears(|heard| {
            if heard.seen.is_none_or(|seen| seen.number <= shot.number) {
                heard.seen = Some(shot);
            }
        });
    }
}

/// The answer of `GET /video`, its body: the stream of what the phone's panel shows, until it
/// shows its theme again, the phone asks for another, or `out` fails (its `flush` is asked now
/// and then whether anybody still reads: nothing is written while nothing changes).
pub fn answer(phone: &str, query: &str, out: &mut dyn Write) {
    let ear = Arc::new(Ear::default());
    let rate = {
        let mut phones = phones();
        let known = phones.entry(phone.into()).or_default();
        if let Some(before) = known.ear.replace(Arc::clone(&ear)) {
            before.hears(|heard| heard.replaced = true);
        }
        known.rate
    };
    let mut stream = Stream::new(Asked::of(query), Arc::clone(&ear), rate);
    let number = || phones().get(phone).and_then(|known| known.panel);
    let end = stream.run(out, &|| number().and_then(Shown::now));
    let (pictures, bytes) = (stream.number, stream.pace.upto);
    let rate = stream.pace.known.then_some(stream.pace.rate);
    drop(stream);
    let mut phones = phones();
    if let Some(known) = phones.get_mut(phone) {
        known.rate = rate.or(known.rate);
        if known.ear.as_ref().is_some_and(|now| Arc::ptr_eq(now, &ear)) {
            known.ear = None;
        }
    }
    drop(phones);
    say(&format!(
        "a stream of {pictures} pictures, {} KB, is over ({end})",
        bytes / 1000
    ));
}

struct Stream {
    asked: Asked,
    ear: Arc<Ear>,
    pace: Pace,
    began: Instant,
    maker: Option<Maker>,
    shown: Option<Shown>,
    /// the Player's pictures that are no video, drawn here
    drawn: player::Screen,
    last: Option<Image>,
    /// a source that could not be had, or ended: when it is tried again
    waits: Option<Instant>,
    /// a picture is asked for and has not come
    next: bool,
    /// ... whether there is anything new or not
    nudged: bool,
    /// the size the phone was told last
    told: Option<(i64, i64)>,
    number: u32,
    since_key: usize,
    card_kbit: u32,
    /// what was last said to be wrong
    said: String,
}

impl Stream {
    fn new(asked: Asked, ear: Arc<Ear>, rate: Option<f64>) -> Stream {
        Stream {
            asked,
            ear,
            pace: Pace::new(rate, asked.keeps),
            began: Instant::now(),
            maker: None,
            shown: None,
            drawn: player::Screen::default(),
            last: None,
            waits: None,
            next: false,
            nudged: false,
            told: None,
            number: 0,
            since_key: 0,
            card_kbit: kbit(RATE),
            said: String::new(),
        }
    }

    fn clock(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    /// The stream, until it ends: why.
    fn run(&mut self, out: &mut dyn Write, now: &dyn Fn() -> Option<Shown>) -> &'static str {
        if out.write_all(b"LPV1").is_err() {
            return "the phone is gone";
        }
        let (mut looked, mut asked) = (None::<Instant>, Instant::now());
        loop {
            // what the panel shows
            if looked.is_none_or(|at| at.elapsed() >= self.look_every()) {
                looked = Some(Instant::now());
                let Some(shown) = now() else {
                    return "the panel shows its theme";
                };
                if let Err(why) = self.follow(shown) {
                    warn(&format!("the stream's engine: {why}"));
                    return "the engine failed";
                }
            }
            if asked.elapsed() >= ASKS {
                asked = Instant::now();
                if out.flush().is_err() || self.pace.lost(self.clock()) {
                    return "the phone is gone";
                }
            }
            // the next picture, as soon as there is room for it
            let kept_back = !self.nudged && self.pace.kept_back(self.clock());
            if self.maker.is_some() && (kept_back || !self.next && self.pace.may()) {
                self.nudged = kept_back;
                let bytes = self.pace.bytes();
                self.pace.nudges += u32::from(kept_back);
                if let Err(why) = self.ask(bytes, kept_back) {
                    warn(&format!("the stream's engine: {why}"));
                    return "the engine failed";
                }
                self.next = true;
            }
            // what came meanwhile
            let ear = Arc::clone(&self.ear);
            let quiet = |heard: &mut Heard| {
                heard.picture.is_none()
                    && heard.stopped.is_none()
                    && heard.seen.is_none()
                    && !heard.ended
                    && !heard.replaced
            };
            let kept_back = self.pace.kept_back_at().filter(|_| !self.nudged);
            let until = kept_back.map_or(f64::MAX, |at| (at - self.clock()).max(0.002));
            let wait = self
                .look_every()
                .min(Duration::from_secs_f64(until.min(1.0)));
            let waited = ear.news.wait_timeout_while(lock(&ear.heard), wait, quiet);
            let (mut heard, _) = waited.unwrap_or_else(PoisonError::into_inner);
            if heard.replaced {
                return "the phone asked for a newer one";
            }
            if std::mem::take(&mut heard.ended) {
                return "the engine ended";
            }
            let (picture, stopped) = (heard.picture.take(), heard.stopped.take());
            let seen = heard.seen.take();
            drop(heard);
            if let Some(Shot {
                number,
                since,
                took,
                at,
            }) = seen
            {
                let at = at.saturating_duration_since(self.began).as_secs_f64();
                self.pace.seen(number, since, took, at);
            }
            if let Some(why) = stopped {
                self.stopped(&why);
            }
            if let Some(picture) = picture {
                (self.next, self.nudged) = (false, false);
                if self.send(out, &picture).is_err() {
                    return "the phone is gone";
                }
            }
        }
    }

    /// How often it is looked what the panel shows: an animated picture's own pace, else now
    /// and then.
    fn look_every(&self) -> Duration {
        match &self.shown {
            Some(Shown::Player(showing)) if showing.kind == "animation" && !showing.paused => {
                Duration::from_secs_f64(1.0 / self.asked.fps.min(30) as f64)
            }
            _ => LOOKS,
        }
    }

    /// The next picture asked for, in at most `bytes`; `anyway`: whether anything is new or not.
    fn ask(&mut self, bytes: u32, anyway: bool) -> Result<(), String> {
        let Some(maker) = &mut self.maker else {
            return Ok(());
        };
        if self.asked.keeps && self.since_key > KEPT_BYTES {
            self.since_key = 0;
            maker.tell(KEYFRAME, 0, &[])?;
        }
        let kbit = kbit(self.pace.rate);
        if self.pace.known && kbit.abs_diff(self.card_kbit) * 5 > self.card_kbit {
            self.card_kbit = kbit;
            maker.tell(RATE_OF_CARD, kbit, &[])?;
        }
        maker.next(bytes, anyway)
    }

    /// What the panel shows now, where it is something else than before or has to begin again.
    fn follow(&mut self, shown: Shown) -> Result<(), String> {
        let same = self
            .shown
            .as_ref()
            .is_some_and(|now| now.goes_on_as(&shown));
        let again = self.waits.is_some_and(|at| Instant::now() >= at);
        if same && !again && self.last.is_none() {
            return Ok(());
        }
        if let (true, Shown::Player(showing), Some(_)) = (same, &shown, &self.last) {
            // (an animated picture goes on, frame by frame)
            return self.draw(&showing.clone());
        }
        self.waits = None;
        self.last = None;
        self.drawn.close();
        self.shown = Some(shown.clone());
        let programs = match &shown {
            Shown::Player(showing) if showing.kind != "video" => {
                return self.draw(&showing.clone());
            }
            Shown::Player(showing) => {
                let ffmpeg = player::find_ffmpeg();
                ffmpeg.and_then(|ffmpeg| {
                    let size = player::info(&showing.path).and_then(|info| info.size);
                    let size = size.ok_or("its size cannot be read")?;
                    let ffmpeg = ffmpeg.to_string_lossy();
                    Ok(video_programs(&ffmpeg, showing, size, self.asked))
                })
            }
            Shown::Monitor(source) => {
                let ffmpeg = match capture::platform() {
                    "wayland" => Ok(PathBuf::new()), // (its capture program does it alone)
                    _ => player::find_ffmpeg(),
                };
                ffmpeg.and_then(|ffmpeg| {
                    let found = programs_of(&ffmpeg.to_string_lossy(), source, self.asked);
                    found.map_err(|MirrorError(why)| why)
                })
            }
        };
        match programs {
            Ok(programs) => {
                self.sized(programs.size)?;
                match &mut self.maker {
                    Some(maker) => maker.show(&programs),
                    None => Ok(()),
                }
            }
            Err(why) => {
                self.stopped(&why);
                Ok(())
            }
        }
    }

    /// The source is not to be had, or ended by itself: tried again after a while. (A paused
    /// video ends as it should.)
    fn stopped(&mut self, why: &str) {
        if matches!(&self.shown, Some(Shown::Player(_))) && why.ends_with("ended") {
            return; // (over: the Player says what comes next)
        }
        if self.said != why {
            warn(&format!("the stream's pictures: {why}"));
            self.said = why.into();
        }
        self.waits = Some(Instant::now() + RETRY);
    }

    /// A picture of the Player's that is no video, drawn here, where it is a new one.
    fn draw(&mut self, showing: &Showing) -> Result<(), String> {
        let room = self.asked.room;
        let size = (room.0 as usize, room.1 as usize);
        let frame = self.drawn.frame(showing, size, self.asked.fps as f64);
        if self.last.as_ref() == Some(&frame) {
            return Ok(());
        }
        self.sized(room)?;
        if let Some(maker) = &mut self.maker {
            maker.draw(&frame)?;
        }
        self.last = Some(frame);
        Ok(())
    }

    /// An engine for pictures of `size`: the one there is, or a new one.
    fn sized(&mut self, size: (i64, i64)) -> Result<(), String> {
        if self.maker.as_ref().is_some_and(|maker| maker.size == size) {
            return Ok(());
        }
        self.maker = None;
        let engine = engine().ok_or("Libre Panel's engine is not there")?;
        (self.next, self.nudged) = (false, false);
        self.maker = Some(Maker::start(&engine, size, self.asked, &self.ear)?);
        let what = match &self.shown {
            Some(Shown::Player(_)) => "the Player",
            _ => "a monitor",
        };
        say(&format!(
            "{what} for a phone, {}x{} at up to {} frames a second",
            size.0, size.1, self.asked.fps
        ));
        Ok(())
    }

    /// A picture to the phone.
    fn send(&mut self, out: &mut dyn Write, picture: &Picture) -> std::io::Result<()> {
        let size = self.maker.as_ref().map(|maker| maker.size);
        let new_size = size.filter(|_| picture.key && self.told != size);
        self.number += 1;
        self.since_key = match picture.key {
            true => 0,
            false => self.since_key + picture.data.len() + KEPT_EACH,
        };
        let even = self.shown.as_ref().is_some_and(Shown::even);
        let what = u8::from(picture.key) | u8::from(new_size.is_some()) << 1 | u8::from(even) << 2;
        let mut head = Vec::with_capacity(24 + picture.data.len());
        head.extend((picture.data.len() as u32).to_le_bytes());
        head.extend(self.number.to_le_bytes());
        head.extend(picture.captured.to_le_bytes());
        head.extend([what, 0, 0, 0]);
        if let Some((w, h)) = new_size {
            head.extend((w as u16).to_le_bytes());
            head.extend((h as u16).to_le_bytes());
            self.told = size;
        }
        head.extend(&picture.data);
        self.pace
            .sent(self.number, picture.data.len(), self.clock());
        self.said.clear();
        out.write_all(&head)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A network and a phone, in steps of a millisecond: so many bytes a second, a way there
    /// and back, and how long the phone needs for a picture.
    struct Way {
        rate: f64,
        trip: f64,
        shows: f64,
        /// it wanders by up to so much, each twentieth of a second
        jitter: f64,
    }

    /// What came of a stream over `way`: pictures a second, bytes a second, and how late the
    /// pictures were (the middle one and one in twenty), each after so many seconds.
    #[derive(Debug)]
    struct Came {
        pictures: f64,
        bytes: f64,
        late: f64,
        latest: f64,
    }

    /// `way` at a time, a screen on which something changes 60 times a second, each change
    /// `wants` bytes if it may have them: `pace` for `seconds`, looked at from `from` on.
    fn stream(
        pace: &mut Pace,
        way: impl Fn(f64) -> Way,
        wants: f64,
        seconds: f64,
        from: f64,
    ) -> Came {
        let (mut link, mut phone, mut there) = (0.0f64, 0.0f64, 0.0f64);
        let mut coming: VecDeque<(f64, u32, f64)> = VecDeque::new();
        let mut late = Vec::new();
        let (mut number, mut sum, mut framed) = (0, 0.0, -1.0);
        for step in 0..(seconds * 1000.0) as u64 {
            let now = step as f64 / 1000.0;
            while coming.front().is_some_and(|(at, ..)| *at <= now) {
                let (_, number, showing) = coming.pop_front().unwrap();
                pace.seen(number, showing, showing, now);
            }
            // (the newest frame; an encoder that needs five milliseconds)
            let frame = (now * 60.0).floor() / 60.0;
            if frame > framed && pace.may() {
                framed = frame;
                number += 1;
                let bytes = wants.min(f64::from(pace.bytes()));
                let sent = now + 0.005;
                pace.sent(number, bytes as usize, sent);
                let way = way(now);
                link = link.max(sent) + bytes / way.rate;
                let wander = ((link * 20.0).floor() * 12.9898).sin().abs() * way.jitter;
                there = there.max(link + way.trip / 2.0 + wander);
                phone = phone.max(there) + way.shows;
                coming.push_back((phone + way.trip / 2.0, number, phone - there));
                if now >= from {
                    late.push(phone - frame);
                    sum += bytes;
                }
            }
        }
        late.sort_by(f64::total_cmp);
        let at = |share: f64| late[((late.len() - 1) as f64 * share) as usize];
        Came {
            pictures: late.len() as f64 / (seconds - from),
            bytes: sum / (seconds - from),
            late: at(0.5),
            latest: at(0.95),
        }
    }

    /// A home network's way: `mbit`, a way there and back of `trip` milliseconds that wanders
    /// by up to `jitter`, a phone that needs `shows` for a picture.
    fn way(mbit: f64, trip: f64, shows: f64, jitter: f64) -> Way {
        Way {
            rate: mbit * 1e6 / 8.0,
            trip: trip / 1000.0,
            shows: shows / 1000.0,
            jitter: jitter / 1000.0,
        }
    }

    /// `way` with changes that want as much as they can get.
    fn full(way: impl Fn(f64) -> Way, seconds: f64, from: f64) -> Came {
        stream(&mut Pace::new(None, false), way, 200e3, seconds, from)
    }

    #[test]
    fn a_full_network_is_used_and_no_picture_waits_long() {
        // (what each picture takes there anyhow, at 60 a second: up to a sixtieth of a second
        // for its frame, 5 ms to encode, 18 on their way, the way itself, 8 on the phone)
        for (mbit, trip, jitter, late, latest) in [
            (20.0, 10.0, 0.0, 0.065, 0.1),
            (5.0, 10.0, 0.0, 0.065, 0.1),
            (20.0, 10.0, 30.0, 0.085, 0.13),
            (5.0, 10.0, 30.0, 0.085, 0.13),
            (20.0, 60.0, 0.0, 0.09, 0.13),
            (5.0, 60.0, 30.0, 0.12, 0.18),
        ] {
            let came = full(|_| way(mbit, trip, 8.0, jitter), 30.0, 3.0);
            let of = format!("{mbit} Mbit/s, {trip} ms, {jitter}: {came:?}");
            assert!(came.late < late && came.latest < latest, "{of}");
            assert!(came.bytes * 8e-6 > 0.8 * mbit, "{of}");
            assert!(came.pictures > 35.0, "{of}");
        }
    }

    #[test]
    fn letters_go_at_once_and_a_wandering_network_is_not_taken_for_a_slow_one() {
        let mut pace = Pace::new(Some(4e6), false);
        let came = stream(&mut pace, |_| way(100.0, 6.0, 4.0, 0.0), 300.0, 10.0, 1.0);
        assert!(came.pictures > 59.0 && came.latest < 0.016, "{came:?}");
        assert_eq!(pace.rate, 4e6); // (they say nothing of it)
        let mut pace = Pace::new(Some(4e6), false);
        let wanders = |_| way(100.0, 6.0, 4.0, 30.0);
        let came = stream(&mut pace, wanders, 60e3, 40.0, 3.0);
        assert!(came.pictures > 55.0 && came.late < 0.06, "{came:?}");
        assert!(pace.rate > 3e6, "{}", pace.rate);
    }

    #[test]
    fn a_network_that_gets_slower_is_noticed_soon_and_one_that_gets_faster_again_too() {
        let changes = |t: f64| {
            way(
                if (10.0..20.0).contains(&t) { 5.0 } else { 20.0 },
                10.0,
                8.0,
                0.0,
            )
        };
        let came = full(changes, 13.0, 11.0);
        assert!(came.late < 0.09 && came.bytes * 8e-6 > 4.0, "{came:?}");
        let came = full(changes, 24.0, 22.0);
        assert!(came.late < 0.075 && came.bytes * 8e-6 > 15.0, "{came:?}");
    }

    #[test]
    fn a_slow_phone_gets_fewer_pictures_not_late_ones() {
        // (30 ms for each: 33 a second at the most)
        for wants in [300.0, 40e3] {
            let came = stream(
                &mut Pace::new(None, false),
                |_| way(100.0, 6.0, 30.0, 0.0),
                wants,
                20.0,
                3.0,
            );
            assert!((22.0..34.0).contains(&came.pictures), "{came:?}");
            assert!(came.late < 0.06 && came.latest < 0.075, "{came:?}");
        }
    }

    #[test]
    fn a_film_player_on_a_wandering_network_keeps_its_rate() {
        // (it shows each picture for a sixtieth of a second, however close two of them come)
        let of = |film| {
            let mut pace = Pace::new(None, film);
            let wanders = |_| way(20.0, 10.0, 16.0, 30.0);
            stream(&mut pace, wanders, 5e3, 30.0, 3.0)
        };
        let (film, other) = (of(true), of(false));
        assert!(film.pictures > 50.0 && film.late < 0.07, "{film:?}");
        assert!(film.pictures > 1.2 * other.pictures, "{film:?} {other:?}");
    }

    #[test]
    fn a_picture_kept_back_gets_another_after_it_and_a_phone_that_is_gone_is_lost() {
        let mut pace = Pace::new(None, false);
        pace.sent(1, 5000, 1.0);
        pace.seen(1, 0.005, 0.005, 1.02);
        assert_eq!(pace.kept_back_at(), None);
        pace.sent(2, 300, 2.0);
        assert!(!pace.kept_back(2.03) && pace.kept_back(2.12));
        pace.nudges = NUDGES;
        assert!(!pace.kept_back(3.0));
        // (a word of nothing that was sent, and one said twice, change nothing)
        pace.seen(1, 0.0, 0.0, 3.0);
        assert!(pace.kept_back_at().is_none() && !pace.lost(3.0));
        assert!(pace.lost(2.1 + UNSEEN_S));
        pace.seen(77, 0.0, 0.0, 11.0);
        assert!(!pace.lost(60.0) && pace.waiting() == 0.0);
    }

    #[test]
    fn a_picture_is_never_enlarged_here_and_never_larger_than_a_phone_plays() {
        assert_eq!(room((1280, 800)), (1280, 800));
        assert_eq!(room((800, 1280)), (800, 1280));
        assert_eq!(room((2560, 1600)), (1920, 1200));
        assert_eq!(room((1600, 2560)), (1200, 1920));
        assert_eq!(room((1080, 2400)), (864, 1920));
        assert_eq!(room((1341, 801)), (1340, 800));
        let of = |from, room, fit| {
            let fitted = Fitted::of(from, room, fit);
            (fitted.part, fitted.size)
        };
        // (as it is, where it fits)
        assert_eq!(
            of((1920, 1200), (1920, 1200), "contain"),
            ((1920, 1200), (1920, 1200))
        );
        assert_eq!(
            of((1280, 720), (1920, 1200), "contain"),
            ((1280, 720), (1280, 720))
        );
        assert_eq!(
            of((2560, 1440), (1280, 800), "contain"),
            ((2560, 1440), (1280, 720))
        );
        assert_eq!(
            of((1920, 1200), (800, 1280), "contain"),
            ((1920, 1200), (800, 500))
        );
        assert_eq!(
            of((1920, 1080), (1280, 800), "cover"),
            ((1728, 1080), (1280, 800))
        );
        assert_eq!(
            of((1280, 720), (1920, 1200), "cover"),
            ((1152, 720), (1152, 720))
        );
        assert_eq!(
            of((1920, 1080), (1280, 800), "stretch"),
            ((1920, 1080), (1280, 800))
        );
        assert_eq!(
            of((1367, 769), (1920, 1200), "contain"),
            ((1366, 768), (1366, 768))
        );
        let asked = Asked::of("width=2560&height=1600&fps=500&way=file");
        assert_eq!(
            (asked.room, asked.fps, asked.keeps),
            ((1920, 1200), 60, true)
        );
        for odd in ["", "width=x&height=-3&fps=nan", "width=1e99&height=0"] {
            let asked = Asked::of(odd);
            let (w, h) = asked.room;
            assert!(
                (LEAST..=1920).contains(&w) && (LEAST..=1920).contains(&h),
                "{odd}"
            );
            assert!(!asked.keeps && (10..=60).contains(&asked.fps), "{odd}");
        }
    }

    fn asked(w: i64, h: i64) -> Asked {
        Asked {
            room: (w, h),
            fps: 60,
            keeps: false,
        }
    }

    fn source(kind: &str, fit: &str) -> Source {
        Source {
            kind: kind.into(),
            id: "1".into(),
            name: String::new(),
            region: None,
            fit: fit.into(),
            cursor: true,
        }
    }

    /// The one program's line, and what its frames are.
    fn line(programs: &Programs) -> (String, bool, (i64, i64)) {
        assert!(programs.screen && programs.lines.len() == 1);
        (programs.lines[0].join(" "), programs.whole, programs.size)
    }

    #[test]
    fn a_screen_s_pixels_go_to_the_engine_as_they_are_where_they_fit() {
        let x11 = capture::Capture {
            inputs: texts(&["-f", "x11grab", "-i", ":0+0,0"]),
            ..capture::Capture::default()
        };
        let of = |from, plain: bool, fit: &str, room| {
            let source = source("monitor", fit);
            line(&capture_programs("ff", &x11, &source, from, || plain, room))
        };
        // (nothing decoded or encoded on the way: each such step kept a frame back)
        assert_eq!(
            of(Some((1280, 800)), true, "contain", asked(1280, 800)),
            (
                "ff -v error -nostdin -f x11grab -i :0+0,0 -c copy -f rawvideo pipe:1".into(),
                true,
                (1280, 800)
            )
        );
        let (command, whole, size) = of(Some((1280, 800)), false, "contain", asked(1280, 800));
        assert!(command.ends_with("-vf setpts=N/60/TB -pix_fmt bgr0 -f rawvideo pipe:1"));
        assert!(whole && size == (1280, 800));
        let (command, whole, size) = of(Some((1920, 1200)), true, "contain", asked(1280, 800));
        let scales = "scale=1280:800:out_color_matrix=bt709:out_range=tv -pix_fmt yuv420p";
        assert!(command.contains(scales), "{command}");
        assert!(!whole && size == (1280, 800));
        let (command, whole, size) = of(Some((1280, 720)), true, "cover", asked(1920, 1200));
        assert!(
            command.contains(",crop=1152:720 -pix_fmt bgr0"),
            "{command}"
        );
        assert!(whole && size == (1152, 720));
        // (a window: ffmpeg finds how large it is, and fits it as a panel's)
        let (command, whole, size) = of(None, true, "contain", asked(1280, 800));
        assert!(command.contains("pad=1280:800:") && command.contains("out_color_matrix=bt709"));
        assert!(!whole && size == (1280, 800));
    }

    #[test]
    fn windows_gives_a_frame_when_something_changed_and_wayland_s_program_fits_them_itself() {
        let graphics = capture::Capture {
            inputs: texts(&[
                "-f",
                "lavfi",
                "-i",
                "gfxcapture=hmonitor=0x1:max_framerate=60",
            ]),
            prefilter: "hwdownload,format=bgra".into(),
            ..capture::Capture::default()
        };
        let monitor = source("monitor", "contain");
        let size = Some((1920, 1200));
        let never = || panic!("only X11 is asked");
        let programs = capture_programs("ff", &graphics, &monitor, size, never, asked(1920, 1200));
        let (command, whole, _) = line(&programs);
        assert!(command.ends_with(
            "-vf hwdownload,format=bgra -fps_mode passthrough -pix_fmt bgra -f rawvideo pipe:1"
        ));
        assert!(whole);
        let feeder = capture::Capture {
            feeder: texts(&["libre-panel", "wayland-feed"]),
            inputs: texts(&["-f", "rawvideo", "-i", "pipe:0"]),
            ..capture::Capture::default()
        };
        let programs = capture_programs("ff", &feeder, &monitor, None, never, asked(1280, 800));
        assert_eq!(
            line(&programs),
            ("libre-panel wayland-feed".into(), true, (1280, 800))
        );
    }

    fn showing(kind: &'static str, path: PathBuf) -> Showing {
        Showing {
            path,
            kind,
            fit: "contain".into(),
            position: 12.5,
            paused: false,
            jump: 3,
            fps: Some(24.0),
        }
    }

    #[test]
    fn a_video_plays_from_where_it_stands_and_paused_shows_that_frame() {
        let mut film = showing("video", "/films/a film.mp4".into());
        let of = |film: &Showing, from| video_programs("ff", film, from, asked(1280, 800));
        let programs = of(&film, (1280, 720));
        assert!(!programs.screen && !programs.whole && programs.size == (1280, 720));
        assert_eq!(
            programs.lines[0].join(" "),
            "ff -v error -nostdin -ss 12.500 -i /films/a film.mp4 -an -sn -vf \
             scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,realtime \
             -pix_fmt yuv420p -f rawvideo pipe:1"
        );
        (film.paused, film.position, film.fps) = (true, 0.0, Some(120.0));
        let command = of(&film, (3840, 2160)).lines[0].join(" ");
        assert!(
            command.contains("-i /films/a film.mp4 -frames:v 1 -an"),
            "{command}"
        );
        assert!(command.contains("scale=1280:720:") && command.contains(",fps=60,"));
        assert!(!command.contains("realtime") && !command.contains("-ss"));
        // (as it goes on it is the same; paused, moved, another file: something else)
        let (now, mut later) = (showing("video", "a".into()), showing("video", "a".into()));
        later.position = 20.0;
        let same = |a: &Showing, b: &Showing| {
            Shown::Player(a.clone()).goes_on_as(&Shown::Player(b.clone()))
        };
        assert!(same(&now, &later));
        later.paused = true;
        assert!(!same(&now, &later));
        later = showing("video", "a".into());
        later.jump += 1;
        assert!(!same(&now, &later));
        assert!(!Shown::Player(now).goes_on_as(&Shown::Monitor(source("monitor", "cover"))));
    }

    /// A picture as a stream wrote it.
    struct Picture {
        number: u32,
        what: u8,
        size: Option<(u16, u16)>,
        h264: Vec<u8>,
    }

    /// What a stream writes, read as a phone does; it says each picture is seen at once, and
    /// after so many of them it is gone.
    struct Phone {
        ear: Arc<Ear>,
        held: Vec<u8>,
        pictures: Vec<Picture>,
        stays: usize,
        written: usize,
    }

    impl Write for Phone {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.held.extend(bytes);
            self.written += 1;
            if self.written == 1 {
                assert_eq!(self.held, b"LPV1");
                self.held.clear();
                return Ok(bytes.len());
            }
            let word = |at: usize| u32::from_le_bytes(self.held[at..at + 4].try_into().unwrap());
            let (length, number, what) = (word(0) as usize, word(4), self.held[16]);
            let sized = what & 2 != 0;
            let size = sized.then(|| {
                let side = |at: usize| u16::from_le_bytes([self.held[at], self.held[at + 1]]);
                (side(20), side(22))
            });
            let from = if sized { 24 } else { 20 };
            assert_eq!(self.held.len(), from + length);
            let h264 = self.held.split_off(from);
            self.held.clear();
            self.pictures.push(Picture {
                number,
                what,
                size,
                h264,
            });
            self.ear.hears(|heard| {
                heard.seen = Some(Shot {
                    number,
                    since: 0.0,
                    took: 0.0,
                    at: Instant::now(),
                });
            });
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            match self.pictures.len() < self.stays {
                true => Ok(()),
                false => Err(std::io::ErrorKind::BrokenPipe.into()),
            }
        }
    }

    #[test]
    fn a_stream_shows_what_the_panel_does_and_ends_with_it() {
        if engine().is_none() {
            return; // (needs Libre Panel's engine)
        }
        let folder = std::env::temp_dir().join(format!("lp-phone-video-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = |name: &str, w: usize, h: usize, colour: [u8; 3]| {
            let image = Image::new(lp_pixels::Mode::RGB, w, h, &colour);
            let path = folder.join(name);
            std::fs::write(&path, lp_devices::png::encode(&image).unwrap()).unwrap();
            showing("picture", path)
        };
        let shows = [
            picture("one.png", 320, 200, [200, 30, 30]),
            picture("two.png", 100, 300, [30, 200, 30]),
        ];
        let ear = Arc::new(Ear::default());
        let phone = |stays| Phone {
            ear: Arc::clone(&ear),
            held: Vec::new(),
            pictures: Vec::new(),
            stays,
            written: 0,
        };
        // one picture, then another, then the theme again
        let began = Instant::now();
        let now = || {
            let at = (began.elapsed().as_millis() / 1500) as usize;
            shows.get(at).cloned().map(Shown::Player)
        };
        let mut out = phone(usize::MAX);
        let mut stream = Stream::new(asked(320, 200), Arc::clone(&ear), None);
        assert_eq!(stream.run(&mut out, &now), "the panel shows its theme");
        drop(stream);
        let numbers: Vec<u32> = out.pictures.iter().map(|picture| picture.number).collect();
        assert_eq!(numbers, (1..=numbers.len() as u32).collect::<Vec<_>>());
        assert!(numbers.len() >= 2, "{numbers:?}");
        // (a keyframe with its size first, even in time as the Player's are, then none)
        let what: Vec<_> = out.pictures.iter().map(|p| (p.what, p.size)).collect();
        assert_eq!(what[0], (1 | 2 | 4, Some((320, 200))));
        assert!(what[1..].iter().all(|what| *what == (4, None)), "{what:?}");
        assert!(
            out.pictures[0].h264.starts_with(&[0, 0, 0, 1, 0x67]),
            "its SPS first"
        );
        // a phone that goes, and one that asks for a newer stream
        let mut stream = Stream::new(asked(320, 200), Arc::clone(&ear), None);
        let always = || Some(Shown::Player(shows[0].clone()));
        assert_eq!(stream.run(&mut phone(1), &always), "the phone is gone");
        ear.hears(|heard| heard.replaced = true);
        let mut stream = Stream::new(asked(320, 200), Arc::clone(&ear), None);
        let end = stream.run(&mut phone(usize::MAX), &always);
        assert_eq!(end, "the phone asked for a newer one");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_a_phone_says_counts_for_its_own_stream_alone() {
        let ear = Arc::new(Ear::default());
        is_panel("test-says-a", 4);
        phones().get_mut("test-says-a").unwrap().ear = Some(Arc::clone(&ear));
        let told = |text: &str| match lp_py::json::loads(text) {
            Ok(Value::Dict(told)) => told,
            _ => panic!("{text}"),
        };
        seen("test-says-b", &told(r#"{"seen": 9}"#));
        seen("test-says-a", &told(r#"{"since": 9}"#));
        seen("test-says-a", &told(r#"{"seen": "9"}"#));
        seen("test-says-a", &told(r#"{"seen": -1}"#));
        assert!(lock(&ear.heard).seen.is_none());
        seen(
            "test-says-a",
            &told(r#"{"seen": 9, "since": 25, "took": 1e30}"#),
        );
        seen("test-says-a", &told(r#"{"seen": 8}"#));
        let shot = lock(&ear.heard).seen.unwrap();
        assert_eq!((shot.number, shot.since, shot.took), (9, 0.025, 0.0));
        phones().remove("test-says-a");
    }
}
