//! The truth is in the drivers: each speaks to a panel that is made up, what went over the wire
//! becomes a capture, and the reader must name its protocol, its model and its pictures, and
//! find nothing new in it.

mod wire;

use lp_devices::models::find_model;
use lp_usbtrace::Found;
use wire::panels::{spoken, ALL};
use wire::told;

#[test]
fn every_driver_s_own_traffic_is_named_and_holds_nothing_new() {
    let mut wrong = Vec::new();
    for case in ALL {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        let outcome = told(&shots);
        let mut say = |what: String| wrong.push(format!("{}: {what}", case.name));
        let Some(panel) = outcome.panels.first() else {
            say(format!("no panel found\n{}", outcome.report));
            continue;
        };
        let label = find_model(case.model).unwrap().label();
        let named = (panel.found, panel.protocol.map(|p| p.0));
        if named != (Found::Known, Some(case.protocol)) {
            say(format!("told as {named:?}\n{}", outcome.report));
            continue;
        }
        if panel.models != [label.clone()] {
            say(format!(
                "the model {label} is told as {:?} (nearest {:?})",
                panel.models, panel.nearest
            ));
        }
        if !outcome.report.contains(case.picture) {
            say(format!(
                "no picture \"{}\" in\n{}",
                case.picture, outcome.report
            ));
        }
        if panel.news != 0 || !outcome.report.contains("Nothing: every command") {
            say(format!("{} things new in\n{}", panel.news, outcome.report));
        }
        if !panel.also.is_empty() {
            say(format!("its ids name it, and {:?} is said too", panel.also));
        }
        if panel.pictures.is_empty() && !case.picture.starts_with("H.264") {
            say("no picture for the page".into());
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Linux hands a long write to the bus in pieces of 16 KB, Windows' serial driver in pieces of
/// 4 KB: the protocol is the same.
#[test]
fn long_writes_cut_into_pieces_are_the_same_protocol() {
    let mut wrong = Vec::new();
    for case in ALL {
        let Some(shots) = spoken(case, 5) else {
            continue;
        };
        for most in [16384, 4096] {
            let mut cut = Vec::new();
            for shot in &shots {
                if shot.setup.is_some() || shot.data.len() <= most {
                    cut.push(shot.clone());
                    continue;
                }
                cut.extend(shot.data.chunks(most).map(|piece| wire::Shot {
                    data: piece.to_vec(),
                    ..shot.clone()
                }));
            }
            let outcome = told(&cut);
            let panel = &outcome.panels[0];
            let named = panel.protocol.map(|p| p.0) == Some(case.protocol);
            if !named || panel.news != 0 || !outcome.report.contains(case.picture) {
                wrong.push(format!(
                    "{} in {most}: {:?}\n{}",
                    case.name, panel.protocol, outcome.report
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
