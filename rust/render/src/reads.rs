//! What a frame of a theme is drawn of, to the last reading: for who draws it elsewhere, of a
//! snapshot that holds this much and no more (a phone that is a panel, lp-phone). What
//! [`Renderer::reads`] names is what the sources are asked for; here are, besides, the readings
//! a widget looks at beside its own (a list's names, whether it is day, whether something
//! plays), the graphs' histories and the pictures.

use std::collections::BTreeSet;

use lp_py::{fnmatch, Dict, Value};

use crate::renderer::{Renderer, COVER_COLOR};
use crate::snapshot::{need_key, needs_of, Snapshot};
use crate::{field, formatting, list, metric, widget};

/// What a theme's frames are drawn of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    /// the readings and pictures it looks at by their keys
    keys: BTreeSet<String>,
    /// each list's lines (keys and patterns), and what it reads beside each reading they match
    lists: Vec<(Vec<String>, Vec<String>)>,
    /// the readings whose histories it draws
    pub histories: BTreeSet<String>,
}

fn pattern(key: &str) -> bool {
    key.contains(['*', '?', '['])
}

/// Whether the cover's colour is named in a value, or in anything in it.
fn names_cover(value: &Value) -> bool {
    match value {
        Value::Str(text) => text == COVER_COLOR,
        Value::List(items) => items.iter().any(names_cover),
        Value::Dict(table) => table.values().any(names_cover),
        _ => false,
    }
}

impl Reads {
    fn add(&mut self, keys: &[&str]) {
        self.keys.extend(keys.iter().map(|key| (*key).to_string()));
    }

    /// The keys of a snapshot's readings that are among these, in the snapshot's order.
    pub fn of<'a>(&self, snapshot: &'a Snapshot) -> Vec<&'a str> {
        let mut beside: BTreeSet<String> = BTreeSet::new();
        let mut matched: BTreeSet<&str> = BTreeSet::new();
        for (lines, names) in &self.lists {
            for key in snapshot.readings.keys() {
                let meets = |line: &String| match pattern(line) {
                    // (a pattern fnmatch refuses fails the list itself, wherever it is drawn)
                    true => fnmatch::fnmatchcase(key, line).unwrap_or(false),
                    false => line == key,
                };
                if lines.iter().any(meets) {
                    matched.insert(key);
                    beside.extend(names.iter().map(|name| list::sibling(key, name)));
                }
            }
        }
        (snapshot.readings.keys().map(String::as_str))
            .filter(|key| {
                self.keys.contains(*key) || matched.contains(key) || beside.contains(*key)
            })
            .collect()
    }

    /// The keys of a snapshot's pictures that are among these.
    pub fn pictures_of<'a>(&self, snapshot: &'a Snapshot) -> Vec<&'a str> {
        (snapshot.images.keys().map(String::as_str))
            .filter(|key| self.keys.contains(*key))
            .collect()
    }
}

impl Renderer {
    /// What this theme's frames are drawn of.
    pub fn drawn_of(&self) -> Reads {
        let mut found = Reads::default();
        for key in self.reads() {
            if !pattern(&key) {
                found.keys.insert(key);
            }
        }
        for w in self.widgets.iter() {
            self.widget_reads(w, &mut found);
        }
        for slot in self.slots() {
            slot.reads(&mut |key| {
                found.keys.insert(key.to_string());
            });
        }
        let theme = &self.theme;
        if theme.palette.values().any(names_cover)
            || theme.widgets.iter().any(|w| w.values().any(names_cover))
            || (self.widgets.iter()).any(|w| w.values().any(names_cover))
        {
            found.add(&["media.cover"]);
        }
        if let Some(light) = &theme.background_field {
            let conditions = needs_of(&light.moves).chain(needs_of(&light.load));
            let keys: Vec<&str> = conditions.map(need_key).collect();
            found.add(&keys);
            if let Some(picture) = light.colours.strip_prefix('@') {
                found.add(&[picture]);
            }
            for key in field::LOAD_SENSORS {
                found.histories.insert(key.to_string());
            }
        }
        // (whether something plays: the light over the music, on the widgets that show it)
        if found.keys.iter().any(|key| key.starts_with("media.")) {
            found.add(&["media.state", "media.playing"]);
        }
        found
    }

    /// What one widget reads besides what the sources are asked for on its behalf.
    fn widget_reads(&self, w: &Dict, found: &mut Reads) {
        let sensor = widget::text(w, "sensor");
        match widget::text(w, "type") {
            "list" => {
                let mut names = vec!["name".to_string()];
                names.extend([widget::text(w, "detail").to_string()]);
                for field in ["format", "detail_format"] {
                    let keys = formatting::format_keys(widget::text(w, field)).into_iter();
                    names.extend(keys.filter_map(|key| key.strip_prefix('.').map(String::from)));
                }
                names.retain(|name| !name.is_empty());
                found
                    .lists
                    .push((list::lines_of(widget::text(w, "items")), names));
            }
            "graph" => {
                found.histories.insert(sensor.to_string());
            }
            "icon" => match widget::text(w, "icon") {
                "link" => found.add(&["net.link.kind", "net.wifi.signal"]),
                "weather" => found.add(&["weather.code", "weather.is_day", "weather.day"]),
                _ => {}
            },
            "sunpath" => found.add(&["sun.up"]),
            "downloads" => found.add(&[widget::text(w, "state")]),
            _ => {}
        }
        if sensor == metric::VOLUME {
            found.add(&[metric::MUTED]);
        }
        // (whether it is day where the weather is of: symbols.rs's night_at)
        if let Some(stem) = sensor.strip_suffix(".code") {
            found.add(&[&format!("{stem}.day"), "weather.is_day"]);
        }
    }
}
