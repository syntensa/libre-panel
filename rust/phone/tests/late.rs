//! Files that come late: a look waits for what it cannot do without, and what turns up as
//! missing while its frames are drawn is asked for then.

mod side;

use lp_phone::Stage;
use lp_pixels::{Image, Mode};
use lp_render::{Options, Renderer};
use side::*;

/// A theme of someone's own, in a folder that goes with the test: a slideshow of three
/// pictures, each on show for two seconds.
struct Slides(std::path::PathBuf);

impl Slides {
    fn new() -> Slides {
        let folder = std::env::temp_dir().join(format!("lp-slides-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, colour) in [
            ("a", [200, 30, 30]),
            ("b", [30, 200, 30]),
            ("c", [30, 30, 200]),
        ] {
            let picture = Image::new(Mode::RGB, 64, 48, &colour);
            let png = lp_devices::png::encode(&picture).unwrap();
            std::fs::write(folder.join(format!("{name}.png")), png).unwrap();
        }
        let theme = r##"{"format": "libre-panel-theme/1", "name": "Slides",
            "display": {"model": "custom", "orientation": "landscape", "width": 640, "height": 480},
            "palette": {"bg": "#101820"}, "background": {"color": "@bg", "image": null},
            "widgets": [{"type": "image", "id": "pictures", "x": 40, "y": 40, "w": 560, "h": 400,
                         "src": "a.png", "slides": "b.png\nc.png", "seconds": 2}]}"##;
        std::fs::write(folder.join("theme.json"), theme).unwrap();
        Slides(folder)
    }

    fn renderer(&self) -> Renderer {
        let theme = lp_theme::load_theme(&self.0, &env()).unwrap();
        let options = Options {
            preview: false,
            animate: true,
            dither: false,
        };
        let mut renderer = Renderer::new(theme, &env(), options).unwrap();
        renderer.fps = 25.0;
        renderer
    }
}

impl Drop for Slides {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The computer's side with a renderer of its own, told and not sent.
fn told_of(renderer: Renderer, size: (i64, i64)) -> Pair {
    let mut pair = Pair::new("pico", LYING);
    pair.reads = renderer.drawn_of();
    pair.renderer = renderer;
    pair.size = size;
    pair.told.clear();
    pair.tell_look(0.0);
    pair.sample(0.0, demo(0.0));
    pair
}

fn lines_of(pair: &mut Pair) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(line) = pair.teller.next(&pair.told) {
        lines.push(line);
    }
    lines
}

#[test]
fn a_look_shows_once_its_files_are_here_and_the_picture_before_it_until_then() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("almanac", LYING);
    let mut phone = Stage::new(false);
    let mut missing = Vec::new();
    for line in lines_of(&mut pair) {
        missing = phone.message(&line, 0.0).unwrap();
    }
    assert!(!missing.is_empty(), "its fonts");
    assert!(phone.frame(0.0).unwrap().is_none(), "nothing to show yet");
    assert!(
        phone.due(0.0) >= 3600.0,
        "nothing to draw until something comes"
    );
    // (a file nobody asked for changes nothing)
    assert_eq!(phone.file(&"0".repeat(64), b"x", 0.0).unwrap(), missing);
    let mut had: Vec<String> = Vec::new();
    while let Some(name) = missing.first().cloned() {
        had.push(name.clone());
        assert!(phone.frame(0.5).unwrap().is_none());
        let bytes = pair.files[&name].bytes().unwrap();
        missing = phone.file(&name, &bytes, 0.5).unwrap();
    }
    let shown = phone.frame(0.5).unwrap().expect("the theme");

    // another theme: the first one goes on until all of the second is here
    let (renderer, size) = renderer_of("arena", LYING);
    pair.reads = renderer.drawn_of();
    pair.renderer = renderer;
    pair.size = size;
    pair.tell_look(2.0);
    pair.sample(2.0, demo(2.0));
    for line in lines_of(&mut pair) {
        missing = phone.message(&line, 2.0).unwrap();
    }
    assert!(!missing.is_empty(), "the fans' pictures");
    assert!(
        missing.iter().all(|name| !had.contains(name)),
        "{missing:?}"
    );
    let before = phone.frame(2.0).unwrap().expect("the first theme");
    assert_eq!(before.size(), shown.size());
    while let Some(name) = missing.first().cloned() {
        let bytes = pair.files[&name].bytes().unwrap();
        missing = phone.file(&name, &bytes, 2.0).unwrap();
    }
    let after = phone.frame(2.0).unwrap().expect("the second theme");
    assert!(*after == *pair.theirs(2.0) && *after != *before);
}

#[test]
fn a_slideshow_s_next_picture_is_asked_for_when_its_turn_comes() {
    if no_letters() {
        return; // (the demo's pictures have some)
    }
    let slides = Slides::new();
    let mut pair = told_of(slides.renderer(), (640, 480));
    let mut phone = Stage::new(false);
    let mut asked: Vec<String> = Vec::new();
    for line in lines_of(&mut pair) {
        let mut missing = phone.message(&line, 0.0).unwrap();
        while let Some(name) = missing.first().cloned() {
            let bytes = pair.files[&name].bytes().unwrap();
            asked.push(name.clone());
            missing = phone.file(&name, &bytes, 0.0).unwrap();
        }
    }
    let known = asked.len();
    let (mut seen, mut waited) = (Vec::new(), 0);
    for half in 0..14 {
        let now = half as f64 * 0.5;
        let mut ours = phone.frame(now).unwrap().expect("a frame");
        if let [name] = phone.missing().as_slice() {
            // (nothing is said of a picture that is on its way)
            assert_eq!(phone.warnings(), Vec::<String>::new());
            let bytes = pair.files[name].bytes().unwrap();
            asked.push(name.clone());
            assert_eq!(phone.file(name, &bytes, now).unwrap(), Vec::<String>::new());
            ours = phone.frame(now).unwrap().expect("a frame");
            waited += 1;
        }
        assert!(*ours == *pair.theirs(now), "at {now}");
        let colour = ours.pixel(320, 240).to_vec();
        if !seen.contains(&colour) {
            seen.push(colour);
        }
    }
    assert_eq!(seen.len(), 3, "all three were on show: {seen:?}");
    assert!(
        (1..=2).contains(&waited),
        "{waited} of them came when their turn came"
    );
    // each picture came once
    assert_eq!(asked.len(), known + waited);
    assert_eq!(phone.warnings(), pair.renderer.warnings());
}

#[test]
fn a_page_that_lost_its_line_goes_on_without_the_transition_again() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("almanac", LYING);
    pair.same(0.0, "the first theme");
    pair.switch("libre-default", LYING, "zoom", 1.0);
    pair.same(1.0, "the transition");
    pair.same(4.0, "the second theme");
    // another visit of the same page: it is told everything from the start
    pair.teller = lp_phone::Teller::new(&pair.told);
    let lines = pair.send(4.04);
    assert!(
        lines.iter().any(|line| line.contains(r#""name":"zoom""#)),
        "as it was told"
    );
    pair.phone.frame(4.04).unwrap();
    let ours = pair.phone.frame(4.3).unwrap().unwrap();
    let theirs = pair.theirs(4.3);
    // (the clock's corner, where nothing glides: a zoom would move it)
    let corner = |image: &Image| -> Vec<Vec<u8>> {
        let row = |y| {
            (0..320)
                .flat_map(move |x| image.pixel(x, y).to_vec())
                .collect()
        };
        (0..90).map(row).collect()
    };
    assert!(corner(&ours) == corner(&theirs));
}

#[test]
fn a_look_that_cannot_be_drawn_leaves_the_one_before_it_and_is_said() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("almanac", LYING);
    let shown = pair.same(0.0, "the first theme");
    assert_eq!(pair.phone.warnings(), Vec::<String>::new());
    // (a widget of a kind this program does not know: another version's, say)
    pair.switch("libre-default", LYING, "cut", 1.0);
    let mut lines = lines_of(&mut pair);
    let look = lines
        .iter_mut()
        .find(|line| line.starts_with(r#"{"t":"look""#))
        .unwrap();
    assert!(look.contains(r#""size":[1488,688]"#), "{}", &look[..200]);
    *look = look.replacen(r#""size":[1488,688]"#, r#""size":null"#, 1);
    for line in &lines {
        // (no error of the talk: the page would begin anew, and again, and again)
        let mut missing = pair.phone.message(line, 1.0).unwrap();
        while let Some(name) = missing.first().cloned() {
            let bytes = pair.files[&name].bytes().unwrap();
            missing = pair.phone.file(&name, &bytes, 1.0).unwrap();
        }
    }
    let after = pair
        .phone
        .frame(1.0)
        .unwrap()
        .expect("the first theme still");
    assert_eq!(after.size(), shown.size());
    let warnings = pair.phone.warnings();
    assert!(
        warnings[0].starts_with("the theme cannot be drawn: "),
        "{warnings:?}"
    );
    // what is no message at all is an error
    assert!(pair.phone.message("{", 1.0).is_err());
    assert!(pair
        .phone
        .message(r#"{"t":"look","v":2,"n":9}"#, 1.0)
        .is_err());
}
