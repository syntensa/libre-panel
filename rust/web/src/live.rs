//! The phone's side of the program: a phone or tablet that is a panel of Libre Panel
//! (data/phone). What it draws comes from the app as messages and files
//! (lp-phone, whose head says what is in them); the page passes each on and shows the frames.
//! There is no demo here, and nothing is read from a disk.
//!
//! The page starts it once (`lp_live_start`) instead of `lp_start`; `lp_frame`, `lp_width`,
//! `lp_height`, `lp_warnings`, `lp_said` and the like answer for the phone from then on.

use std::cell::RefCell;
use std::time::Instant;

use lp_phone::stage::Over;
use lp_phone::Stage;
use lp_pixels::Mode;

struct Live {
    stage: Stage,
    /// the page's time as it said it last, and when that was
    now: f64,
    said: Instant,
    rgba: Vec<u8>,
}

impl Live {
    fn at(&mut self, now: f64) {
        self.now = now;
        self.said = Instant::now();
    }

    /// The page's time by now.
    fn now(&self) -> f64 {
        self.now + self.said.elapsed().as_secs_f64()
    }
}

thread_local! {
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
}

fn live<T>(with: impl FnOnce(&mut Live) -> Result<T, String>) -> Result<T, String> {
    LIVE.with(|live| match live.borrow_mut().as_mut() {
        Some(live) => with(live),
        None => Err("not started".into()),
    })
}

/// Whether the program was started for a phone.
pub fn on() -> bool {
    LIVE.with(|live| live.borrow().is_some())
}

pub fn start() -> Result<String, String> {
    LIVE.with(|live| {
        *live.borrow_mut() = Some(Live {
            stage: Stage::new(true),
            now: 0.0,
            said: Instant::now(),
            rgba: Vec::new(),
        });
    });
    Ok(String::new())
}

/// The names of files as a JSON list.
fn listed(names: Vec<String>) -> String {
    let names: Vec<String> = names.iter().map(|name| crate::quoted(name)).collect();
    format!("[{}]", names.join(","))
}

/// A message: the files still missing before all that was told holds.
pub fn message(line: &str, now: f64) -> Result<String, String> {
    live(|live| {
        live.at(now);
        live.stage.message(line, now).map(listed)
    })
}

/// A file asked for: the files still missing.
pub fn file(name: &str, bytes: &[u8]) -> Result<String, String> {
    live(|live| {
        let now = live.now();
        live.stage.file(name, bytes, now).map(listed)
    })
}

/// The frame at `now` as RGBA; null where there is none to show yet.
pub fn frame(now: f64) -> Result<*const u8, String> {
    live(|live| {
        live.at(now);
        let Some(frame) = live.stage.frame(now)? else {
            return Ok(std::ptr::null());
        };
        let size = frame.width() * frame.height() * 4;
        if live.stage.over() != Over::Whole {
            live.rgba.clear();
            live.rgba.extend_from_slice(frame.as_bytes());
        } else if live.stage.changed() || live.rgba.len() != size {
            let converted;
            let rgb = match frame.mode() {
                Mode::RGB => &*frame,
                _ => {
                    converted = frame.convert(Mode::RGB).map_err(|e| e.to_string())?;
                    &converted
                }
            };
            live.rgba.resize(size, 255);
            let pixels = rgb.as_bytes().chunks_exact(3);
            for (to, from) in live.rgba.chunks_exact_mut(4).zip(pixels) {
                to.copy_from_slice(&[from[0], from[1], from[2], 255]);
            }
        }
        Ok(live.rgba.as_ptr())
    })
}

pub fn size() -> (usize, usize) {
    live(|live| Ok(live.stage.size())).unwrap_or((0, 0))
}

pub fn warnings() -> Vec<String> {
    live(|live| Ok(live.stage.warnings())).unwrap_or_default()
}

pub fn due() -> f64 {
    live(|live| Ok(live.stage.due(live.now()))).unwrap_or(1.0)
}

pub fn changed() -> bool {
    live(|live| Ok(live.stage.changed())).unwrap_or(false)
}

/// What the last frame is to a video under it: 0, there is none; 1, it lies over one; 2, one
/// shows and nothing lies over it.
pub fn over() -> i32 {
    live(|live| Ok(live.stage.over())).map_or(0, |over| match over {
        Over::Whole => 0,
        Over::Video => 1,
        Over::Nothing => 2,
    })
}

pub fn set_fps(fps: f64) {
    let _ = live(|live| {
        live.stage.set_fps(fps);
        Ok(())
    });
}
