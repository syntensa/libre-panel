//! How a theme is written, for the assistant that writes one, in pieces it can use. It is made
//! of what the program itself knows: the tables the validator checks by (every widget's
//! fields, kinds and defaults), the modules, looks, fonts, icons and panels, and the guide for
//! people, docs/THEMES.md, which is built into the program: a change there is a change here.
//! Only the start and the advice are written here, and the examples, which a test draws.

use lp_devices::models::MODELS;
use lp_py::json::Dumps;
use lp_py::{Dict, Value};
use lp_theme::modules::info::{self, KINDS};
use lp_theme::specs::Field;
use lp_theme::tables;
use lp_theme::Env;

/// The guide for people who write themes by hand (as the checkout has it: [`doc`] reads it).
const DOC: &str = include_str!("../../../../docs/THEMES.md");

const BAR: &str = include_str!("examples/bar.json");
const SMALL: &str = include_str!("examples/small.json");
const ROUND: &str = include_str!("examples/round.json");

/// A piece is at most so long, a whole answer at most so (characters).
const PIECE: usize = 9_000;
const ANSWER: usize = 26_000;

/// The topics beside the names of widgets and modules.
pub const TOPICS: [&str; 17] = [
    "start",
    "tricks",
    "format",
    "widgets",
    "modules",
    "cards",
    "looks",
    "colours",
    "fonts",
    "icons",
    "motion",
    "finish",
    "formats",
    "conditions",
    "lists",
    "panels",
    "messages",
];

/// The guide with a line's end as this file looks for it: git on Windows writes "\r\n".
fn doc() -> &'static str {
    static READ: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    READ.get_or_init(|| lines(DOC))
}

fn lines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The part of the guide under `heading` ("## Widgets"), as far as the next heading of its
/// rank; with `whole` its parts under smaller headings too.
fn section(heading: &str, whole: bool) -> &'static str {
    let rank = heading.bytes().take_while(|b| *b == b'#').count();
    let start = format!("\n{heading}\n");
    let doc = doc();
    let Some(at) = doc.find(&start) else {
        return "";
    };
    let body = &doc[at + start.len()..];
    let mut fenced = false;
    let mut end = body.len();
    let mut offset = 0;
    for line in body.split_inclusive('\n') {
        if line.starts_with("```") {
            fenced = !fenced;
        }
        let marks = line.bytes().take_while(|b| *b == b'#').count();
        let is_heading = !fenced && marks > 0 && line[marks..].starts_with(' ');
        if is_heading && (marks <= rank || !whole) {
            end = offset;
            break;
        }
        offset += line.len();
    }
    body[..end].trim()
}

/// Markdown as an assistant needs it: links as their words, no line breaks within paragraphs.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let after = &rest[at + 1..];
        let words = after.find("](").filter(|end| !after[..*end].contains('['));
        let link = words.and_then(|end| {
            let close = after[end + 2..].find(')')?;
            Some((end, end + 2 + close))
        });
        out.push_str(&rest[..at]);
        match link {
            Some((words, close)) => {
                out.push_str(&after[..words]);
                rest = &after[close + 1..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The bullets of a part of the guide, each whole.
fn bullets(text: &'static str) -> Vec<&'static str> {
    let mut starts: Vec<usize> = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("- ") {
            starts.push(offset);
        }
        offset += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    // (the last one ends where a paragraph of the guide's own begins)
    let whole = |bullet: &'static str| {
        let after = |at: &usize| !bullet[at + 2..].starts_with([' ', '\n']);
        let end = bullet.match_indices("\n\n").map(|(at, _)| at).find(after);
        bullet[..end.unwrap_or(bullet.len())].trim_end()
    };
    starts
        .iter()
        .zip(ends)
        .map(|(from, to)| whole(&text[*from..to]))
        .collect()
}

/// The bullets of theme.json's part that say one of `words`.
fn told_of(words: &[&str]) -> String {
    let all = bullets(section("## theme.json", false));
    let found = all
        .iter()
        .filter(|b| words.iter().any(|word| b.contains(word)));
    found.copied().collect::<Vec<_>>().join("\n")
}

/// The paragraph of `text` that begins with `words`.
fn paragraph(text: &'static str, words: &str) -> &'static str {
    let found = text
        .split("\n\n")
        .find(|part| part.trim_start().starts_with(words));
    found.unwrap_or("").trim()
}

/// The cells of the row of a table of the guide that begins with `name` in its first cell.
fn row(text: &'static str, name: &str) -> Vec<&'static str> {
    let first = format!("| `{name}` |");
    let Some(line) = text.lines().find(|line| line.starts_with(&first)) else {
        return Vec::new();
    };
    // (a "|" within code does not part cells)
    let mut cells = Vec::new();
    let (mut from, mut coded) = (1, false);
    for (at, byte) in line.bytes().enumerate().skip(1) {
        match byte {
            b'`' => coded = !coded,
            b'|' if !coded => {
                cells.push(line[from..at].trim());
                from = at + 1;
            }
            _ => {}
        }
    }
    cells
}

/// The beginning of a text: to its first full stop or semicolon after a few words, not longer
/// than `most`.
fn beginning(text: &str, most: usize) -> String {
    const LEAST: usize = 24;
    let end = text
        .match_indices([';', '.', ':'])
        .map(|(at, _)| at)
        .find(|at| {
            let next = text[at + 1..].chars().next();
            let closed = text[..*at].matches('(').count() == text[..*at].matches(')').count();
            let ends = next.is_none_or(char::is_whitespace) && !text[..*at].ends_with("e.g");
            ends && closed && *at >= LEAST
        })
        .unwrap_or(text.len());
    let said = &text[..end];
    match said.chars().count() > most {
        true => format!(
            "{}…",
            said.chars().take(most).collect::<String>().trim_end()
        ),
        false => said.to_string(),
    }
}

fn json(value: &Value) -> String {
    let how = Dumps {
        ensure_ascii: false,
        ..Dumps::default()
    };
    lp_py::json::dumps(value, &how)
}

/// A field's kind in words.
fn kind_of(field: &Field) -> String {
    let base = field.kind.trim_end_matches('?');
    let words = match base {
        "int" => "whole number".to_string(),
        "number" => "number".to_string(),
        "string" | "text" => "text".to_string(),
        "color" => "colour".to_string(),
        "bool" => "true/false".to_string(),
        "sensor" => "a reading's key".to_string(),
        "format" => "a format (topic \"formats\")".to_string(),
        "font" => "font (topic \"fonts\"; \"\": the theme's)".to_string(),
        "asset" => "a file of the theme (add_file), or \"@media.cover\"".to_string(),
        "rules" => "[{\"above\": n, \"color\": c}, ...]".to_string(),
        "icon" => "an icon (topic \"icons\")".to_string(),
        "box" => "[x, y, w, h]".to_string(),
        other => match other.strip_prefix("enum:") {
            Some(choices) => choices.replace('|', " | "),
            None => other.to_string(),
        },
    };
    match field.kind.ends_with('?') {
        true => format!("{words}, or null"),
        false => words,
    }
}

fn fields(table: &[Field]) -> String {
    let line = |field: &Field| {
        format!(
            "- {}: {} = {}",
            field.name,
            kind_of(field),
            json(&field.default.value())
        )
    };
    table.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What the fields every widget has do, from the guide.
fn common() -> String {
    let widgets = section("## Widgets", false);
    format!(
        "Fields of every widget:\n{}\n\n{}\n\n{}",
        fields(tables::COMMON),
        paragraph(widgets, "`rotate` turns"),
        paragraph(widgets, "Text-like widgets share"),
    )
}

fn widget(kind: &str) -> Option<String> {
    let (_, own) = tables::WIDGETS.iter().find(|(name, _)| *name == kind)?;
    if kind == "module" {
        return topic("modules", None, None);
    }
    let cells = row(section("## Widgets", false), kind);
    let said = cells.get(2).copied().unwrap_or("");
    let more = match kind {
        "list" => section("### Lists", true),
        "fan" => section("### Fans", true),
        "symbol" => section("### Weather symbols", true),
        "downloads" => section("### Downloads", true),
        _ => "",
    };
    Some(format!(
        "# widget \"{kind}\"\n{said}\n\nIts fields = their defaults (beside id, x, y and those \
         every widget has: topic \"widgets\"):\n{}{}{more}",
        fields(own),
        if more.is_empty() { "" } else { "\n\n" },
    ))
}

fn widgets() -> String {
    let doc = section("## Widgets", false);
    let mut out = String::from(
        "# Widgets\nDrawn in the list's order, later ones on top. Ask for a type by its name for \
         its fields.\n",
    );
    for (kind, _) in tables::WIDGETS {
        let cells = row(doc, kind);
        let said = beginning(cells.get(2).copied().unwrap_or(""), 170);
        out += &format!("- {kind}: {said}\n");
    }
    out + "\n" + &common()
}

/// The kinds of module, each in a line.
fn modules() -> String {
    let doc = section("## Modules", false);
    let told = info::module_info();
    let kinds = told
        .get("kinds")
        .and_then(Value::as_dict)
        .cloned()
        .unwrap_or_default();
    let mut out = String::from("# Modules\n");
    out += doc.split("\n\n").next().unwrap_or("");
    out += "\n\n```json\n\"grid\": {\"columns\": 8, \"rows\": 2},\n\"widgets\": [\n  {\"type\": \
            \"module\", \"id\": \"cpu\", \"module\": \"ring\", \"source\": \"cpu\", \"col\": 5, \
            \"row\": 0, \"cols\": 3, \"rows\": 1}\n]\n```\n\nThe kinds (their usual size in \
            cells of about half the panel's short side); ask \"module <kind>\" for one:\n";
    for (kind, _) in KINDS {
        let cells = row(doc, kind);
        let span = kinds
            .get(*kind)
            .and_then(Value::as_dict)
            .and_then(|kind| kind.get("span"))
            .map(json)
            .unwrap_or_default();
        out += &format!(
            "- {kind} {span}: {}\n",
            beginning(cells.get(1).copied().unwrap_or(""), 120)
        );
    }
    let look = paragraph(section("### Cards", true), "**The grid.**");
    let style = paragraph(section("### Cards", true), "**The look.**");
    out += "\nTheir fields:\n";
    let bullets = bullets(doc);
    out += &bullets.join("\n");
    out + "\n\n" + look + "\n\n" + style
}

fn module(kind: &str) -> Option<String> {
    let (_, name) = KINDS.iter().find(|(known, _)| *known == kind)?;
    let cells = row(section("## Modules", false), kind);
    let told = info::module_info();
    let about = told
        .get("kinds")
        .and_then(Value::as_dict)
        .and_then(|kinds| kinds.get(kind))
        .cloned()
        .unwrap_or(Value::None);
    let of_card = bullets(section("### Cards", true))
        .into_iter()
        .find(|bullet| bullet.starts_with(&format!("- **`{kind}`**")))
        .unwrap_or("");
    let (_, own) = tables::WIDGETS.iter().find(|(name, _)| *name == "module")?;
    let takes = match cells.get(2).copied().unwrap_or("") {
        "" => String::new(),
        takes => format!("\nIts own fields: {takes}"),
    };
    Some(format!(
        "# module \"{kind}\" ({name})\n{}{takes}\nWhat the app knows of it (span: its usual \
         columns and rows; items: what it shows by itself): {}\n{of_card}\n\nAll fields a module \
         can have = their defaults:\n{}",
        cells.get(1).copied().unwrap_or(""),
        json(&about),
        fields(own),
    ))
}

fn looks() -> String {
    let mut out = String::from(
        "# Looks\nA palette and a style to begin with: create_theme (look: its name) or put them \
         in theme.json as \"palette\" and \"style\". Every colour and the style may be changed.\n",
    );
    for key in lp_theme::design::looks().keys() {
        let Some((palette, style)) = info::look_theme_parts(key) else {
            continue;
        };
        out += &format!(
            "- {key}: \"palette\": {}, \"style\": {}\n",
            json(&Value::Dict(palette)),
            json(&Value::Dict(style))
        );
    }
    out + "\n" + paragraph(section("### Cards", true), "**The look.**")
}

fn colours() -> String {
    let widgets = section("## Widgets", false);
    let rules = widgets
        .find("`color_rules` change")
        .map_or("", |at| &widgets[at..]);
    format!(
        "# Colours\n{}\n{}\n\n{rules}\n\nModules paint with the palette's roles (topic \"looks\"). \
         On a panel in a room: a dark ground, one or two strong colours that mean something, the \
         rest calm; a text at 3:1 and more against what is behind it. A very bright whole ground \
         glares at night.",
        told_of(&["- Colours are"]),
        told_of(&["- `background`:"]),
    )
}

fn fonts(env: &Env) -> String {
    let look = |name: &str| match name {
        _ if name.starts_with("BarlowCondensed") => "narrow, for large figures and headings",
        _ if name.starts_with("Barlow") => "plain and round, the usual one",
        _ if name.starts_with("JetBrainsMono") => "a typewriter's, every letter as wide",
        _ if name.starts_with("LiberationSans") => "as Arial and Helvetica",
        _ => "",
    };
    let fonts: Vec<String> = env
        .builtin_fonts()
        .into_iter()
        .map(|(name, path)| {
            let wide = widths(&path).map_or(String::new(), |wide| format!("; {wide}"));
            format!("- {}{name}: {}{wide}", tables::BUILTIN_PREFIX, look(&name))
        })
        .collect();
    format!(
        "# Fonts\nThe fonts that come with Libre Panel, and about how wide a text comes out in each, in \
         parts of its font_size (letter_spacing 0, digits as in a clock or metric):\n{}\nThere is \
         none with serifs or as from a hand. The theme's \"font\" is for every text without one of \
         its own; another font is a file of the theme (add_file), named by its path \
         (\"assets/Name.ttf\"): one the person has and may use, never fetched by this program.\n{}",
        fonts.join("\n"),
        told_of(&[
            "- `font` is the default",
            "- A character the font has no glyph"
        ]),
    )
}

/// How wide some texts are in the font at `path`, as parts of its size; None where fonts
/// cannot be measured here.
fn widths(path: &std::path::Path) -> Option<String> {
    const SIZE: f64 = 200.0;
    let font = lp_text::truetype(path, SIZE, 0, "", None).ok()?;
    let wide = |text: &str| -> Option<f64> {
        let tabular = ["tnum".to_string()];
        let of = |features| font.getlength(text, "L", None, features, None).ok();
        Some(of(Some(&tabular)).or_else(|| of(None))? / SIZE)
    };
    Some(format!(
        "\"22:13\" {:.2}, \"100 %\" {:.2}, \"Wednesday\" {:.2}",
        wide("22:13")?,
        wide("100 %")?,
        wide("Wednesday")?
    ))
}

/// What a theme can do that its fields do not say by themselves.
fn tricks() -> String {
    "# Tricks\n\
     - A round thing is a rect with \"radius\" half its side; an image takes a \"radius\" too (a \
     cover as a record's label). Discs of outlines alone (\"color\": null, \"outline\": ...) make \
     grooves, a target, a porthole.\n\
     - A ring that shows no value (a rim, a bezel): a gauge with \"sensor\": \"\" and only its \
     \"background\", \"start_angle\": 0, \"end_angle\": 360. A slice of light on a disc: the same, \
     thick, over 30 degrees, in a \"background\" such as \"#ffffff0a\". Angles run clockwise from 3 \
     o'clock; a ring that closes at the top goes from -90 to 270.\n\
     - Marks around a dial: a second gauge about the same middle, \"sensor\": \"\", \
     \"background\": null, \"tick_color\" and \"ticks\": 20, which makes 21 marks, both ends too, each \
     0.6 of its \"thickness\" long.\n\
     - A needle on a straight scale (a tuner, a thermometer, a ruler): a bar with \"color\": \
     \"#00000000\", \"background\": null, and \"mark\" its own sensor, \"mark_color\", \"mark_width\": 5. \
     The scale under it is thin rects and small texts, one each (tick-0, tick-20 ...).\n\
     - A round dial with a needle is not there: a ring's lit part says the same; \"analog\" is a \
     clock's face.\n\
     - \"finish\": \"lit\" makes light, and light runs towards white: where the colour is the point \
     (amber, red) use the flat finish with \"glow\" 0.3 to 0.6.\n\
     - On a panel that moves, light runs along every ring with a value and gathers at its end, and \
     at graphs' ends: on a ring thicker than about 30 px it glares. \"animation\": {\"shine\": false} or \
     a list without \"rings\" (topic \"motion\") keeps them calm; preview_theme with \"moments\" shows it.\n\
     - A light behind a thing: a rect with a gradient to \"#00000000\" under it, or the text's own \
     \"glow\". On a light ground glow does nothing: use thin lines, weight and one dark accent.\n\
     - What is missing on a PC leaves a hole: put something plain there with \"needs\": \
     \"!gpu.load\" (a speaker's slats, a month, the disk). preview_theme with \"state\": \"bare\" says \
     where.\n\
     - A wide bar reads best as two to four blocks side by side, a tall one as blocks one under \
     another, divided by thin rects; on a round screen the widest text goes through the middle.\n\
     - A text's width: topic \"fonts\" has the measures; preview_theme with \"outlines\" says where \
     every text really is.\n\
     - @cover is the colour of the album cover on show: a ring or a line in it goes with the \
     music.\n\
     - Rows of the same (days, events, drives): one widget each with the number in its key \
     (weather.day.1.high, calendar.2.title), or a \"list\" with a pattern."
        .to_string()
}

fn motion() -> String {
    let widgets = section("## Widgets", false);
    let rows: Vec<String> = ["clock", "analog", "earth", "fan", "image"]
        .iter()
        .map(|kind| {
            let said = row(widgets, kind).get(2).copied().unwrap_or("");
            format!("- {kind}: {said}")
        })
        .collect();
    format!(
        "# Motion\nabout_this_panel says whether the panel shows motion smoothly. Where it does \
         not, it gets a picture as the readings change, and what moves stands still: a theme must \
         look right so too. preview_theme with \"moments\" shows a moving theme and says what a \
         frame costs. What moves:\n- a bar, ring or graph with \"smooth\" (the default) and a \
         metric with \"smooth\": true glide to a new reading\n{}\n{}",
        rows.join("\n"),
        told_of(&[
            "- `refresh_ms` is how often",
            "- Optional: `animation.shine`",
            "- Optional: `background.field`"
        ]),
    )
}

fn conditions() -> String {
    let widgets = section("## Widgets", false);
    let parts = [
        "`needs` shows a widget",
        "A condition may also",
        "`=` and `!=` also",
        "A theme can offer",
    ]
    .map(|words| paragraph(widgets, words));
    format!("# Conditions and switches\n{}", parts.join("\n\n"))
}

fn icons() -> String {
    format!(
        "# Icons\nFor the widget \"icon\" (line drawings, \"stroke\" their width): {}. \"weather\" \
         follows the live weather, \"link\" the network connection.",
        tables::ICON_NAMES.join(", ")
    )
}

fn panels() -> String {
    let mut out = String::from(
        "# Panels\nA theme is made for one size. On another panel Libre Panel scales it, unless \
         there is a version for that size (create_theme with version_of).\n\
         - A bar (1920×480, 9.2\"): wide and low: three or four blocks side by side, texts of 34 px \
         and more, the main number 80 px and more. Keep 40 px clear at the ends.\n\
         - A small panel (480×320, 3.5\"; 160×80, 0.96\"): two or three things, large. No text under \
         20 px at 480×320, none under 11 px at 160×80.\n\
         - A round panel (480×480): the corners are not there. Centre everything; at y 80 and y 400 \
         only the middle 350 px are visible, at y 40 and y 440 the middle 260. Rings along the rim \
         (a gauge of 450×450) use the shape; so does a clock in the middle.\n\
         - On end (480×1920): blocks one under the other.\n\
         - Edges hidden behind the frame: about_this_panel names them; the ground may run under \
         them, nothing else.\n\
         The models (display.model; size on its side; hidden strips top/right/bottom/left):\n",
    );
    for model in MODELS {
        let (w, h) = model.size("landscape");
        let hidden = model.hidden_edges("landscape");
        out += &format!("- {}: {}, {w}×{h}", model.id, model.label());
        if hidden.iter().any(|n| *n > 0) {
            let [t, r, b, l] = hidden;
            out += &format!(", hidden {t}/{r}/{b}/{l}");
        }
        out.push('\n');
    }
    out
}

fn start(size: Option<(i64, i64)>, round: bool) -> String {
    let (example, told) = match size {
        _ if round => (ROUND, "for a round panel of 480×480"),
        Some((w, h)) if w >= 3 * h => (BAR, "for a bar of 1920×480"),
        Some((w, h)) if w == h => (ROUND, "for a square panel"),
        Some((w, h)) if h > w => (
            SMALL,
            "for a panel of 480×320; yours stands on end: blocks like these one under another",
        ),
        _ => (
            SMALL,
            "for a panel of 480×320; use your panel's own size and room",
        ),
    };
    format!(
        "# How to make a theme\n\
         1. about_this_panel: its size, round or not, hidden edges, whether motion is smooth. Ask \
         the person what they like if they have not said it: the mood, the colours, what they want \
         to see, one thing that is large.\n\
         2. Decide the idea before the widgets: one ground, one or two accent colours, one or two \
         fonts, one thing that is large and the rest smaller around it. Few widgets, well placed, \
         look better than many.\n\
         3. create_theme with the whole theme_json. Look at the picture it answers with.\n\
         4. Correct with edit_theme: what overlaps, is cut off, too small or too faint; then what \
         does not look like the person's words. Use preview_theme with \"area\" for a close look and \
         with \"outlines\" to see which box is whose and where each text really ends.\n\
         5. preview_theme in the states idle, hot and bare (a PC without most readings: fill the holes \
         it names), and music or game if the theme shows them; where the panel moves smoothly, once \
         with \"moments\" too.\n\
         6. show_on_panel, tell the person, change what they say; put_back if they want the old one.\n\
         \n\
         Good to know:\n\
         - Pixels from the top left. x, y is a widget's top left corner; of a text (text, metric, \
         clock, weather, countdown) the top of its line and, with \"align\", its left end, middle or \
         right end. A line is about 1.2 times font_size high, its capitals and \
         digits from 0.25 to 0.85 of that.\n\
         - Texts and numbers change their width: \"100 %\", \"Wednesday, 30 September\", a long \
         song title. Leave room or set max_width (it shrinks the text, or cuts it with \"fit\": \
         \"ellipsis\").\n\
         - A PC may not have every reading: put \"needs\": \"gpu.load\" on every widget of the \
         graphics card, hide_if_missing on what stands alone, and something else in its place with \
         \"needs\": \"!media.title\".\n\
         - A number in a ring: a gauge, and a metric with \"align\": \"center\" at the ring's middle \
         x, its y the middle less 0.65 times font_size.\n\
         - Modules (topic \"modules\") are whole blocks that lay themselves out: quick and good for \
         weather, music, calendars; plain widgets give a look of its own. Both mix. With modules or a \
         grid a gradient of the palette's bg and bg2 is laid over \"background\" unless \"style\": \
         {{\"backdrop\": \"flat\"}}.\n\
         - Texts in the panel's language: \"translate\": true for Libre Panel's own words; weekdays \
         and months of a clock are in it by themselves. Write other labels in the person's language.\n\
         \n\
         More: \"tricks\" (needles, scales, discs, holes), then the types you use. Topics of \
         theme_guide: {}; and the name of any widget type or \"module <kind>\".\n\
         \n\
         A whole theme {told}, to learn the form from, not to copy its look:\n```json\n{}\n```",
        TOPICS.join(", "),
        lines(example.trim())
    )
}

/// One topic's text; None for one there is not.
fn topic(
    name: &str,
    env: Option<&Env>,
    panel: Option<(Option<(i64, i64)>, bool)>,
) -> Option<String> {
    let doc = |title: &str, heading: &str, whole: bool| {
        Some(format!("# {title}\n{}", section(heading, whole)))
    };
    match name {
        "start" => {
            let (size, round) = panel.unwrap_or((None, false));
            Some(start(size, round))
        }
        "tricks" => Some(tricks()),
        "format" => doc("theme.json", "## theme.json", false),
        "widgets" => Some(widgets()),
        "modules" => Some(modules()),
        "cards" => doc("Cards and slots of cards", "### Cards", true),
        "looks" => Some(looks()),
        "colours" | "colors" => Some(colours()),
        "fonts" => env.map(fonts),
        "icons" => Some(icons()),
        "motion" => Some(motion()),
        "finish" => Some(format!(
            "# Look and finish\n{}\n\n## Facets\n{}",
            section("## Look and finish", true),
            section("### Facets", true)
        )),
        "facets" => doc("Facets", "### Facets", true),
        "formats" => doc("Format strings", "## Format strings", true),
        "conditions" | "needs" | "switches" => Some(conditions()),
        "lists" => doc("Lists", "### Lists", true),
        "panels" => Some(panels()),
        "messages" => Some(format!(
            "# Messages (\"toast\")\n{}",
            told_of(&["- Optional: `\"toast\"`", "- The band ("])
        )),
        other => match other.strip_prefix("module ") {
            Some(kind) => module(kind.trim()),
            None => {
                widget(other.strip_prefix("widget ").unwrap_or(other)).or_else(|| module(other))
            }
        },
    }
}

/// A piece of a long text: the `n`th (from 1) of at most PIECE characters, cut between lines,
/// and how many there are.
fn piece(text: &str, n: usize) -> Option<(String, usize)> {
    let mut pieces = vec![String::new()];
    for line in text.split_inclusive('\n') {
        let now = pieces.last_mut().expect("one");
        if !now.is_empty() && now.chars().count() + line.chars().count() > PIECE {
            pieces.push(line.to_string());
        } else {
            now.push_str(line);
        }
    }
    let count = pieces.len();
    Some((pieces.into_iter().nth(n.checked_sub(1)?)?, count))
}

/// The answer to `topics` for a panel of that size (round or not); Err: a topic that is none.
pub fn told(
    topics: &[String],
    env: &Env,
    panel: (Option<(i64, i64)>, bool),
) -> Result<String, String> {
    let mut out = String::new();
    let mut left = Vec::new();
    for asked in topics {
        let name = asked.trim().to_lowercase();
        let (name, n) = match name.rsplit_once('/') {
            Some((name, n)) if n.parse::<usize>().is_ok() => {
                (name.trim().to_string(), n.parse().unwrap_or(1))
            }
            _ => (name, 1),
        };
        let Some(text) = topic(&name, Some(env), Some(panel)) else {
            let types = tables::WIDGETS.iter().map(|(name, _)| *name);
            let kinds = KINDS.iter().map(|(kind, _)| *kind);
            let near = super::themes::near(&name, TOPICS.iter().copied().chain(types).chain(kinds));
            let named: String = asked.chars().take(80).collect();
            return Err(format!(
                "there is no topic {}{} Topics: {}; every widget type; \"module <kind>\"",
                lp_py::repr(&named),
                near.map_or(".".into(), |near| format!(", did you mean \"{near}\"?")),
                TOPICS.join(", ")
            ));
        };
        let Some((part, count)) = piece(&plain(&text), n) else {
            return Err(format!("{name} has no part {n}"));
        };
        if !out.is_empty() && out.chars().count() + part.chars().count() > ANSWER {
            left.push(asked.clone());
            continue;
        }
        if !out.is_empty() {
            out += "\n\n---\n\n";
        }
        out += part.trim_end();
        if count > n {
            out += &format!(
                "\n\n(part {n} of {count}: ask for \"{name}/{}\" to go on)",
                n + 1
            );
        }
    }
    if !left.is_empty() {
        out += &format!(
            "\n\n---\n\nToo much for one answer, ask again for: {}",
            left.join(", ")
        );
    }
    Ok(out)
}

/// The words of a theme.json's start for an empty theme in the look `look` on a panel of `size`.
pub fn empty_theme(name: &str, look: &str, display: Dict) -> Result<Dict, String> {
    let Some((palette, style)) = info::look_theme_parts(look) else {
        let known: Vec<String> = lp_theme::design::looks().keys().cloned().collect();
        return Err(format!(
            "there is no look {}: {}",
            lp_py::repr(look),
            known.join(", ")
        ));
    };
    let mut background = Dict::default();
    background.insert("color".into(), Value::from("@bg"));
    Ok(super::table([
        ("format", Value::from(tables::THEME_FORMAT)),
        ("name", Value::from(name)),
        ("author", Value::from("")),
        ("license", Value::from("CC-BY-4.0")),
        ("description", Value::from("")),
        ("display", Value::Dict(display)),
        ("palette", Value::Dict(palette)),
        ("font", Value::from(tables::DEFAULT_FONT)),
        ("background", Value::Dict(background)),
        ("style", Value::Dict(style)),
        ("widgets", Value::List(Vec::new())),
    ]))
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

    fn one(topic: &str) -> String {
        let told = told(&[topic.to_string()], &env(), (Some((1920, 480)), false));
        told.unwrap_or_else(|why| panic!("{topic}: {why}"))
    }

    #[test]
    fn every_topic_widget_and_module_has_its_words() {
        for topic in TOPICS {
            let said = one(topic);
            let long = said.chars().count();
            assert!(
                long > 300 && long < PIECE + 100,
                "{topic}: {long} characters"
            );
            // (nothing of the guide looked for and not found, no link left over)
            assert!(!said.contains("]("), "{topic}");
            assert!(
                !said.contains("\n\n\n\n"),
                "{topic}: a part that is missing: {said}"
            );
        }
        for (kind, table) in tables::WIDGETS.iter().filter(|(kind, _)| *kind != "module") {
            let said = one(kind);
            for field in *table {
                assert!(
                    said.contains(&format!("- {}: ", field.name)),
                    "{kind}.{}",
                    field.name
                );
            }
            let row = row(section("## Widgets", false), kind);
            assert_eq!(row.len(), 3, "{kind} has a row in docs/THEMES.md");
            assert!(one("widgets").contains(&format!("- {kind}: ")), "{kind}");
        }
        let listed = one("modules");
        for (kind, _) in KINDS {
            assert!(listed.contains(&format!("- {kind} [")), "{kind}");
            assert_eq!(row(section("## Modules", false), kind).len(), 3, "{kind}");
            let said = one(&format!("module {kind}"));
            assert!(said.len() > 500 && said.contains("- items: "), "{kind}");
            assert!(!said.contains(" to go on)"), "{kind}: {said}");
        }
    }

    #[test]
    fn a_checkout_with_windows_line_ends_reads_the_same() {
        let windows = lines(DOC).replace('\n', "\r\n");
        assert_eq!(lines(&windows), doc());
        assert!(!doc().contains('\r') && !one("start").contains('\r'));
    }

    #[test]
    fn a_long_topic_comes_in_parts_and_a_wrong_one_is_named() {
        let first = one("cards");
        assert!(first.contains("ask for \"cards/2\" to go on"), "{first}");
        assert!(one("cards/2").chars().count() > 300);
        let ask = |topics: &[&str]| {
            let topics: Vec<String> = topics.iter().map(|t| t.to_string()).collect();
            told(&topics, &env(), (None, false))
        };
        let many = ask(&["format", "widgets", "modules", "cards", "finish"]).expect("the guide");
        assert!(
            many.chars().count() <= ANSWER + 200,
            "{}",
            many.chars().count()
        );
        assert!(many.contains("ask again for: "));
        let wrong = ask(&["guage"]).expect_err("no topic");
        assert!(wrong.contains("did you mean \"gauge\"?"), "{wrong}");
        assert!(ask(&["cards/99"]).is_err() && ask(&["cards/0"]).is_err());
    }

    #[test]
    fn the_examples_are_themes_without_a_warning() {
        for text in [BAR, SMALL, ROUND] {
            let data = lp_py::json::loads(text).expect("JSON");
            let theme = lp_theme::parse_theme(&data, None, &env()).expect("a theme");
            assert_eq!(theme.warnings, Vec::<String>::new());
            lp_theme::limits::check(&theme, &env()).expect("within the bounds");
        }
        for look in lp_theme::design::looks().keys() {
            let mut display = Dict::default();
            display.insert("width".into(), Value::int(480));
            display.insert("height".into(), Value::int(320));
            let data = empty_theme("x", look, display).expect("a look");
            lp_theme::parse_theme(&Value::Dict(data), None, &env()).expect("a theme");
        }
        assert!(empty_theme("x", "none", Dict::default()).is_err());
    }
}
