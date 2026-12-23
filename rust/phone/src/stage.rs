//! The phone's side: the messages taken as they come, and the frames drawn of them. What the
//! panel's loop does with a theme and its readings on the computer this does here, with the
//! same parts: the same renderer, the same dressing (lp_render::dress).

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use indexmap::IndexMap;
use lp_pixels::{Filter, Image, Mode};
use lp_py::shelf::{Bytes, Shelf};
use lp_py::{Dict, Value};
use lp_render::alarm::AlarmEdge;
use lp_render::dress::{self, Blend};
use lp_render::overlays::ToastLayer;
use lp_render::transitions::Transition;
use lp_render::{Moment, Options, Reading, Renderer, Snapshot};
use lp_theme::Env;

use crate::messages::{toast_of, Ways, ALARM, VERSION};
use crate::{files, theme};

/// A frame that rests is drawn anew this often at least, as the panels' loop does: a clock
/// with seconds never skips one.
const RESTS_S: f64 = 0.5;
/// What the computer's clock is taken to be moves back by this much a second at most, where
/// the messages come later than they did: the phone's clock may go faster than the computer's.
const DRIFT: f64 = 0.0005;
/// A message that says a time this far (s) from what was expected: the computer's clock was
/// set, or it is another run of the app.
const ANOTHER_CLOCK_S: f64 = 1.0;
/// The files kept that no look names any more, at most (bytes): a theme shown a moment ago
/// comes back without asking for them again.
const SPARE_BYTES: usize = 24 << 20;
/// The folder of the shelf with the computer's fonts for missing letters.
const LETTERS: &str = "letters/";

/// The panel loop's clock, as this phone knows it: how far it is ahead of the phone's own.
#[derive(Default)]
struct Clock {
    ahead: Option<f64>,
    /// the phone's time when that was last looked at
    asked: f64,
}

impl Clock {
    /// A message came at the phone's `now` that was written at `at`: a message is never early,
    /// so the one that took the least time says it best.
    fn heard(&mut self, at: f64, now: f64) -> bool {
        let ahead = at - now;
        let known = self
            .ahead
            .map(|known| known - (now - self.asked).max(0.0) * DRIFT);
        self.asked = now;
        let another = known.is_none_or(|known| (known - ahead).abs() > ANOTHER_CLOCK_S);
        self.ahead = Some(match known {
            Some(known) if !another => known.max(ahead),
            _ => ahead,
        });
        another
    }

    fn at(&self, now: f64) -> f64 {
        now + self.ahead.unwrap_or(0.0)
    }
}

/// A look told and what is known of its readings.
struct Coming {
    n: i64,
    fields: Dict,
    snapshot: Option<Snapshot>,
    sample: Option<(f64, f64)>,
    /// its pictures by key, each by its file's name
    pictures: IndexMap<String, String>,
    /// the files it cannot do without and that are not here
    needs: BTreeSet<String>,
}

/// The look on show.
struct Shown {
    n: i64,
    renderer: Renderer,
    ways: Ways,
    /// the frame's size
    size: (usize, usize),
    snapshot: Snapshot,
    pictures: IndexMap<String, String>,
    /// its folders on the shelf
    folders: Vec<String>,
}

/// A picture the computer drew: its file's name and, once that is here, itself (until then
/// the one before it).
struct Theirs {
    name: String,
    here: bool,
    picture: Option<Rc<Image>>,
}

/// The moment the local time was said for, and what it was: microseconds since 1970 began.
#[derive(Clone, Copy, Default)]
struct Wall {
    at: f64,
    local: i64,
    fold: bool,
}

pub struct Stage {
    /// whether this process is the phone's: its language, time zone and fonts are the
    /// computer's then, as told (beside the app itself, in a test, they are the app's)
    alone: bool,
    shelf: Arc<Shelf>,
    /// the files that are here, by their names
    here: HashMap<String, Bytes>,
    clock: Clock,
    /// the time drawn last on the loop's clock: it only goes on
    drawn_at: f64,
    wall: Wall,
    coming: Option<Coming>,
    shown: Option<Shown>,
    /// files missed by the frames drawn, asked for with the next answer
    wanted: BTreeSet<String>,
    toasts: Option<ToastLayer>,
    alarm: AlarmEdge,
    blend: Option<Blend>,
    /// the transition begins with the next frame
    begins: bool,
    /// the frame drawn last before the messages, and with them
    last_frame: Option<Rc<Image>>,
    shown_frame: Option<Rc<Image>>,
    theirs: Option<Theirs>,
    /// a video is on show, beneath what is drawn here
    video: bool,
    over: Over,
    /// the pictures of messages, by key: a style may show one
    lent: IndexMap<String, String>,
    pictures: HashMap<String, Arc<Image>>,
    light: i64,
    /// why the look told last, or its last frame, could not be drawn
    fault: Option<String>,
    /// something was told since the last frame
    news: bool,
    /// when the next frame is worth drawing, on the loop's clock
    due: f64,
    /// the list of the computer's fonts for missing letters, and those fonts, by their names
    letters: Option<String>,
    letter_fonts: BTreeSet<String>,
    out: Option<Rc<Image>>,
    /// whether `out` is another picture than the frame before it
    changed: bool,
}

type Said<T> = Result<T, String>;

/// What the frame drawn last is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// all there is to see
    Whole,
    /// it lies over a video: RGBA, and its alpha counts. Its first pixel is always clear: by
    /// that the page tells it from a whole frame
    Video,
    /// a video shows and nothing lies over it: the frame is clear all over
    Nothing,
}

fn text<'a>(table: &'a Dict, key: &str) -> &'a str {
    table.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn float(table: &Dict, key: &str) -> Option<f64> {
    table.get(key).and_then(Value::to_f64)
}

fn whole(value: Option<&Value>) -> Option<i64> {
    match value {
        Some(Value::Int(n)) => i64::try_from(n).ok(),
        _ => None,
    }
}

fn texts(value: Option<&Value>) -> Vec<String> {
    let items = value.and_then(Value::as_list).unwrap_or(&[]);
    (items.iter())
        .filter_map(|item| item.as_str().map(String::from))
        .collect()
}

fn pair(value: Option<&Value>) -> Option<(f64, f64)> {
    let items = value.and_then(Value::as_list)?;
    items.first()?.to_f64().zip(items.get(1)?.to_f64())
}

impl Stage {
    /// A phone that was told nothing yet. `alone`: the process is the phone's program (its
    /// language, time zone and the fonts of missing letters are what the messages say); else
    /// they stay those of the process.
    pub fn new(alone: bool) -> Stage {
        Stage {
            alone,
            shelf: Shelf::new(),
            here: HashMap::new(),
            clock: Clock::default(),
            drawn_at: f64::NEG_INFINITY,
            wall: Wall::default(),
            coming: None,
            shown: None,
            wanted: BTreeSet::new(),
            toasts: None,
            alarm: AlarmEdge::new(),
            blend: None,
            begins: false,
            last_frame: None,
            shown_frame: None,
            theirs: None,
            video: false,
            over: Over::Whole,
            lent: IndexMap::new(),
            pictures: HashMap::new(),
            light: 100,
            fault: None,
            news: false,
            due: 0.0,
            letters: None,
            letter_fonts: BTreeSet::new(),
            out: None,
            changed: false,
        }
    }

    // -- what comes ------------------------------------------------------------------------

    /// One message, come at `now` (seconds of the phone's clock, which only goes on). The
    /// names of the files it takes before all that was told holds: none where all are here.
    /// An error is one of the talk itself, after which both begin anew; a theme that cannot be
    /// drawn is none ([`Stage::warnings`]).
    pub fn message(&mut self, line: &str, now: f64) -> Said<Vec<String>> {
        let Ok(Value::Dict(mut told)) = lp_py::json::loads(line) else {
            return Err("not a message".into());
        };
        if let Some(at) = float(&told, "at") {
            if self.clock.heard(at, now) {
                // (another clock: what goes by the one before has no meaning any more)
                self.drawn_at = f64::NEG_INFINITY;
                self.blend = None;
            }
        }
        match text(&told, "t") {
            "look" => self.look(told)?,
            "readings" => self.readings(&told)?,
            "ways" => {
                if let (Some(shown), Some(ways)) = (
                    &mut self.shown,
                    Ways::read(Some(&Value::Dict(told.clone()))),
                ) {
                    take_ways(shown, ways.clone());
                }
                if let Some(coming) = &mut self.coming {
                    told.shift_remove("t");
                    coming.fields.insert("ways".into(), Value::Dict(told));
                }
            }
            "notice" => self.notice(&told),
            "light" => self.light = whole(told.get("brightness")).unwrap_or(100),
            "frame" => {
                let name = text(&told, "file");
                // (the picture before it stays until this one is here)
                let before = self.theirs.take().and_then(|theirs| theirs.picture);
                self.theirs = (!name.is_empty()).then(|| Theirs {
                    name: name.to_string(),
                    here: false,
                    picture: before,
                });
            }
            "video" => {
                let on = told.get("on").is_some_and(Value::truthy);
                if std::mem::replace(&mut self.video, on) != on {
                    // (what was on show before it is no beginning for a transition after it)
                    self.blend = None;
                    self.last_frame = None;
                    self.shown_frame = None;
                }
            }
            _ => return Ok(self.missing()), // (the page's own, or one of a newer app)
        }
        self.news = true;
        self.try_coming(now)?;
        Ok(self.missing())
    }

    /// A file asked for is here. The names of those still missing.
    pub fn file(&mut self, name: &str, bytes: &[u8], now: f64) -> Said<Vec<String>> {
        if !self.missing().iter().any(|missing| missing == name) {
            return Ok(self.missing()); // (what asked for it is gone meanwhile)
        }
        self.news = true;
        if let Some(theirs) = self.theirs.as_mut().filter(|theirs| theirs.name == name) {
            theirs.here = true;
            if let Ok(picture) = lp_decode::open(bytes, Mode::RGB) {
                theirs.picture = Some(Rc::new(picture));
            }
            return Ok(self.missing());
        }
        let bytes: Bytes = bytes.into();
        self.here.insert(name.to_string(), Arc::clone(&bytes));
        self.shelve(name, &bytes);
        if self.letters.as_deref() == Some(name) || self.letter_fonts.contains(name) {
            self.know_letters();
        }
        // (what a frame missed: a slideshow's next picture, a font of another script)
        let missed = self.wanted.remove(name);
        if let Some(shown) = self.shown.as_mut().filter(|_| missed) {
            shown.renderer.read_again();
            self.toasts.iter_mut().for_each(ToastLayer::read_again);
        }
        self.try_coming(now)?;
        Ok(self.missing())
    }

    /// The files that are not here and are needed: by what is to come, by the frames drawn.
    pub fn missing(&self) -> Vec<String> {
        let coming = self.coming.iter().flat_map(|coming| &coming.needs);
        let theirs = self.theirs.iter().filter(|theirs| !theirs.here);
        let theirs = theirs.map(|theirs| &theirs.name);
        let shown = self.shown.iter().flat_map(|shown| shown.pictures.values());
        let mut missing: Vec<String> = Vec::new();
        for name in (coming.chain(theirs).chain(shown))
            .chain(self.lent.values())
            .chain(&self.wanted)
        {
            if !self.here.contains_key(name) && !missing.contains(name) {
                missing.push(name.clone());
            }
        }
        missing
    }

    /// The bytes of a file on the shelf under each path that names it; a pack's files each.
    fn shelve(&self, name: &str, bytes: &Bytes) {
        self.shelf.put(name, bytes);
        for folder in self.shelf.packs_of(name) {
            for (path, range) in files::unpacked(bytes).unwrap_or_default() {
                let below = format!("{folder}{path}");
                self.shelf.tell(&below, name, Some(bytes[range].into()));
            }
        }
    }

    fn look(&mut self, told: Dict) -> Said<()> {
        if whole(told.get("v")) != Some(VERSION) {
            return Err("this page is of another version of Libre Panel: load it again".into());
        }
        let n = whole(told.get("n")).ok_or("a look without a number")?;
        let needs = texts(told.get("first")).into_iter();
        let needs = needs.filter(|name| !self.here.contains_key(name)).collect();
        self.coming = Some(Coming {
            n,
            fields: told,
            snapshot: None,
            sample: None,
            pictures: IndexMap::new(),
            needs,
        });
        Ok(())
    }

    fn readings(&mut self, told: &Dict) -> Said<()> {
        let at = float(told, "at").unwrap_or_default();
        let look = whole(told.get("look"));
        self.wall = Wall {
            at,
            local: whole(told.get("local")).unwrap_or_default(),
            fold: told.get("fold").is_some_and(Value::truthy),
        };
        if let (true, Some(east)) = (self.alone, whole(told.get("east"))) {
            lp_py::zones::tell_local(east);
        }
        let sample = pair(told.get("sample"));
        let coming = (self.coming.as_mut()).filter(|coming| Some(coming.n) == look);
        let shown = (self.shown.as_mut()).filter(|shown| Some(shown.n) == look);
        let mut snapshot = match (&coming, &shown) {
            _ if told.get("all").is_some_and(Value::truthy) => Snapshot::default(),
            (Some(coming), _) => coming.snapshot.clone().unwrap_or_default(),
            (None, Some(shown)) => shown.snapshot.clone(),
            (None, None) => return Ok(()), // (of a look that was let go)
        };
        if let Some(readings) = told.get("r").and_then(Value::as_dict) {
            for (key, value) in readings {
                take_reading(&mut snapshot, key, value);
            }
        }
        if let Some(histories) = told.get("h").and_then(Value::as_dict) {
            let kept = Arc::make_mut(&mut snapshot.history);
            for (key, value) in histories {
                take_history(kept, key, value);
            }
        }
        let pictures = told.get("p").and_then(Value::as_dict).map(named);
        if let Some(coming) = coming {
            coming.snapshot = Some(snapshot);
            coming.sample = sample.or(coming.sample);
            coming.pictures = pictures.unwrap_or(std::mem::take(&mut coming.pictures));
            coming.needs.extend(coming.pictures.values().cloned());
        } else if let Some(shown) = shown {
            shown.pictures = pictures.unwrap_or(std::mem::take(&mut shown.pictures));
            // (a picture that is on its way: the one before it until then)
            snapshot.images = std::mem::take(&mut shown.snapshot.images);
            let named = &shown.pictures;
            snapshot.images.retain(|key, _| named.contains_key(key));
            shown.snapshot = snapshot;
            if let Some((at, every)) = sample {
                shown.renderer.new_sample(at, every);
            }
        }
        Ok(())
    }

    fn notice(&mut self, told: &Dict) {
        let toast = told
            .get("toast")
            .and_then(Value::as_dict)
            .and_then(toast_of);
        if let Some(pictures) = told.get("p").and_then(Value::as_dict) {
            self.lent = named(pictures);
        }
        if let (Some(toasts), Some(toast)) = (&mut self.toasts, toast) {
            toasts.add([Rc::new(toast)]);
        }
    }

    // -- a look ----------------------------------------------------------------------------

    /// The look that is to come, shown where all it needs is here: its renderer made, and its
    /// first frame drawn (its letters and lights are made then, which takes many times what a
    /// later frame takes: the transition begins once that is done).
    fn try_coming(&mut self, now: f64) -> Said<()> {
        let Some(coming) = &mut self.coming else {
            return Ok(());
        };
        coming.needs.retain(|name| !self.here.contains_key(name));
        if !coming.needs.is_empty() || coming.snapshot.is_none() {
            return Ok(());
        }
        let coming = self.coming.take().expect("seen above");
        let at = self.clock.at(now);
        let folders = self.put_up(&coming);
        self.shelf.missed();
        let made = self.made_of(&coming, at, &folders);
        // (letters of another script come after it: their fonts are large)
        let mut needs = BTreeSet::new();
        self.wanted.extend(self.shelf.missed_below(LETTERS));
        for name in self.shelf.missed() {
            if !self.here.contains_key(&name) {
                needs.insert(name);
            }
        }
        if !needs.is_empty() {
            self.coming = Some(Coming { needs, ..coming });
            return Ok(());
        }
        match made {
            Ok(shown) => {
                self.fault = None;
                self.switch_to(shown, &coming, at);
            }
            // (what was on show goes on: the page says why with its warnings)
            Err(why) => self.fault = Some(why),
        }
        Ok(())
    }

    /// The files a look names told to the shelf, those that are here with their bytes: its
    /// folders.
    fn put_up(&mut self, coming: &Coming) -> Vec<String> {
        let mut folders = Vec::new();
        for part in ["app", "own"] {
            let Some(told) = coming.fields.get(part).and_then(Value::as_dict) else {
                continue;
            };
            let folder = format!("{part}-{}/", text(told, "at"));
            for (key, pack) in [("files", false), ("packs", true)] {
                let listed = told.get(key).and_then(Value::as_list).unwrap_or(&[]);
                for file in listed {
                    let file = texts(Some(file));
                    let [path, name] = file.as_slice() else {
                        continue;
                    };
                    let below = format!("{folder}{path}");
                    let here = self.here.get(name);
                    if !pack {
                        self.shelf.tell(&below, name, here.cloned());
                    } else if self.shelf.tell_pack(&below, name) {
                        here.into_iter().for_each(|bytes| self.shelve(name, bytes));
                    }
                }
            }
            folders.push(folder);
        }
        if self.alone {
            self.speak(coming, &folders);
        }
        folders
    }

    /// The process speaks the computer's language and knows its time zones and fonts.
    fn speak(&mut self, coming: &Coming, folders: &[String]) {
        let fields = &coming.fields;
        let code = text(fields, "language").to_string();
        if let Some(app) = folders.first() {
            if lp_i18n::language().code() != code {
                let folder = self.shelf.path(&format!("{app}locale"));
                if let Ok(language) = lp_i18n::Language::load(&folder, &code) {
                    lp_i18n::set_language(language);
                }
                lp_text::fallback::set_language(Box::new(|| {
                    lp_i18n::language().code().to_string()
                }));
            }
        }
        lp_i18n::set_data_in_mb(fields.get("mb").is_some_and(Value::truthy));
        for zone in fields.get("zones").and_then(Value::as_list).unwrap_or(&[]) {
            let zone = texts(Some(zone));
            if let [key, name] = zone.as_slice() {
                if let Some(bytes) = self.here.get(name) {
                    lp_py::zoneinfo::give(key, Arc::clone(bytes));
                }
            }
        }
        let letters = text(fields, "letters");
        if !letters.is_empty() && self.letters.as_deref() != Some(letters) {
            self.letters = Some(letters.to_string());
            let table = format!("{LETTERS}table");
            self.shelf.tell(&table, letters, None);
            let path = self.shelf.path(&table);
            // (asked for where a letter is missing, not before)
            let ask = Box::new(move |_: char, _: bool| {
                let _ = lp_py::shelf::read(&path);
                Ok(Vec::new())
            });
            let chain =
                lp_text::fallback::Fallbacks::new(Vec::new(), Some(ask), None, HashMap::new());
            lp_text::fallback::set_fallbacks(Some(Arc::new(chain)));
            self.know_letters();
        }
    }

    /// The computer's fonts for letters the theme's have not, as files::Letters lists them,
    /// where the list is here; those of them that are here open from now on.
    fn know_letters(&mut self) {
        let table = self.letters.as_ref().and_then(|name| self.here.get(name));
        let told = table.and_then(|table| std::str::from_utf8(table).ok());
        let told = told.map(lp_py::json::loads);
        let Some(Ok(Value::Dict(told))) = told else {
            return;
        };
        let path = |below: &str| self.shelf.path(&format!("{LETTERS}{below}"));
        for (below, file) in told
            .get("files")
            .and_then(Value::as_dict)
            .into_iter()
            .flatten()
        {
            let file = file.as_list().unwrap_or(&[]);
            let (Some(name), Some(ranges)) = (
                file.first().and_then(Value::as_str),
                file.get(1).and_then(Value::as_dict),
            ) else {
                continue;
            };
            let bytes = self.here.get(name).cloned();
            self.shelf.tell(&format!("{LETTERS}{below}"), name, bytes);
            self.letter_fonts.insert(name.to_string());
            for (index, ranges) in ranges {
                let ranges = ranges.as_list().unwrap_or(&[]).iter();
                let ranges: Vec<i64> = ranges.filter_map(|n| whole(Some(n))).collect();
                let index = index.parse().unwrap_or(0);
                lp_text::fallback::tell(&path(below), index, &ranges);
            }
        }
        let entries = |value: Option<&Value>| -> Vec<lp_text::fallback::Entry> {
            let listed = value.and_then(Value::as_list).unwrap_or(&[]).iter();
            let told = |below: &Value| Some(path(below.as_str()?).to_string_lossy().into_owned());
            listed
                .filter_map(|entry| {
                    let entry = entry.as_list()?;
                    let index = whole(entry.get(2)).unwrap_or(0);
                    Some((told(entry.first()?)?, entry.get(1).and_then(told), index))
                })
                .collect()
        };
        let scripts = told.get("scripts").and_then(Value::as_dict);
        let scripts = (scripts.into_iter().flatten())
            .map(|(language, listed)| (language.clone(), entries(Some(listed))))
            .collect();
        let chain = lp_text::fallback::Fallbacks::new(
            entries(told.get("fonts")),
            None,
            Some(Box::new(|| lp_i18n::language().code().to_string())),
            scripts,
        );
        lp_text::fallback::set_fallbacks(Some(Arc::new(chain)));
    }

    /// The renderer of a look, with its first frame drawn (and forgotten).
    fn made_of(&mut self, coming: &Coming, at: f64, folders: &[String]) -> Said<Shown> {
        let fields = &coming.fields;
        let folder = |n: usize| folders.get(n).cloned().unwrap_or_default();
        let env = Env {
            fonts_dir: self.shelf.path(&format!("{}fonts", folder(0))),
        };
        let told = fields.get("theme").and_then(Value::as_dict).cloned();
        let theme = theme::read(
            told.ok_or("a look without a theme")?,
            self.shelf.path(&folder(1)),
        )?;
        let ways = Ways::read(fields.get("ways")).ok_or("a look without its ways")?;
        let options = Options {
            preview: false,
            animate: ways.animate,
            dither: false,
        };
        let mut renderer = Renderer::new(theme, &env, options).map_err(|e| e.0)?;
        if let Some(name) = fields.get("backdrop").and_then(Value::as_str) {
            match self.here.get(name) {
                Some(bytes) => {
                    let picture = lp_decode::open(bytes, Mode::RGBA).map_err(|e| e.msg)?;
                    renderer.set_backdrop(Some(picture)).map_err(|e| e.0)?;
                }
                // (missed like any file)
                None => {
                    self.shelf.tell("backdrop", name, None);
                    let _ = lp_py::shelf::read(self.shelf.path("backdrop"));
                }
            }
        }
        for (id, pictures) in fields
            .get("slides")
            .and_then(Value::as_dict)
            .into_iter()
            .flatten()
        {
            let pictures = texts(Some(pictures));
            renderer.slides_given.insert(id.clone(), pictures);
        }
        let moves = fields
            .get("moves")
            .and_then(Value::as_dict)
            .into_iter()
            .flatten();
        renderer.know_moves(moves.map(|(name, on)| (name.clone(), on.truthy())));
        let switches = fields
            .get("switches")
            .and_then(Value::as_dict)
            .into_iter()
            .flatten();
        renderer.switches = switches
            .map(|(name, on)| (name.clone(), on.truthy()))
            .collect();
        renderer.symbols = text(fields, "symbols").to_string();
        renderer.place = pair(fields.get("place"));
        if let Some(fans) = fields.get("fans").and_then(Value::as_dict) {
            let table = |key: &str| {
                let chosen = fans.get(key).and_then(Value::as_dict).into_iter().flatten();
                let chosen = chosen.filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())));
                chosen.collect::<HashMap<String, String>>()
            };
            renderer.fan_choices = lp_render::fan::Choices {
                look: text(fans, "look").to_string(),
                paint: text(fans, "paint").to_string(),
                looks: table("looks"),
                paints: table("paints"),
            };
        }
        let size = pair(fields.get("size")).ok_or("a look without a size")?;
        let mut shown = Shown {
            n: coming.n,
            size: (size.0.max(1.0) as usize, size.1.max(1.0) as usize),
            snapshot: coming.snapshot.clone().unwrap_or_default(),
            pictures: coming.pictures.clone(),
            folders: folders.to_vec(),
            ways: Ways::default(),
            renderer,
        };
        take_ways(&mut shown, ways);
        let (when, every) = coming.sample.unwrap_or((at, 1.0));
        shown.renderer.new_sample(when, every);
        hang(&mut shown, &IndexMap::new(), &mut self.pictures, &self.here);
        let mut first = shown.snapshot.clone();
        self.set_time(&mut first, at);
        // (the zones its clocks show: missed as a frame's files are)
        for zone in fields.get("zones").and_then(Value::as_list).unwrap_or(&[]) {
            if let [_, name] = texts(Some(zone)).as_slice() {
                if self.alone && !self.here.contains_key(name) {
                    self.shelf.tell("zone", name, None);
                    let _ = lp_py::shelf::read(self.shelf.path("zone"));
                }
            }
        }
        shown.renderer.render_shared(first, at).map_err(|e| e.0)?;
        Ok(shown)
    }

    /// The look on show from now on, with the transition it came with from what the phone
    /// shows.
    fn switch_to(&mut self, shown: Shown, coming: &Coming, at: f64) {
        let toasts = match self.toasts.take() {
            Some(mut toasts) => {
                toasts.set_renderer(&shown.renderer);
                toasts
            }
            None => ToastLayer::new(&shown.renderer),
        };
        self.toasts = Some(toasts);
        // (told again, as after a lost connection: it came with its transition once)
        let again = self.shown.as_ref().is_some_and(|shown| shown.n == coming.n);
        let change = coming.fields.get("change").and_then(Value::as_dict);
        let change = change.filter(|_| !again);
        if let Some(change) = change {
            let params = change.get("params").and_then(Value::as_dict);
            let name = text(change, "name");
            let params = params.cloned().unwrap_or_default();
            let kind = Transition::new(name, &params, &shown.renderer).map(|mut kind| {
                kind.duration = float(change, "seconds").unwrap_or(kind.duration);
                let before = self.shown.as_ref();
                kind.set_before(before.and_then(|b| b.renderer.parting().ok().flatten()));
                kind
            });
            // (over all the panels it begins on each at the moment told; by itself with the
            // next frame)
            let begins = float(change, "begins").unwrap_or(at).max(at);
            self.begins = begins <= at;
            self.blend = Blend::begin(
                kind,
                self.last_frame.as_deref(),
                self.shown_frame.as_deref(),
                begins,
                whole(change.get("key")).unwrap_or(0) as u64,
                self.toasts.as_mut(),
            );
        } else {
            // (the same theme drawn anew: a transition under way goes on to it)
            let size = |image: &Rc<Image>| image.size();
            let same = self.last_frame.as_ref().map(size) == Some(shown.size);
            self.blend = self.blend.take().filter(|_| same);
        }
        let before = self.shown.replace(shown);
        if let Some(mut before) = before {
            before.renderer.close();
            let now = &self.shown.as_ref().expect("put there above").folders;
            for folder in before.folders.iter().filter(|folder| !now.contains(folder)) {
                for pack in self.shelf.drop_folder(folder) {
                    self.here.remove(&pack);
                }
            }
        }
        self.tidy();
    }

    /// The files that nothing names any more let go, but for some that were used last.
    fn tidy(&mut self) {
        let mut named = self.shelf.names();
        let shown = self.shown.iter().flat_map(|shown| shown.pictures.values());
        let hung: BTreeSet<String> = shown.chain(self.lent.values()).cloned().collect();
        named.extend(hung.iter().cloned());
        named.extend(self.letters.iter().cloned());
        let mut spare = 0;
        self.here.retain(|name, bytes| {
            named.contains(name) || {
                spare += bytes.len();
                spare <= SPARE_BYTES
            }
        });
        self.pictures.retain(|name, _| hung.contains(name));
    }

    // -- the frames ------------------------------------------------------------------------

    /// The computer's time at the loop's `at`.
    fn set_time(&self, snapshot: &mut Snapshot, at: f64) {
        let since = ((at - self.wall.at) * 1e6).round() as i64;
        let first = Moment::date(1970, 1, 1);
        snapshot.now = first.plus(self.wall.local + since).unwrap_or(first);
        snapshot.fold = self.wall.fold;
    }

    /// The frame at `now` (seconds of the phone's clock): None where there is nothing to show
    /// yet. Where the theme cannot be drawn the one before it stays.
    pub fn frame(&mut self, now: f64) -> Said<Option<Rc<Image>>> {
        let at = self.clock.at(now).max(self.drawn_at);
        self.drawn_at = at;
        self.news = false;
        if self.video {
            return self.over_video(at);
        }
        self.over = Over::Whole;
        if let Some(Theirs {
            picture: Some(picture),
            ..
        }) = &self.theirs
        {
            // (what the next look's transition starts from)
            self.last_frame = Some(Rc::clone(picture));
            self.shown_frame = None;
            self.due = f64::INFINITY;
            let picture = Rc::clone(picture);
            return self.lit(picture).map(Some);
        }
        let Some(mut shown) = self.shown.take() else {
            self.due = f64::INFINITY;
            return Ok(None);
        };
        hang(&mut shown, &self.lent, &mut self.pictures, &self.here);
        if std::mem::take(&mut self.begins) {
            self.blend.iter_mut().for_each(|blend| blend.begin_at(at));
        }
        let drawn = self.drawn(&mut shown, at);
        self.shown = Some(shown);
        match drawn {
            Ok(frame) => self.lit(frame).map(Some),
            Err(why) => {
                self.fault = Some(why);
                self.due = at + RESTS_S;
                self.changed = false;
                Ok(self.out.clone())
            }
        }
    }

    /// What lies over a video at `at`: the message on show, the alarm's edge, the dark where
    /// the panel is not set to all its light. RGBA, clear where nothing does.
    fn over_video(&mut self, at: f64) -> Said<Option<Rc<Image>>> {
        // (drawn on black and on white: what differs between the two lets the video through.
        // So every style of a message goes over it, one that draws on the frame itself too)
        let size = self.shown.as_ref().map_or((16, 16), |shown| shown.size);
        let ground = |grey: u8| Rc::new(Image::new(Mode::RGB, size.0, size.1, &[grey; 3]));
        let (mut black, mut white) = (ground(0), ground(255));
        let mut moves = false;
        if let Some(mut shown) = self.shown.take() {
            hang(&mut shown, &self.lent, &mut self.pictures, &self.here);
            if let Some(toasts) = &mut self.toasts {
                toasts.advance(at, false);
                moves = toasts.active();
            }
            let alarm = shown.snapshot.readings.get(ALARM);
            let alarm = alarm.is_some_and(|alarm| alarm.value.to_f64() == Some(1.0));
            self.alarm.follow(alarm, at);
            moves |= self.alarm.showing(at);
            if moves {
                self.shelf.missed();
                let mut on = |ground: Rc<Image>| {
                    let toasts = self.toasts.as_mut();
                    let (renderer, alarm) = (&shown.renderer, &mut self.alarm);
                    let still = shown.ways.still;
                    dress::dressed(ground, renderer, at, &mut None, toasts, alarm, still).frame
                };
                (black, white) = (on(black), on(white));
                self.wanted.extend(self.shelf.missed());
            }
            self.shown = Some(shown);
        }
        self.due = if moves { at } else { f64::INFINITY };
        if self.light < 100 {
            let dark = |picture: &Image| lp_devices::base::dimmed(picture, self.light);
            black = Rc::new(dark(&black).map_err(|e| e.0)?);
            white = Rc::new(dark(&white).map_err(|e| e.0)?);
        }
        let nothing = !moves && self.light >= 100;
        self.over = if nothing { Over::Nothing } else { Over::Video };
        let frame = Rc::new(laid_bare(&black, &white)?);
        let same = |before: &Rc<Image>| **before == *frame;
        self.changed = !self.out.as_ref().is_some_and(same);
        self.out = Some(Rc::clone(&frame));
        Ok(Some(frame))
    }

    fn drawn(&mut self, shown: &mut Shown, at: f64) -> Said<Rc<Image>> {
        let renderer = &mut shown.renderer;
        let mut snapshot = shown.snapshot.clone();
        self.set_time(&mut snapshot, at);
        if let Some(toasts) = &mut self.toasts {
            toasts.advance(at, dress::holds_messages(self.blend.as_ref()));
        }
        let alarm = snapshot.readings.get(ALARM);
        let alarm = alarm.is_some_and(|alarm| alarm.value.to_f64() == Some(1.0));
        self.alarm.follow(alarm, at);
        self.shelf.missed();
        let warned = renderer.warnings().len();
        let drawn = renderer.render_shared(snapshot, at).map_err(|e| e.0);
        let frame = fitted(drawn?.0, renderer, shown.size)?;
        let dressed = dress::dressed(
            frame,
            renderer,
            at,
            &mut self.blend,
            self.toasts.as_mut(),
            &mut self.alarm,
            shown.ways.still,
        );
        let missed = self.shelf.missed();
        if !missed.is_empty() {
            // (what is on its way is no fault of the theme's: nothing is said of it)
            self.wanted.extend(missed);
            renderer.unwarn(warned);
        }
        self.last_frame = Some(dressed.last);
        self.shown_frame = dressed.shown;
        let moves = renderer.moving
            || self.blend.is_some()
            || self.toasts.as_ref().is_some_and(ToastLayer::active)
            || self.alarm.showing(at);
        self.due = match (moves, renderer.due) {
            (true, _) => at,
            (false, due) => {
                // (at the next half second of the computer's clock: a clock's second)
                let wall = self.wall.local as f64 / 1e6 + (at - self.wall.at);
                let rest = RESTS_S - wall.rem_euclid(RESTS_S);
                let rest = if rest < 1e-3 { RESTS_S } else { rest };
                due.map_or(at + rest, |due| due.min(at + rest))
            }
        };
        Ok(dressed.frame)
    }

    /// The picture as the phone shows it: as dark as the panel is set.
    fn lit(&mut self, frame: Rc<Image>) -> Said<Rc<Image>> {
        let lit = match self.light {
            100.. => frame,
            percent => Rc::new(lp_devices::base::dimmed(&frame, percent).map_err(|e| e.0)?),
        };
        self.changed = self.out.as_ref().is_none_or(|before| {
            !Rc::ptr_eq(before, &lit)
                && (before.size() != lit.size() || before.as_bytes() != lit.as_bytes())
        });
        self.out = Some(Rc::clone(&lit));
        Ok(lit)
    }

    /// Whether the frame drawn last is another picture than the one before it.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// What the frame drawn last is: all there is to see, or what lies over a video.
    pub fn over(&self) -> Over {
        self.over
    }

    /// The size of the frame drawn last.
    pub fn size(&self) -> (usize, usize) {
        self.out.as_ref().map_or((0, 0), |out| out.size())
    }

    /// The seconds from `now` until the next frame is worth drawing (0: at once, something
    /// moves).
    pub fn due(&self, now: f64) -> f64 {
        if self.news {
            return 0.0;
        }
        let due = self.due - self.clock.at(now);
        if due.is_finite() {
            due.max(0.0)
        } else {
            3600.0 // (nothing until something is told)
        }
    }

    /// What went wrong while the look on show was drawn, each once, and why one could not be.
    pub fn warnings(&self) -> Vec<String> {
        let shown = self.shown.as_ref();
        let warnings = shown
            .map(|shown| shown.renderer.warnings())
            .unwrap_or_default();
        let fault = self
            .fault
            .iter()
            .map(|why| format!("the theme cannot be drawn: {why}"));
        fault.chain(warnings).collect()
    }

    /// The frames a second the phone draws now, where that is not what the look was told: the
    /// turning fans go by it.
    pub fn set_fps(&mut self, fps: f64) {
        if let Some(shown) = self.shown.as_mut().filter(|_| fps > 0.0) {
            shown.renderer.fps = fps;
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.shelf.clear_away();
    }
}

/// What was drawn on both a black and a white ground, without either: RGBA, the first pixel
/// left clear ([`Over::Video`]).
fn laid_bare(black: &Image, white: &Image) -> Said<Image> {
    let (w, h) = black.size();
    let mut out = Vec::with_capacity(w * h * 4);
    let pixels = black
        .as_bytes()
        .chunks_exact(3)
        .zip(white.as_bytes().chunks_exact(3));
    for (on_black, on_white) in pixels {
        // (how much of the ground shows through, as each colour says it; the least counts)
        let through = |c: usize| on_white[c].saturating_sub(on_black[c]);
        let alpha = 255 - through(0).min(through(1)).min(through(2));
        let colour = |c: usize| match alpha {
            0 => 0,
            _ => {
                ((u32::from(on_black[c]) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255)
            }
        };
        out.extend([colour(0) as u8, colour(1) as u8, colour(2) as u8, alpha]);
    }
    out[..4].fill(0);
    Image::from_bytes(Mode::RGBA, w, h, out).map_err(|e| e.to_string())
}

/// A look's pictures and those of a message (`lent`) in its snapshot, as far as they are here.
fn hang(
    shown: &mut Shown,
    lent: &IndexMap<String, String>,
    pictures: &mut HashMap<String, Arc<Image>>,
    here: &HashMap<String, Bytes>,
) {
    let own = &shown.pictures;
    let lent = lent.iter().filter(|(key, _)| !own.contains_key(*key));
    for (key, name) in own.iter().chain(lent) {
        if let Some(image) = picture(pictures, here, name) {
            shown.snapshot.images.insert(key.clone(), image);
        }
    }
}

/// The pictures of a message by key, each by its file's name.
fn named(told: &Dict) -> IndexMap<String, String> {
    let told = told.iter();
    told.filter_map(|(key, name)| Some((key.clone(), name.as_str()?.to_string())))
        .collect()
}

/// The picture of the file `name`, read once.
fn picture(
    pictures: &mut HashMap<String, Arc<Image>>,
    here: &HashMap<String, Bytes>,
    name: &str,
) -> Option<Arc<Image>> {
    if let Some(known) = pictures.get(name) {
        return Some(Arc::clone(known));
    }
    let image = Arc::new(files::picture_of(here.get(name)?)?);
    pictures.insert(name.to_string(), Arc::clone(&image));
    Some(image)
}

fn take_ways(shown: &mut Shown, ways: Ways) {
    let renderer = &mut shown.renderer;
    renderer.fps = ways.fps;
    renderer.options.animate = ways.animate;
    renderer.continuous = ways.continuous;
    renderer.graph_steps = ways.steps;
    renderer.canvas = ways.canvas;
    let kinds = ways.shine.iter().map(String::as_str);
    renderer.shine.borrow_mut().set_kinds(kinds);
    shown.ways = ways;
}

fn take_reading(snapshot: &mut Snapshot, key: &str, told: &Value) {
    let told = told.as_list().unwrap_or(&[]);
    let Some(value) = told.first().cloned() else {
        return;
    };
    let word = |n: usize| {
        let word = told.get(n).and_then(Value::as_str);
        word.unwrap_or_default().to_string()
    };
    match snapshot.readings.get_mut(key) {
        Some(known) if told.len() == 1 => known.value = value,
        _ => {
            let reading = Reading {
                value,
                unit: word(1),
                label: word(2),
                origin: word(3),
                stamp: told.get(4).and_then(Value::to_f64),
                device: word(5),
            };
            snapshot.readings.insert(key.to_string(), reading);
        }
    }
}

fn take_history(kept: &mut IndexMap<String, Vec<f64>>, key: &str, told: &Value) {
    let Some([gone, came]) = told.as_list() else {
        return;
    };
    let came = came
        .as_list()
        .unwrap_or(&[])
        .iter()
        .filter_map(Value::to_f64);
    let values = kept.entry(key.to_string()).or_default();
    match whole(Some(gone)) {
        Some(gone) => drop(values.drain(..usize::try_from(gone).unwrap_or(0).min(values.len()))),
        None => values.clear(),
    }
    values.extend(came);
}

/// The frame made the screen's size where the theme is another (the loop's fit_frame: scaled
/// into it, the theme's background round it).
pub fn fitted(frame: Rc<Image>, renderer: &Renderer, size: (usize, usize)) -> Said<Rc<Image>> {
    if frame.size() == size {
        return Ok(frame);
    }
    let ground = renderer
        .color(Some(&renderer.theme.background_color), 1.0)
        .map_err(|e| e.0)?
        .unwrap_or([0, 0, 0, 255]);
    let colour: Vec<u8> = ground[..3].iter().map(|c| *c as u8).collect();
    frame
        .pad(size, Filter::Lanczos, Some(&colour), (0.5, 0.5))
        .map(Rc::new)
        .map_err(|e| e.to_string())
}
