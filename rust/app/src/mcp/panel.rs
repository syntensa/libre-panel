//! The person's panels for the assistant's tools: which there are, what each shows, a theme
//! put on one as Start puts it there (config.toml, its comments kept), and what was there
//! before put back. The running app follows config.toml by itself within a second or two;
//! where it runs, its own server says what it shows (the console API, docs/ARCHITECTURE.md).

use std::path::Path;
use std::time::{Duration, Instant};

use lp_config::Config;
use lp_devices::models::PanelModel;
use lp_py::{Dict, Value};
use lp_theme::versions::{self, Places};

use super::table;
use crate::home::Home;
use crate::settings::Settings;

/// What `show_on_panel` changed and what was there before (in the settings folder).
const BEFORE: &str = "assistant-shown.json";
/// config.toml as it was before (beside it, with its rights)
const COPY: &str = "config.toml.before-assistant";
/// how long the running app is waited for to show a theme
const SHOWN_WAIT_S: f64 = 4.0;

/// One of the person's panels, as config.toml and the bus have it.
pub struct Panel {
    /// 1 the first
    pub number: usize,
    pub model: Option<&'static PanelModel>,
    /// its frames as they are mounted
    pub size: Option<(i64, i64)>,
    /// the way its picture stands ("" where nothing says)
    pub way: String,
    pub on: bool,
    /// the theme set for it
    pub theme: String,
    /// whether a theme's motion is smooth on it (None: not known without the panel)
    pub moves: Option<bool>,
}

impl Panel {
    fn of(number: usize, config: &Config, on: bool, places: &Places) -> Panel {
        let model = crate::settings::panel_at_hand(config);
        let device = &config.device;
        let theme = match config.theme_given || number > 1 {
            true => config.theme.clone(),
            false => lp_theme::defaults::default_theme(model, places).to_string(),
        };
        let video = &device.video;
        let moves = model.map(|m| {
            m.protocol == "usb-turing"
                && crate::settings::video_on(&video.mode, &video.local_clip, model)
        });
        Panel {
            number,
            model,
            size: model.map(|model| device.picture_size(model)),
            way: device.picture_way(model).to_string(),
            on,
            theme,
            moves,
        }
    }

    pub fn round(&self) -> bool {
        self.model.is_some_and(|model| model.shape == "round")
    }

    pub fn label(&self) -> String {
        match (self.model, self.size) {
            (Some(model), Some((w, h))) => format!("{}, {w}×{h}", model.label()),
            _ => "a panel whose model is not known (none found)".to_string(),
        }
    }

    /// The theme the panel shows for `theme`: its version for the panel.
    pub fn version_of(&self, theme: &str, places: &Places) -> String {
        versions::theme_for(theme, &self.way, self.size, places)
    }
}

/// The person's panels, the first first.
pub fn panels(config: &Config, places: &Places) -> Vec<Panel> {
    let mut found = vec![Panel::of(1, config, true, places)];
    for (index, panel) in config.panels.iter().enumerate() {
        if let Some(own) = config.for_panel(index) {
            found.push(Panel::of(index + 2, &own, panel.on, places));
        }
    }
    found
}

/// Panel `number`, or what there is instead.
pub fn panel_at(number: i64, config: &Config, places: &Places) -> Result<Panel, String> {
    let all = panels(config, places);
    let count = all.len();
    all.into_iter()
        .find(|panel| panel.number as i64 == number)
        .ok_or_else(|| match count {
            1 => format!("panel {number}: there is one panel, number 1"),
            _ => format!("panel {number}: the panels are numbered 1 to {count}"),
        })
}

// -- the running app ------------------------------------------------------------------------------

/// The running app's server, asked with the run's token as `libre-panel quit` asks it.
pub struct App {
    url: String,
    token: String,
}

impl App {
    /// None where no app runs (or not one of this version's kind).
    pub fn running(home: &Home) -> Option<App> {
        let url = crate::instance::editor_of_running_app(&home.settings, 0.0)?;
        let port = url.trim_end_matches('/').rsplit(':').next()?.parse().ok()?;
        let token = crate::access::read_token(&home.settings, Some(port))?;
        Some(App { url, token })
    }

    pub fn get(&self, path: &str, seconds: f64) -> Option<Dict> {
        let headers = [(crate::access::HEADER, self.token.as_str())];
        let (status, body) = crate::client::get(&self.url, path, &headers, seconds).ok()?;
        let body = String::from_utf8(body).ok().filter(|_| status == 200)?;
        match lp_py::json::loads(&body) {
            Ok(Value::Dict(told)) => Some(told),
            _ => None,
        }
    }

    /// What each panel shows now: its number, the theme and whether its motion is smooth.
    /// None while no panel runs.
    pub fn shown(&self) -> Option<Vec<(usize, String, Option<bool>)>> {
        let told = self.get("/api/plugins/control/panel", 2.0)?;
        let panel = told.get("panel")?.as_dict()?;
        let text = |d: &Dict, key: &str| d.get(key).map(Value::str).unwrap_or_default();
        let showing = |d: &Dict| ["showing", "paused"].contains(&text(d, "state").as_str());
        let mut out = Vec::new();
        if showing(panel) {
            let stats = panel.get("stats").and_then(Value::as_dict);
            let streams = stats.and_then(|stats| match stats.get("streaming") {
                Some(Value::Bool(streams)) => Some(*streams),
                _ => None,
            });
            out.push((1, text(panel, "theme"), streams));
        }
        for more in panel.get("more").and_then(Value::as_list).unwrap_or(&[]) {
            let Some(more) = more.as_dict().filter(|more| showing(more)) else {
                continue;
            };
            let index = more.get("index").and_then(Value::to_f64);
            if let Some(index) = index {
                out.push((index as usize + 2, text(more, "theme"), None));
            }
        }
        Some(out)
    }
}

// -- a theme on the panel -------------------------------------------------------------------------

/// What was there before the assistant's own, by the panel's number: read and written whole.
fn kept(settings: &Path) -> Dict {
    let text = std::fs::read_to_string(settings.join(BEFORE)).unwrap_or_default();
    match lp_py::json::loads(&text) {
        Ok(Value::Dict(kept)) => kept,
        _ => Dict::default(),
    }
}

fn keep(settings: &Path, kept: &Dict) -> Result<(), String> {
    let file = settings.join(BEFORE);
    if kept.is_empty() {
        let _ = std::fs::remove_file(settings.join(COPY));
        return match std::fs::remove_file(&file) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why.to_string()),
            _ => Ok(()),
        };
    }
    let text = lp_py::json::dumps(&Value::Dict(kept.clone()), &lp_py::json::Dumps::file(2)) + "\n";
    super::themes::write_whole(&file, text.as_bytes())
}

/// SHA-256 of a file, "" for one that is not there.
fn digest(file: &Path) -> String {
    use sha2::Digest;
    let Ok(bytes) = std::fs::read(file) else {
        return String::new();
    };
    let digest = sha2::Sha256::digest(&bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn settings<'a>(
    home: &'a Home,
    config_file: &'a Path,
    restart: &'a crate::settings::Restart,
) -> Settings<'a> {
    Settings {
        home,
        config_file,
        controls: None,
        restart,
    }
}

/// `theme` set as what panel `number` shows, as Start's gallery sets it.
fn set(home: &Home, config_file: &Path, number: usize, theme: &str) -> Result<(), String> {
    let restart = crate::settings::Restart::default();
    let asked = table([
        ("page", Value::from("normal")),
        ("theme", Value::from(theme)),
        ("panel", Value::int(number as i64)),
    ]);
    settings(home, config_file, &restart)
        .set_page(&Value::Dict(asked))
        .map(|_| ())
        .map_err(|why| why.message)
}

/// What is set for a panel now, to be put back: for the first panel `theme` (None: the panel's
/// own, config.toml names none), whether the screens take turns, and the scene; for one beside
/// it `theme` and `follow`.
fn now_set(config: &Config, number: usize) -> Dict {
    if number > 1 {
        let panel = &config.panels[number - 2];
        return table([
            ("theme", Value::from(panel.theme.as_str())),
            ("follow", panel.follow.map_or(Value::None, Value::Bool)),
            ("scene", Value::from(config.scene.as_str())),
        ]);
    }
    table([
        (
            "theme",
            match config.theme_given {
                true => Value::from(config.theme.as_str()),
                false => Value::None,
            },
        ),
        ("sequence", Value::Bool(config.sequence.on)),
        ("scene", Value::from(config.scene.as_str())),
    ])
}

fn load(config_file: &Path) -> Result<Config, String> {
    lp_config::load_config(config_file, lp_config::platform()).map_err(|why| why.msg)
}

/// `theme` on panel `number`: written to config.toml, what was there kept for put_back (what
/// the person had, not another theme of the assistant's: while the panel still has the theme
/// shown last, the one kept stays). The words for the assistant.
pub fn show(home: &Home, config_file: &Path, number: usize, theme: &str) -> Result<String, String> {
    let config = load(config_file)?;
    let places = home.places();
    let panel = panel_at(number as i64, &config, &places)?;
    versions::find_theme(theme, &places).map_err(|why| why.msg)?;
    let mut kept = kept(&home.settings);
    let key = number.to_string();
    let before = now_set(&config, number);
    let shown_last = |kept: &Dict| {
        let of = kept.get(&key).and_then(Value::as_dict);
        of.and_then(|of| of.get("shown")).map(Value::str)
    };
    let current = before.get("theme").map(Value::str).unwrap_or_default();
    let anew = shown_last(&kept).is_none_or(|last| last != current);
    let copy = home.settings.join(COPY);
    // (one copy of config.toml, as it was before the first of the panels was changed)
    let others = kept
        .keys()
        .filter(|k| *k != "written" && **k != key)
        .count();
    let first = anew && others == 0;
    if first {
        kept = Dict::default();
        let _ = std::fs::remove_file(&copy);
        if config_file.is_file() {
            std::fs::copy(config_file, &copy).map_err(|why| {
                format!("config.toml is not kept as it was, so nothing is changed: {why}")
            })?;
        }
    }
    let was = digest(config_file);
    let unchanged = kept
        .get("written")
        .map(Value::str)
        .is_some_and(|w| w == was);
    if anew {
        kept.insert(key.clone(), Value::Dict(before));
    }
    set(home, config_file, number, theme)?;
    if let Some(Value::Dict(one)) = kept.get_mut(&key) {
        one.insert("shown".into(), Value::from(theme));
    }
    // (the copy stands for config.toml only while nobody but this wrote it)
    let whole = first || unchanged;
    kept.insert(
        "written".into(),
        Value::Str(if whole {
            digest(config_file)
        } else {
            String::new()
        }),
    );
    keep(&home.settings, &kept)?;
    Ok(told(home, &config, &panel, theme))
}

/// What came of it: whether the running app shows it, and what else decides what is shown.
fn told(home: &Home, config: &Config, panel: &Panel, theme: &str) -> String {
    let places = home.places();
    let version = panel.version_of(theme, &places);
    let mut said = format!("“{theme}” is set for panel {}.", panel.number);
    if version != theme {
        said += &format!(" The panel shows its version {version}.");
    }
    if !panel.on {
        said += " That panel is switched off in Settings, More panels: the person switches it on.";
    }
    let Some(app) = App::running(home) else {
        return said
            + " Libre Panel is not running now: the panel shows the theme when the person starts \
               it.";
    };
    let until = Instant::now() + Duration::from_secs_f64(SHOWN_WAIT_S);
    let mut now = String::new();
    while Instant::now() < until {
        let shown = app.shown().unwrap_or_default();
        now = (shown.into_iter())
            .find(|(number, ..)| *number == panel.number)
            .map(|(_, theme, _)| theme)
            .unwrap_or_default();
        if now == version || now == theme {
            return said + " The panel shows it now.";
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if now.is_empty() {
        return said + " Libre Panel runs, but its panel shows nothing at the moment.";
    }
    let modes: Vec<&str> = (config.modes.keys().map(String::as_str))
        .filter(|name| crate::modes::page_on(config, name))
        .collect();
    said += &format!(" The panel still shows “{now}”");
    match modes.is_empty() {
        true => said + ": it follows in a moment, or a game or a rule of the person's decides now.",
        false => {
            said + &format!(
                ": while a game, music or nobody at the PC decides ({}), the panel shows the \
                 theme of that page.",
                modes.join(", ")
            )
        }
    }
}

/// What was on panel `number` before the assistant's first theme, put back: config.toml byte
/// for byte as it was where nothing else changed it since, else its theme alone.
pub fn put_back(home: &Home, config_file: &Path, number: usize) -> Result<String, String> {
    let mut kept = kept(&home.settings);
    let key = number.to_string();
    let Some(Value::Dict(before)) = kept.get(&key).cloned() else {
        return Err(format!(
            "Nothing to put back on panel {number}: show_on_panel has changed nothing there."
        ));
    };
    let config = load(config_file)?;
    let shown = before.get("shown").map(Value::str).unwrap_or_default();
    let current = now_set(&config, number);
    if current.get("theme").map(Value::str).unwrap_or_default() != shown {
        kept.shift_remove(&key);
        forget(home, &mut kept)?;
        return Err(format!(
            "The person has chosen another theme for panel {number} since (“{}”): it stays.",
            current.get("theme").map(Value::str).unwrap_or_default()
        ));
    }
    let copy = home.settings.join(COPY);
    let panels = kept.keys().filter(|key| *key != "written").count();
    let written = kept.get("written").map(Value::str).unwrap_or_default();
    if panels == 1 && !written.is_empty() && written == digest(config_file) {
        // nothing else was written since: the file as it was
        match copy.is_file() {
            true => {
                let bytes = std::fs::read(&copy).map_err(|why| why.to_string())?;
                super::themes::write_whole(config_file, &bytes)?;
            }
            // (there was none before)
            false => std::fs::remove_file(config_file).map_err(|why| why.to_string())?,
        }
    } else {
        restore(home, config_file, &config, number, &before)?;
        // (the copy is of another state now)
        kept.insert("written".into(), Value::Str(String::new()));
    }
    kept.shift_remove(&key);
    forget(home, &mut kept)?;
    let named = match before.get("theme") {
        Some(Value::Str(theme)) if !theme.is_empty() => format!("“{theme}”"),
        _ => "the panel's own default theme".to_string(),
    };
    Ok(format!(
        "Panel {number} has {named} again, as before. Your theme is still among the person's \
         themes (Start, Themes)."
    ))
}

fn forget(home: &Home, kept: &mut Dict) -> Result<(), String> {
    if kept.keys().all(|key| key == "written") {
        kept.clear();
    }
    keep(&home.settings, kept)
}

/// The settings show changed, one by one, in a config.toml that was changed otherwise too.
fn restore(
    home: &Home,
    config_file: &Path,
    config: &Config,
    number: usize,
    before: &Dict,
) -> Result<(), String> {
    use lp_config::edit::Change;
    use lp_py::toml::Toml;
    let theme = before.get("theme").and_then(Value::as_str);
    let mut changes = Vec::new();
    if number > 1 {
        set(home, config_file, number, theme.unwrap_or(""))?;
        if before.get("follow") == Some(&Value::Bool(true)) {
            let restart = crate::settings::Restart::default();
            let asked = table([
                ("page", Value::from("normal")),
                ("panel", Value::int(number as i64)),
                ("follow", Value::Bool(true)),
                ("theme", Value::from(theme.unwrap_or(""))),
            ]);
            settings(home, config_file, &restart)
                .set_page(&Value::Dict(asked))
                .map_err(|why| why.message)?;
        }
    } else {
        changes.push(match theme {
            Some(theme) => Change::Value("theme".into(), Toml::Str(theme.to_string())),
            None => Change::Unset("theme".into()),
        });
        if before.get("sequence") == Some(&Value::Bool(true)) && !config.sequence.on {
            changes.push(Change::Value("sequence.on".into(), Toml::Bool(true)));
        }
    }
    let scene = before.get("scene").and_then(Value::as_str).unwrap_or("");
    let there = config.scenes.iter().any(|known| known.name == scene);
    if there && config.scene.is_empty() {
        changes.push(Change::Value("scene".into(), Toml::Str(scene.to_string())));
    }
    if changes.is_empty() {
        return Ok(());
    }
    lp_config::edit::edit_config(&changes, config_file, lp_config::platform())
        .map_err(|why| why.msg)
}
