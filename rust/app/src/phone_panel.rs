//! A phone or tablet as the panel of a loop (`[device] driver = "browser"`): what the loop
//! does for it at its end, where another panel would be drawn for. The phone draws itself
//! ([`Telling`] says to it what it would have been sent); what it cannot draw comes to it as a
//! picture ([`Pictures`]): a plugin's widgets and screens, the Player, the panel as a monitor,
//! a video in a theme, a transition shown to see it, its number.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use indexmap::IndexMap;
use lp_config::DeviceConfig;
use lp_devices::base::Counters;
use lp_devices::models::PanelModel;
use lp_phone::files::{self, Named};
use lp_phone::messages::{App, Look, Notice, Seen, Ways};
use lp_pixels::Image;
use lp_render::dress::Blend;
use lp_render::overlays::Toast;
use lp_render::reads::Reads;
use lp_render::{Renderer, Snapshot};

use crate::phone_line::{Line, Screen};

/// How often the readings that change between two rounds are told (s): the load, the volume, a
/// new song. The phone glides from one to the next.
pub const FRESH_S: f64 = 0.2;
/// ... and while a message shows (the volume as it is turned).
pub const FRESH_MESSAGE_S: f64 = 0.1;
/// Pictures that come faster than this one after the other (s) are a moving one: each is seen
/// for a moment, and goes at `ROUGH` with its colours at half the size.
const MOVING_S: f64 = 0.25;
const ROUGH: i64 = 80;

/// Which look, and which readings, over all the panels: a phone that comes to another loop
/// (the app paused and went on) never takes a new one for one it knows.
static COUNT: AtomicU64 = AtomicU64::new(1);

fn next() -> u64 {
    COUNT.fetch_add(1, Ordering::Relaxed)
}

/// Why no phone is there, in the app's language.
pub fn waits(phone: &str) -> String {
    match phone {
        "" => lp_i18n::t("no phone is paired for this panel"),
        _ => lp_i18n::t("the phone is not connected: open Libre Panel's page on it"),
    }
}

/// The device of a panel for who draws a picture of it: a phone's picture stands as the phone
/// is held (`size`: its frames, as its loop says), whatever is written of how it is mounted;
/// any other's as it is.
pub fn as_held(device: &DeviceConfig, size: Option<(i64, i64)>) -> DeviceConfig {
    let mut device = device.clone();
    if device.is_phone() {
        let (w, h) = size.unwrap_or((1, 1));
        device.orientation = lp_devices::models::orientation_of(w, h).into();
        device.rotate = 0;
    }
    device
}

// -- what the phone draws --------------------------------------------------------------------

/// What holds at a step of the loop, for a phone that draws itself.
pub struct Now<'a> {
    pub at: f64,
    pub snapshot: &'a Snapshot,
    pub size: (i64, i64),
    pub ways: Ways,
    /// the transition under way, where the phone plays it
    pub blend: Option<&'a Blend>,
    pub app: App<'a>,
}

/// What a phone was told of the theme on show and of its readings.
#[derive(Default)]
pub struct Telling {
    /// the renderer whose theme it was told, for which size, and with which transition
    look: Option<(u64, (i64, i64), Option<u64>)>,
    number: u64,
    reads: Reads,
    seen: Option<Arc<Seen>>,
    /// the services' pictures by where they are, each as its file
    pictures: Pictures,
    /// whether a renderer's theme shows a video, asked once
    with_video: Option<(u64, bool)>,
    /// told to show a video instead of the theme
    video: bool,
}

type Pictures = HashMap<usize, (Weak<Image>, Named)>;

impl Telling {
    /// Whether the phone was told a theme that it draws.
    pub fn shows(&self) -> bool {
        self.look.is_some()
    }

    /// Whether a phone draws the theme of `renderer` by itself.
    pub fn draws(&mut self, renderer: &mut Renderer) -> bool {
        if renderer
            .plugins
            .as_ref()
            .is_some_and(|plugins| plugins.draws())
        {
            return false;
        }
        let video = match self.with_video {
            Some((serial, video)) if serial == renderer.serial => video,
            _ => renderer.shows_video(),
        };
        self.with_video = Some((renderer.serial, video));
        !video
    }

    /// The loop draws for the phone now: what it was told of another theme holds no more.
    pub fn drawn_here(&mut self, line: &Line, renderer: &Renderer) {
        self.video = false;
        if self
            .look
            .is_some_and(|(serial, ..)| serial != renderer.serial)
        {
            self.look = None;
            self.seen = None;
            line.tell(|state| state.forget_look());
        }
    }

    /// The phone shows a video that is made elsewhere (phone_video.rs: a monitor, the Player)
    /// instead of what it draws. It is told the theme all the same, where it is one that it
    /// can draw: its messages and the alarm's edge go over the video, and the theme is there
    /// at once when the video ends.
    pub fn tell_video(&mut self, line: &Line, renderer: &mut Renderer, now: Now<'_>) {
        line.tell(|state| state.set_video(true));
        if self.draws(renderer) {
            self.tell_theme(line, renderer, now);
        } else {
            self.drawn_here(line, renderer);
        }
        self.video = true;
    }

    /// Whether it was told to show a video.
    pub fn video(&self) -> bool {
        self.video
    }

    /// The phone told what holds now, as far as it is news.
    pub fn tell(&mut self, line: &Line, renderer: &mut Renderer, now: Now<'_>) {
        self.tell_theme(line, renderer, now);
        line.tell(|state| {
            state.draws(None);
            state.set_video(false);
        });
        self.video = false;
    }

    fn tell_theme(&mut self, line: &Line, renderer: &mut Renderer, now: Now<'_>) {
        let change = now.blend.map(Blend::key);
        let known = self.look.is_some_and(|(serial, size, with)| {
            // (a transition that began since: also from a theme to itself, in another mode)
            serial == renderer.serial && size == now.size && (change.is_none() || change == with)
        });
        if known {
            let ways = now.ways;
            line.tell(|state| {
                state.set_ways(ways);
            });
        } else {
            self.number = next();
            self.reads = renderer.drawn_of();
            self.seen = None;
            self.look = Some((renderer.serial, now.size, change));
            let look = Look::of(
                self.number,
                now.at,
                renderer,
                now.size,
                &now.ways,
                now.blend,
                &now.app,
            );
            line.name_look(&look.files);
            let ways = now.ways;
            line.tell(|state| state.set_look(Arc::new(look), ways));
        }
        let pictures = &mut self.pictures;
        let seen = Seen::of(
            self.number,
            next(),
            now.at,
            now.snapshot,
            &self.reads,
            renderer.sample,
            self.seen.as_deref(),
            |picture| name_picture(pictures, line, picture),
        );
        if self
            .seen
            .as_ref()
            .is_none_or(|before| !before.same_as(&seen))
        {
            let seen = Arc::new(seen);
            self.seen = Some(Arc::clone(&seen));
            line.tell(|state| state.seen = Some(seen));
        }
    }

    /// A message for the phone to show, with the pictures it names.
    pub fn notice(&mut self, line: &Line, toast: &Toast, snapshot: Option<&Snapshot>, at: f64) {
        let mut pictures = IndexMap::new();
        for value in toast.payload.values() {
            let Some(key) = value.as_str() else { continue };
            let Some(picture) = snapshot.and_then(|snapshot| snapshot.images.get(key)) else {
                continue;
            };
            let name = name_picture(&mut self.pictures, line, picture);
            pictures.extend(name.map(|name| (key.to_string(), name)));
        }
        let toast = Arc::new(toast.clone());
        line.tell(|state| {
            state.notice(Notice {
                at,
                toast,
                pictures,
            });
        });
    }
}

/// The file's name of a picture of the services', which the line has from then on. (Named
/// anew each time: the frames drawn here since may have pushed it out.)
fn name_picture(known: &mut Pictures, line: &Line, picture: &Arc<Image>) -> Option<String> {
    known.retain(|_, (picture, _)| picture.strong_count() > 0);
    let at = Arc::as_ptr(picture) as usize;
    let file = match known.get(&at) {
        Some((_, file)) => file.clone(),
        None => {
            let file = files::picture_file(picture)?;
            known.insert(at, (Arc::downgrade(picture), file.clone()));
            file
        }
    };
    let name = file.name.clone();
    line.name_picture(file);
    Some(name)
}

// -- what is drawn for it ----------------------------------------------------------------------

/// Whether the phone of a panel is still there, as it was.
#[derive(Debug, PartialEq, Eq)]
pub enum Is {
    Here,
    /// turned, or its page has another size: the frames too
    Turned,
    Gone,
}

/// The display of a phone: its line, the frames its screen takes and the pictures sent to it.
pub struct Phone {
    id: String,
    pub line: Arc<Line>,
    screen: Screen,
    model: &'static PanelModel,
    size: (i64, i64),
    /// the size of a monitor's picture on it
    monitor: (i64, i64),
    /// how fine its pictures are: JPEG's quality, and its colours at every pixel
    quality: (i64, bool),
    /// the picture it was sent last, when, and whether that was a rough one
    sent: Option<(Rc<Image>, Instant, bool)>,
    counters: Counters,
}

impl Phone {
    /// The phone at the end of `line`, where it is there.
    pub fn open(id: &str, line: Arc<Line>, quality: (i64, bool)) -> Option<Phone> {
        let screen = line.here()?;
        let (model, size) = frames_of(screen)?;
        let monitor = monitor_size(screen)?;
        // (a loop's own: nothing of the one before it)
        line.tell(|state| state.clear());
        Some(Phone {
            id: id.to_string(),
            line,
            screen,
            model,
            size,
            monitor,
            quality,
            sent: None,
            counters: Counters::default(),
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn model(&self) -> &'static PanelModel {
        self.model
    }

    pub fn size(&self) -> (i64, i64) {
        self.size
    }

    /// The size of a monitor's picture on it: finer than a theme's frames, as the letters of
    /// other programs are to be read on it.
    pub fn monitor_size(&self) -> (i64, i64) {
        self.monitor
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    pub fn follow(&mut self) -> Is {
        let Some(screen) = self.line.here() else {
            return Is::Gone;
        };
        if screen == self.screen {
            return Is::Here;
        }
        self.screen = screen;
        self.monitor = monitor_size(screen).unwrap_or(self.monitor);
        match frames_of(screen) {
            Some((model, size)) if size != self.size || model.id != self.model.id => {
                (self.model, self.size) = (model, size);
                self.sent = None;
                Is::Turned
            }
            _ => Is::Here,
        }
    }

    /// A frame drawn here: sent where it is another one than the phone shows, and only once
    /// the phone has the one before.
    pub fn show(&mut self, frame: Rc<Image>) -> Result<(), String> {
        let same = |sent: &Rc<Image>| Rc::ptr_eq(sent, &frame) || **sent == *frame;
        let since = self
            .sent
            .as_ref()
            .map(|(_, at, _)| at.elapsed().as_secs_f64());
        let moving = since.is_some_and(|since| since < MOVING_S);
        if let Some((sent, _, rough)) = &self.sent {
            // (a moving picture that came to rest goes once more, as fine as it gets)
            if same(sent) && (!rough || moving) {
                return Ok(());
            }
        }
        if !self.line.free() {
            return Ok(()); // (the next frame, then)
        }
        let file = encoded(&frame, if moving { (ROUGH, false) } else { self.quality })?;
        self.counters.bytes += file.size;
        self.sent = Some((frame, Instant::now(), moving));
        self.line.show(file);
        Ok(())
    }

    /// The phone draws itself: a picture sent before is not on its screen any more.
    pub fn forget_sent(&mut self) {
        self.sent = None;
    }
}

/// The model a screen makes, and the size of its frames as it is held now.
fn frames_of(screen: Screen) -> Option<(&'static PanelModel, (i64, i64))> {
    let (model, upright) = lp_devices::phone::model_of(screen.width, screen.height, screen.ratio)?;
    let way = if upright { "portrait" } else { "landscape" };
    Some((model, model.size(way)))
}

/// The size of a monitor's picture on a screen.
pub fn monitor_size(screen: Screen) -> Option<(i64, i64)> {
    lp_devices::phone::monitor_size(screen.width, screen.height, screen.ratio)
}

/// A frame as a file: a JPEG, or a PNG where no libjpeg is there to write one.
fn encoded(frame: &Image, (quality, fine): (i64, bool)) -> Result<Named, String> {
    if let Ok(data) = lp_decode::save_jpeg_with(frame, quality, fine) {
        return Ok(files::here(data, "image/jpeg"));
    }
    lp_devices::png::encode(frame).map(|data| files::here(data, "image/png"))
}
