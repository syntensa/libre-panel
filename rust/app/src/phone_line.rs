//! The line between a panel's loop and a phone that is its panel: what the loop tells the
//! phone, and what the phone says of itself. The loop lays down what holds now (lp-phone's
//! Told) and goes on; the server's thread that answers the phone takes the difference to what
//! that phone knows and writes it. So nobody waits for a slow phone, and nothing queues up: a
//! reading is overtaken by the next one, a look by a newer look, a picture by a newer picture.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use lp_phone::files::{Named, Place};
use lp_phone::messages::Told as State;
use lp_phone::Teller;

/// The files of messages, pictures and the like that a phone may still ask for, the newest.
const PICTURES: usize = 12;
/// A picture the phone was told of and did not fetch after so long is taken for lost: the
/// next one goes.
const FETCHED_S: f64 = 3.0;
/// What a page says of itself is kept to this: so many warnings, each so long.
const WARNINGS: (usize, usize) = (8, 200);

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
    /// the computer's own pictures cannot come as a stream (phone_video.rs): single ones instead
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

type Kept = (String, Place, &'static str);

#[derive(Default)]
struct Inside {
    /// the visits so far; the newest one's number while it lasts
    visits: u64,
    visit: Option<u64>,
    removed: bool,
    /// no video stream can be made on this computer
    no_stream: bool,
    screen: Option<Screen>,
    said: Told,
    state: State,
    /// the files of the look on show and of the one before it, by name
    look: HashMap<String, (Place, &'static str)>,
    before: HashMap<String, (Place, &'static str)>,
    /// covers, a message's pictures, the frames drawn here: the newest last
    pictures: VecDeque<Kept>,
    /// a frame told of and not fetched yet, and since when
    under_way: Option<(String, Instant)>,
}

#[derive(Default)]
pub struct Line {
    inside: Mutex<Inside>,
    news: Condvar,
}

/// A phone that looks at its line, from when it came until it is gone: dropped, it is gone.
pub struct Visit {
    line: Arc<Line>,
    number: u64,
    teller: Mutex<Teller>,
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
        let mut inside = line.lock();
        inside.state.say_bye("removed");
        inside.removed = true;
        drop(inside);
        line.news.notify_all();
    }
}

impl Line {
    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // -- the server's side -----------------------------------------------------------------

    /// The phone is there: a newer visit ends the one before.
    pub fn arrived(self: &Arc<Self>, screen: Screen) -> Visit {
        let mut inside = self.lock();
        inside.visits += 1;
        let number = inside.visits;
        inside.visit = Some(number);
        inside.screen = Some(screen);
        inside.under_way = None;
        let teller = Teller::new(&inside.state);
        drop(inside);
        self.news.notify_all();
        Visit {
            line: Arc::clone(self),
            number,
            teller: Mutex::new(teller),
        }
    }

    pub fn turned(&self, screen: Screen) {
        self.lock().screen = Some(screen);
    }

    /// What the page says of itself, as far as it can be true: it comes from outside, and the
    /// doctor and the status show it.
    pub fn told(&self, told: Told) {
        let number = |number: f64, most: f64| {
            let number = if number.is_finite() { number } else { 0.0 };
            number.clamp(0.0, most)
        };
        let (count, long) = WARNINGS;
        let one = |warning: &String| -> String {
            let warning = warning.chars().take(long);
            warning
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect()
        };
        let said = Told {
            fps: number(told.fps, 1000.0),
            frame_ms: number(told.frame_ms, 60_000.0),
            warnings: told.warnings.iter().take(count).map(one).collect(),
            no_video: told.no_video,
        };
        self.lock().said = said;
    }

    /// A file by its name (64 hexadecimal digits), only where a message of this line named it.
    pub fn file(&self, sha256: &str) -> Option<File> {
        let (place, kind) = {
            let mut inside = self.lock();
            if (inside.under_way.as_ref()).is_some_and(|(name, _)| name == sha256) {
                inside.under_way = None; // (the next one may go)
            }
            let of_look = inside
                .look
                .get(sha256)
                .or_else(|| inside.before.get(sha256));
            let picture = || {
                let kept = inside.pictures.iter().find(|(name, ..)| name == sha256)?;
                Some((kept.1.clone(), kept.2))
            };
            of_look.cloned().or_else(picture)?
        };
        // (read outside the lock: the loop does not wait for a disk)
        Some((place.bytes()?, kind))
    }

    /// Whether a video stream for it can be made on this computer (phone_video.rs; true until
    /// it says otherwise): where not, the loop sends a monitor and the Player as pictures.
    #[allow(dead_code)] // (phone_video.rs says it)
    pub fn can_stream(&self, can: bool) {
        self.lock().no_stream = !can;
    }

    // -- the loop's side -------------------------------------------------------------------

    /// The screen of the phone, while it is there.
    pub fn here(&self) -> Option<Screen> {
        let inside = self.lock();
        inside
            .screen
            .filter(|_| inside.visit.is_some() && !inside.removed)
    }

    /// What the page said of itself last.
    pub fn says(&self) -> Told {
        self.lock().said.clone()
    }

    /// Whether a monitor and the Player go to it as a video stream: it is made here, and its
    /// page did not say that it cannot show one.
    pub fn plays_video(&self) -> bool {
        let inside = self.lock();
        !(inside.no_stream || inside.said.no_video)
    }

    /// What the phone is to know changed: `lay` lays it down. (It is not written here: the
    /// server's thread does that.)
    pub fn tell(&self, lay: impl FnOnce(&mut State)) {
        lay(&mut self.lock().state);
        self.news.notify_all();
    }

    /// The files of a new look; those of the one before stay to be asked for.
    pub fn name_look(&self, files: &[Named]) {
        let files = files.iter();
        let files = files.map(|file| (file.name.clone(), (file.place.clone(), file.kind)));
        let files = files.collect();
        let mut inside = self.lock();
        inside.before = std::mem::replace(&mut inside.look, files);
    }

    /// A picture that a message is going to name.
    pub fn name_picture(&self, file: Named) {
        let mut inside = self.lock();
        inside.pictures.retain(|(name, ..)| *name != file.name);
        inside
            .pictures
            .push_back((file.name, file.place, file.kind));
        while inside.pictures.len() > PICTURES {
            inside.pictures.pop_front();
        }
    }

    /// Whether the phone has the picture drawn here that it was told of last: another one
    /// only then, so that none queues up behind it.
    pub fn free(&self) -> bool {
        let mut inside = self.lock();
        let late = |since: &Instant| since.elapsed().as_secs_f64() > FETCHED_S;
        if (inside.under_way.as_ref()).is_some_and(|(_, since)| late(since)) {
            inside.under_way = None;
        }
        inside.under_way.is_none()
    }

    /// A frame drawn here, for the phone to show as it is.
    pub fn show(&self, frame: Named) {
        let name = frame.name.clone();
        self.name_picture(frame);
        let mut inside = self.lock();
        if inside.state.drawn() == Some(&name) && !inside.state.video() {
            return; // (the very picture it shows)
        }
        inside.under_way = Some((name.clone(), Instant::now()));
        inside.state.draws(Some(name));
        inside.state.set_video(false);
        drop(inside);
        self.news.notify_all();
    }
}

impl Visit {
    /// The next message, waited for at most `wait`.
    pub fn next(&self, wait: Duration) -> Next {
        let mut teller = self.teller.lock().unwrap_or_else(PoisonError::into_inner);
        let newer = |inside: &Inside| inside.visits != self.number;
        let inside = self.line.lock();
        let (inside, _) = self
            .line
            .news
            .wait_timeout_while(inside, wait, |inside| {
                !newer(inside) && !inside.removed && !teller.behind(&inside.state)
            })
            .unwrap_or_else(PoisonError::into_inner);
        if newer(&inside) {
            return Next::Over;
        }
        let removed = inside.removed;
        // (written outside the lock: a look is a long text)
        let state = inside.state.clone();
        drop(inside);
        match teller.next(&state) {
            Some(line) => Next::Line(line),
            None if removed => Next::Over,
            None => Next::Nothing,
        }
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        let mut inside = self.line.lock();
        if inside.visit == Some(self.number) {
            inside.visit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPRIGHT: Screen = Screen {
        width: 390.0,
        height: 844.0,
        ratio: 3.0,
    };
    const SOON: Duration = Duration::from_millis(1);

    /// The word every visit gets where no video shows: the page may have been here before, and
    /// shown one then.
    const NO_VIDEO: &str = r#"{"t":"video","on":false}"#;

    fn kind(next: Next) -> String {
        match next {
            Next::Line(line) => line,
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_phone_is_there_while_its_visit_lasts_and_a_newer_one_ends_it() {
        let line = line("test-visits");
        assert_eq!(line.here(), None);
        let first = line.arrived(UPRIGHT);
        assert_eq!(line.here(), Some(UPRIGHT));
        assert_eq!(kind(first.next(SOON)), NO_VIDEO);
        assert_eq!(first.next(SOON), Next::Nothing);
        let second = line.arrived(Screen {
            width: 844.0,
            height: 390.0,
            ..UPRIGHT
        });
        assert_eq!(first.next(Duration::from_secs(30)), Next::Over);
        // (the old one's end is not the new one's)
        drop(first);
        assert_eq!(line.here().map(|screen| screen.width), Some(844.0));
        drop(second);
        assert_eq!(line.here(), None);
        drop_line("test-visits");
    }

    #[test]
    fn what_a_page_says_of_itself_is_cut_to_what_can_be_shown() {
        let line = line("test-says");
        line.told(Told {
            fps: f64::NAN,
            frame_ms: -3.0,
            warnings: vec![format!("a\nb\u{1b}[2J{}", "x".repeat(5000)); 100],
            no_video: true,
        });
        let says = line.says();
        assert_eq!((says.fps, says.frame_ms), (0.0, 0.0));
        assert_eq!(says.warnings.len(), WARNINGS.0);
        assert!(says.warnings[0].starts_with("a b [2Jxxx"));
        assert_eq!(says.warnings[0].chars().count(), WARNINGS.1);
        let says = Told {
            fps: 24.5,
            frame_ms: 12.25,
            warnings: vec!["no font".into()],
            no_video: false,
        };
        line.told(says.clone());
        assert_eq!(line.says(), says);
        drop_line("test-says");
    }

    #[test]
    fn what_is_overtaken_is_not_told_and_a_message_wakes_who_waits() {
        let line = line("test-light");
        let visit = line.arrived(UPRIGHT);
        for percent in [10, 20, 30] {
            line.tell(|state| state.set_light(percent));
        }
        assert_eq!(kind(visit.next(SOON)), r#"{"t":"light","brightness":30}"#);
        assert_eq!(kind(visit.next(SOON)), NO_VIDEO);
        assert_eq!(visit.next(SOON), Next::Nothing);
        let began = Instant::now();
        let teller = Arc::clone(&line);
        let tells = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            teller.tell(|state| state.set_light(40));
        });
        assert_eq!(
            kind(visit.next(Duration::from_secs(30))),
            r#"{"t":"light","brightness":40}"#
        );
        assert!(began.elapsed() < Duration::from_secs(10));
        tells.join().unwrap();
        // (one that comes later is told what holds now)
        let again = line.arrived(UPRIGHT);
        assert_eq!(kind(again.next(SOON)), r#"{"t":"light","brightness":40}"#);
        drop_line("test-light");
        assert_eq!(kind(again.next(SOON)), r#"{"t":"bye","why":"removed"}"#);
        assert_eq!(again.next(SOON), Next::Over);
        assert_eq!(line.here(), None);
    }

    #[test]
    fn no_picture_goes_before_the_one_before_it_was_fetched() {
        let line = line("test-pictures");
        let visit = line.arrived(UPRIGHT);
        let picture = |n: u8| lp_phone::files::here(vec![n; 4], "image/png");
        let (one, two) = (picture(1), picture(2));
        let names = [one.name.clone(), two.name.clone()];
        assert!(line.free() && line.file(&names[0]).is_none());
        line.show(one.clone());
        assert!(!line.free());
        assert_eq!(
            kind(visit.next(SOON)),
            format!(r#"{{"t":"frame","file":"{}"}}"#, names[0])
        );
        assert_eq!(kind(visit.next(SOON)), NO_VIDEO);
        let (bytes, kind_of) = line.file(&names[0]).unwrap();
        assert_eq!((bytes.as_slice(), kind_of), (&[1u8; 4][..], "image/png"));
        assert!(line.free());
        // (the same picture is not told twice)
        line.show(one);
        assert!(line.free());
        assert_eq!(visit.next(SOON), Next::Nothing);
        line.show(two);
        assert!(!line.free() && line.file(&names[1]).is_some());
        // (a name nobody was told is no file, whatever it looks like)
        assert!(line.file(&"0".repeat(64)).is_none());
        assert!(line.file("../config.toml").is_none());
        drop_line("test-pictures");
    }
}
