//! The two sides of a phone for the tests: what the panel's loop has and tells ([`Pair`]'s
//! renderer and [`Told`]), and the phone, which has the messages' text and the files they name
//! and nothing else.
#![allow(dead_code)] // (each test file uses its part of it)

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use lp_phone::files::Place;
use lp_phone::messages::{App, Look, Notice, Seen, Teller, Told, Ways};
use lp_phone::Stage;
use lp_pixels::Image;
use lp_py::Dict;
use lp_render::alarm::AlarmEdge;
use lp_render::dress::{self, Blend};
use lp_render::overlays::{Toast, ToastLayer};
use lp_render::reads::Reads;
use lp_render::transitions::Transition;
use lp_render::{Options, Renderer, Snapshot};
use lp_theme::versions::{self, Places};
use lp_theme::Env;

/// A Friday morning.
pub const T0: f64 = 1_791_533_304.0;
/// A phone lying and upright, a tablet lying (CSS pixels, as their browsers say them).
pub const LYING: (f64, f64, f64) = (844.0, 390.0, 3.0);
pub const UPRIGHT: (f64, f64, f64) = (390.0, 844.0, 3.0);
pub const TABLET: (f64, f64, f64) = (1180.0, 820.0, 2.0);

pub fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

pub fn places() -> Places {
    Places {
        user: PathBuf::from("/none"),
        plugins: Vec::new(),
        builtin: data().join("themes"),
    }
}

pub fn env() -> Env {
    Env {
        fonts_dir: data().join("fonts"),
    }
}

/// Whether letters can be drawn here at all (the Windows CI has no FreeType).
pub fn no_letters() -> bool {
    lp_text::freetype_version().is_err()
}

/// The renderer the panel's loop would draw the theme `name` with on such a screen.
pub fn renderer_of(name: &str, screen: (f64, f64, f64)) -> (Renderer, (i64, i64)) {
    let (model, upright) = lp_devices::phone::model_of(screen.0, screen.1, screen.2).unwrap();
    let way = if upright { "portrait" } else { "landscape" };
    let size = model.size(way);
    let version = versions::theme_for(name, way, Some(size), &places());
    let folder = versions::find_theme(&version, &places()).unwrap();
    let theme = lp_theme::load_theme(&folder, &env()).unwrap();
    let theme =
        lp_theme::adapt::laid_out(&theme, Some(size), model.id, &places().builtin, &env()).unwrap();
    let options = Options {
        preview: false,
        animate: true,
        dither: false,
    };
    let mut renderer = Renderer::new(theme, &env(), options).unwrap();
    renderer.fps = 25.0;
    renderer.continuous = true;
    renderer
        .shine
        .borrow_mut()
        .set_kinds(lp_render::shine::KINDS);
    renderer.place = Some((52.5, 13.4));
    (renderer, size)
}

pub fn ways() -> Ways {
    Ways {
        fps: 25.0,
        animate: true,
        still: false,
        continuous: true,
        steps: false,
        shine: lp_render::shine::KINDS.map(String::from).to_vec(),
        canvas: None,
    }
}

/// The demo's readings at `at` seconds, with the histories of the seconds before.
pub fn demo(at: f64) -> Snapshot {
    let utc = lp_py::zones::Zone::utc();
    let zone = lp_py::zones::local().unwrap_or(&utc);
    let mut snapshot = lp_services::demo::demo_snapshot(T0 + at, 300, zone).unwrap();
    let pictures = lp_services::demo::pictures(&env().fonts_dir).unwrap();
    snapshot.images = PICTURES.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.get_or_insert_with(|| lp_render::snapshot::shared(pictures))
            .clone()
    });
    snapshot
}

thread_local! {
    /// (a picture that stays is the same one from reading to reading, as the services' are)
    static PICTURES: std::cell::RefCell<Option<lp_render::snapshot::Pictures>> =
        const { std::cell::RefCell::new(None) };
}

/// The loop's side and the phone's, side by side.
pub struct Pair {
    pub renderer: Renderer,
    pub size: (i64, i64),
    pub reads: Reads,
    pub snapshot: Snapshot,
    /// when the snapshot was taken
    pub taken: f64,
    pub blend: Option<Blend>,
    pub toasts: ToastLayer,
    pub alarm: AlarmEdge,
    pub last: Option<Rc<Image>>,
    pub told: Told,
    pub teller: Teller,
    pub looks: u64,
    pub seens: u64,
    pub files: HashMap<String, Place>,
    pub named: HashMap<usize, String>,
    pub phone: Stage,
    /// the bytes of the messages so far, and of the files asked for
    pub line: usize,
    pub asked: Vec<String>,
    pub frame: Option<Rc<Image>>,
}

impl Pair {
    pub fn new(name: &str, screen: (f64, f64, f64)) -> Pair {
        let (renderer, size) = renderer_of(name, screen);
        let toasts = ToastLayer::new(&renderer);
        let told = Told::default();
        let mut pair = Pair {
            reads: renderer.drawn_of(),
            renderer,
            size,
            snapshot: demo(0.0),
            taken: 0.0,
            blend: None,
            toasts,
            alarm: AlarmEdge::new(),
            last: None,
            teller: Teller::new(&told),
            told,
            looks: 0,
            seens: 0,
            files: HashMap::new(),
            named: HashMap::new(),
            phone: Stage::new(false),
            line: 0,
            asked: Vec::new(),
            frame: None,
        };
        pair.tell_look(0.0);
        pair.sample(0.0, demo(0.0));
        pair
    }

    pub fn tell_look(&mut self, at: f64) {
        self.looks += 1;
        let app = App {
            fonts: &data().join("fonts"),
            locale: &data().join("locale"),
        };
        let look = Look::of(
            self.looks,
            at,
            &mut self.renderer,
            self.size,
            &ways(),
            self.blend.as_ref(),
            &app,
        );
        let files = look.files.iter();
        self.files
            .extend(files.map(|file| (file.name.clone(), file.place.clone())));
        self.told.set_look(Arc::new(look), ways());
    }

    /// Another theme, by a transition, as the loop switches (switch.rs).
    pub fn switch(&mut self, name: &str, screen: (f64, f64, f64), by: &str, at: f64) {
        let (renderer, size) = renderer_of(name, screen);
        let params = Dict::default();
        let mut kind = Transition::new(by, &params, &renderer);
        if let Some(kind) = kind.as_mut().filter(|kind| kind.name == "morph") {
            kind.set_before(self.renderer.parting().unwrap());
        }
        self.toasts.set_renderer(&renderer);
        let last = self.last.as_deref();
        self.blend = Blend::begin(kind, last, last, at, self.looks, Some(&mut self.toasts));
        self.reads = renderer.drawn_of();
        self.renderer = renderer;
        self.size = size;
        self.tell_look(at);
        self.sample(at, demo(at));
    }

    /// A whole round of readings.
    pub fn sample(&mut self, at: f64, snapshot: Snapshot) {
        self.renderer.new_sample(at, 1.0);
        self.fresh(at, snapshot);
    }

    /// Readings between two rounds.
    pub fn fresh(&mut self, at: f64, snapshot: Snapshot) {
        self.snapshot = snapshot;
        self.taken = at;
        self.seens += 1;
        let (files, named) = (&mut self.files, &mut self.named);
        let seen = Seen::of(
            self.looks,
            self.seens,
            at,
            &self.snapshot,
            &self.reads,
            self.renderer.sample,
            self.told.seen.as_deref(),
            |picture| Some(name_picture(files, named, picture)),
        );
        self.told.seen = Some(Arc::new(seen));
    }

    pub fn notice(&mut self, at: f64, toast: Toast) {
        let toast = Arc::new(toast);
        self.toasts.add([Rc::new((*toast).clone())]);
        self.told.notice(Notice {
            at,
            toast,
            pictures: indexmap::IndexMap::new(),
        });
    }

    /// Everything the phone does not know yet, sent at `at`, with the files it asks for: the
    /// lines.
    pub fn send(&mut self, at: f64) -> Vec<String> {
        let mut told = Vec::new();
        while let Some(line) = self.teller.next(&self.told) {
            assert!(!line.contains('\n'));
            self.line += line.len() + 1;
            let mut wanted = self.phone.message(&line, at).unwrap();
            let mut rounds = 0;
            while let Some(name) = wanted.first().cloned() {
                let place = self.files.get(&name).expect("a file that was named");
                let bytes = place.bytes().expect("its bytes");
                wanted = self.phone.file(&name, &bytes, at).unwrap();
                self.asked.push(name);
                rounds += 1;
                assert!(rounds < 200, "it asks on and on: {wanted:?}");
            }
            told.push(line);
        }
        assert!(!self.teller.behind(&self.told));
        told
    }

    /// The loop's frame at `at`, as it would show it.
    pub fn theirs(&mut self, at: f64) -> Rc<Image> {
        let mut snapshot = self.snapshot.clone();
        let since = ((at - self.taken) * 1e6).round() as i64;
        snapshot.now = snapshot.now.plus(since).unwrap();
        self.toasts
            .advance(at, dress::holds_messages(self.blend.as_ref()));
        let alarm = snapshot.readings.get("alarm");
        self.alarm
            .follow(alarm.is_some_and(|a| a.value.to_f64() == Some(1.0)), at);
        let (frame, _) = self.renderer.render_shared(snapshot, at).unwrap();
        let size = (self.size.0 as usize, self.size.1 as usize);
        let frame = lp_phone::stage::fitted(frame, &self.renderer, size).unwrap();
        let dressed = dress::dressed(
            frame,
            &self.renderer,
            at,
            &mut self.blend,
            Some(&mut self.toasts),
            &mut self.alarm,
            false,
        );
        assert_eq!(dressed.failed, None);
        self.last = Some(dressed.last);
        dressed.frame
    }

    /// Both frames at `at`, held against one another.
    pub fn same(&mut self, at: f64, what: &str) -> Rc<Image> {
        self.send(at);
        let ours = self.phone.frame(at).unwrap().expect("a frame");
        let theirs = self.theirs(at);
        assert_eq!(ours.size(), theirs.size(), "{what} at {at}");
        let apart = (ours.as_bytes().chunks(3))
            .zip(theirs.as_bytes().chunks(3))
            .filter(|(a, b)| a != b)
            .count();
        if apart > 0 {
            keep(&ours, &theirs, what);
        }
        assert_eq!(apart, 0, "{what} at {at}: {apart} pixels are others");
        assert_eq!(self.phone.warnings(), self.renderer.warnings(), "{what}");
        self.frame = Some(Rc::clone(&ours));
        ours
    }

    /// The frame both drew last.
    pub fn shown(&self) -> Rc<Image> {
        self.frame.clone().expect("a frame")
    }
}

/// Two pictures that should be one, for a look at them.
pub fn keep(ours: &Image, theirs: &Image, what: &str) {
    if let Some(folder) = std::env::var_os("LP_PHONE_PICTURES").map(PathBuf::from) {
        let name = what.replace([' ', ',', '/'], "-");
        let _ = lp_devices::png::save(ours, &folder.join(format!("{name}-phone.png")));
        let _ = lp_devices::png::save(theirs, &folder.join(format!("{name}-app.png")));
    }
}

pub fn name_picture(
    files: &mut HashMap<String, Place>,
    named: &mut HashMap<usize, String>,
    picture: &Arc<Image>,
) -> String {
    let key = Arc::as_ptr(picture) as usize;
    if let Some(name) = named.get(&key) {
        return name.clone();
    }
    let file = lp_phone::files::picture_file(picture).unwrap();
    files.insert(file.name.clone(), file.place);
    named.insert(key, file.name.clone());
    file.name
}
