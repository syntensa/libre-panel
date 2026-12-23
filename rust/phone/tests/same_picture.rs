//! The heart of it: what a phone draws from the messages alone is what the app's own renderer
//! draws for the same moment, pixel for pixel. Each test plays the panel's loop on one side
//! (the renderer it would draw with, and what it tells) and the phone on the other (the
//! messages' text and the files they name, nothing else).

mod side;

use std::sync::Arc;

use lp_py::Value;
use lp_render::overlays::Toast;
use lp_render::Reading;
use lp_theme::versions;
use side::*;

/// Every theme of the app's own that is no version of another one: the ones a person picks.
fn themes() -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(data().join("themes"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| versions::sized(name).is_none())
        .collect();
    found.sort();
    found
}

fn every_theme_is_the_same_picture(screen: (f64, f64, f64), share: usize) {
    if no_letters() {
        return;
    }
    let (mut changed, mut count) = (0, 0);
    for name in themes().iter().skip(share).step_by(2) {
        let mut pair = Pair::new(name, screen);
        let before = pair.same(0.0, name);
        pair.same(0.04, name);
        // a second later: new readings, each added to its history
        pair.sample(1.0, demo(1.0));
        let after = pair.same(1.0, name);
        count += 1;
        changed += usize::from(before.as_bytes() != after.as_bytes());
    }
    // (it is no still they were held against)
    assert!(
        count > 20 && changed * 10 > count * 9,
        "{changed} of {count}"
    );
}

#[test]
fn every_theme_of_the_apps_is_the_same_picture_on_a_phone_lying() {
    every_theme_is_the_same_picture(LYING, 0);
}

#[test]
fn every_other_theme_of_the_apps_is_the_same_picture_on_a_phone_lying() {
    every_theme_is_the_same_picture(LYING, 1);
}

#[test]
fn every_theme_of_the_apps_is_the_same_picture_on_a_phone_upright() {
    every_theme_is_the_same_picture(UPRIGHT, 0);
}

#[test]
fn every_other_theme_of_the_apps_is_the_same_picture_on_a_phone_upright() {
    every_theme_is_the_same_picture(UPRIGHT, 1);
}

#[test]
fn a_tablet_shows_the_same_picture_too() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("lumen-v2", TABLET);
    for step in 0..4 {
        pair.same(f64::from(step) * 0.04, "a tablet");
    }
}

/// Through every kind of transition there is, from one screen to the next: each frame of it.
#[test]
fn the_transitions_are_the_same_pictures() {
    if no_letters() {
        return;
    }
    let ways = lp_render::transitions::BUILT_IN;
    let two = ["libre-default", "almanac"];
    let mut pair = Pair::new(two[0], LYING);
    pair.same(0.0, "before");
    let mut at = 0.04;
    let mut played = 0;
    for (n, by) in ways.iter().filter(|by| **by != "cut").enumerate() {
        pair.switch(two[(n + 1) % 2], LYING, by, at);
        let seconds = pair.blend.as_ref().map_or(0.0, |blend| blend.kind.duration);
        assert!(seconds > 0.0, "{by}");
        let begins = at;
        let plain = {
            // (what the new theme's own frame is: a transition's is another one)
            let (mut renderer, _) = renderer_of(two[(n + 1) % 2], LYING);
            renderer.render(demo(at), at).unwrap().0
        };
        let mut between = 0;
        for step in 0..6 {
            at = begins + seconds * f64::from(step) / 5.5;
            let frame = pair.same(at, by);
            between += usize::from(frame.as_bytes() != plain.as_bytes());
        }
        at = begins + seconds + 0.1;
        pair.same(at, by);
        at += 0.04;
        assert!(pair.blend.is_none() && between > 2, "{by}: {between}");
        played += 1;
    }
    assert!(played >= 19, "{played}");
}

#[test]
fn a_message_and_the_alarm_s_edge_are_the_same_pictures() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("lumen-v2", LYING);
    let plain = pair.same(0.0, "plain");
    let mut toast = Toast::new("Ein Spiel wurde gestartet: Starfall — 日本");
    toast.icon = Some("game".into());
    toast.kind = "game".into();
    toast.seconds = Some(1.0);
    pair.notice(0.04, toast);
    for step in 1..8 {
        let at = f64::from(step) * 0.04;
        let frame = pair.same(at, "a message");
        assert_ne!(frame.as_bytes(), plain.as_bytes());
    }
    // the volume's look, from what the service sends with it, replaced as it is turned
    for (n, level) in [30, 45, 70].into_iter().enumerate() {
        let mut toast = Toast::new(format!("{level} %"));
        toast.kind = "volume".into();
        toast.rank = 5;
        toast.payload.insert("look".into(), "ring".into());
        toast.payload.insert("volume".into(), Value::int(level));
        pair.notice(0.4 + n as f64 * 0.2, toast);
        for step in 0..4 {
            pair.same(0.4 + n as f64 * 0.2 + f64::from(step) * 0.04, "the volume");
        }
    }
    // a sensor at its critical limit
    let mut hot = demo(2.0);
    hot.readings
        .insert("alarm".into(), Reading::of(Value::int(1)));
    pair.sample(2.0, hot);
    let mut lit = 0;
    for step in 0..5 {
        let at = 2.0 + f64::from(step) * 0.3;
        let frame = pair.same(at, "the alarm");
        assert!(pair.alarm.showing(at));
        // (red at the rim)
        let corner = &frame.as_bytes()[..3];
        lit += usize::from(corner[0] > 100 && corner[0] > corner[1]);
    }
    assert_eq!(lit, 5);
}

#[test]
fn histories_that_grew_by_messages_draw_the_same_graphs() {
    if no_letters() {
        return;
    }
    let mut pair = Pair::new("lumen", LYING);
    let mut own = Vec::new();
    for second in 0..8 {
        let at = f64::from(second);
        if second > 0 {
            // (as the hub keeps them: the newest at the end, the oldest gone)
            let mut next = demo(at);
            let mut history = (*pair.snapshot.history).clone();
            for (key, values) in &mut history {
                let value = next.readings.get(key).and_then(|r| r.value.to_f64());
                values.extend(value);
                if values.len() > 303 {
                    values.remove(0);
                }
            }
            next.history = Arc::new(history);
            pair.sample(at, next);
        }
        pair.line = 0;
        pair.same(at, "a growing graph");
        own.push(pair.line);
        // the fast readings between two rounds: the load
        let mut fresh = pair.snapshot.clone();
        let load = 10.0 + 9.7 * f64::from(second);
        if let Some(reading) = fresh.readings.get_mut("cpu.load") {
            reading.value = Value::Float(load);
        }
        fresh.now = demo(at + 0.4).now;
        pair.fresh(at + 0.4, fresh);
        pair.same(at + 0.4, "a load between");
        pair.same(at + 0.6, "a load between");
    }
    // only what is new goes over the line: the histories once, a number a round after that
    assert!(own[0] > 20_000, "{own:?}");
    assert!(own[2..].iter().all(|bytes| *bytes < 4_000), "{own:?}");
}
