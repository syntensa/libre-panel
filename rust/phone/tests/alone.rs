//! The phone's program where it is alone, as in a browser: the computer's language, its time
//! zones and its fonts for letters the theme's have not come with the messages. One test in a
//! process of its own: it sets all of these, for the computer's side first and then, as on a
//! phone, to nothing.

mod side;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use lp_phone::Stage;
use lp_pixels::Image;
use lp_py::zones::{self, Zone};
use lp_render::overlays::Toast;
use lp_text::fallback::{self, Fallbacks};
use side::*;

const TITLE: &str = "Καλημέρα κόσμε";

#[test]
fn a_phone_speaks_the_computer_s_language_knows_its_zones_and_borrows_its_letters() {
    if no_letters() {
        return;
    }
    // the computer's side: German, a zone with an odd offset, a font for Greek
    std::env::set_var("TZ", "Asia/Kathmandu");
    let german = lp_i18n::Language::load(&data().join("locale"), "de").unwrap();
    lp_i18n::set_language(german);
    let greek = data().join("fonts/LiberationSans-Regular.ttf");
    let greek = greek.canonicalize().unwrap().to_string_lossy().into_owned();
    let chain = |fonts: Vec<fallback::Entry>| {
        let scripts = HashMap::new();
        let language = Box::new(|| lp_i18n::language().code().to_string());
        Some(Arc::new(Fallbacks::new(
            fonts,
            None,
            Some(language),
            scripts,
        )))
    };
    fallback::set_fallbacks(chain(vec![(greek, None, 0)]));
    // (a theme with clocks of other cities)
    let mut pair = Pair::new("terra", LYING);
    let mut lines = pair.send(0.0);
    let first = pair.theirs(0.0);
    let mut toast = Toast::new(TITLE);
    toast.seconds = Some(5.0);
    pair.notice(1.0, toast);
    lines.extend(pair.send(1.0));
    let _ = pair.theirs(1.0);
    let second = pair.theirs(1.4);
    let third = pair.theirs(2.5);

    // a phone: English, no zone, no fonts but what it is told
    lp_i18n::set_language(lp_i18n::Language::load(&data().join("locale"), "en").unwrap());
    zones::tell_local(0);
    fallback::set_fallbacks(chain(Vec::new()));
    let mut phone = Stage::new(true);
    let mut asked = Vec::new();
    let mut fetch = |phone: &mut Stage, now: f64| {
        let mut rounds = 0;
        while let Some(name) = phone.missing().first().cloned() {
            let bytes = pair.files.get(&name).and_then(|place| place.bytes());
            phone
                .file(&name, &bytes.expect("a file that was named"), now)
                .unwrap();
            asked.push(name);
            rounds += 1;
            assert!(rounds < 200, "it asks on and on");
        }
    };
    let last = lines.pop().unwrap();
    for line in &lines {
        phone.message(line, 0.0).unwrap();
        fetch(&mut phone, 0.0);
    }
    let same = |ours: Rc<Image>, theirs: &Image, what: &str| {
        if *ours != *theirs {
            keep(&ours, theirs, "alone");
            panic!("{what}: another picture");
        }
    };
    same(
        phone.frame(0.0).unwrap().unwrap(),
        &first,
        "the theme in German",
    );
    assert_eq!(lp_i18n::language().code(), "de");
    let zone = zones::local().unwrap_or_else(|| panic!("no zone"));
    let moment = demo(0.0).now;
    let east = zones::utcoffset(zone, &moment, false).unwrap();
    let utc = zones::utcoffset(&Zone::utc(), &moment, false).unwrap();
    assert_ne!(east, utc, "Kathmandu's time");

    // a message in letters the theme's fonts have not: they are asked for once they are missed,
    // and the message is there with other letters until then
    phone.message(&last, 1.0).unwrap();
    assert_eq!(phone.missing(), Vec::<String>::new());
    let _ = phone.frame(1.0).unwrap();
    let without = phone.frame(1.4).unwrap().unwrap();
    assert_eq!(phone.missing().len(), 1, "the list of the fonts");
    fetch(&mut phone, 1.4);
    let _ = phone.frame(1.4).unwrap();
    assert_eq!(phone.missing().len(), 1, "one font of it");
    fetch(&mut phone, 1.4);
    let with = phone.frame(1.4).unwrap().unwrap();
    assert!(*without != *with);
    same(with, &second, "the message");
    same(
        phone.frame(2.5).unwrap().unwrap(),
        &third,
        "the message a while later",
    );
    assert_eq!(phone.missing(), Vec::<String>::new());
    // (what cannot be drawn on this computer either: a JPEG without libjpeg)
    assert_eq!(phone.warnings(), pair.renderer.warnings());
    // (each file once, and no other font than the one)
    let mut once = asked.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), asked.len());
}
