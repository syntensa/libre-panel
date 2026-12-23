//! A phone or tablet as a panel (its browser shows the frames): the model its screen makes.
//! There is no list of phones: a model is made of the screen's size when a phone says it, and
//! is found again by its id (`phone-720x1560-6.2`: the frame's size upright and the screen's
//! inches), by the phone's own program too. None of these is in the catalog (MODELS).

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::models::{Inch, PanelModel};

/// The protocol of these models, and the driver that config.toml names for them.
pub const PROTOCOL: &str = "browser";
const ID: &str = "phone-";
/// A frame has no more pixels than a phone draws easily, and no more than its screen has: a
/// tablet's 1280 x 800 as they are, about a third of what a phone's screen has. Measured with
/// the phone's program in Chromium: at this size a frame of Lumen takes 7 to 9 ms on a 2.1 GHz
/// server core, 20 with that slowed four times and 27 to 30 slowed six times, and 5 to 7 more
/// to be put on the page. With six tenths of the pixels it is 15 and 25: letters and lights
/// cost most of it, whatever their size, so less would be softer and hardly faster.
pub const MOST_PIXELS: f64 = 1_024_000.0;
/// The same for a picture of this computer's screen (the phone as a monitor), which is made
/// here: letters are sharp only where each of its pixels is one of the phone's screen. So many
/// are a tablet's 2000 x 1200 or a phone's 2400 x 1080; a finer screen gets a picture scaled
/// down to this.
pub const MOST_OF_A_MONITOR: f64 = 2_600_000.0;
/// The shorter side of a frame at least, and the longer one at most.
const LEAST: f64 = 240.0;
const LONGEST: f64 = 2400.0;
/// What a side of a page is taken to be at most, in CSS pixels, and at least.
const PAGE: (f64, f64) = (120.0, 4000.0);
/// CSS pixels an inch of a phone's or tablet's screen has, about: how large it is in the hand
/// is not said by its browser.
const PER_INCH: f64 = 150.0;
/// The models made in one run at most: each stays.
const MOST_MODELS: usize = 512;

/// The size of the frames a screen of `width` x `height` CSS pixels with `ratio` of its own
/// pixels each is drawn at: its shape, both sides even, no more than [`MOST_PIXELS`]. None for
/// numbers that are no screen's.
pub fn frame_size(width: f64, height: f64, ratio: f64) -> Option<(i64, i64)> {
    size_of(width, height, ratio, MOST_PIXELS)
}

/// The size of a monitor's picture on such a screen: the screen's own pixels, as far as
/// [`MOST_OF_A_MONITOR`] goes.
pub fn monitor_size(width: f64, height: f64, ratio: f64) -> Option<(i64, i64)> {
    size_of(width, height, ratio, MOST_OF_A_MONITOR)
}

fn size_of(width: f64, height: f64, ratio: f64, most: f64) -> Option<(i64, i64)> {
    let screen = |side: f64| side.is_finite() && (PAGE.0..=PAGE.1).contains(&side);
    if !(screen(width) && screen(height) && ratio.is_finite() && ratio > 0.0) {
        return None;
    }
    let ratio = ratio.clamp(1.0, 5.0);
    let (w, h) = (width * ratio, height * ratio);
    let mut scale = (most / (w * h)).sqrt().min(1.0);
    scale = scale.min(LONGEST / w.max(h)).max(LEAST / w.min(h));
    let even = |side: f64| 2 * lp_py::round(side * scale / 2.0) as i64;
    Some((even(w), even(h)))
}

/// The model of a screen (as [`frame_size`] takes it), and whether it stands upright now.
pub fn model_of(width: f64, height: f64, ratio: f64) -> Option<(&'static PanelModel, bool)> {
    let (w, h) = frame_size(width, height, ratio)?;
    let inch = lp_py::round_digits(width.hypot(height) / PER_INCH, 1);
    let model = found(&format!("{ID}{}x{}-{inch:.1}", w.min(h), w.max(h)))?;
    Some((model, h >= w))
}

type Made = HashMap<String, &'static PanelModel>;

fn all_made() -> MutexGuard<'static, Made> {
    static MADE: OnceLock<Mutex<Made>> = OnceLock::new();
    (MADE.get_or_init(Default::default).lock()).unwrap_or_else(PoisonError::into_inner)
}

/// Whether a phone that was here in this run has frames of `size`, as it lies or stands.
pub fn shows(size: (i64, i64)) -> bool {
    let size = (size.0.min(size.1), size.0.max(size.1));
    let made = all_made();
    let mut sizes = made
        .values()
        .map(|model| (model.native_width, model.native_height));
    sizes.any(|upright| upright == size)
}

/// The model of such an id; None for another id.
pub fn found(id: &str) -> Option<&'static PanelModel> {
    let (size, inch) = id.strip_prefix(ID)?.split_once('-')?;
    let mut made = all_made();
    if let Some(model) = made.get(id) {
        return Some(model);
    }
    let (width, height) = size.split_once('x')?;
    let side = |text: &str| {
        let side: i64 = text.parse().ok()?;
        (side % 2 == 0 && (100..=LONGEST as i64 + 1).contains(&side)).then_some(side)
    };
    let (width, height) = (side(width)?, side(height)?);
    let inch: f64 = inch
        .parse()
        .ok()
        .filter(|inch| (0.5..=60.0).contains(inch))?;
    // (one id a model: no "phone-0720x1560-6.20")
    let same = format!("{ID}{width}x{height}-{inch:.1}") == id && width <= height;
    if !same || made.len() >= MOST_MODELS {
        return None;
    }
    let model: &'static PanelModel = Box::leak(Box::new(PanelModel {
        id: Box::leak(id.to_string().into_boxed_str()),
        vendor: "",
        name: "Phone",
        size_inch: Inch::Float(inch),
        native_width: width,
        native_height: height,
        protocol: PROTOCOL,
        shape: "rect",
        usb_ids: &[],
        serial_numbers: &[],
        driver: "supported",
        notes: "",
        limits: "",
        hidden: [0; 4],
        portrait_clear: None,
        video: false,
        video_range: "limited",
        video_range_seen: false,
    }));
    made.insert(id.to_string(), model);
    Some(model)
}

/// How such a model is called: by its frames, as its size in the hand is only guessed.
pub(crate) fn label(model: &PanelModel) -> String {
    let (width, height) = model.size("landscape");
    let values = [("width", width.into()), ("height", height.into())];
    lp_i18n::t_format("Phone, {width} × {height}", &values).unwrap_or_else(|why| why.msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{find_model, model_for_size, MODELS};

    #[test]
    fn a_monitor_has_the_screen_s_own_pixels_up_to_what_can_be_sent() {
        // (tablets of 1280 x 800 and 1920 x 1200, a phone of 1080 x 2400)
        assert_eq!(monitor_size(1280.0, 800.0, 1.0), Some((1280, 800)));
        assert_eq!(monitor_size(1280.0, 800.0, 1.5), Some((1920, 1200)));
        assert_eq!(monitor_size(360.0, 800.0, 3.0), Some((1080, 2400)));
        assert_eq!(frame_size(1280.0, 800.0, 1.0), Some((1280, 800)));
        // (the theme's frames have fewer: they are drawn, many times a second)
        let (w, h) = frame_size(1280.0, 800.0, 1.5).unwrap();
        assert!((w * h) as f64 <= MOST_PIXELS * 1.01);
        // a finer screen: its shape, no more than can be sent
        let (w, h) = monitor_size(1180.0, 820.0, 2.0).unwrap();
        assert!(
            (w * h) as f64 <= MOST_OF_A_MONITOR * 1.01 && w > 1800,
            "{w} x {h}"
        );
        assert!((w as f64 / h as f64 - 1180.0 / 820.0).abs() < 0.005);
        assert_eq!(monitor_size(f64::NAN, 800.0, 1.0), None);
    }

    #[test]
    fn a_screen_makes_a_model_of_its_shape_that_is_found_by_its_id() {
        // (a phone of 390 x 844 CSS pixels at three times as many of its own, upright)
        let (model, upright) = model_of(390.0, 844.0, 3.0).unwrap();
        let (w, h) = model.size("portrait");
        assert!(upright && w < h);
        assert!((w * h) as f64 <= MOST_PIXELS * 1.01, "{w} x {h}");
        assert!((w as f64 / h as f64 - 390.0 / 844.0).abs() < 0.005);
        assert!(w % 2 == 0 && h % 2 == 0);
        assert!(std::ptr::eq(find_model(model.id).unwrap(), model));
        assert_eq!(model.size("landscape"), (h, w));
        assert!(shows((w, h)) && shows((h, w)) && !shows((w, h + 2)) && !shows((1920, 480)));
        // (turned, it is the same model lying)
        let (lying, upright) = model_of(844.0, 390.0, 3.0).unwrap();
        assert!(std::ptr::eq(lying, model) && !upright);
        // (never more pixels than the screen has)
        assert_eq!(frame_size(1024.0, 600.0, 1.0), Some((1024, 600)));
    }

    #[test]
    fn no_phone_is_in_the_catalog_and_no_other_id_is_a_phone() {
        assert!(MODELS.iter().all(|model| model.protocol != PROTOCOL));
        let (model, _) = model_of(390.0, 844.0, 3.0).unwrap();
        assert!(!MODELS.iter().any(|known| known.id == model.id));
        assert!(model_for_size(model.native_width, model.native_height).is_none());
        for id in [
            "phone-",
            "phone-10x20-6.0",
            "phone-1560x720-6.2",
            "phone-0720x1560-6.2",
            "phone-720x1560",
            "phone-720x1560-6.25",
            "phone-721x1560-6.2",
            "phone-720x1560-x",
            "turing-9.2-usb-phone",
        ] {
            assert!(find_model(id).is_none(), "{id}");
        }
        for (width, height, ratio) in [
            (0.0, 844.0, 3.0),
            (f64::NAN, 844.0, 3.0),
            (390.0, f64::INFINITY, 3.0),
            (390.0, 844.0, 0.0),
            (390.0, 1e9, 1.0),
            (390.0, -844.0, 1.0),
        ] {
            assert!(
                frame_size(width, height, ratio).is_none(),
                "{width} x {height}"
            );
        }
    }
}
