//! The person's own themes for the assistant's tools: which of them may be changed, a change
//! written whole or not at all, the versions before kept, and pictures and fonts added.
//!
//! What the assistant writes is input like any other: a theme's name leads nowhere but into
//! the themes folder, no link is followed out of it, and every theme.json is read, checked
//! and held to bounds (lp_theme's `limits`) before it replaces the one that was there.

use std::path::{Path, PathBuf};

use lp_py::json::Dumps;
use lp_py::{Dict, Value};
use lp_theme::tables;
use lp_theme::versions::{self, Places};
use lp_theme::{Env, Theme};

/// a theme.json from an assistant is at most this long (the largest built-in one: 47 KB)
pub const JSON_MOST: usize = 512 * 1024;
/// a picture or a font for a theme, as the app takes it (server.rs)
pub const FILE_MOST: u64 = 10 * 1024 * 1024;
/// files a theme's folder may hold before no more is added
const FILES_MOST: usize = 200;
/// the pixels of a picture for a theme: more than any panel shows
const PICTURE_MOST: usize = 40_000_000;
/// the folder of the versions before, in the settings folder, and how many are kept of a theme
pub const HISTORY: &str = "theme-history";
const KEPT: usize = 10;
/// the version that undo_theme took back, kept beside them
const UNDONE: &str = "undone.json";

const THEME_FILENAME: &str = tables::THEME_FILENAME;
const REPLACE_TRIES: usize = 20;

/// The file itself, or where it is a link the one it leads to: that is written, and the link
/// stays, as in a home folder kept in a repository. With the highest rights no link is
/// followed (whoever can lay one could have any file written so): it gives way to a file.
pub fn behind_link(file: &Path) -> Result<PathBuf, String> {
    let link = std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink());
    match link && !lp_devices::rights::elevated() {
        true => {
            std::fs::canonicalize(file).map_err(|why| lp_theme::model::os_error_of(&why, file).1)
        }
        false => Ok(file.to_path_buf()),
    }
}

/// `bytes` written beside `file` and put in its place (on Windows again where a reader has it
/// open just then), with the rights the file had; behind a link, see [`behind_link`].
pub fn write_whole(file: &Path, bytes: &[u8]) -> Result<(), String> {
    let file = behind_link(file)?;
    let file = file.as_path();
    let said = |why: std::io::Error| lp_theme::model::os_error_of(&why, file).1;
    let mut name = std::ffi::OsString::from(".");
    name.push(file.file_name().unwrap_or_default());
    name.push(format!(".{}.tmp", std::process::id()));
    let part = file.with_file_name(name);
    // (a folder of the user's while this runs with the highest rights: lp_rights::not_followed)
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    lp_devices::rights::not_followed(&mut open)
        .open(&part)
        .and_then(|mut made| std::io::Write::write_all(&mut made, bytes))
        .map_err(said)?;
    if let Ok(there) = std::fs::metadata(file) {
        let _ = std::fs::set_permissions(&part, there.permissions());
    }
    for attempt in 1.. {
        match std::fs::rename(&part, file) {
            Ok(()) => break,
            Err(why)
                if why.kind() == std::io::ErrorKind::PermissionDenied
                    && attempt < REPLACE_TRIES =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(why) => {
                let _ = std::fs::remove_file(&part);
                return Err(said(why));
            }
        }
    }
    Ok(())
}

/// Names Windows gives to devices: no folder is called so there, and a settings folder may
/// move to a Windows PC.
fn device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let numbered = |of: &str| {
        (stem.strip_prefix(of)).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
}

/// Whether `id` may be a theme's (its folder's name).
pub fn valid_id(id: &str) -> bool {
    lp_theme::model::valid_theme_name(id) && !id.ends_with(['.', '\n']) && !device_name(id)
}

/// The themes installed from the community's list (their folders).
pub fn from_community(places: &Places) -> Dict {
    crate::community::installed(&places.user)
}

/// Whose a theme is, for the lists: "own", "community", "built-in" or "plugin".
pub fn whose(id: &str, source: &str, community: &Dict) -> &'static str {
    match source {
        "user" if community.contains_key(id) => "community",
        "user" => "own",
        "plugin" => "plugin",
        _ => "built-in",
    }
}

/// The folder of the person's own theme `id`, to be changed; Err: why it is not.
pub fn own(id: &str, places: &Places) -> Result<PathBuf, String> {
    let named = lp_py::repr(&id.chars().take(80).collect::<String>());
    if !valid_id(id) {
        return Err(format!("{named} is no theme's id: list_themes has them"));
    }
    let folder = places.user.join(id);
    if !folder.join(THEME_FILENAME).is_file() {
        return Err(match versions::find_theme(id, places) {
            Ok(_) => format!(
                "{named} comes with Libre Panel or a plugin and is never changed. Make a copy \
                 with create_theme (from: {named}) and change that."
            ),
            Err(_) => format!("there is no theme {named}: list_themes has them"),
        });
    }
    if from_community(places).contains_key(id) {
        return Err(format!(
            "{named} is a community theme, installed from the list: a change would be lost with \
             its next update. Make a copy with create_theme (from: {named}) and change that."
        ));
    }
    // (a link to a folder or a file elsewhere: what is there is not the themes folder's)
    let plain = |path: &Path, folder: bool| {
        std::fs::symlink_metadata(path).is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() })
    };
    if !plain(&folder, true) || !plain(&folder.join(THEME_FILENAME), false) {
        return Err(format!(
            "{named} is a link to a place outside the themes folder and is left alone"
        ));
    }
    Ok(folder)
}

/// The theme.json of `folder` as it is written, and read.
pub fn read(folder: &Path) -> Result<(Vec<u8>, Dict), String> {
    let file = folder.join(THEME_FILENAME);
    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
    if size > 2 * 1024 * 1024 {
        return Err("its theme.json is larger than 2 MB".into());
    }
    let bytes = std::fs::read(&file).map_err(|why| lp_theme::model::os_error_of(&why, &file).1)?;
    let text = lp_theme::paths::read_text(&bytes)?;
    match lp_py::json::loads(&text) {
        Ok(Value::Dict(data)) => Ok((bytes, data)),
        Ok(_) => Err("its theme.json holds no object".into()),
        Err(why) => Err(format!("its theme.json is broken: {why}")),
    }
}

/// `data` as a theme in `folder`, checked: read by the validator, within the bounds.
pub fn checked(data: &Dict, folder: &Path, env: &Env) -> Result<Theme, String> {
    let theme = lp_theme::parse_theme(&Value::Dict(data.clone()), Some(folder), env)
        .map_err(|why| why.msg)?;
    lp_theme::limits::check(&theme, env)?;
    Ok(theme)
}

fn json_of(data: &Dict) -> Result<String, String> {
    let text = lp_py::json::dumps(&Value::Dict(data.clone()), &Dumps::file(2)) + "\n";
    match text.len() > JSON_MOST {
        true => Err(format!(
            "a theme.json of {} KB, at most {} KB",
            text.len() / 1024,
            JSON_MOST / 1024
        )),
        false => Ok(text),
    }
}

/// The time now as a version's file is named: `2026-12-22 14.03.22.417`.
fn stamp() -> String {
    let now = crate::share::now();
    let [y, mo, d, h, mi, s] = crate::share::local_time(now);
    let milli = (now.fract() * 1000.0) as u32;
    format!("{y:04}-{mo:02}-{d:02} {h:02}.{mi:02}.{s:02}.{milli:03}")
}

/// The name of the version kept after `last`: `now`, or where that is not later (two changes
/// in a millisecond, a clock set back, as each autumn) the last one's with a number more, so
/// that the names stay in the order the versions were kept.
fn next_name(last: Option<&str>, now: String) -> String {
    let Some(last) = last.filter(|last| *last >= now.as_str()) else {
        return now;
    };
    let long = now.len();
    let (time, n) = last.split_at(last.len().min(long));
    let n = n.trim_start_matches('.').parse::<u32>().unwrap_or(0);
    format!("{time}.{:04}", n + 1)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// The versions kept of `id`, the oldest first.
pub fn history(settings: &Path, id: &str) -> Vec<PathBuf> {
    let folder = settings.join(HISTORY).join(id);
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.ends_with(".json") && name.starts_with(|c: char| c.is_ascii_digit())
        })
        .collect();
    found.sort_by_key(|path| stem(path));
    found
}

/// The theme.json `bytes` of `id` kept as a version before, the oldest beyond KEPT let go.
fn keep(settings: &Path, id: &str, bytes: &[u8]) -> Result<(), String> {
    let before = history(settings, id);
    let last = before.last().and_then(|last| std::fs::read(last).ok());
    if last.is_some_and(|last| last == bytes) {
        return Ok(());
    }
    let folder = settings.join(HISTORY).join(id);
    let said = |why: std::io::Error| format!("the version before cannot be kept: {why}");
    std::fs::create_dir_all(&folder).map_err(said)?;
    let name = next_name(before.last().map(|last| stem(last)).as_deref(), stamp());
    std::fs::write(folder.join(format!("{name}.json")), bytes).map_err(said)?;
    let much = (before.len() + 1).saturating_sub(KEPT);
    for old in &before[..much] {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// The person's own theme `id` changed to `data`, the version before kept. The theme as read.
pub fn save(
    settings: &Path,
    id: &str,
    data: &Dict,
    places: &Places,
    env: &Env,
) -> Result<Theme, String> {
    let folder = own(id, places)?;
    let theme = checked(data, &folder, env)?;
    let text = json_of(data)?;
    let file = folder.join(THEME_FILENAME);
    let before = std::fs::read(&file).map_err(|why| why.to_string())?;
    if before != text.as_bytes() {
        keep(settings, id, &before)?;
        write_whole(&file, text.as_bytes())?;
    }
    Ok(theme)
}

/// The version before of the person's own theme `id` in its place again (when it was kept);
/// the one it replaces is kept as `undone.json` beside the others.
pub fn undo(settings: &Path, id: &str, places: &Places, env: &Env) -> Result<String, String> {
    let folder = own(id, places)?;
    let versions = history(settings, id);
    let Some(last) = versions.last() else {
        return Err(format!("no earlier version of {} is kept", lp_py::repr(id)));
    };
    let bytes = std::fs::read(last).map_err(|why| why.to_string())?;
    let readable = lp_theme::paths::read_text(&bytes)
        .ok()
        .and_then(|text| lp_py::json::loads(&text).ok());
    let Some(Value::Dict(data)) = readable else {
        return Err(format!("{} cannot be read", last.display()));
    };
    checked(&data, &folder, env)?;
    let file = folder.join(THEME_FILENAME);
    let now = std::fs::read(&file).map_err(|why| why.to_string())?;
    let undone = settings.join(HISTORY).join(id).join(UNDONE);
    std::fs::write(&undone, now).map_err(|why| why.to_string())?;
    write_whole(&file, &bytes)?;
    let _ = std::fs::remove_file(last);
    let name = stem(last);
    let left = versions.len() - 1;
    Ok(format!(
        "{} is as it was before its last change (kept {name}); {left} earlier version{} left.",
        lp_py::repr(id),
        if left == 1 { " is" } else { "s are" }
    ))
}

/// A new theme of the person's in a folder of its own, with the pictures and fonts of the
/// theme `from` where it is a copy: written whole or not at all. Its id (its folder's name).
pub fn create(
    settings: &Path,
    wanted: &str,
    data: &Dict,
    from: Option<&Path>,
    places: &Places,
    env: &Env,
) -> Result<(String, Theme), String> {
    let id = crate::share::free_name(wanted, &places.user, places);
    if !valid_id(&id) {
        return Err(format!("{} cannot be a theme's id", lp_py::repr(&id)));
    }
    let text = json_of(data)?;
    // (hidden: no list shows it while it is made)
    let part = places
        .user
        .join(format!(".new-{id}-{}", std::process::id()));
    let made = (|| {
        std::fs::create_dir_all(&part).map_err(|why| why.to_string())?;
        if let Some(from) = from {
            let source = Value::Dict(data.clone());
            for file in crate::share::referenced_files(from, &source) {
                let to = part.join(&file);
                if let Some(folder) = to.parent() {
                    std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
                }
                std::fs::copy(from.join(&file), &to).map_err(|why| format!("{file}: {why}"))?;
            }
        }
        let theme = checked(data, &part, env)?;
        std::fs::write(part.join(THEME_FILENAME), &text).map_err(|why| why.to_string())?;
        std::fs::rename(&part, places.user.join(&id)).map_err(|why| why.to_string())?;
        Ok(theme)
    })();
    match made {
        Ok(mut theme) => {
            theme.root = Some(places.user.join(&id));
            // (versions of another theme that had the name before are not this one's)
            let old = settings.join(HISTORY).join(&id);
            if old.is_dir() {
                let aside = settings.join(HISTORY).join(format!("{id} {}", stamp()));
                let _ = std::fs::rename(&old, aside);
            }
            Ok((id, theme))
        }
        Err(why) => {
            let _ = std::fs::remove_dir_all(&part);
            Err(why)
        }
    }
}

// -- changes ---------------------------------------------------------------------------------------

/// The nearest of `known` to a word that is none of them (a letter wrong, left out, swapped).
pub fn near<'a>(word: &str, known: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let word: Vec<char> = word.to_lowercase().chars().take(60).collect();
    let distance = |other: &str| {
        let other: Vec<char> = other.to_lowercase().chars().collect();
        let mut row: Vec<usize> = (0..=other.len()).collect();
        for (i, a) in word.iter().enumerate() {
            let mut corner = row[0];
            row[0] = i + 1;
            for (j, b) in other.iter().enumerate() {
                let changed = corner + usize::from(a != b);
                corner = row[j + 1];
                row[j + 1] = changed.min(row[j] + 1).min(corner + 1);
            }
        }
        row[other.len()]
    };
    let most = (word.len() / 3).max(2);
    known
        .into_iter()
        .map(|other| (distance(other), other))
        .filter(|(far, _)| *far <= most)
        .min_by_key(|(far, _)| *far)
        .map(|(_, other)| other)
}

/// The fields a widget of `kind` has, the common ones too; None for a plugin's type or none.
pub fn fields_of(kind: &str) -> Option<Vec<&'static str>> {
    let (_, own) = tables::WIDGETS.iter().find(|(name, _)| *name == kind)?;
    let common = tables::COMMON.iter();
    Some(own.iter().chain(common).map(|field| field.name).collect())
}

/// The parts of a theme.json beside its widgets.
const THEME_FIELDS: [&str; 16] = [
    "name",
    "author",
    "license",
    "description",
    "collection",
    "display",
    "palette",
    "font",
    "background",
    "refresh_ms",
    "animation",
    "grid",
    "style",
    "look",
    "toast",
    "switches",
];

/// What widgets are called: their ids, those without one by the name the app gives them.
fn ids(widgets: &[Value]) -> Vec<String> {
    let id = |(i, widget): (usize, &Value)| {
        let of = |key: &str| widget.as_dict().and_then(|w| w.get(key)).map(Value::str);
        match of("id").filter(|id| !id.is_empty()) {
            Some(id) => id,
            None => format!("{}-{}", of("type").unwrap_or_default(), i + 1),
        }
    };
    widgets.iter().enumerate().map(id).collect()
}

fn position(widgets: &[Value], id: &str) -> Result<usize, String> {
    let known = ids(widgets);
    if let Some(at) = known.iter().position(|known| known == id) {
        return Ok(at);
    }
    let named = lp_py::repr(&id.chars().take(80).collect::<String>());
    let hint = match near(id, known.iter().map(String::as_str)) {
        Some(near) => format!(", but {}", lp_py::repr(near)),
        None => format!(
            "; its widgets: {}",
            known
                .iter()
                .take(40)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    Err(format!("the theme has no widget {named}{hint}"))
}

/// Fields set in `into` as `given` has them; null takes one out, so that its default holds.
fn merge(into: &mut Dict, given: &Dict) {
    for (key, value) in given {
        match value {
            Value::None => drop(into.shift_remove(key)),
            other => drop(into.insert(key.clone(), other.clone())),
        }
    }
}

fn known_fields(kind: &str, given: &Dict) -> Result<(), String> {
    let Some(known) = fields_of(kind) else {
        return Ok(()); // (a plugin's widget: its plugin knows)
    };
    for key in given.keys().filter(|key| *key != "type") {
        if known.contains(&key.as_str()) {
            continue;
        }
        let named = lp_py::repr(&key.chars().take(80).collect::<String>());
        let hint = match near(key, known.iter().copied()) {
            Some(near) => format!(", did you mean {}?", lp_py::repr(near)),
            None => format!("; it has {}", known.join(", ")),
        };
        return Err(format!("a {kind} has no field {named}{hint}"));
    }
    Ok(())
}

/// One change of `edit_theme` made in `data`; what it did, in a few words.
fn change(data: &mut Dict, change: &Value) -> Result<String, String> {
    const FORMS: &str = "a change is one of {\"widget\": id, \"set\": {field: value}}, {\"add\": \
                         {widget}}, {\"remove\": id}, {\"theme\": {part: value}}";
    let Value::Dict(change) = change else {
        return Err(FORMS.into());
    };
    let known = ["widget", "set", "add", "remove", "theme", "before", "after"];
    if let Some(other) = change.keys().find(|key| !known.contains(&key.as_str())) {
        let named = other.chars().take(80).collect::<String>();
        return Err(format!("{} is unknown here: {FORMS}", lp_py::repr(&named)));
    }
    let heads = ["widget", "add", "remove", "theme"];
    let mut heads = heads.iter().filter(|key| change.contains_key(**key));
    let (Some(&head), None) = (heads.next(), heads.next()) else {
        return Err(format!("one thing at a time: {FORMS}"));
    };
    let table_at = |key: &str| match change.get(key) {
        Some(Value::Dict(table)) => Ok(table),
        _ => Err(format!("\"{key}\" is an object: {FORMS}")),
    };
    if head == "theme" {
        let parts = table_at("theme")?;
        for (key, value) in parts {
            if !THEME_FIELDS.contains(&key.as_str()) {
                let named = lp_py::repr(&key.chars().take(80).collect::<String>());
                let hint = match key.as_str() {
                    "widgets" => "; change the widgets one by one, or use write_theme".to_string(),
                    _ => format!("; it has {}", THEME_FIELDS.join(", ")),
                };
                return Err(format!("a theme has no part {named} to set{hint}"));
            }
            match (data.get_mut(key), value) {
                (Some(Value::Dict(there)), Value::Dict(given)) => merge(there, given),
                (_, Value::None) => drop(data.shift_remove(key)),
                (_, value) => drop(data.insert(key.clone(), value.clone())),
            }
        }
        let parts: Vec<&str> = parts.keys().map(String::as_str).collect();
        return Ok(format!("theme: {}", parts.join(", ")));
    }
    let widgets = data
        .entry("widgets".into())
        .or_insert_with(|| Value::List(Vec::new()));
    let Value::List(widgets) = widgets else {
        return Err("the theme's \"widgets\" is no list".into());
    };
    let as_id = |key: &str| match change.get(key) {
        Some(Value::Str(id)) => Ok(id.clone()),
        _ => Err(format!("\"{key}\" is a widget's id: {FORMS}")),
    };
    // where it goes: later in the list is on top
    let place =
        |widgets: &[Value]| match (change.contains_key("before"), change.contains_key("after")) {
            (true, true) => Err("before or after, not both".to_string()),
            (true, _) => position(widgets, &as_id("before")?).map(Some),
            (_, true) => position(widgets, &as_id("after")?).map(|at| Some(at + 1)),
            _ => Ok(None),
        };
    // (a name that hangs on the place in the list is written down before the list changes)
    let name_all = |widgets: &mut [Value]| {
        let named = ids(widgets);
        for (widget, id) in widgets.iter_mut().zip(named) {
            if let Value::Dict(widget) = widget {
                if !widget.get("id").is_some_and(Value::truthy) {
                    widget.insert("id".into(), Value::Str(id));
                }
            }
        }
    };
    match head {
        "add" => {
            let widget = table_at("add")?;
            let kind = widget.get("type").and_then(Value::as_str).unwrap_or("");
            if fields_of(kind).is_none() && !kind.contains('.') {
                let types: Vec<&str> = tables::WIDGETS.iter().map(|(name, _)| *name).collect();
                return Err(format!(
                    "a widget to add names its type, one of {}",
                    types.join(", ")
                ));
            }
            known_fields(kind, widget)?;
            name_all(widgets);
            let mut widget = widget.clone();
            if !widget.get("id").is_some_and(Value::truthy) {
                let taken = ids(widgets);
                let free = (1..)
                    .map(|n| format!("{kind}-{n}"))
                    .find(|id| !taken.contains(id));
                widget.insert("id".into(), Value::Str(free.unwrap_or_default()));
            }
            let id = widget["id"].str();
            if ids(widgets).contains(&id) {
                return Err(format!(
                    "the theme has a widget {} already",
                    lp_py::repr(&id)
                ));
            }
            let at = place(widgets)?.unwrap_or(widgets.len());
            widgets.insert(at, Value::Dict(widget));
            Ok(format!("added {id}"))
        }
        "remove" => {
            let id = as_id("remove")?;
            let at = position(widgets, &id)?;
            name_all(widgets);
            widgets.remove(at);
            Ok(format!("removed {id}"))
        }
        _ => {
            let id = as_id("widget")?;
            let at = position(widgets, &id)?;
            let mut done = format!("{id}: ");
            if change.contains_key("set") {
                let given = table_at("set")?;
                let Value::Dict(widget) = &mut widgets[at] else {
                    return Err(format!("{id} is no object in the theme"));
                };
                let kind = widget.get("type").map(Value::str).unwrap_or_default();
                if given.get("type").is_some_and(|new| new.str() != kind) {
                    return Err(format!(
                        "{id} is a {kind}: to make another kind of it, remove it and add one"
                    ));
                }
                known_fields(&kind, given)?;
                merge(widget, given);
                let set: Vec<&str> = given.keys().map(String::as_str).collect();
                done += &set.join(", ");
            } else if !change.contains_key("before") && !change.contains_key("after") {
                return Err(format!("what to set of {id}? {FORMS}"));
            }
            if change.contains_key("before") || change.contains_key("after") {
                let to = place(widgets)?.unwrap_or(widgets.len());
                name_all(widgets);
                let widget = widgets.remove(at);
                widgets.insert(if to > at { to - 1 } else { to }, widget);
                done += " (moved in the list)";
            }
            Ok(done)
        }
    }
}

/// All `changes` made in `data`, in their order, or none: Err names the first that cannot be.
pub fn edited(data: &Dict, changes: &[Value]) -> Result<(Dict, Vec<String>), String> {
    let mut data = data.clone();
    let mut done = Vec::new();
    for (i, one) in changes.iter().enumerate() {
        let made = change(&mut data, one).map_err(|why| format!("changes[{i}]: {why}"))?;
        done.push(made);
    }
    Ok((data, done))
}

// -- files -----------------------------------------------------------------------------------------

/// A file's name for the theme's `assets` folder, made of the one it had.
fn asset_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                true => c,
                false => '-',
            },
        )
        .collect();
    let plain = plain.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
    let (stem, ending) = plain.rsplit_once('.').unwrap_or((plain, ""));
    let stem: String = stem.chars().take(60).collect();
    let stem = stem.trim_end_matches(['.', '-']);
    let stem = if stem.is_empty() || device_name(stem) {
        "file"
    } else {
        stem
    };
    format!("{stem}.{}", ending.to_ascii_lowercase())
}

/// The size a picture says it has at its head, before it is decoded (a small file may hold a
/// picture of hundreds of megabytes); None where it says none here.
fn picture_size(bytes: &[u8]) -> Option<(usize, usize)> {
    let two = |at: usize, big: bool| {
        let pair: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
        let n = if big {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        };
        Some(usize::from(n))
    };
    let four = |at: usize| {
        let four: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four) as usize)
    };
    if bytes.starts_with(b"\x89PNG") {
        return Some((four(16)?, four(20)?));
    }
    if bytes.starts_with(b"GIF8") {
        return Some((two(6, false)?, two(8, false)?));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(12..16) == Some(b"VP8X") {
        let three = |at: usize| {
            let b = bytes.get(at..at + 3)?;
            Some(usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16)
        };
        return Some((three(24)? + 1, three(27)? + 1));
    }
    if !bytes.starts_with(b"\xff\xd8") {
        return None; // (a plain WebP: 16383 a side at most)
    }
    // a JPEG's segments, up to the frame's
    let mut at = 2;
    while bytes.get(at) == Some(&0xff) {
        let mark = *bytes.get(at + 1)?;
        match mark {
            0xff => at += 1,
            0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&mark) => {
                return Some((two(at + 7, true)?, two(at + 5, true)?));
            }
            _ => at += 2 + two(at + 2, true)?.max(2),
        }
    }
    None
}

/// Whether `bytes` is a picture or a font of the kind `name` says, decoded once as the panel
/// would read it; what it is, in words.
pub fn looked_at(name: &str, bytes: &[u8]) -> Result<String, String> {
    of_a_kind(name)?;
    if !crate::share::what_it_says(name, bytes) {
        return Err("the file is not of the kind its name says".into());
    }
    if ends(name, &FONTS) {
        let font = lp_text::Font::from_bytes(bytes.to_vec(), 24.0, 0, "", None)
            .map_err(|why| format!("the font cannot be read: {why}"))?;
        let (family, style) = font.getname();
        return Ok(format!(
            "a font: {} {}",
            family.unwrap_or_default(),
            style.unwrap_or_default()
        ));
    }
    if let Some((w, h)) = picture_size(bytes) {
        if w.saturating_mul(h) > PICTURE_MOST {
            return Err(format!(
                "a picture of {w}×{h} pixels, more than a panel can use: make it smaller first"
            ));
        }
    }
    let picture = lp_decode::open(bytes, lp_pixels::Mode::RGBA)
        .map_err(|why| format!("the picture cannot be read: {}", why.text("the file")))?;
    Ok(format!(
        "a picture, {}×{}",
        picture.width(),
        picture.height()
    ))
}

/// The kinds of file a theme takes here.
const PICTURES: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
const FONTS: [&str; 2] = [".ttf", ".otf"];

fn ends(name: &str, known: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    known.iter().any(|ending| lower.ends_with(ending))
}

fn of_a_kind(name: &str) -> Result<(), String> {
    match ends(name, &PICTURES) || ends(name, &FONTS) {
        true => Ok(()),
        false => Err(format!(
            "a theme takes pictures ({}) and fonts ({}) here; videos are added in the app",
            PICTURES.join(" "),
            FONTS.join(" ")
        )),
    }
}

/// The bytes of the file at `path` where both it and `name` say it is a picture or a font.
pub fn file_of_kind(path: &str, name: &str) -> Result<Vec<u8>, String> {
    of_a_kind(path)?;
    of_a_kind(name)?;
    file_at(path)
}

/// The bytes of the file at `path`, a file the person named: a plain file of this computer,
/// not a device, not another computer's.
fn file_at(path: &str) -> Result<Vec<u8>, String> {
    // (a name of a server, or of Windows' devices: asking for it alone tells the other end
    // who asks)
    if path.starts_with("\\\\") || path.starts_with("//") {
        return Err("a file of this computer, not of a server".into());
    }
    let expanded = match path.strip_prefix("~/") {
        Some(rest) => crate::autostart::user_home().join(rest),
        None => PathBuf::from(path),
    };
    if !expanded.is_absolute() {
        return Err("the whole path of the file, from the root or the drive".into());
    }
    let about = std::fs::metadata(&expanded).map_err(|_| "there is no such file".to_string())?;
    if !about.is_file() {
        return Err("this is no file".into());
    }
    if about.len() > FILE_MOST {
        return Err(format!(
            "the file is larger than {} MB, the most a theme takes of a picture or a font",
            FILE_MOST / (1024 * 1024)
        ));
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(&expanded)
        .and_then(|file| file.take(FILE_MOST + 1).read_to_end(&mut bytes))
        .map_err(|_| "the file cannot be read".to_string())?;
    match bytes.len() as u64 > FILE_MOST {
        true => Err("the file grew while it was read".into()),
        false => Ok(bytes),
    }
}

/// base64 as the assistant sends it (line breaks, a `data:` head and URL letters taken too).
pub fn from_base64(text: &str) -> Result<Vec<u8>, String> {
    let text = match text.strip_prefix("data:") {
        Some(rest) => rest.split_once(',').map_or("", |(_, data)| data),
        None => text,
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for byte in text.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\r' | b'\n' | b' ' => continue,
            _ => return Err("data is the file's bytes in base64".into()),
        };
        bits = bits << 6 | u32::from(six);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    match out.is_empty() {
        true => Err("data holds nothing".into()),
        false if out.len() as u64 > FILE_MOST => Err(format!(
            "the file is larger than {} MB, the most a theme takes of a picture or a font",
            FILE_MOST / (1024 * 1024)
        )),
        false => Ok(out),
    }
}

/// `bytes` put into the assets of the person's own theme `id` as `name`, or with a number
/// where another file has the name; its path in the theme.
pub fn add_file(id: &str, name: &str, bytes: &[u8], places: &Places) -> Result<String, String> {
    let folder = own(id, places)?;
    let assets = folder.join("assets");
    match std::fs::symlink_metadata(&assets) {
        Err(_) => std::fs::create_dir(&assets).map_err(|why| why.to_string())?,
        Ok(there) if there.is_dir() => {}
        Ok(_) => return Err("the theme's assets are a link elsewhere: nothing is added".into()),
    }
    let count = std::fs::read_dir(&assets).map_or(0, |entries| entries.count());
    if count >= FILES_MOST {
        return Err(format!("the theme holds {count} files already"));
    }
    let name = asset_name(name);
    let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
    let tried = std::iter::once(name.clone()).chain((2..).map(|n| format!("{stem}-{n}.{ending}")));
    for name in tried {
        let file = assets.join(&name);
        match std::fs::symlink_metadata(&file) {
            Err(_) => {
                write_whole(&file, bytes)?;
                return Ok(format!("assets/{name}"));
            }
            // (the same file again)
            Ok(there) if there.is_file() && std::fs::read(&file).is_ok_and(|b| b == bytes) => {
                return Ok(format!("assets/{name}"));
            }
            Ok(_) => {}
        }
    }
    Err("no name is free".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_named_in_the_order_they_are_kept() {
        let at = |text: &str| text.to_string();
        let first = next_name(None, at("2026-10-25 02.59.59.900"));
        assert_eq!(first, "2026-10-25 02.59.59.900");
        // the same millisecond, then the clock an hour back, then on again
        let second = next_name(Some(&first), first.clone());
        let third = next_name(Some(&second), at("2026-10-25 02.00.00.100"));
        let fourth = next_name(Some(&third), at("2026-10-25 03.00.00.000"));
        assert_eq!(second, "2026-10-25 02.59.59.900.0001");
        assert_eq!(third, "2026-10-25 02.59.59.900.0002");
        assert_eq!(fourth, "2026-10-25 03.00.00.000");
        assert!(first < second && second < third && third < fourth);
    }
}
