//! A whole loop with a phone as its panel: what it does while none is there, what it tells
//! one that comes, and that it draws nothing while the phone draws. The phone here is
//! lp-phone's Stage at the other end of the line, as in the phone's browser.

use std::time::Duration;

use super::*;
use crate::phone_line::{drop_line, line, Line, Next, Screen, Visit};
use lp_phone::stage::{Over, Stage};

const UPRIGHT: Screen = Screen {
    width: 390.0,
    height: 844.0,
    ratio: 3.0,
};
const LYING: Screen = Screen {
    width: 844.0,
    height: 390.0,
    ratio: 3.0,
};

/// (the panels' numbers show on all of them at once: one test at a time)
static ONE: Mutex<()> = Mutex::new(());

struct Loop {
    _alone: MutexGuard<'static, ()>,
    made: MainLoop,
    folder: PathBuf,
    id: String,
}

impl Loop {
    /// A loop on the demo's readings whose panel is the phone `id`; None where no letters can
    /// be drawn (the Windows CI has no FreeType).
    fn new(id: &str, config: &str) -> Option<Loop> {
        lp_text::freetype_version().ok()?;
        let alone = ONE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let folder = std::env::temp_dir().join(format!("lp-{id}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!(
            "{config}\n[device]\ndriver = \"browser\"\nphone = \"{id}\"\n[services]\nenabled = []\n"
        );
        std::fs::write(folder.join("config.toml"), text).unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let home = Home {
            data,
            settings: folder.clone(),
        };
        let asked = Asked {
            demo: true,
            config: Some(folder.join("config.toml")),
            ..Asked::default()
        };
        Some(Loop {
            _alone: alone,
            made: MainLoop::new(home, asked).unwrap(),
            folder,
            id: id.into(),
        })
    }

    fn line(&self) -> Arc<Line> {
        line(&self.id)
    }

    fn state(&self) -> (String, String, Option<(i64, i64)>) {
        let status = self.made.status.lock().unwrap();
        (status.state.into(), status.detail.clone(), status.size)
    }

    /// How many frames were drawn here.
    fn drawn(&self) -> u64 {
        self.made
            .renderer
            .as_ref()
            .map_or(0, |renderer| renderer.renders)
    }
}

impl Drop for Loop {
    fn drop(&mut self) {
        drop_line(&self.id);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The phone: its visit, and what it draws with.
struct Phone {
    visit: Visit,
    stage: Stage,
    kinds: Vec<String>,
}

impl Phone {
    fn come(line: &Arc<Line>, screen: Screen) -> Phone {
        Phone {
            visit: line.arrived(screen),
            stage: Stage::new(false),
            kinds: Vec::new(),
        }
    }

    /// All there is to hear now, with the files it asks for.
    fn hear(&mut self, line: &Line, now: f64) {
        self.kinds.clear();
        while let Next::Line(text) = self.visit.next(Duration::ZERO) {
            let Ok(Value::Dict(told)) = lp_py::json::loads(&text) else {
                panic!("no message: {text}");
            };
            self.kinds.push(told["t"].as_str().unwrap().into());
            let mut missing = self.stage.message(&text, now).unwrap();
            while let Some(name) = missing.first().cloned() {
                let (bytes, _) = line.file(&name).expect("a file the line named");
                missing = self.stage.file(&name, &bytes, now).unwrap();
            }
        }
    }
}

#[test]
fn without_its_phone_the_loop_waits_and_says_why_and_draws_for_none() {
    let Some(mut run) = Loop::new("test-waits", "theme = \"lumen-v2\"") else {
        return;
    };
    for _ in 0..5 {
        assert_eq!(run.made.step(), Duration::from_millis(250));
    }
    let (state, detail, _) = run.state();
    assert_eq!(state, "waiting");
    assert!(detail.contains("not connected"), "{detail}");
    // (nothing tried, nothing counted, nothing to be said in the log)
    assert_eq!((run.made.failures, run.made.frames), (0, 0));
    assert!(run.made.renderer.is_none() && run.made.snapshot.is_none());
}

#[test]
fn a_phone_that_comes_is_told_the_theme_and_draws_it_while_the_loop_draws_nothing() {
    let Some(mut run) = Loop::new("test-comes", "theme = \"lumen-v2\"\ntransition = \"fade\"")
    else {
        return;
    };
    let line = run.line();
    let mut phone = Phone::come(&line, UPRIGHT);
    let wait = run.made.step();
    let (state, _, size) = run.state();
    assert_eq!(state, "showing");
    let size = size.unwrap();
    assert!(size.0 < size.1, "{size:?}");
    let model = run.made.status.lock().unwrap().model.clone();
    assert!(model.starts_with("phone-"), "{model}");
    // it rests until something can have changed, not a frame at a time
    assert!(wait > Duration::from_millis(100), "{wait:?}");
    phone.hear(&line, 100.0);
    assert_eq!(
        phone.kinds,
        ["light", "look", "ways", "readings", "frame", "video"]
    );
    let frame = phone.stage.frame(100.0).unwrap().expect("a frame");
    assert_eq!((frame.width() as i64, frame.height() as i64), size);
    assert_eq!(phone.stage.warnings(), Vec::<String>::new());
    // steps go by: only readings are told, and nothing is drawn here
    let mut told = Vec::new();
    for _ in 0..12 {
        std::thread::sleep(run.made.step().min(Duration::from_millis(400)));
        phone.hear(&line, 100.1);
        told.append(&mut phone.kinds);
    }
    assert!(
        told.len() > 1 && told.iter().all(|kind| kind == "readings"),
        "{told:?}"
    );
    assert_eq!(run.drawn(), 0);

    // turned: the theme laid out anew for the way it is held now
    line.turned(LYING);
    run.made.step();
    phone.hear(&line, 101.0);
    assert!(
        phone.kinds.contains(&"look".to_string()),
        "{:?}",
        phone.kinds
    );
    let lying = phone.stage.frame(101.0).unwrap().unwrap();
    assert_eq!(
        (lying.width() as i64, lying.height() as i64),
        (size.1, size.0)
    );
    assert_eq!(run.state().2, Some((size.1, size.0)));

    // gone: waited for again; and back: told all of it once more
    drop(phone);
    run.made.step();
    assert_eq!(run.state().0, "waiting");
    let mut again = Phone::come(&line, LYING);
    run.made.step();
    again.hear(&line, 5.0);
    assert!(
        again.kinds.contains(&"look".to_string()),
        "{:?}",
        again.kinds
    );
    assert!(again.stage.frame(5.0).unwrap().is_some());

    // it quits: the phone hears why
    run.made.close(Ending::Quit);
    let Next::Line(bye) = again.visit.next(Duration::ZERO) else {
        panic!("no word at the end");
    };
    assert_eq!(bye, r#"{"t":"bye","why":"quit"}"#);
}

#[test]
fn a_theme_that_follows_another_comes_with_its_transition_which_the_phone_plays() {
    let config = "theme = \"libre-default\"\ntransition = \"wipe\"";
    let Some(mut run) = Loop::new("test-switch", config) else {
        return;
    };
    let line = run.line();
    let mut phone = Phone::come(&line, LYING);
    run.made.step();
    phone.hear(&line, 1.0);
    let before = phone.stage.frame(1.0).unwrap().unwrap();
    let other = std::fs::read_to_string(run.folder.join("config.toml")).unwrap();
    let other = other.replace("libre-default", "almanac");
    std::fs::write(run.folder.join("config.toml"), other).unwrap();
    run.made.clip_config();
    run.made.step();
    assert!(run.made.blend.as_ref().is_some_and(Blend::is_elsewhere));
    phone.hear(&line, 1.5);
    assert_eq!(&phone.kinds[..1], ["look"]);
    // (it begins with the first frame, from what the phone showed)
    let first = phone.stage.frame(1.5).unwrap().unwrap();
    assert_eq!(first.size(), before.size());
    assert_eq!(phone.stage.due(1.5), 0.0);
    let half = phone.stage.frame(1.8).unwrap().unwrap();
    let over = phone.stage.frame(4.0).unwrap().unwrap();
    assert!(half.as_bytes() != before.as_bytes() && half.as_bytes() != over.as_bytes());
    assert_eq!(run.drawn(), 0);
    // here it is over as well, a while later
    let blend = run.made.blend.as_ref().unwrap();
    assert!(!blend.over(blend.began()) && blend.over(blend.began() + 5.0));
}

#[test]
fn what_the_phone_cannot_draw_comes_as_a_picture_and_the_theme_after_it_again() {
    let Some(mut run) = Loop::new("test-pictures-here", "theme = \"libre-default\"") else {
        return;
    };
    let line = run.line();
    let mut phone = Phone::come(&line, LYING);
    run.made.step();
    phone.hear(&line, 1.0);
    let own = phone.stage.frame(1.0).unwrap().unwrap();
    // "Which is which?": every panel shows its number a moment
    crate::identify::show();
    run.made.step();
    phone.hear(&line, 1.5);
    assert_eq!(phone.kinds, ["frame"]);
    let number = phone.stage.frame(1.5).unwrap().unwrap();
    assert_eq!(number.size(), own.size());
    assert!(number.as_bytes() != own.as_bytes());
    // (it stands still: nothing to be drawn or sent until something else comes)
    assert!(phone.stage.due(1.5) > 60.0);
    run.made.step();
    phone.hear(&line, 1.6);
    assert_eq!(phone.kinds, Vec::<String>::new());
    crate::identify::hide_for_the_test();
    run.made.step();
    phone.hear(&line, 2.0);
    assert!(
        phone.kinds.contains(&"frame".to_string()),
        "{:?}",
        phone.kinds
    );
    assert!(
        !phone.kinds.contains(&"look".to_string()),
        "{:?}",
        phone.kinds
    );
    let back = phone.stage.frame(2.0).unwrap().unwrap();
    assert!(back.as_bytes() != number.as_bytes());
}

#[test]
fn a_monitor_and_the_player_go_to_a_phone_as_a_video_and_as_pictures_where_it_shows_none() {
    let config = "theme = \"libre-default\"\ntransition = \"wipe\"";
    let Some(mut run) = Loop::new("test-video", config) else {
        return;
    };
    let line = run.line();
    let mut phone = Phone::come(&line, LYING);
    run.made.step();
    phone.hear(&line, 1.0);
    let theme = phone.stage.frame(1.0).unwrap().unwrap();

    // the Player, on this panel: the phone is told, and nothing of it is drawn here
    let picture = Image::new(lp_pixels::Mode::RGB, 320, 160, &[200, 40, 40]);
    lp_devices::png::save(&picture, &run.folder.join("red.png")).unwrap();
    let names = ["red.png".to_string()];
    let (fit, looping, seconds) = (Value::from("cover"), Value::from("all"), Value::int(60));
    let asked = crate::player::Asked {
        names: &names,
        panels: &[1],
        start: None,
        fit: &fit,
        looping: &looping,
        shuffle: false,
        picture_s: &seconds,
    };
    assert!(crate::player::play(&asked, &run.folder).is_ok());
    let wait = run.made.step();
    phone.hear(&line, 1.5);
    assert_eq!(phone.kinds[0], "video");
    assert!(
        phone.kinds[1..].iter().all(|kind| kind == "readings"),
        "{:?}",
        phone.kinds
    );
    phone.stage.frame(1.5).unwrap();
    assert_eq!(phone.stage.over(), Over::Nothing);
    assert!(!run.made.playing && run.drawn() == 0 && wait > Duration::from_millis(100));

    // another theme meanwhile: it is there when the video ends, and plays no transition
    let other = std::fs::read_to_string(run.folder.join("config.toml")).unwrap();
    let other = other.replace("libre-default", "almanac");
    std::fs::write(run.folder.join("config.toml"), other).unwrap();
    run.made.clip_config();
    run.made.step();
    assert!(run.made.blend.is_none());
    phone.hear(&line, 2.0);
    assert!(
        phone.kinds.contains(&"look".to_string()),
        "{:?}",
        phone.kinds
    );
    phone.stage.frame(2.0).unwrap();
    assert_eq!(phone.stage.over(), Over::Nothing);

    // a browser that shows no such stream says so: single pictures, drawn here
    line.told(crate::phone_line::Told {
        no_video: true,
        ..Default::default()
    });
    run.made.step();
    phone.hear(&line, 2.5);
    assert_eq!(phone.kinds, ["frame", "video"]);
    let red = phone.stage.frame(2.5).unwrap().unwrap();
    let middle = red.pixel(red.width() / 2, red.height() / 2).to_vec();
    assert!(middle[0] > 150 && middle[1] < 90, "{middle:?}");
    assert!(run.made.playing);

    // it ends: the theme, from what the phone knows already
    crate::player::stop();
    run.made.step();
    phone.hear(&line, 3.0);
    assert!(
        !phone.kinds.contains(&"look".to_string()),
        "{:?}",
        phone.kinds
    );
    let after = phone.stage.frame(3.0).unwrap().unwrap();
    assert!(after.as_bytes() != red.as_bytes() && after.as_bytes() != theme.as_bytes());
    assert!(!run.made.playing && run.drawn() == 0);
    // (and where the stream cannot be made here, pictures as well)
    line.told(crate::phone_line::Told::default());
    assert!(line.plays_video());
    line.can_stream(false);
    assert!(!line.plays_video());
}
