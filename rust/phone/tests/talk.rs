//! A whole talk between the app and a phone, kept as files (tests/data/phone_talk): what the
//! phone's page and its program are tried with where there is no app (tests/test_phone_program.py
//! plays it to the program in a browser). It is written by this test from the demo with
//! `LP_PHONE_TALK=record`, and held here to be understood still, and drawn as it was.

mod side;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lp_devices::phone::model_of;
use lp_phone::Stage;
use lp_py::{Dict, Value};
use lp_render::overlays::Toast;
use side::*;

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/phone_talk")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(folder().join(name)).unwrap()
}

/// The moments kept as pictures too: a message, the middle of the transition, the end.
const PICTURES: [f64; 3] = [2.7, 4.4, 5.0];

/// The frames are to the bit where the letters are drawn by the FreeType the phone's program
/// has in it, laid out as it lays them out (a Linux PC with HarfBuzz sets some pairs of
/// letters closer).
fn letters_as_a_phone_s() -> bool {
    lp_text::freetype_version().is_ok_and(|v| v == (2, 14, 3)) && !lp_text::have_raqm()
}

/// Where a file lies in the repository, if it does.
fn in_the_repository(path: &Path) -> Option<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (root, path) = (root.canonicalize().ok()?, path.canonicalize().ok()?);
    Some(path.strip_prefix(root).ok()?.to_str()?.replace('\\', "/"))
}

fn dict(items: Vec<(&str, Value)>) -> Value {
    let items = items.into_iter();
    Value::Dict(items.map(|(k, v)| (k.to_string(), v)).collect::<Dict>())
}

/// The talk: a theme, its readings by the second, a message, darker, another theme.
fn record() {
    assert!(letters_as_a_phone_s(), "LP_LIBFREETYPE, LP_LIBHARFBUZZ");
    let mut pair = Pair::new("libre-default", LYING);
    let (mut lines, mut steps) = (Vec::new(), Vec::new());
    let _ = std::fs::remove_dir_all(folder());
    for inside in ["files", "frames"] {
        std::fs::create_dir_all(folder().join(inside)).unwrap();
    }
    let mut say = |pair: &mut Pair, at: f64, frames: &[f64]| {
        let told = pair.send(at);
        let mut kept = Vec::new();
        for now in frames {
            pair.same(*now, "the talk");
            let shown = pair.shown();
            let mut frame = vec![
                ("now", (*now).into()),
                ("sha256", lp_phone::files::name_of(shown.as_bytes()).into()),
            ];
            if PICTURES.contains(now) {
                let name = format!("frames/{now}.png");
                std::fs::write(
                    folder().join(&name),
                    lp_devices::png::encode(&shown).unwrap(),
                )
                .unwrap();
                frame.push(("picture", format!("tests/data/phone_talk/{name}").into()));
            }
            kept.push(dict(frame));
        }
        steps.push(dict(vec![
            ("now", at.into()),
            ("lines", Value::int(told.len() as i64)),
            ("frames", Value::List(kept)),
        ]));
        lines.extend(told);
    };
    say(&mut pair, 0.0, &[0.0, 0.04, 0.5]);
    for second in [1.0, 2.0] {
        pair.sample(second, demo(second));
        say(&mut pair, second, &[second, second + 0.4]);
    }
    let mut toast = Toast::new("Update ready");
    toast.icon = Some("download".into());
    toast.kind = "update".into();
    toast.seconds = Some(0.6);
    pair.notice(2.5, toast);
    say(&mut pair, 2.5, &[2.5, 2.7, 2.9]);
    pair.switch("almanac", LYING, "wipe", 4.0);
    say(&mut pair, 4.0, &[4.0, 4.2, 4.4, 5.0]);

    std::fs::write(folder().join("talk.jsonl"), lines.join("\n") + "\n").unwrap();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for name in &pair.asked {
        let place = &pair.files[name];
        let known = match place {
            lp_phone::files::Place::Path(path) => in_the_repository(path),
            _ => None,
        };
        let known = known.unwrap_or_else(|| {
            let bytes = place.bytes().unwrap();
            std::fs::write(folder().join("files").join(name), &*bytes).unwrap();
            format!("tests/data/phone_talk/files/{name}")
        });
        files.insert(name.clone(), known);
    }
    let files = files.into_iter().map(|(name, path)| (name, path.into()));
    let plan = dict(vec![
        ("files", Value::Dict(files.collect())),
        ("steps", Value::List(steps)),
    ]);
    let text = lp_py::json::dumps(&plan, &lp_py::json::Dumps::file(1));
    std::fs::write(folder().join("plan.json"), text + "\n").unwrap();
}

#[test]
fn the_kept_talk_is_understood_and_drawn_as_it_was() {
    if no_letters() {
        return;
    }
    if std::env::var_os("LP_PHONE_TALK").is_some_and(|how| how == "record") {
        record();
    }
    let Ok(Value::Dict(plan)) = lp_py::json::loads(&read("plan.json")) else {
        panic!("no plan");
    };
    let talk = read("talk.jsonl");
    let mut lines = talk.lines();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut phone = Stage::new(false);
    let mut frames = 0;
    for step in plan["steps"].as_list().unwrap() {
        let step = step.as_dict().unwrap();
        let now = step["now"].to_f64().unwrap();
        for _ in 0..step["lines"].to_f64().unwrap() as usize {
            let mut missing = phone.message(lines.next().unwrap(), now).unwrap();
            while let Some(name) = missing.first().cloned() {
                let files = plan["files"].as_dict().unwrap();
                let path = files.get(&name).unwrap_or_else(|| panic!("no file {name}"));
                let bytes = std::fs::read(root.join(path.as_str().unwrap())).unwrap();
                missing = phone.file(&name, &bytes, now).unwrap();
            }
        }
        for told in step["frames"].as_list().unwrap() {
            let told = told.as_dict().unwrap();
            let now = told["now"].to_f64().unwrap();
            let frame = phone.frame(now).unwrap().unwrap();
            let size = model_of(LYING.0, LYING.1, LYING.2)
                .unwrap()
                .0
                .size("landscape");
            assert_eq!((frame.width() as i64, frame.height() as i64), size);
            if letters_as_a_phone_s() {
                let drawn = lp_phone::files::name_of(frame.as_bytes());
                assert_eq!(Some(drawn.as_str()), told["sha256"].as_str(), "at {now}");
            }
            frames += 1;
        }
    }
    assert!(lines.next().is_none() && frames > 10);
    assert_eq!(phone.warnings(), Vec::<String>::new());
}

#[test]
fn a_phone_is_told_the_readings_its_theme_shows_and_no_others() {
    if no_letters() {
        return;
    }
    let told = |name: &str| Pair::new(name, LYING).send(0.0).join("\n");
    // (the line is not encrypted: what goes over it is what stands on the screen)
    let lumen = told("lumen");
    let almanac = told("almanac");
    for of_music in ["Midnight Drive", "The Night Owls", "\"cpu.load\""] {
        assert!(lumen.contains(of_music), "Lumen shows {of_music}");
        assert!(!almanac.contains(of_music), "Almanac shows no {of_music}");
    }
}
