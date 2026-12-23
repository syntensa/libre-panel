//! "Design with your AI assistant" (Start, Themes): whether Claude Code, Codex and Claude
//! Desktop are here and know Libre Panel's tools (`libre-panel mcp`, mcp.rs), and their entry
//! added or taken out again on a click. Claude Code and Codex have a command of their own for
//! it (`claude mcp add`, `codex mcp add`), which is run where the program is found; Claude
//! Desktop's file, and Codex's where only its app is here, is written by Libre Panel: a copy
//! of the file as it was stays beside it, and only the entry "libre-panel" changes. Claude
//! Code writes into its `.claude.json` all the time, so without its program the person is
//! given the command instead.
//!
//! The entry names this program where it stays after an update: the installed one, the
//! `.AppImage` file itself. A portable copy and an unpacked archive move with each version:
//! what was set up is written down in the settings folder, and the first start from the new
//! place names it anew (`follow`).

use std::path::{Path, PathBuf};
use std::process::Command;

use lp_py::{Dict, Value};
use lp_services::agents_setup as files;

/// The entry's name in every program.
const NAME: &str = "libre-panel";
/// What was set up, and with which program (in the settings folder).
const KEPT: &str = "assistants.json";
/// How long one of their commands may take.
const RUN_S: f64 = 40.0;

/// The three programs, by the names the page asks with.
pub const PROGRAMS: [&str; 3] = ["claude", "codex", "desktop"];

/// Why it was not done: the words and the status.
pub struct Refused(pub String, pub u16);

fn said(text: &str, values: &[(&str, &str)]) -> String {
    let values: Vec<(&str, Value)> = values
        .iter()
        .map(|(name, value)| (*name, Value::from(*value)))
        .collect();
    lp_i18n::t_format(text, &values).unwrap_or_else(|why| why.msg)
}

// -- the entry --------------------------------------------------------------------------------------

/// How an assistant starts Libre Panel's tools.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub program: String,
    pub args: Vec<String>,
    /// what the program must be told: these programs start it without the person's environment
    pub env: Vec<(String, String)>,
}

/// This Libre Panel's entry; `config_file` is named where it is not the usual one.
pub fn entry(config_file: &Path, usual: &Path) -> Entry {
    let mut args = vec!["mcp".to_string()];
    if config_file != usual {
        let whole = std::path::absolute(config_file).unwrap_or_else(|_| config_file.into());
        args.extend(["--config".to_string(), whole.display().to_string()]);
    }
    let env = ["LIBRE_PANEL_HOME", "XDG_CONFIG_HOME"]
        .into_iter()
        .filter(|name| !cfg!(windows) || *name != "XDG_CONFIG_HOME")
        .filter_map(|name| {
            let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
            Some((name.to_string(), value))
        })
        .collect();
    Entry {
        program: crate::autostart::program(),
        args,
        env,
    }
}

impl Entry {
    fn json(&self) -> Value {
        let texts = |all: &[String]| Value::List(all.iter().cloned().map(Value::Str).collect());
        let mut entry = Dict::default();
        entry.insert("command".into(), Value::from(self.program.as_str()));
        entry.insert("args".into(), texts(&self.args));
        if !self.env.is_empty() {
            let env = self
                .env
                .iter()
                .map(|(k, v)| (k.clone(), Value::from(v.as_str())));
            entry.insert("env".into(), Value::Dict(env.collect()));
        }
        Value::Dict(entry)
    }

    /// The entry a program's settings hold; None for one that starts no program.
    fn of(there: &Dict) -> Option<Entry> {
        Some(Entry {
            program: there.get("command")?.as_str()?.to_string(),
            args: match there.get("args") {
                None => Vec::new(),
                Some(args) => args.as_list()?.iter().map(Value::str).collect(),
            },
            env: (there.get("env").and_then(Value::as_dict))
                .map(|env| env.iter().map(|(k, v)| (k.clone(), v.str())).collect())
                .unwrap_or_default(),
        })
    }

    /// Whether an entry of a program's settings starts this very Libre Panel so.
    fn is(&self, there: &Dict) -> bool {
        Entry::of(there).is_some_and(|there| {
            crate::autostart::same_program(&there.program, &self.program)
                && there.args == self.args
                && there.env == self.env
        })
    }

    /// The command that adds the entry to Claude Code or Codex, without the program itself.
    fn add(&self, program: &str) -> Vec<String> {
        let env = self
            .env
            .iter()
            .flat_map(|(name, value)| ["--env".to_string(), format!("{name}={value}")]);
        let mut args: Vec<String> = vec!["mcp".into(), "add".into()];
        if program == "claude" {
            // (--env takes several: not the last before the name)
            args.extend(env);
            args.extend(["--transport", "stdio", "--scope", "user", NAME].map(String::from));
        } else {
            args.push(NAME.into());
            args.extend(env);
        }
        args.push("--".into());
        args.push(self.program.clone());
        args.extend(self.args.iter().cloned());
        args
    }
}

fn remove_args(program: &str) -> Vec<String> {
    let args: &[&str] = match program {
        "claude" => &["mcp", "remove", "--scope", "user", NAME],
        _ => &["mcp", "remove", NAME],
    };
    args.iter().map(|arg| arg.to_string()).collect()
}

/// A command as one types it in the system's terminal.
fn typed(program: &str, args: &[String]) -> String {
    let all: Vec<String> = std::iter::once(program.to_string())
        .chain(args.iter().cloned())
        .collect();
    if cfg!(windows) {
        return crate::autostart::list2cmdline(&all);
    }
    let plain = |arg: &str| {
        !arg.is_empty()
            && arg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"@%+=:,./_-".contains(&b))
    };
    let quoted = |arg: &String| match plain(arg) {
        true => arg.clone(),
        false => format!("'{}'", arg.replace('\'', "'\"'\"'")),
    };
    all.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

// -- where they keep it --------------------------------------------------------------------------------

/// Where a program's settings are looked for.
pub struct Places {
    pub home: PathBuf,
    /// CLAUDE_CONFIG_DIR and CODEX_HOME, where they are set (and believed)
    pub claude: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    /// the folders of the person's settings: APPDATA (Windows), else XDG_CONFIG_HOME or
    /// ~/.config
    pub roaming: PathBuf,
    /// LOCALAPPDATA (Windows)
    pub local: Option<PathBuf>,
}

impl Places {
    pub fn here() -> Places {
        let home = crate::autostart::user_home();
        // (folders written to: believed as the tests' are, lp_rights)
        let named = |name: &str| lp_devices::rights::believed_var_os(name).map(PathBuf::from);
        let roaming = match cfg!(windows) {
            true => named("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming")),
            false => named("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
        };
        let local = cfg!(windows)
            .then(|| named("LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local")));
        Places {
            claude: named("CLAUDE_CONFIG_DIR"),
            codex: named("CODEX_HOME"),
            home,
            roaming,
            local,
        }
    }

    /// Claude Desktop's folder: of the app from Microsoft's kind of package where it is there
    /// (Windows shows such an app a copy of the roaming folder in the package's own), else the
    /// usual one.
    fn desktop_folder(&self) -> PathBuf {
        let packages = self.local.as_ref().map(|local| local.join("Packages"));
        let packaged = packages.and_then(|packages| {
            let mut found: Vec<PathBuf> = std::fs::read_dir(packages)
                .ok()?
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with("Claude_"))
                .map(|entry| {
                    entry
                        .path()
                        .join("LocalCache")
                        .join("Roaming")
                        .join("Claude")
                })
                .filter(|folder| folder.is_dir())
                .collect();
            found.sort();
            found.into_iter().next()
        });
        packaged.unwrap_or_else(|| self.roaming.join("Claude"))
    }

    /// The file a program keeps its entry in.
    pub fn file(&self, program: &str) -> PathBuf {
        match program {
            "claude" => (self.claude.as_ref())
                .unwrap_or(&self.home)
                .join(".claude.json"),
            "codex" => match &self.codex {
                Some(folder) => folder.join("config.toml"),
                None => self.home.join(".codex").join("config.toml"),
            },
            _ => self.desktop_folder().join("claude_desktop_config.json"),
        }
    }

    /// The program of Claude Code or Codex, on the PATH or where its installer puts it (a start
    /// at login may not have that folder on its PATH).
    fn program(&self, name: &str) -> Option<PathBuf> {
        lp_devices::rights::which(name, &mut Vec::new()).or_else(|| {
            let name = if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_string()
            };
            let there = self.home.join(".local").join("bin").join(name);
            (!lp_devices::rights::elevated() && there.is_file()).then_some(there)
        })
    }
}

/// The entry a program's file has under our name; Err: why the file cannot be read.
fn there(program: &str, file: &Path) -> Result<Option<Dict>, String> {
    if program == "codex" {
        let Some(text) = toml_text(file)? else {
            return Ok(None);
        };
        let read = lp_py::toml::loads(&text).map_err(|why| why.msg)?;
        let entry = match read.get("mcp_servers") {
            Some(lp_py::toml::Toml::Table(servers)) => servers.get(NAME),
            _ => None,
        };
        return Ok(entry
            .map(crate::sensors::value_of)
            .and_then(|entry| match entry {
                Value::Dict(entry) => Some(entry),
                _ => None,
            }));
    }
    let data = files::read_settings(file)?;
    let servers = data.get("mcpServers").and_then(Value::as_dict);
    Ok(servers
        .and_then(|servers| servers.get(NAME))
        .and_then(Value::as_dict)
        .cloned())
}

fn toml_text(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|why| why.to_string()),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why.to_string()),
    }
}

/// `text` (a config.toml of Codex's) without our entry's tables and, where they stand at its
/// end as [`with_entry`] puts them, the empty line before them; every other line as it is.
fn without_entry(text: &str) -> String {
    let ours = [
        format!("mcp_servers.{NAME}"),
        format!("mcp_servers.\"{NAME}\""),
    ];
    let mut out = String::with_capacity(text.len());
    let mut within = false;
    for line in text.split_inclusive('\n') {
        let head = line.trim_start();
        if head.starts_with('[') {
            let name = head
                .trim_start_matches('[')
                .split(']')
                .next()
                .unwrap_or("")
                .trim();
            within = ours.iter().any(|own| {
                name.strip_prefix(own.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            });
        }
        if !within {
            out.push_str(line);
        }
    }
    if within {
        let end = if out.ends_with("\r\n") { "\r\n" } else { "\n" };
        if out.ends_with(&end.repeat(2)) {
            out.truncate(out.len() - end.len());
        }
    }
    out
}

/// `text` with our entry as a table of its own at the end.
fn with_entry(text: &str, entry: &Entry) -> Result<String, String> {
    use lp_py::toml::Toml;
    let literal = |value: &Toml| lp_config::edit::toml_literal(value).map_err(|why| why.msg);
    let line_end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines = vec![
        format!("[mcp_servers.{NAME}]"),
        format!("command = {}", literal(&Toml::Str(entry.program.clone()))?),
        format!(
            "args = {}",
            literal(&Toml::Array(
                entry.args.iter().cloned().map(Toml::Str).collect()
            ))?
        ),
    ];
    if !entry.env.is_empty() {
        lines.push(String::new());
        lines.push(format!("[mcp_servers.{NAME}.env]"));
        for (name, value) in &entry.env {
            lines.push(format!("{name} = {}", literal(&Toml::Str(value.clone()))?));
        }
    }
    let mut out = without_entry(text);
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out += line_end;
        }
        out += line_end;
    }
    Ok(out + &lines.join(line_end) + line_end)
}

/// Codex's config.toml written with our entry (None: without it), a copy kept; nothing where
/// another setting would change with it.
fn write_codex(file: &Path, entry: Option<&Entry>) -> Result<(), String> {
    let before = toml_text(file)?.unwrap_or_default();
    let after = match entry {
        Some(entry) => with_entry(&before, entry)?,
        None => without_entry(&before),
    };
    let others = |text: &str| -> Result<lp_py::toml::Table, String> {
        let mut read = lp_py::toml::loads(text).map_err(|why| why.msg)?;
        let gone = match read.get_mut("mcp_servers") {
            Some(lp_py::toml::Toml::Table(servers)) => {
                servers.shift_remove(NAME);
                servers.is_empty()
            }
            _ => false,
        };
        if gone {
            read.shift_remove("mcp_servers");
        }
        Ok(read)
    };
    if others(&before)? != others(&after)? {
        return Err(lp_i18n::t(
            "the entry is not written as Libre Panel writes it: change it by hand",
        ));
    }
    if before == after {
        return Ok(());
    }
    let folder = file.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    keep_copy(file).map_err(|why| why.to_string())?;
    crate::mcp::write_whole(file, after.as_bytes())
}

/// The file as it is kept beside it, once: the first copy is the person's own.
fn keep_copy(file: &Path) -> std::io::Result<()> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let copy = file.with_file_name(format!("{name}.libre-panel.bak"));
    if file.is_file() && !copy.exists() {
        std::fs::copy(file, &copy)?;
    }
    Ok(())
}

/// Claude Desktop's file written with our entry (None: without it).
fn write_desktop(file: &Path, entry: Option<&Entry>) -> Result<(), String> {
    let mut data = files::read_settings(file)?;
    let before = data.clone();
    match (data.get_mut("mcpServers"), entry) {
        (Some(Value::Dict(servers)), Some(entry)) => {
            servers.insert(NAME.into(), entry.json());
        }
        (Some(Value::Dict(servers)), None) => {
            // (without another server the table goes too, which was not there before ours)
            if servers.shift_remove(NAME).is_some() && servers.is_empty() {
                data.shift_remove("mcpServers");
            }
        }
        (None, Some(entry)) => {
            let mut servers = Dict::default();
            servers.insert(NAME.into(), entry.json());
            data.insert("mcpServers".into(), Value::Dict(servers));
        }
        (None, None) => {}
        (Some(_), _) => return Err("\"mcpServers\" is no table".into()),
    }
    if data == before {
        return Ok(());
    }
    files::write_settings(&crate::mcp::behind_link(file)?, &data)
        .map(|_| ())
        .map_err(|why| why.to_string())
}

// -- what the page shows and does -----------------------------------------------------------------------

/// What was set up, as the settings folder keeps it: the program named, and for whom.
fn kept(settings: &Path) -> Option<(String, Vec<String>)> {
    let text = std::fs::read_to_string(settings.join(KEPT)).ok()?;
    let Ok(Value::Dict(told)) = lp_py::json::loads(&text) else {
        return None;
    };
    let program = told.get("program")?.as_str()?.to_string();
    let whom = told.get("for")?.as_list()?.iter().map(Value::str);
    Some((
        program,
        whom.filter(|p| PROGRAMS.contains(&p.as_str())).collect(),
    ))
}

/// Whether anything was ever set up from this settings folder.
pub fn was_set_up(settings: &Path) -> bool {
    settings.join(KEPT).is_file()
}

/// That `program` (one of PROGRAMS) names our entry now, or no more.
fn keep(settings: &Path, entry: &Entry, program: &str, on: bool) {
    let mut whom = kept(settings).map(|(_, whom)| whom).unwrap_or_default();
    whom.retain(|other| other != program);
    if on {
        whom.push(program.to_string());
    }
    let file = settings.join(KEPT);
    if whom.is_empty() {
        let _ = std::fs::remove_file(file);
        return;
    }
    let mut told = Dict::default();
    told.insert("program".into(), Value::from(entry.program.as_str()));
    told.insert(
        "for".into(),
        Value::List(whom.into_iter().map(Value::Str).collect()),
    );
    let text = lp_py::json::dumps(&Value::Dict(told), &lp_py::json::Dumps::file(2)) + "\n";
    if let Err(why) = crate::mcp::write_whole(&file, text.as_bytes()) {
        crate::logs::say("libre_panel.editor.assistants", &format!("not kept: {why}"));
    }
}

/// What the page shows of one program.
fn state_of(program: &str, places: &Places, entry: &Entry) -> Dict {
    let file = places.file(program);
    let command = match program {
        "desktop" => None,
        _ => places.program(program),
    };
    let (there, problem) = match there(program, &file) {
        Ok(there) => (there, String::new()),
        Err(why) => (None, why),
    };
    let folder = file.parent().is_some_and(Path::is_dir);
    // (Codex's folder is there with its app or its editor's extension alone too)
    let found = match program {
        "claude" => command.is_some() || file.is_file(),
        _ => command.is_some() || folder,
    };
    let can = command.is_some() || (program != "claude" && folder);
    let mut told = Dict::default();
    let mut put = |key: &str, value: Value| drop(told.insert(key.into(), value));
    put("found", Value::Bool(found));
    put("can", Value::Bool(can && problem.is_empty()));
    put("set", Value::Bool(there.is_some()));
    // (set up for a Libre Panel elsewhere: one that has moved, or another copy)
    put(
        "elsewhere",
        Value::Bool(there.as_ref().is_some_and(|there| !entry.is(there))),
    );
    put("file", Value::Str(file.display().to_string()));
    put("problem", Value::Str(problem));
    match program {
        "desktop" => {
            let mut servers = Dict::default();
            servers.insert(NAME.into(), entry.json());
            let mut whole = Dict::default();
            whole.insert("mcpServers".into(), Value::Dict(servers));
            let how = lp_py::json::Dumps {
                ensure_ascii: false,
                ..lp_py::json::Dumps::file(2)
            };
            put(
                "entry",
                Value::Str(lp_py::json::dumps(&Value::Dict(whole), &how)),
            );
        }
        _ => {
            put("command", Value::Str(typed(program, &entry.add(program))));
            put("removal", Value::Str(typed(program, &remove_args(program))));
        }
    }
    told
}

/// `GET /api/assistants`: each program: whether it is found, whether it knows Libre Panel's
/// tools, whether a click can set it up, its file, and how to do it by hand.
pub fn state(entry: &Entry) -> Value {
    let places = Places::here();
    let told = PROGRAMS.map(|program| {
        (
            program.to_string(),
            Value::Dict(state_of(program, &places, entry)),
        )
    });
    Value::Dict(told.into_iter().collect())
}

/// One of their own commands run without a window; Err: what it said.
fn run(program: &Path, args: &[String], home: &Path) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args).current_dir(home);
    match crate::capture::output(&mut command, RUN_S) {
        Some((_, _, 0)) => Ok(()),
        Some((said, error, _)) => {
            let all = format!("{error}\n{said}");
            let line = all.lines().map(str::trim).find(|line| !line.is_empty());
            Err(line
                .unwrap_or("it said nothing")
                .chars()
                .take(300)
                .collect())
        }
        None => Err(lp_i18n::t("it did not start, or did not end in time")),
    }
}

/// The entry of one program added, or taken out (`on` false); an entry of ours that is there
/// is replaced.
fn change(program: &str, on: bool, places: &Places, entry: &Entry) -> Result<(), String> {
    let file = places.file(program);
    let before = there(program, &file)?;
    if program == "desktop" {
        return write_desktop(&file, on.then_some(entry));
    }
    let Some(command) = places.program(program) else {
        return match program {
            "codex" => write_codex(&file, on.then_some(entry)),
            _ => Err(lp_i18n::t(
                "its program is not found: use the command below",
            )),
        };
    };
    if program == "codex" && file.is_file() {
        keep_copy(&file).map_err(|why| why.to_string())?;
    }
    if before.is_some() {
        run(&command, &remove_args(program), &places.home)?;
    }
    if on {
        if let Err(why) = run(&command, &entry.add(program), &places.home) {
            // (the entry from before, taken out just now, in again)
            if let Some(old) = before.as_ref().and_then(Entry::of) {
                let _ = run(&command, &old.add(program), &places.home);
            }
            return Err(why);
        }
    }
    // (what its file says counts, not what the command said)
    match there(program, &file)?.is_some() == on {
        true => Ok(()),
        false => Err(lp_i18n::t("its settings are as they were before")),
    }
}

/// `POST /api/assistants {"program": "claude" | "codex" | "desktop", "action": "add" |
/// "remove"}`.
pub fn set_up(settings: &Path, entry: &Entry, payload: &Value) -> Result<Value, Refused> {
    let get = |key: &str| {
        payload
            .as_dict()
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
    };
    let program = get("program").filter(|program| PROGRAMS.contains(program));
    let on = match get("action") {
        Some("add") => Some(true),
        Some("remove") => Some(false),
        _ => None,
    };
    let (Some(program), Some(on)) = (program, on) else {
        return Err(Refused(
            "expected {\"program\": \"claude\"|\"codex\"|\"desktop\", \"action\": \"add\"|\"remove\"}"
                .into(),
            400,
        ));
    };
    change(program, on, &Places::here(), entry).map_err(|why| {
        let name = match program {
            "claude" => "Claude Code",
            "codex" => "Codex",
            _ => "Claude Desktop",
        };
        Refused(
            said(
                "{name} was not changed: {error}",
                &[("name", name), ("error", &why)],
            ),
            409,
        )
    })?;
    keep(settings, entry, program, on);
    Ok(state(entry))
}

/// As the app starts: where Libre Panel was set up from a place it has left (a portable copy
/// updated into a new folder, an archive unpacked anew), its entries name the new place. One
/// small file is looked for where nothing was ever set up. `own`: the settings folder lies in
/// this copy's own folder (a portable one).
pub fn follow(settings: &Path, entry: &Entry, own: bool) {
    let Some((before, whom)) = kept(settings) else {
        return;
    };
    if crate::autostart::same_program(&before, &entry.program) {
        return;
    }
    // (another copy that is still there keeps its entry; what a portable copy brought along
    // with its settings was the copy's it was made of)
    if Path::new(&before).exists() && !own {
        return;
    }
    let places = Places::here();
    for program in whom {
        let file = places.file(&program);
        // (only an entry that names the place left: the person may have changed it since)
        let named = there(&program, &file).ok().flatten();
        let named = named.and_then(|there| there.get("command").map(Value::str));
        if !named.is_some_and(|named| crate::autostart::same_program(&named, &before)) {
            keep(settings, entry, &program, false);
            continue;
        }
        let note = match change(&program, true, &places, entry) {
            Ok(()) => {
                keep(settings, entry, &program, true);
                format!(
                    "{program}: Libre Panel's tools are at {} now",
                    entry.program
                )
            }
            Err(why) => format!("{program}: still names {before}: {why}"),
        };
        crate::logs::say("libre_panel.editor.assistants", &note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry {
            program: "/opt/Libre Panel/libre-panel".into(),
            args: vec!["mcp".into()],
            env: vec![("LIBRE_PANEL_HOME".into(), "/home/a b".into())],
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("lp-assistants-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    #[test]
    fn the_commands_as_their_documentation_has_them() {
        let entry = entry();
        assert_eq!(
            entry.add("claude")[..],
            [
                "mcp",
                "add",
                "--env",
                "LIBRE_PANEL_HOME=/home/a b",
                "--transport",
                "stdio",
                "--scope",
                "user",
                "libre-panel",
                "--",
                "/opt/Libre Panel/libre-panel",
                "mcp"
            ]
        );
        assert_eq!(
            entry.add("codex")[..],
            [
                "mcp",
                "add",
                "libre-panel",
                "--env",
                "LIBRE_PANEL_HOME=/home/a b",
                "--",
                "/opt/Libre Panel/libre-panel",
                "mcp"
            ]
        );
        if !cfg!(windows) {
            assert_eq!(
                typed("codex", &entry.add("codex")),
                "codex mcp add libre-panel --env 'LIBRE_PANEL_HOME=/home/a b' -- \
                 '/opt/Libre Panel/libre-panel' mcp"
            );
        }
    }

    #[test]
    fn codex_s_file_keeps_every_line_of_the_person_s() {
        let folder = folder("codex");
        let file = folder.join("config.toml");
        let own = "# mine\nmodel = \"x\"  # the one\n\n[mcp_servers.docs]\ncommand = \"npx\"\nargs = [\n  \"-y\",\n]\n\n[tui]\ntheme = \"dark\"\n";
        std::fs::write(&file, own).expect("written");
        write_codex(&file, Some(&entry())).expect("added");
        let after = std::fs::read_to_string(&file).expect("read");
        assert!(after.starts_with(own.trim_end()), "{after}");
        let named = there("codex", &file).expect("readable").expect("an entry");
        assert!(entry().is(&named), "{named:?}");
        // again: one entry, replaced
        let moved = Entry {
            program: "/new/libre-panel".into(),
            env: Vec::new(),
            ..entry()
        };
        write_codex(&file, Some(&moved)).expect("replaced");
        let after = std::fs::read_to_string(&file).expect("read");
        assert_eq!(after.matches("libre-panel]").count(), 1, "{after}");
        assert!(!after.contains("LIBRE_PANEL_HOME"), "{after}");
        assert!(moved.is(&there("codex", &file).expect("readable").expect("an entry")));
        // out again: as it was, and the copy is the person's own
        write_codex(&file, None).expect("removed");
        let after = std::fs::read_to_string(&file).expect("read");
        assert_eq!(after, own);
        let copy = std::fs::read_to_string(folder.join("config.toml.libre-panel.bak"));
        assert_eq!(copy.expect("a copy"), own);
        for own in [
            "",
            "a = 1",
            "a = 1\n",
            "a = 1\n\n\n",
            "a = 1\r\n",
            "[tui]\r\nb = 2\r\n\r\n",
        ] {
            let added = with_entry(own, &entry()).expect("added");
            let twice = with_entry(&added, &entry()).expect("added again");
            assert_eq!(added, twice, "{own:?}");
            let out = without_entry(&added);
            assert!(out == own || out == format!("{own}\n"), "{own:?}: {out:?}");
        }
        // an entry written in another way is not half taken out
        let inline =
            "mcp_servers = { libre-panel = { command = \"x\" }, docs = { command = \"y\" } }\n";
        std::fs::write(&file, inline).expect("written");
        assert!(write_codex(&file, Some(&entry())).is_err());
        assert_eq!(std::fs::read_to_string(&file).expect("read"), inline);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn claude_desktop_s_file_keeps_the_other_servers() {
        let folder = folder("desktop");
        let file = folder.join("claude_desktop_config.json");
        write_desktop(&file, Some(&entry())).expect("made");
        assert!(entry().is(&there("desktop", &file)
            .expect("readable")
            .expect("an entry")));
        let own = "{\"a\": 1, \"mcpServers\": {\"files\": {\"command\": \"npx\"}}, \"b\": [true]}";
        std::fs::write(&file, own).expect("written");
        write_desktop(&file, Some(&entry())).expect("added");
        write_desktop(&file, Some(&entry())).expect("added again");
        let data = files::read_settings(&file).expect("read");
        let servers = data["mcpServers"].as_dict().expect("servers");
        assert_eq!(servers.keys().collect::<Vec<_>>(), ["files", "libre-panel"]);
        write_desktop(&file, None).expect("removed");
        let data = files::read_settings(&file).expect("read");
        assert_eq!(Value::Dict(data), lp_py::json::loads(own).expect("JSON"));
        for broken in ["{", "[]", "{\"mcpServers\": []}"] {
            std::fs::write(&file, broken).expect("written");
            assert!(write_desktop(&file, Some(&entry())).is_err(), "{broken}");
            assert_eq!(std::fs::read_to_string(&file).expect("read"), broken);
        }
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn claude_desktop_s_folder_on_windows_and_linux() {
        let home = folder("places");
        let mut places = Places {
            home: home.clone(),
            claude: None,
            codex: None,
            roaming: home.join("Roaming"),
            local: Some(home.join("Local")),
        };
        assert_eq!(
            places.file("desktop"),
            home.join("Roaming/Claude/claude_desktop_config.json")
        );
        // (as Microsoft's kind of package keeps it, where that app is there)
        let packaged = home.join("Local/Packages/Claude_x1/LocalCache/Roaming/Claude");
        std::fs::create_dir_all(&packaged).expect("made");
        assert_eq!(
            places.file("desktop"),
            packaged.join("claude_desktop_config.json")
        );
        assert_eq!(places.file("claude"), home.join(".claude.json"));
        places.codex = Some(home.join("other"));
        assert_eq!(places.file("codex"), home.join("other/config.toml"));
        let _ = std::fs::remove_dir_all(home);
    }
}
