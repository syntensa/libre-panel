//! JONSBO DS916 (devices/jonsbo_ds916.py): a 9.16" screen of 462x1920, "HLVMAX" firmware (USB
//! 33c3:f101) behind a USB serial port that takes whole JPEG pictures. The DS360 (10.36",
//! 720x1600, issue 98 on GitHub) has the same USB ids and protocol ("VMAXC58").
//!
//! - F0 A5 5A 0F asks what it is: 26 ASCII characters, its model (7), the size of its
//!   framebuffer, which stands on end ("0462*1920", the DS360's "0720*1600"), and its serial
//!   number. The size says which of the catalog's models of these USB ids it is (model_of).
//! - A picture is a JPEG of the framebuffer's size, written as it is.
//! - The last picture goes again every half second while nothing changes; the brightness goes
//!   into the pixels.

use lp_pixels::Image;

use crate::base::{dimmed, leave_place, take_place, tf, Counters, DeviceError, Result};
use crate::driver::{Driver, Region};
use crate::keep::Keeper;
use crate::link::Link;
use crate::models::{find_model, PanelModel, MODELS};
use crate::ports::FoundPort;

pub const MODEL_ID: &str = "jonsbo-ds916";
const HELLO: [u8; 4] = [0xF0, 0xA5, 0x5A, 0x0F];
const ANSWER: usize = 26;
pub const MAX_JPEG: usize = 256 * 1024;
pub const QUALITIES: [i64; 5] = [90, 80, 65, 50, 30];
const AGAIN_S: f64 = 0.5;

/// jpeg: `native` as a JPEG small enough for the panel (the lowest quality where none is).
pub fn jpeg(native: &Image) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    for quality in QUALITIES {
        data = lp_decode::save_jpeg(native, quality)?;
        if data.len() <= MAX_JPEG {
            break;
        }
    }
    Ok(data)
}

/// to_native: a frame turned and sized into the framebuffer, which stands on end.
pub fn to_native(frame: &Image, size: (i64, i64)) -> Result<Image> {
    crate::ms9132::to_native(frame, size)
}

/// The identity a panel says: its model, width and height ("VMAXB16" "0462*1920" ...); None
/// where it is not of that shape (IDENTITY's match).
pub fn identity(answer: &str) -> Option<(String, i64, i64)> {
    let chars: Vec<char> = answer.chars().collect();
    // (re's `.` takes no line feed)
    if chars.len() < 7 || chars[..7].contains(&'\n') {
        return None;
    }
    let name: String = chars[..7].iter().collect();
    let rest: String = chars[7..].iter().collect();
    let (width, tail) = rest.split_once('*')?;
    let digits = |text: &str| -> Option<i64> {
        let count = text
            .chars()
            .take_while(|c| lp_py::decimal(*c).is_some())
            .count();
        if !(3..=4).contains(&count) {
            return None;
        }
        text.chars()
            .take(count)
            .try_fold(0i64, |n, c| Some(n * 10 + i64::from(lp_py::decimal(c)?)))
    };
    // (\d{3,4}) before the star is all of the width; after it, the first 3 or 4 digits
    let width_digits = width.chars().count();
    if !(3..=4).contains(&width_digits) || digits(width).is_none() {
        return None;
    }
    let lead: String = tail
        .chars()
        .take_while(|c| lp_py::decimal(*c).is_some())
        .collect();
    let height_text: String = lead.chars().take(4).collect();
    if height_text.chars().count() < 3 {
        return None;
    }
    Some((name, digits(width)?, digits(&height_text)?))
}

/// model_of: the model of a panel that says its framebuffer is `width` x `height`, on the port
/// found as `found` (its model the one config.toml names, else the first its USB ids name):
/// the catalog's model of `found`'s protocol and USB ids whose framebuffer is that size (the
/// DS916's 462x1920, the DS360's 720x1600); `found` where none is.
pub fn model_of(found: &'static PanelModel, width: i64, height: i64) -> &'static PanelModel {
    MODELS
        .iter()
        .filter(|m| m.protocol == found.protocol)
        .filter(|m| m.usb_ids.iter().any(|ids| found.usb_ids.contains(ids)))
        .find(|m| (m.native_width, m.native_height) == (width, height))
        .unwrap_or(found)
}

/// What the keeper guards.
pub struct Port {
    link: Option<Box<dyn Link>>,
    place: String,
    counters: Counters,
    jpeg: Vec<u8>,
}

impl Port {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        let Some(link) = self.link.as_mut() else {
            return Err(DeviceError("panel not open".into()));
        };
        match link.write(data) {
            Ok(()) => {
                self.counters.bytes += data.len() as u64;
                self.jpeg = data.to_vec();
                Ok(())
            }
            Err(e) => {
                self.counters.usb_errors += 1;
                Err(e)
            }
        }
    }

    fn again(port: &mut Port) -> Result<()> {
        if port.link.is_some() && !port.jpeg.is_empty() {
            let last = port.jpeg.clone();
            return port.send(&last);
        }
        Ok(())
    }
}

/// The DS916 (Ds916Display).
pub struct Ds916 {
    pub model: &'static PanelModel,
    port: String,
    pub native: (i64, i64),
    brightness: i64,
    picture: Option<Image>,
    keeper: Keeper<Port>,
    /// what the driver has for the log (Driver::notes)
    notes: Vec<String>,
}

impl Ds916 {
    pub fn new(model: Option<&'static PanelModel>, port: &str) -> Ds916 {
        let model = model
            .or_else(|| find_model(MODEL_ID))
            .expect("the DS916 in the catalog");
        let link = Port {
            link: None,
            place: String::new(),
            counters: Counters::default(),
            jpeg: Vec::new(),
        };
        Ds916 {
            model,
            port: port.to_string(),
            native: (model.native_width, model.native_height),
            brightness: 100,
            picture: None,
            keeper: Keeper::new(AGAIN_S, link, Port::again, "ds916-keep"),
            notes: Vec::new(),
        }
    }

    pub fn open(&mut self) -> Result<()> {
        let Some(found) = crate::ports::find_port(Some(self.model), &self.port)? else {
            return Err(DeviceError(tf(
                "no {panel} found on a serial port",
                &[("panel", "JONSBO DS916")],
            )));
        };
        if !take_place(&found.device) {
            return Err(DeviceError(tf(
                "{port} is in use by another panel of Libre Panel",
                &[("port", &found.device)],
            )));
        }
        let link = crate::serial::SerialPort::open(&found.device, 115_200, false).map_err(|e| {
            leave_place(&found.device);
            DeviceError(tf(
                "cannot open {port}: {error}",
                &[
                    ("port", &found.device),
                    (
                        "error",
                        &crate::serial::SerialPort::cause(&e, &found.device),
                    ),
                ],
            ))
        })?;
        let place = found.device.clone();
        self.open_on(Box::new(link), &found, place)
    }

    /// open on `link`, the port of `found`, taken as `place` ("" for none).
    pub fn open_on(
        &mut self,
        mut link: Box<dyn Link>,
        found: &FoundPort,
        place: String,
    ) -> Result<()> {
        let mut said = None;
        let mut asked = || -> Result<()> {
            for _ in 0..2 {
                link.drain_input();
                link.write(&HELLO)?;
                let answer = link.read(ANSWER)?;
                // (decode("ascii", "replace"): a byte past ASCII is U+FFFD)
                let text: String = answer
                    .iter()
                    .map(|b| {
                        if b.is_ascii() {
                            char::from(*b)
                        } else {
                            '\u{FFFD}'
                        }
                    })
                    .collect();
                let text = text.trim_matches(['\0', '\r', '\n', ' ']);
                if let Some(identity) = identity(text) {
                    said = Some(identity);
                    break;
                }
            }
            Ok(())
        };
        let asked = asked();
        let failed = match (asked, said) {
            (Err(e), _) => Some(e),
            (Ok(()), None) => Some(DeviceError(tf(
                "the panel on {port} does not say what it is",
                &[("port", &found.device)],
            ))),
            (Ok(()), Some((name, width, height))) => {
                link.drain_input();
                // (the model of the size it says, whatever model config.toml names of these
                // USB ids: a DS360 set up as the DS916 before the catalog had it; a size the
                // catalog has not: the model found, its frames at the size it says)
                self.model = model_of(found.model, width, height);
                if !std::ptr::eq(self.model, found.model) {
                    self.notes.push(format!(
                        "the panel on {} calls itself {name:?}, {width}x{height}: driven as the \
                         {}, not the {}",
                        found.device,
                        self.model.label(),
                        found.model.label()
                    ));
                }
                self.native = if width != 0 && height != 0 {
                    (width, height)
                } else {
                    (self.model.native_width, self.model.native_height)
                };
                None
            }
        };
        if let Some(e) = failed {
            link.close();
            if !place.is_empty() {
                leave_place(&place);
            }
            return Err(e);
        }
        self.keeper.with(|kept| {
            kept.inner.link = Some(link);
            kept.inner.place = place;
            kept.inner.jpeg.clear();
        });
        self.keeper.start();
        Ok(())
    }

    fn is_open(&self) -> bool {
        self.keeper.with(|kept| kept.inner.link.is_some())
    }
}

impl Driver for Ds916 {
    fn model(&self) -> Option<&'static PanelModel> {
        Some(self.model)
    }

    fn describe(&self) -> String {
        self.model.label()
    }

    fn show(&mut self, frame: &Image, _region: Option<Region>) -> Result<()> {
        if !self.is_open() {
            return Err(DeviceError("panel not open".into()));
        }
        let native = to_native(frame, self.native)?;
        let data = jpeg(&dimmed(&native, self.brightness)?)?;
        let mut checked = false;
        let shown = self.keeper.with(|kept| {
            kept.check()?;
            checked = true;
            kept.inner.send(&data)?;
            kept.sent();
            Ok(())
        });
        if checked {
            self.picture = Some(native);
        }
        shown
    }

    fn set_brightness(&mut self, percent: i64) -> Result<()> {
        self.brightness = percent.clamp(0, 100);
        if self.is_open() {
            if let Some(picture) = &self.picture {
                let data = jpeg(&dimmed(picture, self.brightness)?)?;
                self.keeper.with(|kept| {
                    kept.inner.send(&data)?;
                    kept.sent();
                    Ok::<(), DeviceError>(())
                })?;
            }
        }
        Ok(())
    }

    fn brightness_in_picture(&self) -> bool {
        true
    }

    fn notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    fn counters(&self) -> Counters {
        self.keeper.with(|kept| kept.inner.counters)
    }

    fn close(&mut self) {
        self.keeper.stop();
        self.keeper.with(|kept| {
            if let Some(mut link) = kept.inner.link.take() {
                link.close();
            }
            if !kept.inner.place.is_empty() {
                leave_place(&std::mem::take(&mut kept.inner.place));
            }
            kept.inner.jpeg.clear();
        });
        self.picture = None;
    }
}

impl Drop for Ds916 {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use lp_pixels::Mode;

    use super::*;
    use crate::models::set_or_said;

    /// A port the test makes up: what the panel answers to F0 A5 5A 0F, read as the driver asks
    /// for it, and each write that went out, in order.
    #[derive(Clone, Default)]
    struct Port {
        said: Arc<Mutex<Vec<u8>>>,
        written: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Link for Port {
        fn write(&mut self, data: &[u8]) -> Result<()> {
            self.written.lock().unwrap().push(data.to_vec());
            Ok(())
        }
        fn read(&mut self, size: usize) -> Result<Vec<u8>> {
            let mut said = self.said.lock().unwrap();
            let n = size.min(said.len());
            Ok(said.drain(..n).collect())
        }
        fn drain_input(&mut self) {}
        fn close(&mut self) {}
    }

    /// The width and height of a JPEG, as its frame header says them.
    fn jpeg_size(data: &[u8]) -> (i64, i64) {
        let at = (data.windows(2))
            .position(|w| w[0] == 0xFF && matches!(w[1], 0xC0 | 0xC2))
            .expect("a frame header");
        let n = |i: usize| i64::from(u16::from_be_bytes([data[at + i], data[at + i + 1]]));
        (n(7), n(5))
    }

    /// A panel that answers `said` (26 characters: its model, its framebuffer's size, its
    /// serial number), opened with `named` as config.toml names it (None: auto, the first
    /// model of its USB ids, the DS916): the model it is driven as, and the size a frame of
    /// `frame`'s goes to it at, turned and sized for it; as the JPEG that went says it too,
    /// where JPEGs can be made here (libjpeg: LP_LIBJPEG names it).
    fn opened(named: Option<&str>, said: &str, frame: (usize, usize)) -> (&'static str, Size) {
        assert_eq!(said.len(), ANSWER);
        let named = named.map(|id| find_model(id).expect("in the catalog"));
        let found = FoundPort {
            device: "COM5".into(),
            model: named.or_else(|| find_model(MODEL_ID)).expect("in the catalog"),
            serial_number: None,
            candidates: Vec::new(),
        };
        let port = Port::default();
        port.said.lock().unwrap().extend_from_slice(said.as_bytes());
        let mut panel = Ds916::new(named, "");
        let link = Box::new(port.clone());
        panel.open_on(link, &found, String::new()).unwrap();
        // (the same question as ever, and nothing else before a picture)
        assert_eq!(port.written.lock().unwrap().as_slice(), [HELLO.to_vec()]);
        let picture = Image::new(Mode::RGB, frame.0, frame.1, &[30, 140, 220]);
        let native = to_native(&picture, panel.native).unwrap();
        let size = (native.width() as i64, native.height() as i64);
        assert_eq!(size, panel.native);
        if lp_decode::save_jpeg(&native, 90).is_ok() {
            panel.show(&picture, None).unwrap();
            let sent = port.written.lock().unwrap()[1].clone();
            assert_eq!(jpeg_size(&sent), size);
        }
        assert_eq!(panel.model().map(|m| m.id), Some(panel.model.id));
        // (said once, where the panel's answer names another model than the one found)
        let noted = match std::ptr::eq(panel.model, found.model) {
            true => vec![],
            false => vec![format!(
                "the panel on COM5 calls itself {:?}, {}x{}: driven as the {}, not the {}",
                &said[..7],
                size.0,
                size.1,
                panel.model.label(),
                found.model.label()
            )],
        };
        assert_eq!(panel.notes(), noted);
        assert!(panel.notes().is_empty());
        (panel.model.id, size)
    }

    type Size = (i64, i64);

    /// What a DS360 says, as its owner's panel said it (issue #98), and a DS916.
    const DS360: &str = "VMAXC580720*1600S012345678";
    const DS916: &str = "VMAXB160462*1920S012345678";

    #[test]
    fn a_ds360_is_told_from_the_ds916_by_the_size_it_says_and_drawn_at_its_own() {
        // (auto: the first model of the USB ids both have is the DS916)
        assert_eq!(opened(None, DS360, (1600, 720)), ("jonsbo-ds360", (720, 1600)));
        assert_eq!(opened(None, DS916, (1920, 462)), ("jonsbo-ds916", (462, 1920)));
        // its frames: its own landscape size, turned onto its framebuffer as they are
        let ds360 = find_model("jonsbo-ds360").unwrap();
        assert_eq!(ds360.size("landscape"), (1600, 720));
        assert_eq!(ds360.label(), "DS360 10.36\"");
        assert_eq!(model_of(find_model(MODEL_ID).unwrap(), 720, 1600).id, ds360.id);
    }

    #[test]
    fn the_panel_s_answer_settles_its_model_over_the_one_config_toml_names() {
        // (a DS360 set up as the DS916 before the catalog had it, and the other way round)
        let as_ds916 = opened(Some("jonsbo-ds916"), DS360, (1600, 720));
        assert_eq!(as_ds916, ("jonsbo-ds360", (720, 1600)));
        let as_ds360 = opened(Some("jonsbo-ds360"), DS916, (1920, 462));
        assert_eq!(as_ds360, ("jonsbo-ds916", (462, 1920)));
        // the app takes it so over config.toml's model (its canvas, what its loop tells)
        let said = |named: &str, there: &str| set_or_said(named, find_model(there)).map(|m| m.id);
        assert_eq!(said("jonsbo-ds916", "jonsbo-ds360"), Some("jonsbo-ds360"));
        assert_eq!(said("jonsbo-ds360", "jonsbo-ds916"), Some("jonsbo-ds916"));
        assert_eq!(said("auto", "jonsbo-ds360"), Some("jonsbo-ds360"));
        assert_eq!(said("jonsbo-ds916", ""), Some("jonsbo-ds916"));
        assert_eq!(said("auto", ""), None);
        // (as before for the others: the model named stays, of another protocol too)
        assert_eq!(said("turing-3.5", "usbpcmonitor-5"), Some("turing-3.5"));
        assert_eq!(said("hongtai-480x960", "majesty-9.16"), Some("hongtai-480x960"));
        assert_eq!(said("turing-3.5", "jonsbo-ds360"), Some("turing-3.5"));
    }

    #[test]
    fn a_size_no_model_has_keeps_the_model_found_and_its_pictures_go_at_that_size() {
        let unknown = "VMAXC990480*0800S012345678";
        for named in [None, Some("jonsbo-ds916"), Some("jonsbo-ds360")] {
            let found = named.unwrap_or(MODEL_ID);
            assert_eq!(opened(named, unknown, (800, 480)), (found, (480, 800)));
        }
        // (a model's size the other way round is not its)
        let across = "VMAXC581600*0720S012345678";
        assert_eq!(opened(None, across, (1600, 720)), (MODEL_ID, (1600, 720)));
    }
}
