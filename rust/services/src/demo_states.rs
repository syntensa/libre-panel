//! What the made-up computer of the demo does: idle, busy, hot, in a game, with music, or one
//! that tells little of itself. The demo's own snapshot (`demo_snapshot`) shows everything at
//! once, a game and a song and a download, as no computer has it; a theme looks different
//! while nothing plays, at 100 % and at 97 °C, and that is what these are for (the pictures an
//! AI assistant asks for, rust/app's `mcp`).

use lp_py::zones::Zone;
use lp_py::Value;
use lp_render::snapshot::Snapshot;

use crate::demo;

/// A state's name and what it is, in words.
pub const STATES: [(&str, &str); 7] = [
    ("normal", "everything at once: a song, a game, a download, medium load (the app's own previews)"),
    ("idle", "nothing to do: 4 % load, cool, fans slow, the graphics card's fan still; no song, game or download"),
    ("busy", "processor and graphics card at about 97 %, warm; no song, game or download"),
    ("hot", "the processor at 97 °C, the graphics card at 91 °C, fans fast: what warnings look like"),
    ("game", "a game runs: its frame rate, the graphics card at 98 %; no song"),
    ("music", "a song plays on a computer with little to do; no game or download"),
    ("bare", "a computer that tells little: load, memory, disk and network only. No temperatures, fans, graphics card, weather, song or game: does the theme still look right?"),
];

/// A reading of a state: its key, the middle it moves about and how far.
type Level = (&'static str, f64, f64);

const IDLE: [Level; 31] = [
    ("cpu.load", 4.0, 3.0),
    ("cpu.temp", 37.0, 1.5),
    ("cpu.freq", 1400.0, 300.0),
    ("cpu.power", 14.0, 3.0),
    ("gpu.load", 2.0, 1.5),
    ("gpu.temp", 34.0, 1.0),
    ("gpu.hotspot", 40.0, 1.0),
    ("gpu.power", 18.0, 3.0),
    ("gpu.freq", 300.0, 60.0),
    ("gpu.mem.load", 7.0, 1.0),
    ("gpu.mem.used", 1100.0, 60.0),
    ("gpu.fan", 0.0, 0.0),
    ("mem.load", 26.0, 1.0),
    ("mem.used", 8.3, 0.3),
    ("mem.free", 23.7, -0.3),
    ("disk.read", 2.0e4, 2.0e4),
    ("disk.write", 6.0e4, 5.0e4),
    ("net.down", 3.0e3, 2.5e3),
    ("net.up", 1.0e3, 9.0e2),
    ("fan.cpu", 520.0, 20.0),
    ("fan.board.case_1", 430.0, 10.0),
    ("fan.board.case_2", 420.0, 10.0),
    ("fan.lpc.fan_1", 430.0, 10.0),
    ("fan.lpc.fan_2", 520.0, 20.0),
    ("fan.lpc.fan_3", 440.0, 10.0),
    ("fan.lpc.fan_4", 0.0, 0.0),
    ("temp.cpu.ccd1", 35.0, 1.5),
    ("cpu.core.1.load", 7.0, 5.0),
    ("cpu.core.2.load", 3.0, 3.0),
    ("cpu.core.5.load", 5.0, 4.0),
    ("cpu.core.7.load", 2.0, 2.0),
];
const BUSY: [Level; 26] = [
    ("cpu.load", 97.0, 3.0),
    ("cpu.temp", 79.0, 2.0),
    ("cpu.freq", 4900.0, 60.0),
    ("cpu.power", 138.0, 6.0),
    ("gpu.load", 97.0, 3.0),
    ("gpu.temp", 71.0, 1.5),
    ("gpu.hotspot", 84.0, 2.0),
    ("gpu.power", 304.0, 9.0),
    ("gpu.freq", 2710.0, 40.0),
    ("gpu.mem.load", 82.0, 3.0),
    ("gpu.mem.used", 13400.0, 200.0),
    ("gpu.fan", 1850.0, 40.0),
    ("mem.load", 88.0, 2.0),
    ("mem.used", 28.2, 0.6),
    ("mem.free", 3.8, -0.6),
    ("disk.read", 2.1e8, 4.0e7),
    ("disk.write", 1.4e8, 3.0e7),
    ("net.down", 1.08e8, 6.0e6),
    ("net.up", 1.1e7, 1.0e6),
    ("fan.cpu", 1720.0, 40.0),
    ("fan.board.case_1", 1240.0, 20.0),
    ("fan.board.case_2", 1180.0, 20.0),
    ("fan.lpc.fan_1", 1240.0, 20.0),
    ("fan.lpc.fan_2", 1720.0, 40.0),
    ("fan.lpc.fan_3", 1310.0, 20.0),
    ("temp.cpu.ccd1", 76.0, 2.0),
];
/// (over the busy one's)
const HOT: [Level; 11] = [
    ("cpu.temp", 97.0, 1.0),
    ("temp.cpu.ccd1", 95.0, 1.0),
    ("gpu.temp", 91.0, 1.0),
    ("gpu.hotspot", 104.0, 1.0),
    ("mem.temp", 71.0, 1.0),
    ("temp.nvme.composite", 78.0, 1.0),
    ("gpu.fan", 3150.0, 50.0),
    ("fan.cpu", 2350.0, 40.0),
    ("fan.lpc.fan_1", 1820.0, 20.0),
    ("fan.lpc.fan_2", 2350.0, 40.0),
    ("fan.lpc.fan_3", 1890.0, 20.0),
];
const GAME: [Level; 12] = [
    ("cpu.load", 46.0, 8.0),
    ("cpu.temp", 68.0, 2.0),
    ("cpu.freq", 4750.0, 100.0),
    ("cpu.power", 84.0, 8.0),
    ("gpu.load", 98.0, 2.0),
    ("gpu.temp", 66.0, 1.5),
    ("gpu.hotspot", 79.0, 2.0),
    ("gpu.power", 285.0, 12.0),
    ("gpu.freq", 2650.0, 50.0),
    ("gpu.mem.load", 74.0, 2.0),
    ("gpu.mem.used", 12100.0, 200.0),
    ("gpu.fan", 1620.0, 30.0),
];
/// What a computer that tells little of itself does tell.
const BARE: [&str; 7] = [
    "cpu.load", "cpu.freq", "mem.", "disk.", "net.", "sys.", "moon.",
];

/// Whether `key` is `part`, or below it where `part` ends in a dot.
fn of(key: &str, part: &str) -> bool {
    match part.ends_with('.') {
        true => key.starts_with(part),
        false => key == part,
    }
}

fn without(snapshot: &mut Snapshot, parts: &[&str]) {
    let gone = |key: &str| parts.iter().any(|part| of(key, part));
    snapshot.readings.retain(|key, _| !gone(key));
    std::sync::Arc::make_mut(&mut snapshot.history).retain(|key, _| !gone(key));
    let kept = std::mem::take(&mut snapshot.images);
    snapshot.images = kept.into_iter().filter(|(key, _)| !gone(key)).collect();
}

fn set(snapshot: &mut Snapshot, key: &str, value: Value) {
    if let Some(reading) = snapshot.readings.get_mut(key) {
        reading.value = value;
    }
}

/// Some readings at other levels, at the pace they have in the demo, with the course that led
/// there; a copy under a friendlier name goes with its reading.
fn level(snapshot: &mut Snapshot, levels: &[Level], t: f64, samples: usize) {
    for (key, base, amp) in levels {
        let Some((unit, period)) = demo::wave_of(key) else {
            continue;
        };
        let course = demo::demo_history(t, (unit, *base, *amp, period), samples);
        let now = Value::Float(course.last().copied().unwrap_or(*base));
        set(snapshot, key, now.clone());
        let copy = snapshot
            .readings
            .get(*key)
            .map(|reading| reading.origin.clone())
            .unwrap_or_default();
        set(snapshot, &copy, now);
        std::sync::Arc::make_mut(&mut snapshot.history).insert((*key).to_string(), course);
    }
}

/// The demo's snapshot at `t` (with its pictures in it already) made one of a computer in
/// `state`; false for a state there is not. "normal" leaves it as it is.
pub fn put_in_state(snapshot: &mut Snapshot, state: &str, t: f64, samples: usize) -> bool {
    const SONG: &str = "media.";
    const GAMES: [&str; 2] = ["game.", "session."];
    const LOADS: &str = "downloads";
    let (gone, levels): (Vec<&str>, Vec<&[Level]>) = match state {
        "normal" => return true,
        "idle" => (vec![SONG, GAMES[0], GAMES[1], LOADS], vec![&IDLE]),
        "busy" => (vec![SONG, GAMES[0], GAMES[1], LOADS], vec![&BUSY]),
        "hot" => (vec![SONG, GAMES[0], GAMES[1], LOADS], vec![&BUSY, &HOT]),
        "game" => (vec![SONG, LOADS], vec![&GAME]),
        "music" => (vec![GAMES[0], GAMES[1], LOADS], vec![&IDLE]),
        "bare" => {
            let told = |key: &str| BARE.iter().any(|part| of(key, part));
            snapshot
                .readings
                .retain(|key, _| told(key) && key != "mem.temp");
            std::sync::Arc::make_mut(&mut snapshot.history).retain(|key, _| told(key));
            snapshot.images = Default::default();
            return true;
        }
        _ => return false,
    };
    without(snapshot, &gone);
    for levels in levels {
        level(snapshot, levels, t, samples);
    }
    // (the busy one's other cores and programs with it, the idle one's quiet)
    let load = snapshot.value("cpu.load").to_f64().unwrap_or(0.0);
    if state != "game" {
        for core in 1..=8 {
            let key = format!("cpu.core.{core}.load");
            if load > 90.0 {
                set(snapshot, &key, Value::Float(100.0 - f64::from(core % 3)));
            } else if !IDLE.iter().any(|(named, ..)| *named == key) {
                set(snapshot, &key, Value::Float(1.0));
            }
        }
    }
    let number = |snapshot: &Snapshot, key: &str| snapshot.value(key).to_f64().unwrap_or(0.0);
    let watts = number(snapshot, "cpu.power") + number(snapshot, "gpu.power") + 50.0;
    set(
        snapshot,
        "power.watts",
        Value::Float(lp_py::round_digits(watts, 1)),
    );
    true
}

/// The demo's snapshot at `t` in `state`, without its pictures' game or song where there is
/// none; None for a state there is not.
pub fn snapshot_in(
    state: &str,
    t: f64,
    local: &Zone,
    pictures: lp_render::snapshot::Pictures,
) -> Result<Option<Snapshot>, String> {
    let mut snapshot = demo::demo_snapshot(t, demo::HISTORY_SAMPLES, local)?;
    snapshot.images = pictures;
    Ok(put_in_state(&mut snapshot, state, t, demo::HISTORY_SAMPLES).then_some(snapshot))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(state: &str) -> Snapshot {
        snapshot_in(state, 1_700_000_000.0, &Zone::utc(), Default::default())
            .expect("the demo's readings")
            .expect("a state")
    }

    #[test]
    fn every_state_is_what_its_words_say() {
        let normal = demo::demo_snapshot(1_700_000_000.0, demo::HISTORY_SAMPLES, &Zone::utc())
            .expect("the demo's readings");
        assert_eq!(at("normal").readings.len(), normal.readings.len());
        let number = |snapshot: &Snapshot, key: &str| snapshot.value(key).to_f64();
        for (state, _) in STATES {
            let there = at(state);
            let has = |key: &str| there.readings.contains_key(key);
            assert_eq!(
                has("game.fps"),
                ["normal", "game"].contains(&state),
                "{state}"
            );
            assert_eq!(
                has("media.title"),
                ["normal", "music"].contains(&state),
                "{state}"
            );
            assert_eq!(has("cpu.temp"), state != "bare", "{state}");
            assert_eq!(has("weather.temperature"), state != "bare", "{state}");
            assert!(has("cpu.load") && has("mem.load"), "{state}");
            // the graph ends where the number is
            if !["normal", "bare"].contains(&state) {
                let course = &there.history["cpu.load"];
                assert_eq!(course.len(), demo::HISTORY_SAMPLES);
                assert_eq!(
                    number(&there, "cpu.load"),
                    course.last().copied(),
                    "{state}"
                );
            }
        }
        let load = |state: &str| number(&at(state), "cpu.load").expect("a load");
        assert!(load("idle") < 10.0 && load("busy") > 90.0 && load("hot") > 90.0);
        let temp = |state: &str| number(&at(state), "cpu.temp").expect("a temperature");
        assert!(temp("idle") < 45.0 && temp("busy") < 85.0 && temp("hot") > 95.0);
        // (a copy under another name goes with it)
        let hot = at("hot");
        assert_eq!(number(&hot, "temp.cpu.package"), number(&hot, "cpu.temp"));
        assert!(
            snapshot_in("asleep", 1_700_000_000.0, &Zone::utc(), Default::default())
                .expect("the demo's readings")
                .is_none()
        );
    }
}
