//! The messages (their fields: the crate's own comment), written of what the panel's loop has.
//! What a phone is to know is kept as it is now ([`Told`]), not as a queue: a phone that comes
//! or falls behind is told the difference between what it knows and what holds
//! ([`Teller::next`]), and nothing in between.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;
use lp_pixels::Image;
use lp_py::{Dict, Value};
use lp_render::dress::Blend;
use lp_render::overlays::Toast;
use lp_render::reads::Reads;
use lp_render::{Moment, Reading, Renderer, Snapshot};

use crate::files::{self, Folder, Named};
use crate::theme;

pub const VERSION: i64 = 1;
/// Messages for the panel kept for a phone at most, and how old one may be for it (s).
const MOST_NOTICES: usize = 20;
const NOTICE_S: f64 = 5.0;

/// `value` as a line of JSON: no line break in it, numbers to the bit.
pub fn line(value: &Value) -> String {
    let how = lp_py::json::Dumps {
        ensure_ascii: false,
        separators: Some((",".into(), ":".into())),
        ..lp_py::json::Dumps::default()
    };
    lp_py::json::dumps(value, &how)
}

/// A message of the kind `t` with these fields.
pub fn message(t: &str, fields: Vec<(&str, Value)>) -> String {
    let mut told = Dict::default();
    told.insert("t".into(), t.into());
    told.extend(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value)),
    );
    line(&Value::Dict(told))
}

fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Value {
    Value::List(items.into_iter().map(Value::from).collect())
}

fn floats(items: impl IntoIterator<Item = f64>) -> Value {
    Value::List(items.into_iter().map(Value::Float).collect())
}

/// How a look is drawn, changed without another look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ways {
    pub fps: f64,
    pub animate: bool,
    pub still: bool,
    pub continuous: bool,
    pub steps: bool,
    pub shine: Vec<String>,
    pub canvas: Option<(lp_render::field::Rect, lp_render::field::Rect)>,
}

impl Ways {
    fn value(&self) -> Value {
        let rect = |r: lp_render::field::Rect| floats([r.0, r.1, r.2, r.3]);
        let canvas = (self.canvas).map(|(own, whole)| Value::List(vec![rect(own), rect(whole)]));
        let fields: [(&str, Value); 7] = [
            ("fps", self.fps.into()),
            ("animate", self.animate.into()),
            ("still", self.still.into()),
            ("continuous", self.continuous.into()),
            ("steps", self.steps.into()),
            ("shine", strings(self.shine.iter().map(String::as_str))),
            ("canvas", canvas.unwrap_or(Value::None)),
        ];
        let fields = fields.into_iter();
        Value::Dict(
            fields
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
        )
    }

    pub(crate) fn read(value: Option<&Value>) -> Option<Ways> {
        let told = value?.as_dict()?;
        let on = |key: &str| told.get(key).is_some_and(Value::truthy);
        let rect = |value: &Value| {
            let n: Vec<f64> = value.as_list()?.iter().filter_map(Value::to_f64).collect();
            <[f64; 4]>::try_from(n)
                .ok()
                .map(|[x, y, w, h]| (x, y, w, h))
        };
        let canvas = told.get("canvas").and_then(Value::as_list);
        let shine = told.get("shine").and_then(Value::as_list).unwrap_or(&[]);
        Some(Ways {
            fps: told.get("fps")?.to_f64()?,
            animate: on("animate"),
            still: on("still"),
            continuous: on("continuous"),
            steps: on("steps"),
            shine: (shine.iter())
                .filter_map(|kind| kind.as_str().map(String::from))
                .collect(),
            canvas: canvas.and_then(|both| rect(both.first()?).zip(rect(both.get(1)?))),
        })
    }
}

/// The app around a look: where its files are and how it speaks.
pub struct App<'a> {
    pub fonts: &'a Path,
    pub locale: &'a Path,
}

/// A look as it is told: its line, made the first time it is asked for, and the files it
/// names.
pub struct Look {
    pub n: u64,
    fields: Dict,
    text: OnceLock<String>,
    pub files: Vec<Named>,
}

impl Look {
    /// The look of the theme `renderer` has (it draws nothing for it), for a frame of `size`,
    /// told at `at`; `change`: the transition it comes with.
    pub fn of(
        n: u64,
        at: f64,
        renderer: &mut Renderer,
        size: (i64, i64),
        ways: &Ways,
        change: Option<&Blend>,
        app: &App<'_>,
    ) -> Look {
        let language = lp_i18n::language();
        let own_files = files::of_the_app(app.fonts, app.locale, language.code());
        let theme_files = files::of_the_theme(renderer.theme.root.as_deref());
        let letters = files::letters();
        let mut named: Vec<Named> = own_files.files.clone();
        named.extend(own_files.packs.iter().cloned());
        named.extend(theme_files.files.iter().cloned());
        named.extend(letters.fonts.iter().cloned());
        named.push(Named {
            path: String::new(),
            name: letters.name.clone(),
            size: letters.table.len() as u64,
            kind: "application/json",
            place: files::Place::Letters,
        });
        let zones = zones_of(renderer);
        let backdrop = renderer
            .backdrop()
            .and_then(|picture| lp_devices::png::encode(picture).ok())
            .map(|data| files::here(data, "image/png"));
        let first = first_of(renderer, &own_files, &theme_files, language.code());
        let (slides, moves) = slides_of(renderer);
        let fans = &renderer.fan_choices;
        let table = |choices: &std::collections::HashMap<String, String>| {
            let mut choices: Vec<(&String, &String)> = choices.iter().collect();
            choices.sort();
            let choices = choices.into_iter();
            Value::Dict(
                choices
                    .map(|(k, v)| (k.clone(), v.clone().into()))
                    .collect(),
            )
        };
        let mut told_fans = Dict::default();
        told_fans.insert("look".into(), fans.look.clone().into());
        told_fans.insert("paint".into(), fans.paint.clone().into());
        told_fans.insert("looks".into(), table(&fans.looks));
        told_fans.insert("paints".into(), table(&fans.paints));
        let switches = renderer.switches.iter();
        let switches = switches
            .map(|(name, on)| (name.clone(), (*on).into()))
            .collect();
        // (your place only where a globe is drawn from it)
        let globe = (renderer.widgets.iter()).any(|w| w.get("type") == Some(&"earth".into()));
        let place = renderer.place.filter(|_| globe);
        let fields: Vec<(&str, Value)> = vec![
            ("t", "look".into()),
            ("v", VERSION.into()),
            ("n", Value::int(n as i64)),
            ("at", at.into()),
            ("size", Value::List(vec![size.0.into(), size.1.into()])),
            ("theme", theme::written(&renderer.theme)),
            ("app", own_files.value()),
            ("own", theme_files.value()),
            ("first", strings(first.iter().map(String::as_str))),
            ("slides", slides),
            ("moves", moves),
            (
                "backdrop",
                (backdrop.as_ref()).map_or(Value::None, |file| file.name.clone().into()),
            ),
            ("language", language.code().into()),
            ("mb", lp_i18n::data_in_mb().into()),
            ("letters", letters.name.clone().into()),
            (
                "zones",
                Value::List(
                    (zones.iter())
                        .map(|zone| strings([zone.path.as_str(), zone.name.as_str()]))
                        .collect(),
                ),
            ),
            ("switches", Value::Dict(switches)),
            ("symbols", renderer.symbols.clone().into()),
            ("fans", Value::Dict(told_fans)),
            (
                "place",
                place.map_or(Value::None, |(lat, lon)| floats([lat, lon])),
            ),
            ("ways", ways.value()),
            ("change", change.map_or(Value::None, changed)),
        ];
        named.extend(zones);
        named.extend(backdrop);
        let fields = fields.into_iter();
        Look {
            n,
            fields: fields
                .map(|(key, value)| (key.to_string(), value))
                .collect(),
            text: OnceLock::new(),
            files: named,
        }
    }

    pub fn text(&self) -> &str {
        self.text
            .get_or_init(|| line(&Value::Dict(self.fields.clone())))
    }
}

/// A transition as it is told.
fn changed(blend: &Blend) -> Value {
    let mut params = blend.kind.params.clone();
    if blend.kind.name == "morph" {
        // (its things do not fly from a phone to the other panels: it morphs by itself)
        params.shift_remove("canvas");
    }
    let mut told = Dict::default();
    told.insert("name".into(), blend.kind.name.into());
    told.insert("params".into(), Value::Dict(params));
    told.insert("seconds".into(), blend.kind.duration.into());
    told.insert("key".into(), Value::int(blend.key() as i64));
    told.insert("begins".into(), blend.began().into());
    Value::Dict(told)
}

/// The files of the time zones the clocks of a theme show, each with its key as its path.
fn zones_of(renderer: &Renderer) -> Vec<Named> {
    let mut keys: Vec<&str> = (renderer.widgets.iter())
        .filter_map(|w| w.get("timezone").and_then(Value::as_str))
        .filter(|key| !key.is_empty())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter()
        .filter_map(|key| {
            let path = lp_py::zoneinfo::file_of(key)?;
            files::named(key.to_string(), &path, files::PLAIN)
        })
        .collect()
}

/// The files a look surely needs: the words, the fonts and pictures its widgets name.
fn first_of(renderer: &Renderer, app: &Folder, own: &Folder, language: &str) -> Vec<String> {
    let mut first: Vec<String> = Vec::new();
    let mut need = |name: Option<&str>| {
        if let Some(name) = name.filter(|name| !first.iter().any(|known| known == name)) {
            first.push(name.to_string());
        }
    };
    need(app.name_of(&format!("locale/{language}.json")));
    // (the messages and the entrance are set in the app's own letters, on any theme, and are
    // over before a font could come)
    for file in &app.files {
        if file.path.starts_with("fonts/Barlow") {
            need(Some(&file.name));
        }
    }
    let theme = &renderer.theme;
    let mut named: Vec<&str> = vec![&theme.font];
    named.extend(theme.background_image.as_deref());
    for w in renderer.widgets.iter() {
        for field in ["font", "label_font", "src"] {
            named.extend(w.get(field).and_then(Value::as_str));
        }
        let kind = w.get("type").and_then(Value::as_str).unwrap_or_default();
        let fans = kind == "list" && w.get("style") == Some(&"fans".into());
        if kind == "fan" || fans {
            need(app.packs.first().map(|pack| pack.name.as_str()));
        }
        if kind == "earth" {
            for file in &app.files {
                if file.path.starts_with("assets/earth/") {
                    need(Some(&file.name));
                }
            }
        }
    }
    for name in named {
        match name.strip_prefix(lp_theme::tables::BUILTIN_PREFIX) {
            Some(font) => need(app.name_of(&format!("fonts/{font}.ttf"))),
            None => need(own.name_of(name)),
        }
    }
    first
}

/// Each slideshow's pictures by its widget's id, and which of the pictures that may move do.
fn slides_of(renderer: &mut Renderer) -> (Value, Value) {
    let slides = renderer.image_slides();
    let slides: Dict = (slides.into_iter())
        .filter_map(|(id, found)| {
            let found = found.ok()?.into_iter().map(Value::Str).collect();
            Some((id, Value::List(found)))
        })
        .collect();
    let moves = renderer.pictures_that_move();
    let moves = moves.into_iter().map(|(name, on)| (name, on.into()));
    (Value::Dict(slides), Value::Dict(moves.collect()))
}

/// The readings as they are told: those a look is drawn of, and no other.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// the look they are for
    pub look: u64,
    /// which readings these are: another number where they are others
    pub n: u64,
    pub at: f64,
    local: i64,
    east: i64,
    fold: bool,
    sample: (f64, f64),
    readings: IndexMap<String, Reading>,
    histories: IndexMap<String, Arc<Vec<f64>>>,
    pictures: IndexMap<String, String>,
}

/// The moment `now` in microseconds since 1970 began on its clock.
pub fn local_micros(now: &Moment) -> i64 {
    now.since(&Moment::date(1970, 1, 1))
}

/// The readings that are always told: whether a sensor is at its critical limit.
pub const ALARM: &str = "alarm";

impl Seen {
    /// Of `snapshot`, taken at `at`, what `reads` names; `sample`: when the last whole round
    /// of readings came and the seconds to the next. `picture` gives a picture's file name.
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        look: u64,
        n: u64,
        at: f64,
        snapshot: &Snapshot,
        reads: &Reads,
        sample: (f64, f64),
        before: Option<&Seen>,
        mut picture: impl FnMut(&Arc<Image>) -> Option<String>,
    ) -> Seen {
        let mut readings: IndexMap<String, Reading> = IndexMap::new();
        for key in reads.of(snapshot) {
            readings.insert(key.to_string(), told_reading(&snapshot.readings[key]));
        }
        if let Some(alarm) = snapshot.readings.get(ALARM) {
            readings.insert(ALARM.into(), told_reading(alarm));
        }
        let histories = (reads.histories.iter())
            .filter_map(|key| {
                let values = snapshot.history.get(key)?;
                // (the same one where nothing was added: not compared number by number)
                let kept = before
                    .and_then(|before| before.histories.get(key))
                    .filter(|kept| ***kept == *values);
                let kept = kept.map_or_else(|| Arc::new(values.clone()), Arc::clone);
                Some((key.clone(), kept))
            })
            .collect();
        let pictures = (reads.pictures_of(snapshot).into_iter())
            .filter_map(|key| Some((key.to_string(), picture(&snapshot.images[key])?)))
            .collect();
        let east = lp_py::zones::local()
            .and_then(|zone| lp_py::zones::utcoffset(zone, &snapshot.now, snapshot.fold));
        Seen {
            look,
            n,
            at,
            local: local_micros(&snapshot.now),
            east: east.unwrap_or(0),
            fold: snapshot.fold,
            sample,
            readings,
            histories,
            pictures,
        }
    }

    /// Whether a phone that knows `self` would be told anything by `other` but the time.
    pub fn same_as(&self, other: &Seen) -> bool {
        self.look == other.look
            && self.sample == other.sample
            && self.east == other.east
            && self.readings == other.readings
            && self.histories == other.histories
            && self.pictures == other.pictures
    }

    /// The message that tells these to who knows `known`.
    fn text(&self, known: Option<&Seen>) -> String {
        let known = known.filter(|known| {
            // (what is new comes after what was there: the order the phone has them in is
            // the computer's)
            known.look == self.look
                && known.readings.len() <= self.readings.len()
                && known
                    .readings
                    .keys()
                    .eq(self.readings.keys().take(known.readings.len()))
        });
        let mut readings = Dict::default();
        for (key, reading) in &self.readings {
            let before = known.and_then(|known| known.readings.get(key));
            if before == Some(reading) {
                continue;
            }
            readings.insert(key.clone(), written(reading, before));
        }
        let mut histories = Dict::default();
        for (key, values) in &self.histories {
            let before = known.and_then(|known| known.histories.get(key));
            histories.extend(added(before, values).map(|told| (key.clone(), told)));
        }
        let mut fields = vec![
            ("look", Value::int(self.look as i64)),
            ("at", self.at.into()),
            ("local", self.local.into()),
            ("east", self.east.into()),
        ];
        if self.fold {
            fields.push(("fold", true.into()));
        }
        if known.is_none_or(|known| known.sample != self.sample) {
            fields.push(("sample", floats([self.sample.0, self.sample.1])));
        }
        if known.is_none() {
            fields.push(("all", true.into()));
        }
        if !readings.is_empty() {
            fields.push(("r", Value::Dict(readings)));
        }
        if !histories.is_empty() {
            fields.push(("h", Value::Dict(histories)));
        }
        if known.is_none_or(|known| known.pictures != self.pictures) {
            fields.push(("p", pictures(&self.pictures)));
        }
        message("readings", fields)
    }

    /// The names of the pictures these are drawn with.
    pub fn pictures(&self) -> impl Iterator<Item = &String> {
        self.pictures.values()
    }
}

fn pictures(named: &IndexMap<String, String>) -> Value {
    let named = named.iter();
    Value::Dict(
        named
            .map(|(key, name)| (key.clone(), name.clone().into()))
            .collect(),
    )
}

/// A reading as a phone gets it: a number that is none, as none (JSON has no word for it, and
/// the renderer takes it so: Snapshot::finite).
fn told_reading(reading: &Reading) -> Reading {
    let mut told = reading.clone();
    if matches!(told.value, Value::Float(x) if !x.is_finite()) {
        told.value = Value::None;
    }
    told
}

fn written(reading: &Reading, before: Option<&Reading>) -> Value {
    let value_alone = before.is_some_and(|before| {
        (
            &before.unit,
            &before.label,
            &before.origin,
            &before.device,
            before.stamp,
        ) == (
            &reading.unit,
            &reading.label,
            &reading.origin,
            &reading.device,
            reading.stamp,
        )
    });
    let mut told = vec![reading.value.clone()];
    if !value_alone {
        told.push(reading.unit.clone().into());
        told.push(reading.label.clone().into());
        told.push(reading.origin.clone().into());
        told.push(reading.stamp.map_or(Value::None, Value::Float));
        told.push(reading.device.clone().into());
    }
    Value::List(told)
}

/// What a history became, of what it was: how many went at its beginning and those that came;
/// all of it where it does not go on from there. None where it is the same.
fn added(before: Option<&Arc<Vec<f64>>>, now: &Arc<Vec<f64>>) -> Option<Value> {
    /// a phone that missed more rounds than this is told all of it
    const ROUNDS: usize = 120;
    let bits = |a: &[f64], b: &[f64]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
    if let Some(before) = before {
        if Arc::ptr_eq(before, now) || (before.len() == now.len() && bits(before, now)) {
            return None;
        }
        for new in 1..=ROUNDS.min(now.len()) {
            let kept = now.len() - new;
            if kept > before.len() {
                continue;
            }
            let gone = before.len() - kept;
            if kept > 0 && bits(&before[gone..], &now[..kept]) {
                let came = floats(now[kept..].iter().copied());
                return Some(Value::List(vec![Value::int(gone as i64), came]));
            }
        }
    }
    let all = floats(now.iter().copied());
    Some(Value::List(vec![Value::None, all]))
}

/// A message for the panel, as a phone is told of it.
pub struct Notice {
    pub at: f64,
    pub toast: Arc<Toast>,
    /// the pictures it shows by key, each by its file's name
    pub pictures: IndexMap<String, String>,
}

impl Notice {
    fn text(&self) -> String {
        let toast = &self.toast;
        let fields: [(&str, Value); 9] = [
            ("text", toast.text.clone().into()),
            ("icon", toast.icon.clone().map_or(Value::None, Value::Str)),
            ("level", toast.level.clone().into()),
            ("seconds", toast.seconds.map_or(Value::None, Value::Float)),
            ("kind", toast.kind.clone().into()),
            ("rank", toast.rank.into()),
            ("payload", Value::Dict(toast.payload.clone())),
            ("service", toast.service.clone().into()),
            ("key", toast.key.clone().into()),
        ];
        let fields = fields.into_iter();
        let told = fields
            .map(|(key, value)| (key.to_string(), value))
            .collect();
        let mut fields = vec![("at", self.at.into()), ("toast", Value::Dict(told))];
        if !self.pictures.is_empty() {
            fields.push(("p", pictures(&self.pictures)));
        }
        message("notice", fields)
    }
}

/// The toast of a message's table.
pub(crate) fn toast_of(told: &Dict) -> Option<Toast> {
    let text = |key: &str| told.get(key).and_then(Value::as_str).map(String::from);
    let mut toast = Toast::new(text("text")?);
    toast.icon = text("icon");
    toast.level = text("level")?;
    toast.seconds = told.get("seconds").and_then(Value::to_f64);
    toast.kind = text("kind")?;
    toast.rank = match told.get("rank") {
        Some(Value::Int(n)) => i64::try_from(n).ok()?,
        _ => 0,
    };
    toast.payload = told.get("payload").and_then(Value::as_dict).cloned()?;
    toast.service = text("service")?;
    toast.key = text("key")?;
    Some(toast)
}

/// What a phone is to know now. (A copy is cheap: what is large in it is shared.)
#[derive(Clone, Default)]
pub struct Told {
    pub look: Option<Arc<Look>>,
    /// how the look is drawn, and how often that changed
    ways: Option<(u64, Ways)>,
    pub seen: Option<Arc<Seen>>,
    /// the messages, each with its number, the last ones
    notices: VecDeque<(u64, Arc<Notice>)>,
    noticed: u64,
    light: Option<i64>,
    /// which picture of the computer's this is (counted), and its name; None: the phone draws
    drawn: (u64, Option<String>),
    /// whether a video is on show instead of either
    video: bool,
    bye: Option<&'static str>,
}

impl Told {
    /// Another look, with the ways it was made with; the phone draws it.
    pub fn set_look(&mut self, look: Arc<Look>, ways: Ways) {
        self.look = Some(look);
        self.set_ways(ways);
        self.draws(None);
    }

    /// How it is drawn; whether that is news.
    pub fn set_ways(&mut self, ways: Ways) -> bool {
        let (n, news) = match &self.ways {
            Some((n, before)) => (*n, *before != ways),
            None => (0, true),
        };
        if news {
            self.ways = Some((n + 1, ways));
        }
        news
    }

    pub fn notice(&mut self, notice: Notice) {
        self.noticed += 1;
        self.notices.push_back((self.noticed, Arc::new(notice)));
        while self.notices.len() > MOST_NOTICES {
            self.notices.pop_front();
        }
    }

    pub fn set_light(&mut self, percent: i64) {
        self.light = Some(percent);
    }

    /// The computer drew the picture of this name; None: the phone draws itself (again).
    pub fn draws(&mut self, name: Option<String>) {
        if self.drawn.1 != name {
            self.drawn = (self.drawn.0 + 1, name);
        }
    }

    /// The name of the computer's picture on show.
    pub fn drawn(&self) -> Option<&String> {
        self.drawn.1.as_ref()
    }

    /// A video is on show (its stream comes another way), or none any more.
    pub fn set_video(&mut self, on: bool) {
        self.video = on;
        if on {
            self.draws(None);
        }
    }

    pub fn video(&self) -> bool {
        self.video
    }

    pub fn say_bye(&mut self, why: &'static str) {
        self.bye = Some(why);
    }

    /// The look on show is one the phone cannot draw: it holds no more, nor do its readings.
    pub fn forget_look(&mut self) {
        self.look = None;
        self.seen = None;
    }

    /// Nothing told any more: a loop begins anew.
    pub fn clear(&mut self) {
        *self = Told {
            noticed: self.noticed,
            ways: self.ways.take(),
            drawn: (self.drawn.0 + 1, None),
            ..Told::default()
        };
    }
}

/// What one visit of a phone was told so far.
#[derive(Default)]
pub struct Teller {
    look: Option<u64>,
    ways: Option<u64>,
    seen: Option<Arc<Seen>>,
    noticed: u64,
    light: Option<i64>,
    drawn: u64,
    /// None: not told yet (the page may have been here before, and shown one then)
    video: Option<bool>,
    bye: bool,
}

impl Teller {
    /// For a phone that has just come: the messages before it are not told again.
    pub fn new(told: &Told) -> Teller {
        Teller {
            noticed: told.noticed,
            ..Teller::default()
        }
    }

    /// Whether [`next`](Teller::next) would tell something.
    pub fn behind(&self, told: &Told) -> bool {
        if let Some(_why) = told.bye {
            return !self.bye;
        }
        let of_look = told.look.as_ref().is_some_and(|look| {
            self.look != Some(look.n)
                || self.ways != told.ways.as_ref().map(|(n, _)| *n)
                || self.news_of(told).is_some()
        });
        of_look
            || self.video != Some(told.video)
            || self.noticed != told.noticed
            || (told.light.is_some() && self.light != told.light)
            || self.drawn != told.drawn.0
    }

    /// The readings this visit does not know (of the look it was told).
    fn news_of<'a>(&self, told: &'a Told) -> Option<&'a Arc<Seen>> {
        let look = told.look.as_ref()?.n;
        let seen = told.seen.as_ref().filter(|seen| seen.look == look)?;
        let known =
            (self.seen.as_ref()).is_some_and(|known| (known.look, known.n) == (look, seen.n));
        (!known).then_some(seen)
    }

    /// The next message for this visit; None where it knows all there is.
    pub fn next(&mut self, told: &Told) -> Option<String> {
        if let Some(why) = told.bye {
            let first = !std::mem::replace(&mut self.bye, true);
            return first.then(|| message("bye", vec![("why", why.into())]));
        }
        if told.light.is_some() && self.light != told.light {
            self.light = told.light;
            let brightness = told.light.unwrap_or_default();
            return Some(message("light", vec![("brightness", brightness.into())]));
        }
        // (a video first: what else comes is not to be seen now)
        let video = |teller: &mut Teller| {
            teller.video = Some(told.video);
            message("video", vec![("on", told.video.into())])
        };
        if told.video && self.video != Some(true) {
            return Some(video(self));
        }
        // (a picture first, before a look that is not to be seen now; that the phone draws
        // again, once it has the look)
        let drawn = |teller: &mut Teller| {
            teller.drawn = told.drawn.0;
            let name = told.drawn.1.clone();
            let name = name.map_or(Value::None, Value::Str);
            message("frame", vec![("file", name)])
        };
        if self.drawn != told.drawn.0 && told.drawn.1.is_some() {
            return Some(drawn(self));
        }
        if let Some(look) = &told.look {
            if self.look != Some(look.n) {
                self.look = Some(look.n);
                self.seen = None;
                // (it holds the ways it was made with; those that changed since come after it)
                self.ways = None;
                return Some(look.text().to_string());
            }
            let ways = told.ways.as_ref();
            if let Some((n, ways)) = ways.filter(|(n, _)| self.ways != Some(*n)) {
                self.ways = Some(*n);
                let Value::Dict(fields) = ways.value() else {
                    unreachable!("the ways are a table");
                };
                let fields = fields
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.clone()));
                return Some(message("ways", fields.collect()));
            }
            if let Some(seen) = self.news_of(told) {
                let text = seen.text(self.seen.as_deref());
                self.seen = Some(Arc::clone(seen));
                return Some(text);
            }
        }
        if self.drawn != told.drawn.0 {
            return Some(drawn(self));
        }
        // (its end once the theme or the picture after it is there)
        if self.video != Some(told.video) {
            return Some(video(self));
        }
        let now = told.seen.as_ref().map_or(0.0, |seen| seen.at);
        for (n, notice) in &told.notices {
            if *n > self.noticed {
                self.noticed = *n;
                if now - notice.at <= NOTICE_S {
                    return Some(notice.text());
                }
            }
        }
        self.noticed = told.noticed;
        None
    }
}
