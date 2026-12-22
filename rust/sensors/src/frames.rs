//! The frames of the game one plays, counted (sensors/presentmon.py's FrameTimes,
//! FrameCounter, limited_by and Columns): what PresentMon's lines (or RTSS's and MangoHud's
//! samples) come to.
//!
//! Readings: `game.fps` (the last second), `game.frametime` (ms), `game.low` (the 1% lows of
//! the last 30 s, in fps), `game.frametime_peak` (the longest frame time since the last
//! reading), `game.limiter` (`cpu`, `gpu` or `cap`: who holds the frame rate down), `game.app`
//! (the program), `game.fps_trace` (the frame rate finely: 25 points a second over the last
//! five seconds, as a list of numbers in text), and what every frame of the round has come to
//! (`game.fps_avg`, `game.fps_1low`, `game.fps_01low`, `game.frametime_avg`,
//! `game.frametime_max`).
//!
//! The game is the program that the `game` service found (`set_target`); without it, or where
//! that program drew nothing for the last half minute, the program with the most frames of
//! those that may be games: not a browser or another program of `NOT_GAMES`, nor one the
//! person never counts as a game (`set_ignored`). The desktop compositor and known overlays
//! never count.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use lp_py::Value;
use lp_render::Reading;

use crate::lhm::Readings;

/// seconds the frame rate is taken over
pub const WINDOW: f64 = 1.0;
/// seconds the 1% lows are taken over
pub const LOWS_WINDOW: f64 = 30.0;
/// a round's frame times up to this are counted in steps of 0.01 ms, longer of 1 ms
pub const FINE_MS: f64 = 100.0;
/// what a round's frames come to is worked out anew at most this often
pub const ROUND_EVERY_S: f64 = 1.0;
/// a game's frame rate holds this long after its frames last counted: PresentMon's lines come
/// in bunches, and under load (an anti-cheat's game) a bunch may come later than a second, so
/// the rate would go and the game module would show "No game running" for a moment
pub const HOLD_SECONDS: f64 = 3.0;
/// seconds of the fine frame rate in each reading
pub const TRACE_S: f64 = 5.0;
/// a point is the rate of the frames of this long up to it ...
pub const TRACE_WINDOW_S: f64 = 0.1;
/// ... of the samples of this long, where they are samples (RTSS's)
pub const SAMPLED_WINDOW_S: f64 = 0.3;
/// a frame placed this much earlier than it came: placed anew from it
pub const TRACE_SLACK_S: f64 = 0.5;
/// A fine course of a reading: this many points a second, the last this long before the
/// reading that brings it (sensors/base.py).
pub const TRACE_RATE: f64 = 25.0;
pub const TRACE_LAG_S: f64 = 0.25;
pub const IGNORED: [&str; 9] = [
    "dwm.exe",
    "explorer.exe",
    "<unknown>",
    "steamwebhelper.exe",
    "discord.exe",
    "nvidia overlay.exe",
    "gamebar.exe",
    "librepanel.exe",
    "libre-panel.exe",
];
/// Programs that draw for hours and are not games: browsers and the web views of apps (Libre
/// Panel's own editor is one), live wallpapers, chat, music and other Electron apps, video
/// players, OBS and the parts of the Windows shell that draw. A browser draws at the screen's
/// rate while something moves in it and nothing while it is still, so as the program with the
/// most frames it came and went as "the game" (#97). They are left out of that choice only:
/// the game the `game` service found counts whatever it is (a game streamed in a browser, with
/// chrome.exe in its `programs`). By file name in lower case without ".exe", with Linux's
/// names where they differ from Windows' (MangoHud names its logs by the program). Opera GX is
/// opera.exe; Yandex's browser (browser.exe) has too plain a name to be here.
pub const NOT_GAMES: &[&str] = &[
    // browsers
    "chrome",
    "chromium",
    "chromium-browser",
    "msedge",
    "firefox",
    "firefox-bin",
    "firefox-esr",
    "brave",
    "opera",
    "vivaldi",
    "vivaldi-bin",
    "arc",
    "zen",
    "librewolf",
    "waterfox",
    "floorp",
    "maxthon",
    "palemoon",
    "thorium",
    "duckduckgo",
    "iexplore",
    "qqbrowser",
    "360se",
    "360chrome",
    "sogouexplorer",
    // web views: WebView2 (Windows), WebKitGTK (Linux)
    "msedgewebview2",
    "webkitwebprocess",
    // live wallpapers: Wallpaper Engine's, Lively
    "wallpaper32",
    "wallpaper64",
    "lively",
    // chat, music, an editor
    "slack",
    "teams",
    "ms-teams",
    "teams-for-linux",
    "whatsapp",
    "telegram",
    "telegram-desktop",
    "spotify",
    "code",
    "code-oss",
    "vscodium",
    "codium",
    // Linux's names of two that IGNORED leaves out on Windows
    "discord",
    "steamwebhelper",
    // video players
    "vlc",
    "mpv",
    "mpc-hc",
    "mpc-hc64",
    "mpc-be",
    "mpc-be64",
    "potplayermini",
    "potplayermini64",
    // recording and streaming
    "obs64",
    "obs32",
    "obs",
    // the Windows shell
    "applicationframehost",
    "searchhost",
    "searchapp",
    "searchui",
    "startmenuexperiencehost",
    "shellexperiencehost",
    "textinputhost",
    "lockapp",
    "widgets",
];
/// the programs whose kind is kept at most (`FrameCounter::kind`): more, and all are judged anew
const KINDS_HELD: usize = 512;
/// the time from one frame to the next, as PresentMon 2 (and 1) names it
const FRAME_COLUMNS: [&str; 4] = [
    "MsBetweenPresents",
    "msBetweenPresents",
    "FrameTime",
    "MsBetweenAppStart",
];
/// how long each side works and waits for the other, per frame (PresentMon 2): named like
/// this by 2.3 and by --v2_metrics, with an Ms in front by the default of 2.6 and later
const WAIT_COLUMNS: [[&str; 4]; 2] = [
    ["CPUBusy", "CPUWait", "GPUBusy", "GPUWait"],
    ["MsCPUBusy", "MsCPUWait", "MsGPUBusy", "MsGPUWait"],
];
const FINE_STEPS: i64 = 10_000;
/// What the frames of a round come to: the readings' names after `game.`, unit and label.
pub const ROUND_READINGS: [(&str, &str, &str); 5] = [
    ("fps_avg", "fps", "Average FPS of the round"),
    ("fps_1low", "fps", "1% low of the round"),
    ("fps_01low", "fps", "0.1% low of the round"),
    ("frametime_avg", "ms", "Average frame time of the round"),
    ("frametime_max", "ms", "Longest frame of the round"),
];

/// How long the processor and the graphics card work and wait for each other in a frame:
/// CPU busy, CPU wait, GPU busy, GPU wait.
pub type Waits = [f64; 4];

/// Every frame time of a round, counted by its length: in steps of 0.01 ms up to `FINE_MS`,
/// of 1 ms above (a stutter that long is one however it is rounded). So a round of any length
/// takes at most some 15,000 counts, and its lows are those of all its frames, exact to the
/// step.
#[derive(Default)]
pub struct FrameTimes {
    /// step -> frames of that length
    counts: BTreeMap<i64, u64>,
    pub frames: u64,
    pub total_ms: f64,
    pub longest: f64,
    /// (when, figures)
    figures: Option<(f64, Option<[f64; 5]>)>,
}

impl FrameTimes {
    pub fn add(&mut self, ms: f64) {
        let step = if ms < FINE_MS {
            (lp_py::round(ms * 100.0) as i64).max(1)
        } else {
            FINE_STEPS + lp_py::round(ms - FINE_MS) as i64
        };
        *self.counts.entry(step).or_insert(0) += 1;
        self.frames += 1;
        self.total_ms += ms;
        self.longest = self.longest.max(ms);
    }

    /// The frame time (ms) that `per_mille` thousandths of the frames take at most, by the
    /// nearest rank (990: the 99th percentile); none without frames.
    pub fn percentile(&self, per_mille: u64) -> Option<f64> {
        if self.frames == 0 {
            return None;
        }
        let rank = (self.frames * per_mille).div_ceil(1000);
        // the frames from that rank on, the slowest first
        let slower = (self.frames + 1).saturating_sub(rank);
        let mut seen = 0;
        for (step, count) in self.counts.iter().rev() {
            seen += count;
            if seen >= slower {
                return Some(if *step <= FINE_STEPS {
                    *step as f64 / 100.0
                } else {
                    FINE_MS + (*step - FINE_STEPS) as f64
                });
            }
        }
        None
    }

    /// What the frames come to, in the order of `ROUND_READINGS`; none without frames. With
    /// `now` (seconds) worked out at most every `ROUND_EVERY_S`.
    pub fn figures(&mut self, now: Option<f64>) -> Option<[f64; 5]> {
        if let (Some(now), Some((at, found))) = (now, &self.figures) {
            if now - at < ROUND_EVERY_S {
                return *found;
            }
        }
        let found = (self.frames > 0).then(|| {
            let mean = self.total_ms / self.frames as f64;
            let at = |per_mille| {
                self.percentile(per_mille)
                    .filter(|ms| *ms != 0.0)
                    .unwrap_or(mean)
            };
            [
                1000.0 / mean,
                1000.0 / at(990),
                1000.0 / at(999),
                mean,
                self.longest,
            ]
        });
        if let Some(now) = now {
            self.figures = Some((now, found));
        }
        found
    }
}

/// statistics.median.
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// limited_by: `cpu`, `gpu` or `cap` from the waits of the last frames, or none. Judged from
/// the waits, not from the load: when the GPU waits longer for the CPU than the CPU for the
/// GPU, the CPU holds the frame rate down. When neither waits much and both work much less
/// than a frame takes, something else does: a frame rate limit, or vertical sync.
pub fn limited_by(waits: &[Waits], mean: f64) -> Option<&'static str> {
    if waits.len() < 3 || mean.is_nan() || mean <= 0.0 {
        return None;
    }
    let of = |i: usize| median(waits.iter().map(|w| w[i]).collect());
    let (cpu_busy, cpu_wait, gpu_busy, gpu_wait) = (of(0), of(1), of(2), of(3));
    if cpu_busy.max(gpu_busy) < 0.6 * mean && cpu_wait.max(gpu_wait) < 0.25 * mean {
        return Some("cap");
    }
    Some(if gpu_wait > cpu_wait { "cpu" } else { "gpu" })
}

/// Where PresentMon's CSV puts what is needed. The header row comes with the first frame, not
/// when PresentMon starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Columns {
    pub app: usize,
    pub frame: usize,
    pub waits: Option<[usize; 4]>,
}

impl Columns {
    /// The columns of a header row; none if the row is no header or has no frame time.
    pub fn of(header: &[String]) -> Option<Columns> {
        let place = |name: &str| header.iter().position(|column| column == name);
        let frame = FRAME_COLUMNS.iter().find_map(|name| place(name))?;
        let app = place("Application")?;
        let waits = WAIT_COLUMNS.iter().find_map(|names| {
            Some([
                place(names[0])?,
                place(names[1])?,
                place(names[2])?,
                place(names[3])?,
            ])
        });
        Some(Columns { app, frame, waits })
    }

    /// (program, frame time, waits) of a row; none for a row that is no frame (PresentMon
    /// writes `NA` where it measured nothing).
    pub fn frame_of(&self, row: &[String]) -> Option<(String, f64, Option<Waits>)> {
        let number = |at: usize| lp_py::float_of_str(row.get(at)?);
        let (app, ms) = (row.get(self.app)?.clone(), number(self.frame)?);
        let waits = self.waits.and_then(|at| {
            Some([
                number(at[0])?,
                number(at[1])?,
                number(at[2])?,
                number(at[3])?,
            ])
        });
        Some((app, ms, waits))
    }

    /// `frame_of(&csv_row(line))` with much less work, where the program's frames count
    /// (`counts`, asked of the program's field before any number is read): none where they do
    /// not. The fields a frame needs are taken where they are in the line, a string made for
    /// none of them; a line where a field before them, or one of them, begins with a double
    /// quote, or one of them has a CR or LF in it (PresentMon writes none), is read by
    /// `csv_row`.
    pub fn frame_in<'l>(
        &self,
        line: &'l str,
        counts: impl FnOnce(&str) -> bool,
    ) -> Option<(Cow<'l, str>, f64, Option<Waits>)> {
        let wanted = self.wanted();
        let mut found = [None; WANTED];
        let mut counts = Some(counts);
        let mut plain = Plain::new(line);
        // the columns wanted from the first on (the program's: PresentMon's first)
        while let Some(next) = wanted
            .iter()
            .copied()
            .filter(|at| *at >= plain.column)
            .min()
        {
            if next == usize::MAX {
                break;
            }
            let field = match plain.field_at(next) {
                Ok(Some(field)) => field,
                Ok(None) => break, // (the line has no more columns)
                Err(NotPlain) => return self.frame_in_row(line, found[0], counts),
            };
            for (place, at) in found.iter_mut().zip(wanted) {
                if at == next {
                    *place = Some(field);
                }
            }
            if next == self.app && !counts.take().is_some_and(|counts| counts(field)) {
                return None;
            }
        }
        let app = found[0]?;
        let ms = number(found[1]?)?;
        let waits = self.waits.and_then(|_| {
            Some([
                number(found[2]?)?,
                number(found[3]?)?,
                number(found[4]?)?,
                number(found[5]?)?,
            ])
        });
        Some((Cow::Borrowed(app), ms, waits))
    }

    /// `frame_in` of a line that `csv_row` reads; `app`: the program, where it was taken (and
    /// `counts` asked) before.
    fn frame_in_row<'l>(
        &self,
        line: &'l str,
        app: Option<&'l str>,
        counts: Option<impl FnOnce(&str) -> bool>,
    ) -> Option<(Cow<'l, str>, f64, Option<Waits>)> {
        let mut row = csv_row(line);
        let app = match (app, counts) {
            (Some(app), _) => Cow::Borrowed(app),
            (None, Some(counts)) => {
                if !counts(row.get(self.app)?) {
                    return None;
                }
                Cow::Owned(std::mem::take(&mut row[self.app]))
            }
            (None, None) => return None,
        };
        let number = |column: usize| number(row.get(column)?);
        let ms = number(self.frame)?;
        let waits = self.waits.and_then(|at| {
            Some([
                number(at[0])?,
                number(at[1])?,
                number(at[2])?,
                number(at[3])?,
            ])
        });
        Some((app, ms, waits))
    }

    /// The columns a frame needs, in this order: program, frame time, the four waits
    /// (`usize::MAX` where there are none).
    fn wanted(&self) -> [usize; WANTED] {
        let [cpu_busy, cpu_wait, gpu_busy, gpu_wait] = self.waits.unwrap_or([usize::MAX; 4]);
        [self.app, self.frame, cpu_busy, cpu_wait, gpu_busy, gpu_wait]
    }
}

/// how many columns a frame needs (`Columns::wanted`)
const WANTED: usize = 6;

/// A line that only `csv_row` reads right.
struct NotPlain;

/// The fields of a line of CSV one after the other, borrowed from it. They are those of
/// `csv_row` for as long as none begins with a double quote (a field in quotes may have commas
/// in it), and where the one taken has no CR or LF (`csv_row` leaves them out; a quote within
/// a field it keeps). (The CRs and LFs at the end of the line are left out as it leaves them
/// out.)
struct Plain<'l> {
    /// the line from the next field on; none past its last field
    rest: Option<&'l str>,
    /// the next field's column
    column: usize,
}

impl<'l> Plain<'l> {
    fn new(line: &'l str) -> Plain<'l> {
        Plain {
            rest: Some(line.trim_end_matches(['\r', '\n'])),
            column: 0,
        }
    }

    /// The field at `column` (from the next one on), the fields before it passed over; none
    /// where the line has fewer columns.
    fn field_at(&mut self, column: usize) -> Result<Option<&'l str>, NotPlain> {
        loop {
            let Some(rest) = self.rest else {
                return Ok(None);
            };
            let bytes = rest.as_bytes();
            // (a quote after a CR or LF at a field's beginning begins a quoted field too)
            if matches!(bytes.first(), Some(b'"' | b'\r' | b'\n')) {
                return Err(NotPlain);
            }
            let taken = self.column == column;
            let end = if taken {
                bytes
                    .iter()
                    .position(|byte| matches!(byte, b',' | b'\r' | b'\n'))
            } else {
                bytes.iter().position(|byte| *byte == b',')
            };
            let field = match end {
                Some(at) if bytes[at] != b',' => return Err(NotPlain),
                Some(at) => {
                    self.rest = Some(&rest[at + 1..]);
                    &rest[..at]
                }
                None => {
                    self.rest = None;
                    rest
                }
            };
            self.column += 1;
            if taken {
                return Ok(Some(field));
            }
        }
    }
}

/// lp_py::float_of_str, without its two strings where the text has only printable ASCII and
/// no underscore (PresentMon's numbers and `NA`): it takes such a text as it is, the whole of
/// it a number in Rust's grammar, which is what `parse` reads.
fn number(text: &str) -> Option<f64> {
    if text
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'_')
    {
        text.parse().ok()
    } else {
        lp_py::float_of_str(text)
    }
}

/// A line of CSV as its fields (csv.reader's default dialect: commas, fields in double quotes
/// with a quote doubled inside).
pub fn csv_row(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if quoted {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            quoted = true;
        } else if ch == ',' {
            fields.push(std::mem::take(&mut field));
        } else if ch != '\r' && ch != '\n' {
            field.push(ch);
        }
    }
    fields.push(field);
    fields
}

type Frame = (f64, f64, Option<Waits>);

/// A program's name as `NOT_GAMES` and the person's list have it: lower case, without ".exe".
pub fn plain_name(app: &str) -> String {
    let lower = lp_py::lower(lp_py::strip(app));
    match lower.strip_suffix(".exe") {
        Some(stem) => stem.to_string(),
        None => lower,
    }
}

/// What a program's frames are to the counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// never counted: the compositor, an overlay (`IGNORED`); a program that is not a game
    /// (`NOT_GAMES`, the person's list) unless it is the game found
    Never,
    /// the game the `game` service found
    Target,
    /// any other: it counts where it has the most frames
    Other,
}

/// What `app`'s frames are with the game found `target` (lower case) and the person's list
/// `never` (as `plain_name` makes them).
fn judge(app: &str, target: Option<&str>, never: &[String]) -> Kind {
    let lower = lp_py::lower(app);
    if app.is_empty() || IGNORED.contains(&lower.as_str()) {
        return Kind::Never;
    }
    if target == Some(lower.as_str()) {
        return Kind::Target;
    }
    let plain = lower.strip_suffix(".exe").unwrap_or(&lower);
    if NOT_GAMES.contains(&plain) || never.iter().any(|name| name == plain) {
        return Kind::Never;
    }
    Kind::Other
}

/// The hash of the maps that are asked a program's name at every line or frame (`Noted`,
/// `FrameCounter::kinds`): FNV-1a, a few instructions a byte, where the standard one (SipHash,
/// made to withstand keys chosen to collide) takes some hundreds a name. Their keys are the
/// names of the programs that show frames, at most `KINDS_HELD` of them.
#[derive(Clone, Copy)]
struct NameHash(u64);

impl Default for NameHash {
    fn default() -> NameHash {
        NameHash(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for NameHash {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

type ByName = BuildHasherDefault<NameHash>;

/// `map[app]`, made by `new` and put at the end the first time (as `entry(app.to_string())`
/// puts it), without a copy of the name each time.
fn held<'m, T>(map: &'m mut IndexMap<String, T>, app: &str, new: impl FnOnce() -> T) -> &'m mut T {
    let at = match map.get_index_of(app) {
        Some(at) => at,
        None => map.insert_full(app.to_string(), new()).0,
    };
    &mut map[at]
}

/// Which programs' frames count (`FrameCounter::counts`), as a reader of PresentMon's lines
/// notes it for itself, for one counter: a line of one that never counts (the compositor, a
/// browser, an overlay: most lines) is then passed over without the counter's lock. The notes
/// go as soon as the counter judges its programs anew (the target or the person's list
/// changed); a line read just as that happens counts as it would have a moment before.
#[derive(Default)]
pub struct Noted {
    /// the counter's count of its judgements (`FrameCounter::judged`), and its value when
    /// these were noted
    judged: Option<(Arc<AtomicU64>, u64)>,
    counts: HashMap<Box<str>, bool, ByName>,
}

impl Noted {
    /// Whether `app`'s frames count in `counter`: as noted, or asked of it under its lock
    /// (false where that is poisoned: nothing would be added to it either).
    pub fn counts(&mut self, app: &str, counter: &Mutex<FrameCounter>) -> bool {
        if let Some((judged, then)) = &self.judged {
            if judged.load(Ordering::Acquire) == *then {
                if let Some(counts) = self.counts.get(app) {
                    return *counts;
                }
            }
        }
        let Ok(mut locked) = counter.lock() else {
            return false;
        };
        let counts = locked.counts(app);
        // (under the lock: what that answer was judged with)
        let now = locked.judged.load(Ordering::Acquire);
        let same = self
            .judged
            .as_ref()
            .is_some_and(|(judged, then)| Arc::ptr_eq(judged, &locked.judged) && *then == now);
        if !same {
            self.counts.clear();
            self.judged = Some((locked.judged.clone(), now));
        }
        drop(locked);
        if self.counts.len() >= KINDS_HELD {
            self.counts.clear();
        }
        self.counts.insert(app.into(), counts);
        counts
    }
}

fn float(value: f64, unit: &str, label: &str) -> Reading {
    Reading {
        unit: unit.into(),
        label: label.into(),
        ..Reading::of(Value::Float(value))
    }
}

fn text(value: &str, unit: &str, label: &str) -> Reading {
    Reading {
        unit: unit.into(),
        label: label.into(),
        ..Reading::of(Value::Str(value.into()))
    }
}

/// Frames per program as they come; the rate of the one that counts.
///
/// The one that counts is the target (the game the service found), else (or where the target
/// drew nothing in the last half minute) the program with the most frames in the last second,
/// of those that may be games (`judge`): the frames of the others are not kept at all. Each
/// program's round holds its frames since it began to draw; half a minute without a frame
/// ends it. The target's lasts as long as it is the target, and ends when another program, or
/// none, is.
pub struct FrameCounter {
    /// every frame (PresentMon's), or samples of the frame time (RTSS's, MangoHud's): those
    /// are placed when they came, and between them the last one holds
    every_frame: bool,
    /// app -> frames of the last LOWS_WINDOW
    frames: IndexMap<String, VecDeque<Frame>>,
    /// app -> (when it was shown, how long it took) of the last TRACE_S and a bit
    shown: IndexMap<String, VecDeque<(f64, f64)>>,
    /// app -> the sum of its frame times so far, and the clock's time at that sum's 0
    sums: IndexMap<String, (f64, f64)>,
    /// app -> longest frame since the last readings()
    peaks: IndexMap<String, f64>,
    /// app -> every frame of its round
    rounds: IndexMap<String, FrameTimes>,
    target: Option<String>,
    /// the programs the person never counts as games (`set_ignored`): as given, and as
    /// `plain_name` makes them
    given: Vec<String>,
    never: Vec<String>,
    /// app -> what its frames are: judged at its first frame and kept, and judged anew when
    /// the target or the person's list changes, so that a frame costs a look-up
    kinds: HashMap<String, Kind, ByName>,
    /// how often the programs were judged anew (`rejudge`): what a reader of lines has noted
    /// of them (`Noted`) holds while this stays
    judged: Arc<AtomicU64>,
    /// the program that counted, when, and what its frames said then (held for a moment
    /// while they stall: HOLD_SECONDS)
    last: Option<(String, f64, Readings)>,
}

impl FrameCounter {
    pub fn new(every_frame: bool) -> FrameCounter {
        FrameCounter {
            every_frame,
            frames: IndexMap::new(),
            shown: IndexMap::new(),
            sums: IndexMap::new(),
            peaks: IndexMap::new(),
            rounds: IndexMap::new(),
            target: None,
            given: Vec::new(),
            never: Vec::new(),
            kinds: HashMap::default(),
            judged: Arc::new(AtomicU64::new(0)),
            last: None,
        }
    }

    fn is_target(&self, app: &str) -> bool {
        self.target.as_deref() == Some(lp_py::lower(app).as_str())
    }

    /// Which program is the game, as the `game` service finds it; none takes it back.
    pub fn set_target(&mut self, exe: Option<&str>) {
        let exe = exe.filter(|exe| !exe.is_empty()).map(lp_py::lower);
        if exe != self.target {
            let target = self.target.clone();
            // the game's round is over
            self.rounds
                .retain(|app, _| Some(lp_py::lower(app)) != target);
            self.target = exe;
            self.last = None;
            self.rejudge();
        }
    }

    /// The game the `game` service found, lower case; none for none.
    pub fn target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    /// The programs the person never counts as games (`[services.game] ignore`), by file
    /// name, in any case, with or without ".exe" ("chrome", "Chrome.exe"): left out of the
    /// choice of the program with the most frames as `NOT_GAMES` are; the game found counts
    /// all the same. (An entry that names a game in a library, as the list does for the
    /// `game` service, leaves out a program only of that very name.)
    pub fn set_ignored(&mut self, names: &[String]) {
        if names == self.given.as_slice() {
            return;
        }
        self.given = names.to_vec();
        let mut never: Vec<String> = names.iter().map(|name| plain_name(name)).collect();
        never.retain(|name| !name.is_empty());
        never.sort();
        never.dedup();
        if never != self.never {
            self.never = never;
            self.rejudge();
        }
    }

    /// Whether `app`'s frames would count (it is no overlay, and a game or the game found).
    pub fn counts(&mut self, app: &str) -> bool {
        self.kind(app) != Kind::Never
    }

    /// What `app`'s frames are: judged once, then looked up.
    fn kind(&mut self, app: &str) -> Kind {
        if let Some(kind) = self.kinds.get(app) {
            return *kind;
        }
        let kind = judge(app, self.target.as_deref(), &self.never);
        if self.kinds.len() >= KINDS_HELD {
            self.kinds.clear();
        }
        self.kinds.insert(app.to_string(), kind);
        kind
    }

    /// Every program judged anew (the target or the person's list changed). What is held of a
    /// program whose frames count no more goes: its frames would keep it the game.
    fn rejudge(&mut self) {
        self.kinds.clear();
        self.judged.fetch_add(1, Ordering::Release);
        let (target, never) = (self.target.as_deref(), self.never.as_slice());
        let counts = |app: &String| judge(app, target, never) != Kind::Never;
        self.frames.retain(|app, _| counts(app));
        self.shown.retain(|app, _| counts(app));
        self.sums.retain(|app, _| counts(app));
        self.peaks.retain(|app, _| counts(app));
        self.rounds.retain(|app, _| counts(app));
        if self.last.as_ref().is_some_and(|(app, _, _)| !counts(app)) {
            self.last = None;
        }
    }

    pub fn add(&mut self, app: &str, ms: f64, at: f64, waits: Option<Waits>) {
        if !(0.0 < ms && ms < 5000.0) {
            return;
        }
        // (judged once per program, not per frame: PresentMon tells every frame of every one)
        let kind = self.kind(app);
        if kind == Kind::Never {
            return;
        }
        let is_target = kind == Kind::Target;
        // (a program's name is copied into the maps at its first frame only)
        let frames = held(&mut self.frames, app, VecDeque::new);
        if frames.back().is_some_and(|last| at - last.0 > LOWS_WINDOW) && !is_target {
            self.rounds.shift_remove(app); // half a minute without a frame: another round
        }
        frames.push_back((at, ms, waits));
        let peak = held(&mut self.peaks, app, || 0.0);
        *peak = peak.max(ms);
        held(&mut self.rounds, app, FrameTimes::default).add(ms);
        while frames
            .front()
            .is_some_and(|first| at - first.0 > LOWS_WINDOW)
        {
            frames.pop_front();
        }
        let placed = self.placed(app, ms, at);
        let shown = held(&mut self.shown, app, VecDeque::new);
        // (in their order)
        let placed = shown.back().map_or(placed, |last| placed.max(last.0));
        shown.push_back((placed, ms));
        while let (Some(first), Some(last)) = (shown.front(), shown.back()) {
            if last.0 - first.0 > TRACE_S + 1.0 {
                shown.pop_front();
            } else {
                break;
            }
        }
    }

    /// When a frame that came at `at` was shown, on the clock of `at`. Every frame: the sum
    /// of the frame times so far, from the moment that fits the frame that came the soonest
    /// after it was shown (lines come in bunches, never before their frame); it is placed
    /// anew where a frame comes much later than it would be placed (frames missed, a pause).
    /// Samples: when they came.
    fn placed(&mut self, app: &str, ms: f64, at: f64) -> f64 {
        if !self.every_frame {
            return at;
        }
        let (total, zero) = held(&mut self.sums, app, || (0.0, at));
        *total += ms / 1000.0;
        if at - *total < *zero || at - (*zero + *total) > TRACE_SLACK_S {
            *zero = at - *total;
        }
        *zero + *total
    }

    /// What the frames say at `now`. Called once per reading of the sensors: the peak is the
    /// longest frame since the call before.
    pub fn readings(&mut self, now: f64) -> Readings {
        let mut best = self.counted(now);
        let peaks = std::mem::take(&mut self.peaks);
        let mut out = Readings::new();
        if let Some(app) = &best {
            out = self.metrics(app, now);
            self.last = Some((app.clone(), now, out.clone()));
        } else {
            // A game whose frames stall for a moment, or come late in a bunch, is still a
            // game, at the rate it had: held, with its fine course as far as it is known.
            let held = self.last.as_ref().filter(|(app, at, _)| {
                now - at <= HOLD_SECONDS && (self.target.is_none() || self.is_target(app))
            });
            match held.cloned() {
                Some((app, _, said)) => {
                    out = said;
                    match self.trace(&app, now) {
                        Some(trace) => out.insert(
                            "game.fps_trace".into(),
                            text(&trace, "fps", "Frame rate, 25 points a second"),
                        ),
                        None => out.shift_remove("game.fps_trace"),
                    };
                    best = Some(app);
                }
                None if self.target.is_none() => return out, // no game: no peak, nothing
                None => {}
            }
        }
        // With a game found (or just seen) the peak is always there, 0 without a frame. The
        // game found counts however few frames it has: a hitch of a second is one frame.
        let targeted = self.target.is_some() && best.as_ref().is_none_or(|app| self.is_target(app));
        let peak = if targeted {
            peaks
                .iter()
                .filter(|(app, _)| self.is_target(app))
                .map(|(_, peak)| *peak)
                .fold(0.0, f64::max)
        } else {
            peaks
                .get(best.as_deref().unwrap_or(""))
                .copied()
                .unwrap_or(0.0)
        };
        out.insert(
            "game.frametime_peak".into(),
            float(lp_py::round_digits(peak, 2), "ms", "Frame time peak"),
        );
        out
    }

    /// The program whose frames count now, or none (fewer than two in the last second).
    fn counted(&mut self, now: f64) -> Option<String> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        let apps: Vec<String> = self.frames.keys().cloned().collect();
        for app in apps {
            let Some(frames) = self.frames.get_mut(&app) else {
                continue;
            };
            while frames
                .front()
                .is_some_and(|first| now - first.0 > LOWS_WINDOW)
            {
                frames.pop_front();
            }
            if frames.is_empty() {
                self.frames.shift_remove(&app);
                self.peaks.shift_remove(&app);
                self.shown.shift_remove(&app);
                self.sums.shift_remove(&app);
                if !self.is_target(&app) {
                    // (the game's round goes on while it is the game)
                    self.rounds.shift_remove(&app);
                }
                continue;
            }
            let count = frames
                .iter()
                .filter(|frame| now - frame.0 <= WINDOW)
                .count();
            counts.push((app, count));
        }
        if self.target.is_some() {
            // The program the game service found counts. Where it drew nothing for the last
            // half minute (a launcher, an anti-cheat's starter that another program of the
            // game draws for), the program with the most frames does.
            let mine: Vec<(String, usize)> = counts
                .iter()
                .filter(|(app, _)| self.is_target(app))
                .cloned()
                .collect();
            if !mine.is_empty() {
                counts = mine;
            }
        }
        let mut best: Option<(String, usize)> = None;
        for (app, count) in counts {
            if count > best.as_ref().map_or(0, |(_, most)| *most) {
                best = Some((app, count));
            }
        }
        best.filter(|(_, count)| *count >= 2).map(|(app, _)| app)
    }

    fn metrics(&mut self, app: &str, now: f64) -> Readings {
        let frames = &self.frames[app];
        let recent: Vec<&Frame> = frames.iter().filter(|f| now - f.0 <= WINDOW).collect();
        let mean = lp_py::sum_floats(recent.iter().map(|f| f.1)) / recent.len() as f64;
        let mut slowest: Vec<f64> = frames.iter().map(|f| f.1).collect();
        slowest.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
        let low = &slowest[..(slowest.len() / 100).max(1)]; // the slowest 1 %
        let low = lp_py::sum_floats(low.iter().copied()) / low.len() as f64;
        let name = if lp_py::lower(app).ends_with(".exe") {
            let cut = app.chars().count() - 4;
            app.chars().take(cut).collect()
        } else {
            app.to_string()
        };
        let waits: Vec<Waits> = recent.iter().filter_map(|f| f.2).collect();
        let mut out = Readings::new();
        out.insert(
            "game.fps".into(),
            float(
                lp_py::round_digits(1000.0 / mean, 1),
                "fps",
                "Frames per second",
            ),
        );
        out.insert(
            "game.frametime".into(),
            float(lp_py::round_digits(mean, 2), "ms", "Frame time"),
        );
        out.insert(
            "game.low".into(),
            float(lp_py::round_digits(1000.0 / low, 1), "fps", "1% low"),
        );
        out.insert("game.app".into(), text(&name, "", "Game"));
        if let Some(trace) = self.trace(app, now) {
            out.insert(
                "game.fps_trace".into(),
                text(&trace, "fps", "Frame rate, 25 points a second"),
            );
        }
        if let Some(limiter) = limited_by(&waits, mean) {
            out.insert("game.limiter".into(), text(limiter, "", "Limited by"));
        }
        let figures = self
            .rounds
            .get_mut(app)
            .and_then(|round| round.figures(Some(now)));
        for ((name, unit, label), value) in ROUND_READINGS.iter().zip(figures.into_iter().flatten())
        {
            let digits = if *unit == "fps" { 1 } else { 2 };
            out.insert(
                format!("game.{name}"),
                float(lp_py::round_digits(value, digits), unit, label),
            );
        }
        out
    }

    /// `app`'s frame rate finely (`game.fps_trace`): `TRACE_RATE` points a second over the
    /// last `TRACE_S`, the last `TRACE_LAG_S` before `now`, as a list of numbers in text:
    /// `null` before its first frame, and at the end where the frame under way has not come
    /// yet (the next reading has it); none without frames.
    pub fn trace(&self, app: &str, now: f64) -> Option<String> {
        let shown = self.shown.get(app).filter(|shown| !shown.is_empty())?;
        let count = lp_py::round(TRACE_S * TRACE_RATE) as usize;
        let end = now - TRACE_LAG_S;
        let window = if self.every_frame {
            TRACE_WINDOW_S
        } else {
            SAMPLED_WINDOW_S
        };
        let mut points: Vec<Option<f64>> = Vec::with_capacity(count);
        let mut first = 0; // the first frame after the window's start
        for k in 0..count {
            let at = end - (count - 1 - k) as f64 / TRACE_RATE;
            while first < shown.len() && shown[first].0 <= at - window {
                first += 1;
            }
            let mut last = first; // the first frame after `at`
            let mut total = 0.0;
            while last < shown.len() && shown[last].0 <= at {
                total += shown[last].1;
                last += 1;
            }
            let mut frames = last - first;
            if self.every_frame {
                if last == shown.len() {
                    break; // the frame under way then has not come yet
                }
                if last == 0 && at <= shown[0].0 - shown[0].1 / 1000.0 {
                    points.push(None); // before the first
                    continue;
                }
                total += shown[last].1;
                frames += 1;
            } else if frames == 0 && first > 0 {
                // between two samples the last one holds
                total = shown[first - 1].1;
                frames = 1;
            }
            points.push(
                (frames > 0 && total > 0.0)
                    .then(|| lp_py::round_digits(1000.0 * frames as f64 / total, 1)),
            );
        }
        points.resize(count, None); // (not known yet)
        let said: Vec<String> = points
            .iter()
            .map(|point| point.map_or("null".to_string(), lp_py::float_repr))
            .collect();
        Some(format!("[{}]", said.join(",")))
    }
}

/// FrameCounter::kinds as it was at f4a9e052 (with the standard hash), for `add_before`: kept
/// beside the counter, forgotten where it judged anew.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct KindsBefore {
    kinds: HashMap<String, Kind>,
    judged: u64,
}

#[cfg(test)]
impl KindsBefore {
    /// FrameCounter::kind as it was.
    fn kind(&mut self, counter: &FrameCounter, app: &str) -> Kind {
        let judged = counter.judged.load(Ordering::Acquire);
        if judged != self.judged {
            self.kinds.clear();
            self.judged = judged;
        }
        if let Some(kind) = self.kinds.get(app) {
            return *kind;
        }
        let kind = judge(app, counter.target.as_deref(), &counter.never);
        if self.kinds.len() >= KINDS_HELD {
            self.kinds.clear();
        }
        self.kinds.insert(app.to_string(), kind);
        kind
    }
}

/// FrameCounter::add as it was at f4a9e052, a copy of every program's name into five maps at
/// every frame: what the tests and the benchmark (presentmon.rs) hold the new one against.
#[cfg(test)]
pub(crate) fn add_before(
    counter: &mut FrameCounter,
    kinds: &mut KindsBefore,
    app: &str,
    ms: f64,
    at: f64,
    waits: Option<Waits>,
) {
    if !(0.0 < ms && ms < 5000.0) {
        return;
    }
    let kind = kinds.kind(counter, app);
    if kind == Kind::Never {
        return;
    }
    let is_target = kind == Kind::Target;
    let frames = counter.frames.entry(app.to_string()).or_default();
    if frames.back().is_some_and(|last| at - last.0 > LOWS_WINDOW) && !is_target {
        counter.rounds.shift_remove(app);
    }
    frames.push_back((at, ms, waits));
    let peak = counter.peaks.entry(app.to_string()).or_insert(0.0);
    *peak = peak.max(ms);
    counter.rounds.entry(app.to_string()).or_default().add(ms);
    while frames
        .front()
        .is_some_and(|first| at - first.0 > LOWS_WINDOW)
    {
        frames.pop_front();
    }
    let placed = if counter.every_frame {
        let (mut total, mut zero) = counter.sums.get(app).copied().unwrap_or((0.0, at));
        total += ms / 1000.0;
        if at - total < zero || at - (zero + total) > TRACE_SLACK_S {
            zero = at - total;
        }
        counter.sums.insert(app.to_string(), (total, zero));
        zero + total
    } else {
        at
    };
    let shown = counter.shown.entry(app.to_string()).or_default();
    let placed = shown.back().map_or(placed, |last| placed.max(last.0));
    shown.push_back((placed, ms));
    while let (Some(first), Some(last)) = (shown.front(), shown.back()) {
        if last.0 - first.0 > TRACE_S + 1.0 {
            shown.pop_front();
        } else {
            break;
        }
    }
}

#[cfg(test)]
impl FrameCounter {
    /// All that the counter holds, in its order, to hold two counters against each other;
    /// without `times` only what does not depend on when the frames came (the clock's).
    pub(crate) fn summary(&self, times: bool) -> String {
        let mut out = format!(
            "target {:?}, never {:?}, last {:?}\n",
            self.target,
            self.never,
            self.last
                .as_ref()
                .map(|(app, at, _)| (app, times.then_some(*at)))
        );
        for (app, frames) in &self.frames {
            let frames: Vec<_> = frames
                .iter()
                .map(|(at, ms, waits)| (times.then_some(*at), ms, waits))
                .collect();
            out += &format!("frames {app:?} {frames:?}\n");
        }
        for (app, peak) in &self.peaks {
            out += &format!("peak {app:?} {peak:?}\n");
        }
        for (app, round) in &self.rounds {
            out += &format!(
                "round {app:?} {:?} {:?} {:?} {:?}\n",
                round.counts, round.frames, round.total_ms, round.longest
            );
        }
        for (app, shown) in &self.shown {
            out += &format!("shown {app:?} {:?}\n", times.then_some(shown));
        }
        for (app, sum) in &self.sums {
            out += &format!("sum {app:?} {:?}\n", times.then_some(sum));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fps(readings: &Readings) -> Option<String> {
        match readings.get("game.fps").map(|r| &r.value) {
            Some(Value::Float(x)) => Some(lp_py::float_repr(*x)),
            _ => None,
        }
    }

    #[test]
    fn a_game_whose_frames_stall_keeps_its_rate_for_a_moment() {
        for target in [None, Some("game.exe")] {
            let mut counter = FrameCounter::new(true);
            counter.set_target(target);
            let mut at = 100.0;
            for _ in 0..120 {
                at += 1.0 / 60.0;
                counter.add("Game.exe", 1000.0 / 60.0, at, None);
            }
            assert_eq!(fps(&counter.readings(at)).as_deref(), Some("60.0"));
            // no line for 1.5 s (a bunch that comes late): the rate holds, the course has
            // its end not known yet
            let held = counter.readings(at + 1.5);
            assert_eq!(fps(&held).as_deref(), Some("60.0"), "{target:?}");
            assert!(held["game.fps_trace"]
                .value
                .as_str()
                .unwrap()
                .ends_with("null]"));
            assert_eq!(held["game.app"].value.as_str(), Some("Game"));
            // the bunch comes: counted again; then a stop longer than HOLD_SECONDS: gone
            for _ in 0..90 {
                at += 1.0 / 60.0;
                counter.add("Game.exe", 1000.0 / 60.0, at + 1.5, None);
            }
            assert!(counter.readings(at + 1.5).contains_key("game.fps"));
            let later = counter.readings(at + 1.5 + HOLD_SECONDS + 0.5);
            assert!(!later.contains_key("game.fps"), "{target:?}");
        }
        // a rate held is the game's: another program's is not held for the game found
        let mut counter = FrameCounter::new(true);
        let mut at = 10.0;
        for _ in 0..60 {
            at += 0.02;
            counter.add("Other.exe", 20.0, at, None);
        }
        assert!(counter.readings(at).contains_key("game.fps"));
        counter.set_target(Some("game.exe"));
        assert!(!counter.readings(at + 1.5).contains_key("game.fps"));
    }

    /// A second of frames of each program, `rate` frames a second each, up to `at`.
    fn draw(counter: &mut FrameCounter, apps: &[(&str, f64)], at: f64) {
        for (app, rate) in apps {
            let frames = *rate as usize;
            for n in 0..frames {
                let when = at - 1.0 + (n + 1) as f64 / rate;
                counter.add(app, 1000.0 / rate, when, None);
            }
        }
    }

    fn app(readings: &Readings) -> Option<&str> {
        readings.get("game.app").and_then(|r| r.value.as_str())
    }

    #[test]
    fn a_browser_is_not_taken_for_the_game() {
        // (#97: the browser draws at the screen's rate while something moves in it)
        let mut counter = FrameCounter::new(true);
        draw(
            &mut counter,
            &[("chrome.exe", 144.0), ("Game.exe", 50.0)],
            10.0,
        );
        let read = counter.readings(10.0);
        assert_eq!(
            (app(&read), fps(&read).as_deref()),
            (Some("Game"), Some("50.0"))
        );
        // alone it is no game either: nothing, as without any program
        for browser in [
            "Chrome.EXE",
            "msedgewebview2.exe",
            "firefox",
            "wallpaper64.exe",
        ] {
            let mut counter = FrameCounter::new(true);
            draw(&mut counter, &[(browser, 144.0)], 10.0);
            assert!(counter.readings(10.0).is_empty(), "{browser}");
            assert!(!counter.counts(browser));
        }
        // as are the frames of a sampled source (RTSS's)
        let mut counter = FrameCounter::new(false);
        draw(&mut counter, &[("vlc.exe", 60.0), ("Other", 30.0)], 10.0);
        assert_eq!(app(&counter.readings(10.0)), Some("Other"));
    }

    #[test]
    fn the_game_found_counts_even_where_it_is_a_browser() {
        // (a game streamed in a browser, with chrome.exe in the game service's programs)
        let mut counter = FrameCounter::new(true);
        counter.set_target(Some("Chrome.exe"));
        draw(
            &mut counter,
            &[("chrome.exe", 60.0), ("Game.exe", 144.0)],
            10.0,
        );
        let read = counter.readings(10.0);
        assert_eq!(
            (app(&read), fps(&read).as_deref()),
            (Some("chrome"), Some("60.0"))
        );
        assert!(read.contains_key("game.fps_avg"));
        // the person's list does not leave out the game found either
        counter.set_ignored(&["chrome".to_string()]);
        draw(&mut counter, &[("chrome.exe", 60.0)], 11.0);
        assert_eq!(app(&counter.readings(11.0)), Some("chrome"));
    }

    #[test]
    fn the_persons_list_leaves_out_programs_by_file_name() {
        for given in ["tool", "Tool.exe", "TOOL.EXE", " tool.exe "] {
            for drawn in ["tool.exe", "Tool.EXE", "TOOL", "tool"] {
                let mut counter = FrameCounter::new(true);
                counter.set_ignored(&[given.to_string(), "Wallpaper Engine".to_string()]);
                draw(&mut counter, &[(drawn, 144.0), ("Game.exe", 30.0)], 10.0);
                let read = counter.readings(10.0);
                assert_eq!(app(&read), Some("Game"), "{given:?} {drawn:?}");
            }
        }
        // a name like it is another program
        let mut counter = FrameCounter::new(true);
        counter.set_ignored(&["tool".to_string()]);
        draw(
            &mut counter,
            &[("tools.exe", 144.0), ("Game.exe", 30.0)],
            10.0,
        );
        assert_eq!(app(&counter.readings(10.0)), Some("tools"));
    }

    #[test]
    fn a_change_of_the_list_or_the_target_counts_at_once() {
        let mut counter = FrameCounter::new(true);
        draw(
            &mut counter,
            &[("Tool.exe", 144.0), ("Game.exe", 30.0)],
            10.0,
        );
        assert_eq!(app(&counter.readings(10.0)), Some("Tool"));
        // left out: the frames it has are no longer counted, nor its rate held
        counter.set_ignored(&["tool.exe".to_string()]);
        assert_eq!(app(&counter.readings(10.1)), Some("Game"));
        draw(&mut counter, &[("Tool.exe", 144.0)], 11.0);
        assert_eq!(app(&counter.readings(11.0)), Some("Game"));
        // alone, it is not held for HOLD_SECONDS as a game whose frames stall would be
        let mut alone = FrameCounter::new(true);
        draw(&mut alone, &[("Tool.exe", 144.0)], 10.0);
        assert_eq!(app(&alone.readings(10.0)), Some("Tool"));
        alone.set_ignored(&["Tool".to_string()]);
        assert!(alone.readings(10.5).is_empty());
        // the list empty again: it counts from its next frames
        counter.set_ignored(&[]);
        draw(
            &mut counter,
            &[("Tool.exe", 144.0), ("Game.exe", 30.0)],
            12.0,
        );
        assert_eq!(app(&counter.readings(12.0)), Some("Tool"));
        // a browser that was the game found and is not any more: its frames go with it
        let mut counter = FrameCounter::new(true);
        counter.set_target(Some("chrome.exe"));
        draw(
            &mut counter,
            &[("chrome.exe", 144.0), ("Game.exe", 30.0)],
            10.0,
        );
        assert_eq!(app(&counter.readings(10.0)), Some("chrome"));
        counter.set_target(None);
        assert_eq!(app(&counter.readings(10.1)), Some("Game"));
        draw(
            &mut counter,
            &[("chrome.exe", 144.0), ("Game.exe", 30.0)],
            11.0,
        );
        assert_eq!(app(&counter.readings(11.0)), Some("Game"));
        // and found again, it counts from its next frames
        counter.set_target(Some("chrome.exe"));
        draw(&mut counter, &[("chrome.exe", 144.0)], 12.0);
        assert_eq!(app(&counter.readings(12.0)), Some("chrome"));
    }

    #[test]
    fn the_names_of_programs_as_the_lists_have_them() {
        assert_eq!(plain_name(" Chrome.EXE "), "chrome");
        assert_eq!(plain_name("firefox-bin"), "firefox-bin");
        assert_eq!(plain_name("My.exe.exe"), "my.exe");
        assert_eq!(plain_name(".exe"), "");
        for name in NOT_GAMES {
            assert_eq!(plain_name(name), *name, "lower case, without .exe");
        }
        let mut seen = std::collections::BTreeSet::new();
        assert!(NOT_GAMES.iter().all(|name| seen.insert(*name)), "each once");
        // an overlay never counts, not even as the game found
        let mut counter = FrameCounter::new(true);
        counter.set_target(Some("dwm.exe"));
        draw(&mut counter, &[("DWM.exe", 60.0)], 10.0);
        assert!(!counter.readings(10.0).contains_key("game.fps"));
    }

    /// A small random number source of the tests' own (xorshift).
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
            &of[self.below(of.len())]
        }
    }

    const HEADERS: [&str; 6] = [
        "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,\
         AllowsTearing,PresentMode,FrameType,CPUStartTime,MsBetweenSimulationStart,MsPCLatency,\
         MsBetweenPresents,MsBetweenAppStart,MsCPUBusy,MsCPUWait,MsInPresentAPI,MsGPULatency,\
         MsGPUTime,MsGPUBusy,MsGPUWait,MsVideoBusy,MsAnimationError,AnimationTime,MsFlipDelay,\
         MsBetweenDisplayChange,MsUntilDisplayed,MsRenderPresentLatency,\
         MsAllInputToPhotonLatency,MsClickToPhotonLatency",
        "Application,ProcessID,MsBetweenPresents,MsCPUBusy,MsCPUWait,MsGPUBusy,MsGPUWait",
        "Application,FrameTime,CPUBusy,CPUWait,GPUBusy,GPUWait,Application",
        "MsGPUWait,MsGPUBusy,MsCPUWait,MsCPUBusy,MsBetweenPresents,ProcessID,Application",
        "ProcessID,msBetweenPresents,Application",
        "Application,MsBetweenPresents,CPUBusy,CPUWait,GPUBusy",
    ];

    /// The pieces random lines are made of: what PresentMon writes, and what it never does.
    const PIECES: [&str; 36] = [
        "Game.exe",
        "dwm.exe",
        "chrome.exe",
        "",
        " ",
        "NVIDIA Overlay.exe",
        "16.6",
        "6.9443",
        "NA",
        "nan",
        "-1",
        "0",
        "5000",
        "1e1",
        " 8.25 ",
        "1_0",
        "_1",
        "\u{663}",
        "\u{a0}2",
        "Gam\u{e9}.exe",
        "\u{fffd}",
        ",",
        ",",
        ",",
        ",",
        "\"",
        "\"\"",
        "\"My, Game.exe\"",
        "\r",
        "\n",
        "\r\n",
        "x",
        "0x000001F2A3B4C5D0",
        "Composed: Flip",
        "\t",
        "1.",
    ];

    fn line_of(dice: &mut Dice) -> String {
        (0..dice.below(24))
            .map(|_| *dice.pick(&PIECES))
            .collect::<String>()
    }

    #[test]
    fn a_line_is_read_as_csv_row_and_frame_of_read_it() {
        let mut dice = Dice(0x5EED);
        let mut lines: Vec<String> = vec![
            "Game.exe,12,16.6,5,1,9,0.5".into(),
            "Game.exe,12,NA,5,1,9,0.5".into(),
            "\"My, Game.exe\",12, 8.25 ,NA,1,9,0.5".into(),
            "Game.exe,12,16.6,5,\"1\",9,0.5".into(),
            "Game.exe,12,16.6,5,1,9,0.5,\"later\"".into(),
            "Game.exe,12,16.6,5,1,9,0.5\r".into(),
            "Game.exe,12,16.6,5,1,9,0.5\r\r\n".into(),
            "Game.exe,12,16.6,5,1\r,9,0.5".into(),
            "Ga\rme.exe,12,16.6,5,1,9,0.5".into(),
            "\"Game.exe,12,16.6".into(),
            "a\"b,12,16.6,5,1,9,0.5".into(),
            "\"a\"\"b\",1,1e1,1,2,3,4".into(),
            ",12,16.6,5,1,9,0.5".into(),
            "Game.exe,12".into(),
            "Game.exe".into(),
            "short".into(),
            String::new(),
            "\r".into(),
            "Application,ProcessID,MsBetweenPresents,MsCPUBusy,MsCPUWait,MsGPUBusy,MsGPUWait"
                .into(),
            "g.exe,_1_0,1_0,1__0,\u{663}.5,\u{a0}2\u{a0},inf".into(),
            "Game\u{fffd}.exe,12,16.6,5,1,9,0.5".into(),
        ];
        lines.extend((0..20_000).map(|_| line_of(&mut dice)));
        for header in HEADERS {
            let columns = Columns::of(&csv_row(header)).unwrap();
            for line in &lines {
                for never in [&["dwm.exe", "chrome.exe", ""][..], &[]] {
                    let counts = |app: &str| !never.contains(&app);
                    let before = columns
                        .frame_of(&csv_row(line))
                        .filter(|(app, _, _)| counts(app));
                    let mut asked = None;
                    let now = columns.frame_in(line, |app| {
                        asked = Some(app.to_string());
                        counts(app)
                    });
                    let now = now.map(|(app, ms, waits)| (app.into_owned(), ms, waits));
                    // (NaN is no number like itself: compared as text)
                    assert_eq!(
                        format!("{now:?}"),
                        format!("{before:?}"),
                        "{header} | {line:?}"
                    );
                    let program = csv_row(line).get(columns.app).cloned();
                    assert_eq!(asked, program, "{header} | {line:?}");
                }
            }
        }
    }

    #[test]
    fn a_number_is_read_as_float_of_str_reads_it() {
        let mut dice = Dice(0xF10A7);
        let bits = [
            "1", "2", "0", ".", "-", "+", "e", "E", "_", " ", "\t", "\r", "\n", "\u{b}", "\u{c}",
            "\0", "\u{7f}", "\u{a0}", "\u{663}", "\u{2003}", "x", "inf", "INF", "nan", "NA",
            "infinity", "\u{fffd}", "\u{e9}",
        ];
        let mut texts: Vec<String> = ["16.6", " 8.25 ", "NA", "", "1_0", "_1", "1__0", "1e", ".e1"]
            .iter()
            .map(|text| text.to_string())
            .collect();
        texts.extend((0..50_000).map(|_| {
            (0..dice.below(7))
                .map(|_| *dice.pick(&bits))
                .collect::<String>()
        }));
        for text in &texts {
            let (now, before) = (number(text), lp_py::float_of_str(text));
            assert_eq!(format!("{now:?}"), format!("{before:?}"), "{text:?}");
        }
    }

    #[test]
    fn a_frame_is_held_as_it_was_before() {
        let mut dice = Dice(0xADD);
        let apps = [
            "Game.exe",
            "game.EXE",
            "Launcher.exe",
            "dwm.exe",
            "Other",
            "",
            "chrome.exe",
            "Tool",
        ];
        for run in 0..150 {
            let every_frame = run % 4 != 0;
            let (mut counter, mut before) = (
                FrameCounter::new(every_frame),
                FrameCounter::new(every_frame),
            );
            let mut kinds = KindsBefore::default();
            let mut at = dice.below(1000) as f64;
            for _ in 0..dice.below(600) {
                match dice.below(100) {
                    0..2 => {
                        let target =
                            *dice.pick(&[None, Some("game.exe"), Some("Chrome.exe"), Some("")]);
                        counter.set_target(target);
                        before.set_target(target);
                    }
                    2..3 => {
                        let names: Vec<String> = dice
                            .pick(&[&["tool"][..], &[], &["GAME.exe", "other"]])
                            .iter()
                            .map(|name| name.to_string())
                            .collect();
                        counter.set_ignored(&names);
                        before.set_ignored(&names);
                    }
                    3..10 => {
                        let (a, b) = (counter.readings(at), before.readings(at));
                        assert_eq!(format!("{a:?}"), format!("{b:?}"));
                    }
                    10..12 => at += *dice.pick(&[0.6, 3.5, 31.0, 6.5]),
                    _ => {
                        let app = *dice.pick(&apps);
                        let ms: f64 =
                            *dice.pick(&[16.6, 8.3, 33.3, 250.0, 0.0, -1.0, 5000.0, 4999.0, 0.004]);
                        at += ms.max(0.0) / 1000.0 * *dice.pick(&[1.0, 1.0, 0.0, 3.0]);
                        let waits = (dice.below(10) < 7).then_some([
                            ms * 0.5,
                            ms * 0.1,
                            ms * 0.7,
                            ms * 0.2,
                        ]);
                        counter.add(app, ms, at, waits);
                        add_before(&mut before, &mut kinds, app, ms, at, waits);
                    }
                }
            }
            assert_eq!(counter.summary(true), before.summary(true), "run {run}");
        }
    }

    #[test]
    fn what_a_reader_notes_follows_the_counter() {
        let counter = Mutex::new(FrameCounter::new(true));
        let mut noted = Noted::default();
        let counts = |noted: &mut Noted, app: &str| noted.counts(app, &counter);
        assert!(!counts(&mut noted, "dwm.exe") && !counts(&mut noted, "chrome.exe"));
        assert!(counts(&mut noted, "Game.exe") && counts(&mut noted, "Game.exe"));
        // the game found, a browser: it counts at once
        counter.lock().unwrap().set_target(Some("chrome.exe"));
        assert!(counts(&mut noted, "chrome.exe"));
        // left out by the person's list (the game found is not)
        counter
            .lock()
            .unwrap()
            .set_ignored(&["game".to_string(), "chrome".to_string()]);
        assert!(!counts(&mut noted, "Game.exe") && counts(&mut noted, "chrome.exe"));
        counter.lock().unwrap().set_target(None);
        assert!(!counts(&mut noted, "chrome.exe"));
        counter.lock().unwrap().set_ignored(&[]);
        assert!(counts(&mut noted, "Game.exe") && !counts(&mut noted, "dwm.exe"));
        // the same again changes nothing; many programs are all noted right
        counter.lock().unwrap().set_target(None);
        for n in 0..(3 * KINDS_HELD) {
            assert!(counts(&mut noted, &format!("app{n}.exe")));
            assert!(!counts(&mut noted, "dwm.exe"));
        }
        // (an overlay never counts, not even as the game found; another program may)
        counter.lock().unwrap().set_target(Some("dwm.exe"));
        assert!(!counts(&mut noted, "dwm.exe") && counts(&mut noted, "Game.exe"));
    }
}
