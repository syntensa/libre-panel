//! The line between a panel's loop and a phone that is its panel: what the loop tells the
//! phone, and what the phone says of itself. (The start both phone workers have: P1 makes it
//! whole, P2 serves it; the signatures are the plan's, briefs/phone_spec.md.)
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// The phone's screen: its page in CSS pixels, and how many of its own pixels one of them is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub width: f64,
    pub height: f64,
    pub ratio: f64,
}

/// What the page says of itself now and then.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub fps: f64,
    pub frame_ms: f64,
    pub warnings: Vec<String>,
    /// the PC's own pictures cannot come as a stream (`GET /video`): single ones instead
    pub no_video: bool,
}

/// What a visit is told next.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// one message: a JSON text without a line break
    Line(String),
    /// nothing within the time
    Nothing,
    /// this visit is over (a newer one came, or the phone was removed)
    Over,
}

/// A file a message named: its bytes and their type.
pub type File = (Arc<Vec<u8>>, &'static str);

#[derive(Default)]
struct Inside {
    visit: u64,
    removed: bool,
    screen: Option<Screen>,
    told: Told,
    waiting: VecDeque<String>,
    files: HashMap<String, File>,
}

#[derive(Default)]
pub struct Line {
    inside: Mutex<Inside>,
    news: Condvar,
}

pub struct Visit {
    line: Arc<Line>,
    number: u64,
}

fn lines() -> &'static Mutex<HashMap<String, Arc<Line>>> {
    static LINES: OnceLock<Mutex<HashMap<String, Arc<Line>>>> = OnceLock::new();
    LINES.get_or_init(Mutex::default)
}

/// The line of the phone `id`, made on first use.
pub fn line(id: &str) -> Arc<Line> {
    let mut lines = lines().lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(lines.entry(id.to_string()).or_default())
}

/// The phone `id` was removed: its visit ends.
pub fn drop_line(id: &str) {
    let gone = lines()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(id);
    if let Some(line) = gone {
        line.lock().removed = true;
        line.news.notify_all();
    }
}

impl Line {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The phone is there: a newer visit ends the one before.
    pub fn arrived(self: &Arc<Self>, screen: Screen) -> Visit {
        let mut inside = self.lock();
        inside.visit += 1;
        inside.screen = Some(screen);
        inside.waiting.clear();
        let number = inside.visit;
        drop(inside);
        self.news.notify_all();
        Visit {
            line: Arc::clone(self),
            number,
        }
    }

    pub fn turned(&self, screen: Screen) {
        self.lock().screen = Some(screen);
    }

    pub fn told(&self, told: Told) {
        self.lock().told = told;
    }

    /// A file by the SHA-256 (hex) of its content, only where a message of this line named it.
    pub fn file(&self, sha256: &str) -> Option<File> {
        self.lock().files.get(sha256).cloned()
    }

    /// The loop's side, as it stands in the start: a message, and a file it names.
    pub fn tell(&self, message: String) {
        self.lock().waiting.push_back(message);
        self.news.notify_all();
    }

    pub fn name_file(&self, sha256: String, bytes: Vec<u8>, kind: &'static str) {
        self.lock().files.insert(sha256, (Arc::new(bytes), kind));
    }
}

impl Visit {
    /// The next message, waited for at most `wait`.
    pub fn next(&self, wait: Duration) -> Next {
        let over = |inside: &Inside| inside.removed || inside.visit != self.number;
        let inside = self.line.lock();
        let (mut inside, _) = self
            .line
            .news
            .wait_timeout_while(inside, wait, |inside| {
                !over(inside) && inside.waiting.is_empty()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if over(&inside) {
            return Next::Over;
        }
        match inside.waiting.pop_front() {
            Some(line) => Next::Line(line),
            None => Next::Nothing,
        }
    }
}
