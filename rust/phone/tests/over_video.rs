//! While the computer sends a video (it is a monitor, or the Player plays), the phone draws
//! what lies over it and nothing else: a message in any style, the alarm's edge, the dark of a
//! panel that is not set to all its light. Laid over a picture of the video it is what the
//! loop would have drawn on that picture.

mod side;

use std::rc::Rc;

use lp_phone::stage::Over;
use lp_pixels::{Image, Mode};
use lp_py::Value;
use lp_render::dress;
use lp_render::overlays::Toast;
use lp_render::Reading;
use side::*;

/// A picture of a video: every colour somewhere in it.
fn video(size: (i64, i64)) -> Rc<Image> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let pixels = (0..h).flat_map(|y| {
        (0..w).flat_map(move |x| {
            [
                (x * 255 / w) as u8,
                (y * 255 / h) as u8,
                ((x + y) % 256) as u8,
            ]
        })
    });
    Rc::new(Image::from_bytes(Mode::RGB, w, h, pixels.collect()).unwrap())
}

/// `over` (RGBA) laid over `under`, as a browser lays a canvas over a video.
fn laid(over: &Image, under: &Image) -> Vec<u8> {
    let pixels = over
        .as_bytes()
        .chunks_exact(4)
        .zip(under.as_bytes().chunks_exact(3));
    let mut out = Vec::new();
    for (over, under) in pixels {
        let alpha = f64::from(over[3]) / 255.0;
        for c in 0..3 {
            out.push(
                (f64::from(over[c]) * alpha + f64::from(under[c]) * (1.0 - alpha)).round() as u8,
            );
        }
    }
    out
}

/// How what the phone draws, laid over a video, stands to what the loop would show there.
struct Held {
    /// how far apart they are at most: at all, and where nothing lies over it
    most: u8,
    plain: u8,
    /// how many pixels lie over it, and how many of them more than 3 levels off
    covered: usize,
    off: usize,
}

fn held(pair: &mut Pair, at: f64, under: &Rc<Image>, light: i64) -> Held {
    pair.send(at);
    let over = pair.phone.frame(at).unwrap().expect("something over it");
    assert_eq!((pair.phone.over(), over.mode()), (Over::Video, Mode::RGBA));
    assert_eq!(over.size(), under.size());
    pair.toasts.advance(at, false);
    let alarm = pair.snapshot.readings.get("alarm");
    pair.alarm
        .follow(alarm.is_some_and(|a| a.value.to_f64() == Some(1.0)), at);
    let (toasts, alarm) = (Some(&mut pair.toasts), &mut pair.alarm);
    let ground = Rc::clone(under);
    let theirs = dress::dressed(ground, &pair.renderer, at, &mut None, toasts, alarm, false).frame;
    let theirs = lp_devices::base::dimmed(&theirs, light).unwrap();
    let ours = laid(&over, under);
    let mut held = Held {
        most: 0,
        plain: 0,
        covered: 0,
        off: 0,
    };
    let pixels = ours.chunks_exact(3).zip(theirs.as_bytes().chunks_exact(3));
    // (the first pixel is the page's mark)
    assert_eq!(over.as_bytes()[..4], [0; 4]);
    for ((ours, theirs), over) in pixels.zip(over.as_bytes().chunks_exact(4)).skip(1) {
        let apart = (0..3).map(|c| ours[c].abs_diff(theirs[c])).max().unwrap();
        held.most = held.most.max(apart);
        if over[3] == 0 {
            held.plain = held.plain.max(apart);
        }
        held.covered += usize::from(over[3] > 0);
        held.off += usize::from(apart > 3);
    }
    held
}

/// Nothing lies over the video at `at`: a frame that is clear all over.
fn clear(pair: &mut Pair, at: f64) {
    let over = pair.phone.frame(at).unwrap().expect("a clear one");
    assert_eq!(
        (pair.phone.over(), over.mode()),
        (Over::Nothing, Mode::RGBA)
    );
    assert!(over.as_bytes().iter().all(|byte| *byte == 0));
}

#[test]
fn a_message_the_alarm_and_the_dark_lie_over_a_video() {
    if no_letters() {
        return;
    }
    for style in ["card", "band"] {
        let mut pair = Pair::new("almanac", LYING);
        pair.renderer
            .theme
            .toast
            .insert("style".into(), style.into());
        pair.toasts.set_renderer(&pair.renderer);
        pair.tell_look(0.0);
        pair.sample(0.0, demo(0.0));
        let plain = pair.same(0.0, "the theme");
        assert_eq!(pair.phone.over(), Over::Whole);
        let under = video(pair.size);
        let all = (pair.size.0 * pair.size.1) as usize;

        pair.told.set_video(true);
        assert_eq!(pair.send(1.0).len(), 1, "one word of it");
        clear(&mut pair, 1.0);
        assert!(pair.phone.changed());
        // (nothing moves over it: nothing to draw until something is told)
        assert!(pair.phone.due(1.0) >= 3600.0);

        let mut toast = Toast::new("Update ready");
        toast.icon = Some("download".into());
        toast.seconds = Some(1.0);
        pair.notice(2.0, toast);
        let mut most = 0;
        for step in 0..12 {
            let at = 2.04 + f64::from(step) * 0.08;
            let held = held(&mut pair, at, &under, 100);
            assert!(
                held.plain <= 2,
                "{style} at {at}: {} levels apart",
                held.plain
            );
            // (the band's rim adds its light to the frame; over a video it is a veil of it)
            match style {
                "card" => assert!(held.most <= 3, "at {at}: {} levels apart", held.most),
                _ => assert!(held.off * 15 < all, "at {at}: {} of {all}", held.off),
            }
            most = most.max(held.covered);
            assert_eq!(pair.phone.due(at), 0.0);
        }
        assert!(most > 5_000 && most < all / 2, "{style}: {most} of {all}");
        // it is gone, and the canvas empty again
        clear(&mut pair, 4.5);
        assert!(pair.phone.changed());
        clear(&mut pair, 4.6);
        assert!(!pair.phone.changed());

        // a sensor at its limit, on a panel set darker
        let mut hot = demo(5.0);
        hot.readings
            .insert("alarm".into(), Reading::of(Value::int(1)));
        pair.sample(5.0, hot);
        pair.told.set_light(40);
        for step in 0..4 {
            let at = 5.0 + f64::from(step) * 0.3;
            let held = held(&mut pair, at, &under, 40);
            assert!(
                held.most <= 3,
                "{style}: the alarm at {at}: {} levels apart",
                held.most
            );
            assert_eq!(held.covered, all - 1, "the dark is everywhere");
        }

        // it ends: the theme as it is by then, without a transition
        pair.told.set_light(100);
        pair.alarm = lp_render::alarm::AlarmEdge::new();
        pair.sample(20.0, demo(20.0));
        pair.told.set_video(false);
        pair.phone.frame(19.9).unwrap();
        let back = pair.same(20.0, "the theme again");
        assert_eq!(pair.phone.over(), Over::Whole);
        assert_ne!(back.as_bytes(), plain.as_bytes());
    }
}

#[test]
fn a_phone_that_comes_while_a_video_plays_shows_nothing_of_the_theme_before_it_ends() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("almanac", LYING);
    pair.told.set_video(true);
    let lines = pair.send(0.0);
    assert!(
        lines[0].starts_with(r#"{"t":"video""#),
        "{}",
        &lines[0][..40]
    );
    assert!(lines.len() > 2, "the theme all the same");
    clear(&mut pair, 0.0);
    // a theme that follows it meanwhile comes without its transition
    pair.switch("libre-default", LYING, "wipe", 1.0);
    pair.send(1.0);
    pair.blend = None;
    pair.theirs(1.0);
    pair.told.set_video(false);
    pair.same(1.1, "the theme after it");
}
