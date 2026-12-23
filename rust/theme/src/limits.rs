//! How large what a theme asks for may be. The format itself sets few bounds: a widget of a
//! million pixels, a font of 100,000, five thousand widgets are valid, and drawing them takes
//! gigabytes and minutes, or never ends. A person who builds a theme in Design sees that at
//! once; a theme written by a program (an AI assistant, rust/app's `mcp`) is held to these
//! bounds before it is saved or drawn. They are far beyond what a theme uses: every built-in
//! one keeps well inside them (the test below), and the messages say what to change.

use lp_py::Value;

use crate::model::{Env, Theme};

/// widgets and modules of a theme (the largest built-in one has 133)
pub const WIDGETS: usize = 400;
/// modules among them: each is many widgets once it is laid out
pub const MODULES: usize = 100;
/// characters of any one text
pub const TEXT: usize = 4000;
/// lines of any one text (a list's `items`, a slideshow's pictures)
pub const LINES: usize = 200;
/// entries of the palette
pub const COLOURS: usize = 200;
/// `color_rules` of a widget
pub const RULES: usize = 32;
/// the pixels all widgets may cover together, as many panels' worth each: a layer is kept of
/// every one
pub const PANELS_OF_LAYERS: i64 = 40;
/// ... and in all, on a large panel (256 MB of layers)
pub const PIXELS: i64 = 64_000_000;
/// a number that is a length, a place, an angle, a count
const NUMBER: f64 = 100_000.0;
/// a number compared with a reading (bytes a second, a disk's bytes)
const VALUE: f64 = 1e18;

/// Fields with a bound of their own.
const FIELDS: &[(&str, f64)] = &[
    ("w", 8192.0),
    ("h", 8192.0),
    ("size", 4096.0),
    ("font_size", 2000.0),
    ("max_width", 16_384.0),
    ("letter_spacing", 500.0),
    ("thickness", 2048.0),
    ("line_width", 200.0),
    ("outline_width", 200.0),
    ("mark_width", 200.0),
    ("stroke", 200.0),
    ("end_dot", 500.0),
    ("shadow_offset", 500.0),
    ("ticks", 720.0),
    ("segments", 500.0),
    ("grid", 200.0),
    ("history", 15_000.0),
    ("seconds", 86_400.0),
    ("columns", 100.0),
    ("max_items", 100.0),
    ("fans", 100.0),
];
/// Fields that are compared with readings.
const VALUES: &[&str] = &["min", "max", "range_step", "above", "max_rpm", "top"];

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(_) | Value::Float(_) => Some(value.to_f64().unwrap_or(f64::INFINITY)),
        _ => None,
    }
}

fn within(place: &str, name: &str, value: &Value) -> Result<(), String> {
    if let Some(n) = number(value) {
        let most = match FIELDS.iter().find(|(field, _)| *field == name) {
            Some((_, most)) => *most,
            None if VALUES.contains(&name) => VALUE,
            None => NUMBER,
        };
        // (NaN is within nothing)
        if n.is_nan() || n.abs() > most {
            return Err(format!(
                "{place}.{name}: {} is out of bounds, at most {}",
                short(&value.repr()),
                lp_py::format_g(most, 12)
            ));
        }
    }
    match value {
        Value::Str(text) => {
            let (chars, lines) = (text.chars().count(), text.lines().count());
            if chars > TEXT || lines > LINES {
                return Err(format!(
                    "{place}.{name}: a text of {chars} characters in {lines} lines, at most \
                     {TEXT} characters and {LINES} lines"
                ));
            }
        }
        Value::List(items) => {
            if items.len() > RULES {
                return Err(format!(
                    "{place}.{name}: {} entries, at most {RULES}",
                    items.len()
                ));
            }
            for item in items {
                within(place, name, item)?;
            }
        }
        Value::Dict(table) => {
            for (key, value) in table {
                within(place, key, value)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A value as a message names it, not the whole of a number of a thousand digits.
fn short(text: &str) -> String {
    match text.chars().count() > 24 {
        true => format!("{}…", text.chars().take(20).collect::<String>()),
        false => text.to_string(),
    }
}

/// About how many pixels the layer of a plain widget covers.
fn covers(widget: &lp_py::Dict, texts: bool) -> f64 {
    let of = |key: &str| widget.get(key).and_then(number).map(f64::abs);
    let size = of("size").unwrap_or(0.0);
    let boxed = of("w").unwrap_or(0.0) * of("h").unwrap_or(0.0);
    let text = match (of("font_size"), texts) {
        (Some(font), true) => {
            // (a reading's text is short; a text's own is as long as its longest line)
            let written = widget.get("text").and_then(Value::as_str);
            let written = written.or(widget.get("format").and_then(Value::as_str));
            let written = written.unwrap_or("");
            let longest = written.lines().map(|l| l.chars().count()).max();
            let wide = longest.unwrap_or(0).max(8) as f64 * font * 0.7;
            wide * written.lines().count().max(1) as f64 * font * 1.3
        }
        _ => 0.0,
    };
    boxed.max(size * size).max(text)
}

/// Whether `theme` keeps within the bounds; Err: what does not, and what it may be.
pub fn check(theme: &Theme, env: &Env) -> Result<(), String> {
    let count = theme.widgets.len();
    if count > WIDGETS {
        return Err(format!("widgets: {count} of them, at most {WIDGETS}"));
    }
    let is_module = |w: &&lp_py::Dict| w.get("type").and_then(Value::as_str) == Some("module");
    let modules = theme.widgets.iter().filter(is_module).count();
    if modules > MODULES {
        return Err(format!(
            "widgets: {modules} modules among them, at most {MODULES}"
        ));
    }
    if theme.palette.len() > COLOURS {
        return Err(format!(
            "palette: {} colours, at most {COLOURS}",
            theme.palette.len()
        ));
    }
    let named = [
        ("name", &theme.name),
        ("author", &theme.author),
        ("license", &theme.license),
        ("description", &theme.description),
        ("collection", &theme.collection),
    ];
    for (key, text) in named {
        if text.chars().count() > TEXT {
            return Err(format!("{key}: at most {TEXT} characters"));
        }
    }
    for (i, widget) in theme.widgets.iter().enumerate() {
        let id = widget.get("id").map(Value::str).unwrap_or_default();
        let place = format!("widgets[{i}] {}", lp_py::repr(&short(&id)));
        for (name, value) in widget {
            within(&place, name, value)?;
        }
    }
    for (name, table) in [("style", &theme.style), ("grid", &theme.grid)] {
        for (key, value) in table.iter().flatten() {
            within(name, key, value)?;
        }
    }
    for (name, table) in [("toast", &theme.toast), ("look", &theme.look)] {
        for (key, value) in table {
            within(name, key, value)?;
        }
    }
    // the layers, the modules laid out as the widgets they are made of
    let laid = crate::modules::expand(theme, env).map_err(|e| e.msg)?;
    let own: std::collections::HashSet<String> = (theme.widgets.iter())
        .filter_map(|w| w.get("id").map(Value::str))
        .collect();
    let mut covered = 0.0;
    let mut largest = (0.0, String::new());
    for widget in &laid.widgets {
        let id = widget.get("id").map(Value::str).unwrap_or_default();
        let kind = widget.get("type").and_then(Value::as_str).unwrap_or("");
        let texts = ["text", "metric", "clock", "weather", "countdown"].contains(&kind);
        let covers = covers(widget, texts);
        covered += covers;
        if covers > largest.0 {
            let named = match own.contains(&id) {
                true => id,
                false => widget.get("_module").map(Value::str).unwrap_or(id),
            };
            largest = (covers, named);
        }
    }
    let panel = theme.width * theme.height;
    let most = (panel * PANELS_OF_LAYERS).min(PIXELS.max(panel * 4));
    if covered > most as f64 {
        return Err(format!(
            "the widgets cover about {:.0} times the panel together, at most {}: fewer or smaller \
             ones; the largest is {}",
            covered / panel as f64,
            most / panel,
            lp_py::repr(&short(&largest.1))
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn env() -> Env {
        Env {
            fonts_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/fonts"),
        }
    }

    fn theme(widgets: &str) -> Theme {
        let text = format!(
            r#"{{"format": "libre-panel-theme/1", "display": {{"width": 480, "height": 320}},
                "widgets": [{widgets}]}}"#
        );
        let data = lp_py::json::loads(&text).expect("a theme's data");
        crate::parse_theme(&data, None, &env()).expect("a theme the format allows")
    }

    #[test]
    fn every_theme_that_comes_with_the_app_keeps_well_within_them() {
        if lp_text::freetype_version().is_err() {
            return; // (the tests of the crates have none on Windows, and some themes measure texts)
        }
        let themes = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/themes");
        let mut seen = 0;
        for folder in std::fs::read_dir(themes).expect("the themes").flatten() {
            let theme = crate::load_theme(&folder.path(), &env()).expect("a theme");
            check(&theme, &env()).unwrap_or_else(|why| panic!("{:?}: {why}", folder.file_name()));
            seen += 1;
        }
        assert!(seen > 100, "{seen}");
    }

    #[test]
    fn what_would_never_be_drawn_is_refused_in_words() {
        let one = |fields: &str| check(&theme(fields), &env());
        assert_eq!(one(r#"{"type": "rect", "w": 480, "h": 320}"#), Ok(()));
        for (fields, said) in [
            (
                r#"{"type": "rect", "w": 1000000000, "h": 5}"#,
                ".w: 1000000000 is out of bounds",
            ),
            (r#"{"type": "rect", "x": 1e300}"#, ".x: "),
            (
                r#"{"type": "text", "font_size": 90000}"#,
                ".font_size: 90000",
            ),
            (r#"{"type": "gauge", "ticks": 5000000}"#, ".ticks: 5000000"),
            (r#"{"type": "moon", "size": 60000}"#, ".size: 60000"),
            (
                r#"{"type": "gauge", "start_angle": -1e9}"#,
                ".start_angle: ",
            ),
            // (many small bounds kept, a great deal together)
            (
                r#"{"type": "text", "font_size": 1500, "text": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}"#,
                "times the panel together",
            ),
        ] {
            let why = one(fields).expect_err(fields);
            assert!(why.contains(said), "{fields}: {why}");
        }
        let digits = format!(r#"{{"type": "rect", "radius": {}}}"#, "9".repeat(200));
        let why = one(&digits).expect_err("200 digits");
        assert!(why.contains(".radius: 999") && why.len() < 200, "{why}");
        let long = format!(r#"{{"type": "text", "text": "{}"}}"#, "a".repeat(TEXT + 1));
        assert!(one(&long)
            .expect_err("a long text")
            .contains(".text: a text of 4001"));
        let many = vec![r#"{"type": "rect"}"#; WIDGETS + 1].join(",");
        assert!(one(&many).expect_err("many").starts_with("widgets: 401"));
        let modules = vec![r#"{"type": "module"}"#; MODULES + 1].join(",");
        assert!(one(&modules).expect_err("modules").contains("101 modules"));
        let layers = vec![r#"{"type": "rect", "w": 480, "h": 320}"#; 60].join(",");
        assert!(one(&layers)
            .expect_err("layers")
            .contains("60 times the panel"));
        // a reading may be compared with a large number: a disk's bytes
        let rates = r#"{"type": "bar", "max": 2000000000000, "sensor": "net.down",
                        "color_rules": [{"above": 1000000000, "color": "red"}]}"#;
        assert_eq!(one(rates), Ok(()));
    }
}
