//! Phones and tablets as panels: how one gets in, and the server it talks to.
//!
//! The app's own server is on 127.0.0.1 and can do a lot (access.rs). This one is another: it
//! listens in the home network, on a port of its own (`[phones] port`), and all a phone can do
//! with it is look at its panel and say how large its screen is. It has none of the app's
//! routes, changes no setting, starts nothing and reads no file by its path.
//!
//! It runs only while `[phones] on` and a phone is known or one is being let in; it starts and
//! stops as config.toml changes ([`Phones::follow`]). Its threads sleep on their reads and on
//! condition variables.
//!
//! - **Who is answered**: only addresses of a home network (addresses.rs), and only requests to
//!   such an address or to this computer's name, so that a page out on the internet cannot come
//!   in through the browser of somebody at home.
//! - **Pairing**: a click in Settings makes a code of eight letters and digits, good once, for
//!   ten minutes and for five wrong tries. The phone hands it in and gets a token of its own.
//!   Here only the token's SHA-256 is kept, in `phones.json` beside config.toml, for this user
//!   only. Each phone is an entry of its own among the panels (`driver = "browser"`, `phone`):
//!   `[device]` where there is no real panel, else one of `[[panels]]`.
//! - **What goes out** is what the panel's loop tells the phone ([`crate::phone_line`]): one
//!   answer that does not end, a message a line, and the files those messages name.
//!
//! The routes: `GET /` and `GET /phone/<file>`, the page's own files, `POST /pair`
//! (`{code, name}` to `{id, token, name}`) and `GET /here?phone=&ask=` (whether this is the PC
//! that let a phone in, [`Shared::proof`]: the app for Android asks it before it shows anybody
//! its token) are for everybody; the others want the token in `X-Libre-Panel-Phone`.
//! `GET /live?width=&height=&ratio=` is the answer that does not end, `GET /file/<sha256>` a
//! file one of its messages named, `POST /screen` (`{width, height, ratio}`) and `POST /told`
//! (`{fps, frame_ms, warnings}`, `video: false` where the page plays no stream) what the page
//! says of itself, `GET /video` the PC's own pictures as a stream
//! ([`Video`]).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use lp_config::edit::Change;
use lp_config::Config;
use lp_i18n::{t, t_format};
use lp_py::toml::{Table, Toml};
use lp_py::{Dict, Value};
use sha2::Digest;

use crate::addresses;
use crate::home::Home;
use crate::phone_line::{self, Next, Screen, Told};

/// carries a phone's token
const HEADER: &str = "x-libre-panel-phone";
/// beside config.toml: the phones let in, each with its name and its token's SHA-256
const KNOWN_FILE: &str = "phones.json";
/// `driver` of a panel that is a phone
const DRIVER: &str = "browser";

/// a pairing code's letters: none that looks like another (no 0 and O, no 1, I and L)
const LETTERS: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LENGTH: usize = 8;
const TRIES: u32 = 5;
const NAME_LENGTH: usize = 40;

/// connections at once, in all and from one address (a browser opens six)
const MOST_SEATS: usize = 40;
const MOST_FROM_ONE: usize = 12;
/// a request's line and headers, and its body
const MAX_HEAD: usize = 8 * 1024;
const MAX_BODY: usize = 4 * 1024;
/// what a phone is told while there is nothing to tell, so that both sides know the other there
const ALIVE: &str = "{\"t\": \"alive\"}";

/// How long each thing may take (the tests' are shorter).
#[derive(Clone, Copy, Debug)]
struct Times {
    /// a pairing code is good for
    code: Duration,
    /// nobody came since the code was made: what may stand in the way is said
    nobody: Duration,
    /// a request, from its first byte to its last
    request: Duration,
    /// a connection between two requests
    idle: Duration,
    /// an answer, and a line of the one that does not end
    answer: Duration,
    /// the longest silence on that line
    alive: Duration,
    /// a phone not heard of for so long is gone, whatever its connection says
    silent: Duration,
    /// a port that is taken is tried again
    retry: Duration,
    /// the server stays after the last code went, for the answer that says so
    linger: Duration,
}

const TIMES: Times = Times {
    code: Duration::from_secs(600),
    nobody: Duration::from_secs(60),
    request: Duration::from_secs(10),
    idle: Duration::from_secs(30),
    answer: Duration::from_secs(15),
    alive: Duration::from_secs(8),
    silent: Duration::from_secs(45),
    retry: Duration::from_secs(30),
    linger: Duration::from_secs(2),
};

fn say(message: &str) {
    crate::logs::say("libre_panel.phones", message);
}

fn said(text: &str, values: &[(&str, Value)]) -> String {
    t_format(text, values).unwrap_or_else(|why| why.msg)
}

fn dict<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    let pairs = pairs.into_iter();
    Value::Dict(pairs.map(|(key, value)| (key.to_string(), value)).collect())
}

fn text(value: &str) -> Value {
    Value::Str(value.to_string())
}

fn whole(value: u64) -> Value {
    Value::int(i64::try_from(value).unwrap_or(i64::MAX))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&sha2::Sha256::digest(bytes))
}

fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).map_err(|why| std::io::Error::other(why.to_string()))?;
    Ok(bytes)
}

/// A new pairing code: each letter as likely as the others.
fn new_code() -> std::io::Result<String> {
    let mut code = String::new();
    while code.len() < CODE_LENGTH {
        // (a byte past the last whole round of the letters would favour the first ones)
        let even = 256 - 256 % LETTERS.len();
        for byte in random::<16>()? {
            if usize::from(byte) < even && code.len() < CODE_LENGTH {
                code.push(char::from(LETTERS[usize::from(byte) % LETTERS.len()]));
            }
        }
    }
    Ok(code)
}

/// A code as a person types it, with spaces, a dash and small letters.
fn typed_code(text: &str) -> String {
    let kept = text.chars().filter(char::is_ascii_alphanumeric);
    kept.take(64).collect::<String>().to_ascii_uppercase()
}

/// A phone's name as it may be shown: one line of at most 40 characters.
fn plain_name(text: &str) -> String {
    let plain = |c: char| if c.is_control() { ' ' } else { c };
    let text: String = text.chars().take(400).map(plain).collect();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = words.chars().take(NAME_LENGTH).collect();
    match name.trim_end() {
        "" => t("Phone"),
        name => name.to_string(),
    }
}

/// A phone let in.
#[derive(Clone, Debug, PartialEq)]
struct Phone {
    id: String,
    name: String,
    /// its token's SHA-256
    token: String,
    /// the day it was let in, as "2026-12-22"
    day: String,
    /// when it was last there, in seconds since 1970
    seen: Option<i64>,
    /// what `[device]` said before this phone took it
    before: Option<Dict>,
}

impl Phone {
    fn read(told: &Value) -> Option<Phone> {
        let told = told.as_dict()?;
        let of = |key: &str| told.get(key).and_then(Value::as_str);
        let token = of("token")?.to_string();
        let id = of("id").filter(|id| is_id(id))?.to_string();
        Some(Phone {
            id,
            name: plain_name(of("name").unwrap_or("")),
            token,
            day: of("day").unwrap_or("").to_string(),
            seen: told
                .get("seen")
                .and_then(Value::to_f64)
                .map(|seen| seen as i64),
            before: told.get("before").and_then(Value::as_dict).cloned(),
        })
    }

    fn told(&self) -> Value {
        let mut told = Dict::default();
        told.insert("id".into(), text(&self.id));
        told.insert("name".into(), text(&self.name));
        told.insert("token".into(), text(&self.token));
        told.insert("day".into(), text(&self.day));
        if let Some(seen) = self.seen {
            told.insert("seen".into(), Value::int(seen));
        }
        if let Some(before) = &self.before {
            told.insert("before".into(), Value::Dict(before.clone()));
        }
        Value::Dict(told)
    }
}

/// Whether a text is a phone's id, as config.toml has it.
fn is_id(text: &str) -> bool {
    (8..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// What is known of a phone while the app runs.
struct Met {
    /// its visits so far, and the one it is on (none: it is not there)
    visits: u64,
    on: Option<u64>,
    screen: Option<Screen>,
    told: Told,
    /// it asked something
    heard: Instant,
}

/// A code made, and who may still come in with it.
struct Pairing {
    code: String,
    made: Instant,
    until: Instant,
    tries: u32,
    /// a phone known already is to come in again (its address changed, its browser forgot)
    again: Option<String>,
}

struct Inner {
    on: bool,
    port: u16,
    phones: Vec<Phone>,
    /// phones.json was read
    read: bool,
    met: HashMap<String, Met>,
    pairing: Option<Pairing>,
    /// the server stays until then, whatever is wanted
    linger: Option<Instant>,
    server: Option<Arc<Gate>>,
    /// why there is no server though one is wanted ("": there is, or none is)
    problem: String,
    /// the port that is taken, as it was last said
    taken: u16,
    /// the thread that ends a code in time and tries a taken port again
    clock: bool,
    /// the app quits
    over: bool,
}

/// Writes a phone's video, the PC's own pictures as a stream (its screen, the Player), into the
/// answer of `GET /video`: until there is no more, or the writer fails, as it does once the phone
/// is gone, removed or asks for a newer one. The phone's id says whose, the request's query how
/// large it is to be.
pub type Video = fn(phone: &str, query: &str, out: &mut dyn Write);
const VIDEO: Option<Video> = Some(crate::phone_video::answer);

/// Whether the first panel is a real one that is there: `[device]` is then no phone's.
pub type RealPanel = Box<dyn Fn(&Config) -> bool + Send + Sync>;

struct Shared {
    data: PathBuf,
    config_file: PathBuf,
    /// this computer's name
    own: String,
    times: Times,
    /// the addresses that are answered
    admits: fn(IpAddr) -> bool,
    real_panel: RealPanel,
    video: Option<Video>,
    inner: Mutex<Inner>,
    news: Condvar,
    /// what the page's files are (their SHA-256): a page that was open while Libre Panel was
    /// updated loads itself anew
    build: OnceLock<String>,
}

/// The phones let in, and the server they talk to.
pub struct Phones {
    shared: Arc<Shared>,
}

impl Phones {
    pub fn new(home: &Home, config_file: PathBuf, real_panel: RealPanel) -> Phones {
        Phones::with(
            home,
            config_file,
            real_panel,
            VIDEO,
            TIMES,
            addresses::at_home,
        )
    }

    fn with(
        home: &Home,
        config_file: PathBuf,
        real_panel: RealPanel,
        video: Option<Video>,
        times: Times,
        admits: fn(IpAddr) -> bool,
    ) -> Phones {
        Phones {
            shared: Arc::new(Shared {
                data: home.data.clone(),
                config_file,
                own: addresses::own_name(),
                times,
                admits,
                real_panel,
                video,
                inner: Mutex::new(Inner {
                    on: false,
                    port: lp_config::PHONES_PORT,
                    phones: Vec::new(),
                    read: false,
                    met: HashMap::new(),
                    pairing: None,
                    linger: None,
                    server: None,
                    problem: String::new(),
                    taken: 0,
                    clock: false,
                    over: false,
                }),
                news: Condvar::new(),
                build: OnceLock::new(),
            }),
        }
    }

    /// The server brought in line with config.toml: started, stopped or moved to another port.
    pub fn follow(&self, config: &Config) {
        self.shared.follow(config);
    }

    /// The app quits: the lines' last word goes out, then the server stops.
    pub fn stop(&self) {
        let open = {
            let mut inner = self.shared.lock();
            inner.over = true;
            inner.pairing = None;
            inner.linger = None;
            inner.met.values().any(|met| met.on.is_some())
        };
        if open {
            std::thread::sleep(Duration::from_millis(150));
        }
        self.shared.settle(&mut self.shared.lock());
    }

    /// `GET /api/phones`: what Settings shows.
    pub fn state(&self) -> Value {
        self.shared.state()
    }

    /// `POST /api/phones`: `{"action": ...}`: "pair" (a code; `id`: for a phone that is known),
    /// "cancel", "rename" (`id`, `name`), "remove" (`id`), "on", "off" and "port" (`port`).
    /// Err: what is wrong, for the person.
    pub fn act(&self, asked: &Value) -> Result<Value, String> {
        let shared = &self.shared;
        let of = |key: &str| asked.as_dict().and_then(|asked| asked.get(key));
        let id = of("id").and_then(Value::as_str);
        match of("action").and_then(Value::as_str).unwrap_or("") {
            "pair" => shared.open_pairing(id)?,
            "cancel" => {
                let mut inner = shared.lock();
                inner.pairing = None;
                shared.settle(&mut inner);
            }
            "rename" => {
                let name = of("name").and_then(Value::as_str).unwrap_or("");
                shared.rename(id.unwrap_or(""), name)?;
            }
            "remove" => shared.remove(id.unwrap_or(""))?,
            action @ ("on" | "off") => {
                shared.write(&[Change::Value(
                    "phones.on".into(),
                    Toml::Bool(action == "on"),
                )])?;
            }
            "port" => {
                let port = of("port").and_then(Value::to_f64).unwrap_or(0.0);
                let port = Toml::Int((port as i64).into());
                shared.write(&[Change::Value("phones.port".into(), port)])?;
            }
            _ => return Err("expected {\"action\": \"pair\", \"cancel\", ...}".into()),
        }
        Ok(shared.state())
    }
}

/// Where the next phone's panel would be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// `[device]`: there is no other panel
    First,
    /// a new one of `[[panels]]`
    Beside,
    /// config.toml takes no more
    Full,
}

/// What of `[device]` a phone changes: put back as it was when the phone is removed.
const TAKEN: [&str; 6] = [
    "driver",
    "model",
    "brightness",
    "rotate",
    "orientation",
    "port",
];

fn string_of<'a>(table: &'a Table, key: &str) -> Option<&'a str> {
    match table.get(key) {
        Some(Toml::Str(value)) => Some(value),
        _ => None,
    }
}

/// The tables of `[[panels]]` in a config.toml as it was read.
fn panels_of(data: &Table) -> Vec<Table> {
    let Some(Toml::Array(tables)) = data.get("panels") else {
        return Vec::new();
    };
    let table = |item: &Toml| match item {
        Toml::Table(table) => Some(table.clone()),
        _ => None,
    };
    tables.iter().filter_map(table).collect()
}

fn device_of(data: &Table) -> Table {
    match data.get("device") {
        Some(Toml::Table(device)) => device.clone(),
        _ => Table::new(),
    }
}

/// The phone each panel of a config.toml is, by the panel's number (1: `[device]`).
fn phones_in(data: &Table) -> Vec<(usize, String)> {
    let device = device_of(data);
    let panels = panels_of(data);
    (std::iter::once(&device).chain(&panels))
        .enumerate()
        .filter(|(_, table)| string_of(table, "driver") == Some(DRIVER))
        .filter_map(|(n, table)| Some((n + 1, string_of(table, "phone")?.to_string())))
        .filter(|(_, id)| is_id(id))
        .collect()
}

/// Where a new phone goes: `[device]` where that names no panel and none is there (nothing set,
/// or only the picture file), else beside it, as far as config.toml takes more.
fn place_for(config: &Config, real_panel: impl Fn(&Config) -> bool) -> Place {
    let device = &config.device;
    let free = match device.driver.as_str() {
        "virtual" => true,
        "auto" => device.model == "auto" && device.port.is_empty() && !real_panel(config),
        _ => false,
    };
    match (free, config.panels.len()) {
        (true, _) => Place::First,
        (_, n) if n < lp_config::MORE_PANELS => Place::Beside,
        _ => Place::Full,
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // -- the phones known ----------------------------------------------------------------------

    fn known_file(&self) -> PathBuf {
        self.config_file.with_file_name(KNOWN_FILE)
    }

    fn read_known(&self) -> Vec<Phone> {
        let Ok(text) = std::fs::read_to_string(self.known_file()) else {
            return Vec::new();
        };
        let told = lp_py::json::loads(&text).ok();
        let listed = told.as_ref().and_then(Value::as_dict);
        let listed = listed
            .and_then(|told| told.get("phones"))
            .and_then(Value::as_list);
        listed
            .unwrap_or(&[])
            .iter()
            .filter_map(Phone::read)
            .collect()
    }

    /// phones.json written, for this user only (as notify.json), and put in its place at once.
    fn write_known(&self, phones: &[Phone]) -> std::io::Result<()> {
        let path = self.known_file();
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = path.with_file_name(format!(".{KNOWN_FILE}.{}", std::process::id()));
        let told = Value::List(phones.iter().map(Phone::told).collect());
        let told = lp_py::json::dumps(&dict([("phones", told)]), &lp_py::json::Dumps::file(2));
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        // (config.toml's folder may be a user's while this runs with the highest rights)
        let mut file = lp_devices::rights::not_followed(&mut open).open(&temporary)?;
        file.write_all(told.as_bytes())?;
        drop(file);
        std::fs::rename(&temporary, &path)
    }

    fn unsaved(why: &str) -> String {
        said(
            "The settings could not be saved: {why}",
            &[("why", text(why))],
        )
    }

    // -- config.toml ---------------------------------------------------------------------------

    fn config(&self) -> Result<Config, String> {
        lp_config::load_config(&self.config_file, lp_config::platform()).map_err(|why| why.msg)
    }

    /// config.toml as it is written, its tables unchecked.
    fn raw(&self) -> Table {
        let read = std::fs::read(&self.config_file).ok();
        let text = read.and_then(|bytes| lp_py::codecs::read_text(&bytes).ok());
        text.and_then(|text| lp_py::toml::loads(&text).ok())
            .unwrap_or_default()
    }

    /// Changes written to config.toml, and followed here at once.
    fn write(self: &Arc<Self>, changes: &[Change]) -> Result<(), String> {
        if !changes.is_empty() {
            lp_config::edit::edit_config(changes, &self.config_file, lp_config::platform())
                .map_err(|why| Shared::unsaved(&why.msg))?;
        }
        self.follow(&self.config()?);
        Ok(())
    }

    fn follow(self: &Arc<Self>, config: &Config) {
        let mut inner = self.lock();
        inner.on = config.phones.on;
        inner.port = config.phones.port;
        if !inner.read && inner.on {
            inner.read = true;
            inner.phones = self.read_known();
        }
        self.settle(&mut inner);
    }

    /// The entry of a new phone in config.toml: what is written, and what `[device]` said
    /// before where the phone takes that.
    fn entry(&self, id: &str) -> Result<(Vec<Change>, Option<Dict>), String> {
        let config = self.config()?;
        let data = self.raw();
        let value = |key: &str, value: Toml| Change::Value(format!("device.{key}"), value);
        let named = |text: &str| Toml::Str(text.to_string());
        match place_for(&config, &self.real_panel) {
            Place::First => {
                let device = device_of(&data);
                let before = TAKEN.into_iter().filter_map(|key| {
                    let was = device.get(key)?;
                    Some((key.to_string(), crate::sensors::value_of(was)))
                });
                let mut changes = vec![
                    value("driver", named(DRIVER)),
                    value("phone", named(id)),
                    value("brightness", Toml::Int(100.into())), // (a phone dims itself)
                ];
                // (what was set for a panel on a cable is not meant for a phone)
                let usual = [
                    ("model", named("auto")),
                    ("rotate", Toml::Int(0.into())),
                    ("orientation", named("")),
                    ("port", named("")),
                ];
                for (key, usual) in usual {
                    if device.get(key).is_some_and(|was| *was != usual) {
                        changes.push(value(key, usual));
                    }
                }
                Ok((changes, Some(before.collect())))
            }
            Place::Beside => {
                let mut panels = panels_of(&data);
                let mut table = Table::new();
                table.insert("driver".into(), named(DRIVER));
                table.insert("phone".into(), named(id));
                table.insert("follow_brightness".into(), Toml::Bool(false));
                table.insert("brightness".into(), Toml::Int(100.into()));
                panels.push(table);
                Ok((vec![Change::Tables("panels".into(), panels)], None))
            }
            Place::Full => Err(said(
                "Libre Panel drives at most {count} panels at once: remove one before you add a phone.",
                &[("count", Value::int(1 + lp_config::MORE_PANELS as i64))],
            )),
        }
    }

    /// What takes a phone's entry out of config.toml again.
    fn without(&self, id: &str, before: Option<&Dict>) -> Vec<Change> {
        let data = self.raw();
        let mut changes = Vec::new();
        for (panel, phone) in phones_in(&data) {
            if phone != id || panel != 1 {
                continue;
            }
            for key in TAKEN {
                let name = format!("device.{key}");
                let was = before.and_then(|before| before.get(key));
                changes.push(match was.and_then(crate::settings::toml_of) {
                    Some(was) => Change::Value(name, was),
                    None => Change::Unset(name),
                });
            }
            changes.push(Change::Unset("device.phone".into()));
        }
        let panels = panels_of(&data);
        let kept: Vec<Table> = (panels.iter())
            .filter(|table| string_of(table, "phone") != Some(id))
            .cloned()
            .collect();
        if kept.len() < panels.len() {
            changes.push(Change::Tables("panels".into(), kept));
        }
        changes
    }

    // -- letting one in ------------------------------------------------------------------------

    /// A code made on a click in Settings; the click switches `[phones]` on.
    fn open_pairing(self: &Arc<Self>, again: Option<&str>) -> Result<(), String> {
        let config = self.config()?;
        match again {
            Some(id) => {
                let there = phones_in(&self.raw()).iter().any(|(_, phone)| phone == id);
                if !is_id(id) || !(there || self.lock().phones.iter().any(|one| one.id == id)) {
                    return Err(t("This phone is no longer known."));
                }
            }
            None => {
                self.entry("0000000000")?; // (is there room: said before the code is made)
            }
        }
        let code = new_code().map_err(|why| Shared::unsaved(&why.to_string()))?;
        let made = Instant::now();
        self.lock().pairing = Some(Pairing {
            code,
            made,
            until: made + self.times.code,
            tries: 0,
            again: again.map(str::to_string),
        });
        let on = Change::Value("phones.on".into(), Toml::Bool(true));
        let changes = if config.phones.on { vec![] } else { vec![on] };
        let written = self.write(&changes);
        if written.is_err() {
            self.lock().pairing = None;
        }
        written
    }

    /// A phone hands in a code: its id, its token and its name, or why not (the answer's
    /// status, a word for the page and one for the person).
    fn pair(
        self: &Arc<Self>,
        code: &str,
        name: &str,
    ) -> Result<Value, (u16, &'static str, String)> {
        let over = || t("This code is no longer good. Make a new one on the PC.");
        let again = {
            let mut inner = self.lock();
            let now = Instant::now();
            let Some(pairing) = inner.pairing.as_mut().filter(|one| now < one.until) else {
                return Err((403, "over", over()));
            };
            if !crate::access::matches(Some(&typed_code(code)), &pairing.code) {
                pairing.tries += 1;
                if pairing.tries < TRIES {
                    return Err((
                        403,
                        "code",
                        t("That is not the code. Look at it again on the PC."),
                    ));
                }
                // (guessed at: whoever it was, this code opens nothing any more)
                inner.pairing = None;
                inner.linger = Some(now + self.times.linger);
                self.news.notify_all();
                say("a pairing code was tried too often: it is no longer good");
                return Err((403, "over", over()));
            }
            // (good once: taken before anything else is done, whoever else hands it in now)
            let pairing = inner.pairing.take();
            inner.linger = Some(now + self.times.linger);
            self.news.notify_all();
            pairing.and_then(|pairing| pairing.again)
        };
        let failed = |why: String| (500, "failed", why);
        let token = crate::access::token_urlsafe(32)
            .map_err(|why| failed(Shared::unsaved(&why.to_string())))?;
        let (id, name) = self
            .let_in(again, &sha256(token.as_bytes()), name)
            .map_err(failed)?;
        Ok(dict([
            ("id", text(&id)),
            ("token", text(&token)),
            ("name", text(&name)),
        ]))
    }

    /// The phone written down with its token's SHA-256, and its panel into config.toml.
    fn let_in(
        self: &Arc<Self>,
        again: Option<String>,
        token: &str,
        name: &str,
    ) -> Result<(String, String), String> {
        // (config.toml's panels are read here and written back whole, as Settings does it)
        let _writing = crate::settings::WRITING.lock();
        let now = crate::share::local_time(crate::clock::now());
        let day = format!("{:04}-{:02}-{:02}", now[0], now[1], now[2]);
        let known = self.lock().phones.clone();
        let mut phones = known.clone();
        let (phone, changes) = match &again {
            Some(id) => {
                let was = phones.iter().find(|one| one.id == *id);
                let phone = Phone {
                    id: id.clone(),
                    name: was.map_or_else(|| plain_name(name), |was| was.name.clone()),
                    token: token.to_string(),
                    day,
                    seen: None,
                    before: was.and_then(|was| was.before.clone()),
                };
                // (its panel taken out of config.toml meanwhile: a new one)
                let there = phones_in(&self.raw()).iter().any(|(_, one)| one == id);
                match there {
                    true => (phone, Vec::new()),
                    false => {
                        let (changes, before) = self.entry(id)?;
                        (Phone { before, ..phone }, changes)
                    }
                }
            }
            None => {
                let id = hex(&random::<8>().map_err(|why| Shared::unsaved(&why.to_string()))?);
                let (changes, before) = self.entry(&id)?;
                let phone = Phone {
                    id,
                    name: plain_name(name),
                    token: token.to_string(),
                    day,
                    seen: None,
                    before,
                };
                (phone, changes)
            }
        };
        let (id, name) = (phone.id.clone(), phone.name.clone());
        phones.retain(|one| one.id != id);
        phones.push(phone);
        self.write_known(&phones)
            .map_err(|why| Shared::unsaved(&why.to_string()))?;
        self.lock().phones = phones;
        if let Err(why) = self.write(&changes) {
            // (no panel without its entry: the phone stays out)
            let _ = self.write_known(&known);
            self.lock().phones = known;
            return Err(why);
        }
        self.part(&id); // (whoever is there with an older token)
        say("a phone was paired");
        Ok((id, name))
    }

    /// The connections of a phone end.
    fn part(&self, id: &str) {
        let server = self.lock().server.clone();
        if let Some(gate) = server {
            gate.part(id);
        }
    }

    fn rename(&self, id: &str, name: &str) -> Result<(), String> {
        let mut inner = self.lock();
        let mut phones = inner.phones.clone();
        let Some(phone) = phones.iter_mut().find(|one| one.id == id) else {
            return Err(t("This phone is no longer known."));
        };
        phone.name = plain_name(name);
        self.write_known(&phones)
            .map_err(|why| Shared::unsaved(&why.to_string()))?;
        inner.phones = phones;
        Ok(())
    }

    /// A phone taken out: first its token, then its panel.
    fn remove(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let before = {
            let mut inner = self.lock();
            let was = inner.phones.iter().find(|one| one.id == id).cloned();
            inner.phones.retain(|one| one.id != id);
            inner.met.remove(id);
            let phones = inner.phones.clone();
            if was.is_some() {
                // (the line that says "removed" goes out before the server may stop)
                inner.linger = Some(Instant::now() + self.times.linger);
                self.write_known(&phones)
                    .map_err(|why| Shared::unsaved(&why.to_string()))?;
            }
            was.and_then(|was| was.before)
        };
        phone_line::drop_line(id);
        let _writing = crate::settings::WRITING.lock();
        self.write(&self.without(id, before.as_ref()))
    }

    // -- the server, as it is wanted -------------------------------------------------------------

    /// The server started or stopped as it is wanted now, and the clock that looks again.
    fn settle(self: &Arc<Self>, inner: &mut Inner) {
        let now = Instant::now();
        if inner.pairing.as_ref().is_some_and(|one| now >= one.until) {
            inner.pairing = None;
        }
        if inner.linger.is_some_and(|until| now >= until) {
            inner.linger = None;
        }
        let some = !inner.phones.is_empty() || inner.pairing.is_some();
        let wanted = inner.on && !inner.over && some;
        let stays = inner.on && !inner.over && inner.linger.is_some() && inner.server.is_some();
        if let Some(gate) = inner.server.take() {
            match (wanted || stays) && gate.port == inner.port {
                true => inner.server = Some(gate),
                false => gate.close(),
            }
        }
        if !wanted {
            inner.problem.clear();
        } else if inner.server.is_none() {
            match Gate::open(self, inner.port) {
                Ok(gate) => {
                    say(&format!("phones are answered on port {}", inner.port));
                    inner.server = Some(gate);
                    inner.problem.clear();
                    inner.taken = 0;
                }
                Err(why) => {
                    inner.problem = said(
                        "Port {port} cannot be used ({why}): another program may have it.",
                        &[
                            ("port", Value::int(inner.port.into())),
                            ("why", text(&why.to_string())),
                        ],
                    );
                    if inner.taken != inner.port {
                        inner.taken = inner.port;
                        say(&format!(
                            "phones: port {} cannot be used: {why}",
                            inner.port
                        ));
                    }
                }
            }
        }
        if !inner.clock && self.next_look(inner).is_some() {
            let shared = Arc::clone(self);
            let thread = std::thread::Builder::new().name("phones-clock".into());
            inner.clock = thread.spawn(move || shared.clock()).is_ok();
        }
        self.news.notify_all(); // (it may have another moment to wait for now)
    }

    /// When the server is to be looked at again by itself: as a code or the stay after it ends,
    /// or to try a port that was taken. None: only when something changes.
    fn next_look(&self, inner: &Inner) -> Option<Instant> {
        if inner.over {
            return None;
        }
        let retry = (!inner.problem.is_empty()).then(|| Instant::now() + self.times.retry);
        let code = inner.pairing.as_ref().map(|one| one.until);
        [code, inner.linger, retry].into_iter().flatten().min()
    }

    fn clock(self: Arc<Self>) {
        let mut inner = self.lock();
        while let Some(at) = self.next_look(&inner) {
            let wait = at.saturating_duration_since(Instant::now());
            let waited = self.news.wait_timeout(inner, wait);
            inner = waited.unwrap_or_else(PoisonError::into_inner).0;
            self.settle(&mut inner);
        }
        inner.clock = false;
    }

    // -- what Settings shows ---------------------------------------------------------------------

    fn state(&self) -> Value {
        let data = self.raw();
        let panels = phones_in(&data);
        let place = self
            .config()
            .ok()
            .map(|config| place_for(&config, &self.real_panel));
        let place = match place {
            Some(Place::First) => "first",
            Some(Place::Beside) => "beside",
            _ => "full",
        };
        let now = Instant::now();
        let inner = self.lock();
        let port = inner.port;
        let pairing = inner
            .pairing
            .as_ref()
            .filter(|one| now < one.until)
            .map(|one| {
                let came = inner
                    .server
                    .as_ref()
                    .is_some_and(|gate| gate.came_since(one.made));
                let ways = (addresses::here().into_iter()).map(|way| {
                    let url = format!("http://{}:{port}/", way.address);
                    let code = crate::qr::encode(&format!("{url}#{}", one.code));
                    dict([
                        ("url", text(&url)),
                        ("adapter", text(&way.name)),
                        ("made_up", Value::Bool(way.made_up)),
                        (
                            "side",
                            Value::int(code.as_ref().map_or(0, |code| code.side() as i64)),
                        ),
                        (
                            "path",
                            text(&code.map_or(String::new(), |code| code.path())),
                        ),
                    ])
                });
                let (first, last) = one.code.split_at(CODE_LENGTH / 2);
                let named = match self.own.is_empty() {
                    true => String::new(),
                    false => format!("http://{}.local:{port}/", self.own),
                };
                dict([
                    ("code", text(&format!("{first}-{last}"))),
                    (
                        "left_s",
                        whole(one.until.saturating_duration_since(now).as_secs()),
                    ),
                    ("again", one.again.as_deref().map_or(Value::None, text)),
                    // (a minute, and nothing knocked: a firewall, or another network)
                    (
                        "nobody",
                        Value::Bool(!came && now >= one.made + self.times.nobody),
                    ),
                    ("ways", Value::List(ways.collect())),
                    ("named", text(&named)),
                ])
            });
        let mut phones = Vec::new();
        for phone in &inner.phones {
            let panel = panels
                .iter()
                .find(|(_, id)| *id == phone.id)
                .map(|(panel, _)| *panel);
            let met = inner.met.get(&phone.id);
            let screen = met.and_then(|met| met.screen);
            let fps = met.filter(|met| met.on.is_some()).map(|met| met.told.fps);
            phones.push(dict([
                ("id", text(&phone.id)),
                ("name", text(&phone.name)),
                ("known", Value::Bool(true)),
                ("day", text(&phone.day)),
                (
                    "panel",
                    panel.map_or(Value::None, |panel| Value::int(panel as i64)),
                ),
                (
                    "connected",
                    Value::Bool(met.is_some_and(|met| met.on.is_some())),
                ),
                ("seen", phone.seen.map_or(Value::None, Value::int)),
                (
                    "screen",
                    screen.map_or(Value::None, |screen| {
                        let pixels = |side: f64| Value::int((side * screen.ratio).round() as i64);
                        Value::List(vec![pixels(screen.width), pixels(screen.height)])
                    }),
                ),
                (
                    "fps",
                    fps.filter(|fps| *fps > 0.0)
                        .map_or(Value::None, Value::Float),
                ),
            ]));
        }
        // (panels of phones nobody knows here: config.toml came from a backup)
        for (panel, id) in &panels {
            if !inner.phones.iter().any(|phone| phone.id == *id) {
                phones.push(dict([
                    ("id", text(id)),
                    ("name", text(&t("Phone"))),
                    ("known", Value::Bool(false)),
                    ("panel", Value::int(*panel as i64)),
                    ("connected", Value::Bool(false)),
                ]));
            }
        }
        dict([
            ("on", Value::Bool(inner.on)),
            ("port", Value::int(port.into())),
            ("running", Value::Bool(inner.server.is_some())),
            ("problem", text(&inner.problem)),
            ("place", text(place)),
            ("most", Value::int(1 + lp_config::MORE_PANELS as i64)),
            ("pairing", pairing.unwrap_or(Value::None)),
            ("phones", Value::List(phones)),
        ])
    }

    // -- a phone's visit ---------------------------------------------------------------------------

    /// The phone a token is (its id), and that it was heard of.
    fn phone_of(&self, token: Option<&str>) -> Option<String> {
        let given = sha256(token?.as_bytes());
        let mut inner = self.lock();
        let mut found = None;
        for phone in &inner.phones {
            // (all of them, whichever it is: the time says nothing)
            if crate::access::matches(Some(&given), &phone.token) {
                found = Some(phone.id.clone());
            }
        }
        if let Some(met) = found.as_ref().and_then(|id| inner.met.get_mut(id)) {
            met.heard = Instant::now();
        }
        found
    }

    /// What proves to a phone that this is the PC that let it in, and not another one that has its
    /// address by now: the SHA-256 of what is kept of its token, a colon and the 32 hex digits the
    /// phone drew for this one question (`ask`). None where the phone is not known. It tells
    /// nobody anything that would let them in.
    fn proof(&self, id: &str, ask: &str) -> Option<String> {
        let drawn = ask.len() == 32 && ask.bytes().all(|b| b.is_ascii_hexdigit());
        let inner = self.lock();
        let phone = inner.phones.iter().find(|one| drawn && one.id == id)?;
        Some(sha256(format!("{}:{ask}", phone.token).as_bytes()))
    }

    /// The phone is there: the number of its visit.
    fn came(&self, id: &str, screen: Screen) -> u64 {
        let mut inner = self.lock();
        let met = inner.met.entry(id.to_string()).or_insert_with(|| Met {
            visits: 0,
            on: None,
            screen: None,
            told: Told::default(),
            heard: Instant::now(),
        });
        met.visits += 1;
        met.on = Some(met.visits);
        met.screen = Some(screen);
        met.told = Told::default();
        met.heard = Instant::now();
        met.visits
    }

    /// Its visit is over, unless a newer one took its place.
    fn went(&self, id: &str, visit: u64) {
        let mut inner = self.lock();
        match inner.met.get_mut(id) {
            Some(met) if met.on == Some(visit) => met.on = None,
            _ => return,
        }
        let mut phones = inner.phones.clone();
        if let Some(phone) = phones.iter_mut().find(|one| one.id == id) {
            phone.seen = Some(crate::clock::now() as i64);
            let _ = self.write_known(&phones); // (only when it was last there is lost)
            inner.phones = phones;
        }
    }

    /// Whether the phone has said nothing for so long that it is gone, or is no longer known.
    fn silent(&self, id: &str) -> bool {
        let inner = self.lock();
        (inner.met.get(id)).is_none_or(|met| met.heard.elapsed() > self.times.silent)
    }

    fn knows(&self, id: &str) -> bool {
        self.lock().phones.iter().any(|one| one.id == id)
    }
}

// -- the connections ---------------------------------------------------------------------------------

/// A connection that is open: who it is with, its socket to end it by, and the phone on it.
struct Seat {
    from: IpAddr,
    stream: TcpStream,
    phone: Option<String>,
    /// it is the phone's video
    video: bool,
}

/// The server while it runs: its port, and who is in.
struct Gate {
    port: u16,
    closed: AtomicBool,
    seats: Mutex<HashMap<u64, Seat>>,
    /// when somebody who is not this computer itself last knocked
    knocked: Mutex<Option<Instant>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

/// Leaves its seat as its connection ends.
struct Seated {
    gate: Arc<Gate>,
    number: u64,
}

impl Drop for Seated {
    fn drop(&mut self) {
        self.gate.seats().remove(&self.number);
    }
}

impl Seated {
    /// Whose connection it is from now on; None: nobody's.
    fn is(&self, phone: Option<&str>) {
        if let Some(seat) = self.gate.seats().get_mut(&self.number) {
            seat.phone = phone.map(String::from);
        }
    }

    /// The phone's video from now on: one before it ends.
    fn is_video(&self) {
        let mut seats = self.gate.seats();
        let phone = (seats.get(&self.number)).and_then(|seat| seat.phone.clone());
        for (number, seat) in seats.iter_mut() {
            if *number == self.number {
                seat.video = true;
            } else if seat.video && seat.phone == phone {
                let _ = seat.stream.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Gate {
    fn seats(&self) -> MutexGuard<'_, HashMap<u64, Seat>> {
        self.seats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The server on `port`, in every network this computer is in: who is answered is decided
    /// by the address a connection comes from.
    fn open(shared: &Arc<Shared>, port: u16) -> std::io::Result<Arc<Gate>> {
        let listener = crate::server::bind_alone(Ipv4Addr::UNSPECIFIED, port)?;
        let gate = Arc::new(Gate {
            port: listener.local_addr()?.port(),
            closed: AtomicBool::new(false),
            seats: Mutex::default(),
            knocked: Mutex::new(None),
            thread: Mutex::new(None),
        });
        let (own, shared) = (Arc::clone(&gate), Arc::clone(shared));
        let thread = std::thread::Builder::new().name("phones".into());
        let thread = thread.spawn(move || own.answer(&listener, &shared))?;
        *gate.thread.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread);
        Ok(gate)
    }

    fn answer(self: &Arc<Self>, listener: &TcpListener, shared: &Arc<Shared>) {
        let mut number = 0u64;
        loop {
            let (stream, from) = match listener.accept() {
                Ok(come) => come,
                Err(_) if self.closed.load(Ordering::Relaxed) => return,
                Err(_) => {
                    // (too many files open, or a connection that broke off: not at once again)
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
            };
            if self.closed.load(Ordering::Relaxed) {
                return;
            }
            crate::server::own_socket(&stream);
            if !(shared.admits)(from.ip()) {
                continue; // (closed, and nothing said)
            }
            let own = stream.local_addr().is_ok_and(|to| to.ip() == from.ip());
            if !own && !from.ip().is_loopback() {
                let mut knocked = self.knocked.lock().unwrap_or_else(PoisonError::into_inner);
                *knocked = Some(Instant::now());
            }
            number += 1;
            let Some(seated) = self.seat(number, from.ip(), &stream) else {
                continue; // (too many: closed, never kept waiting)
            };
            let shared = Arc::clone(shared);
            let thread = std::thread::Builder::new().name("phone".into());
            let _ = thread.spawn(move || talk(&shared, stream, &seated));
        }
    }

    /// A seat for a connection; None where there are too many, in all or from its address.
    fn seat(self: &Arc<Self>, number: u64, from: IpAddr, stream: &TcpStream) -> Option<Seated> {
        let mut seats = self.seats();
        let alike = seats.values().filter(|seat| seat.from == from).count();
        if seats.len() >= MOST_SEATS || alike >= MOST_FROM_ONE {
            return None;
        }
        let seat = Seat {
            from,
            stream: stream.try_clone().ok()?,
            phone: None,
            video: false,
        };
        seats.insert(number, seat);
        Some(Seated {
            gate: Arc::clone(self),
            number,
        })
    }

    fn came_since(&self, moment: Instant) -> bool {
        let knocked = self.knocked.lock().unwrap_or_else(PoisonError::into_inner);
        knocked.is_some_and(|at| at >= moment)
    }

    /// The connections of one phone end.
    fn part(&self, phone: &str) {
        for seat in self.seats().values() {
            if seat.phone.as_deref() == Some(phone) {
                let _ = seat.stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// The server ends: its port is free when this returns, and every connection is closed.
    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        // (its thread sleeps until somebody knocks)
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let knocked = TcpStream::connect_timeout(&own, Duration::from_secs(1));
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let (Ok(_), Some(thread)) = (knocked, thread) {
            let _ = thread.join();
        }
        for seat in self.seats().values() {
            let _ = seat.stream.shutdown(Shutdown::Both);
        }
        say("phones are no longer answered");
    }
}

/// A request, read whole.
struct Request {
    method: String,
    path: String,
    query: String,
    /// the names in small letters
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        let found = self.headers.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The body, a JSON object.
    fn json(&self) -> Option<Dict> {
        let text = std::str::from_utf8(&self.body).ok()?;
        match lp_py::json::loads(text).ok()? {
            Value::Dict(told) => Some(told),
            _ => None,
        }
    }

    /// Its line and headers; Err: the status that says what is wrong with them.
    fn head(head: &[u8]) -> Result<Request, u16> {
        let head = std::str::from_utf8(head).map_err(|_| 400u16)?;
        let mut lines = head.split("\r\n");
        let words: Vec<&str> = lines.next().unwrap_or("").split(' ').collect();
        let [method, target, "HTTP/1.1" | "HTTP/1.0"] = words[..] else {
            return Err(400);
        };
        if !target.starts_with('/') || target.bytes().any(|b| b.is_ascii_control()) {
            return Err(400);
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let mut request = Request {
            method: method.to_string(),
            path: path.to_string(),
            query: query.to_string(),
            headers: Vec::new(),
            body: Vec::new(),
        };
        for line in lines {
            let (name, value) = line.split_once(':').ok_or(400u16)?;
            let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
            if name.is_empty() || !name.bytes().all(fits) {
                return Err(400);
            }
            let name = name.to_ascii_lowercase();
            // (said twice, one part of the way could believe the other)
            let once = ["host", "content-length", HEADER, "origin"].contains(&name.as_str());
            if once && request.header(&name).is_some() {
                return Err(400);
            }
            request.headers.push((name, value.trim().to_string()));
        }
        Ok(request)
    }

    /// How long its body is to be.
    fn length(&self) -> Result<usize, u16> {
        if self.header("transfer-encoding").is_some() {
            return Err(501);
        }
        let Some(given) = self.header("content-length") else {
            return Ok(0);
        };
        if given.is_empty() || !given.bytes().all(|b| b.is_ascii_digit()) {
            return Err(400);
        }
        match given.parse::<usize>() {
            Ok(length) if length <= MAX_BODY => Ok(length),
            _ => Err(413),
        }
    }
}

/// Why no request came.
enum Unread {
    /// the other side is gone, or took too long to begin
    Gone,
    /// it is answered with this status, and that is the end
    Refused(u16),
}

/// A connection's two ways, each with an end to its patience.
struct Wire {
    stream: TcpStream,
    /// what was read beyond the last request
    held: Vec<u8>,
}

impl Wire {
    /// More of what is sent, until `until`: whether some came.
    fn more(&mut self, until: Instant) -> bool {
        let wait = until.saturating_duration_since(Instant::now());
        if wait.is_zero() || self.stream.set_read_timeout(Some(wait)).is_err() {
            return false;
        }
        let mut some = [0u8; 2048];
        match self.stream.read(&mut some) {
            Ok(count) if count > 0 => {
                self.held.extend_from_slice(&some[..count]);
                true
            }
            _ => false,
        }
    }

    /// The next request: waited for at most `idle`, and whole within `times.request` of its
    /// first byte, however slowly it trickles in.
    fn request(&mut self, idle: Duration, times: &Times) -> Result<Request, Unread> {
        if self.held.is_empty() && !self.more(Instant::now() + idle) {
            return Err(Unread::Gone);
        }
        if !self.held[0].is_ascii_alphabetic() {
            // (a browser that tries https first: told at once that there is none here)
            return Err(Unread::Refused(400));
        }
        let until = Instant::now() + times.request;
        let end = loop {
            if let Some(end) = self.held.windows(4).position(|four| four == b"\r\n\r\n") {
                break end;
            }
            if self.held.len() > MAX_HEAD {
                return Err(Unread::Refused(431));
            }
            if !self.more(until) {
                return Err(Unread::Gone);
            }
        };
        if end > MAX_HEAD {
            return Err(Unread::Refused(431));
        }
        let mut request = Request::head(&self.held[..end]).map_err(Unread::Refused)?;
        let length = request.length().map_err(Unread::Refused)?;
        while self.held.len() < end + 4 + length {
            if !self.more(until) {
                return Err(Unread::Gone);
            }
        }
        request.body = self.held[end + 4..end + 4 + length].to_vec();
        self.held.drain(..end + 4 + length);
        Ok(request)
    }

    /// All of it sent within `within`, however slowly the other side reads.
    fn send(&mut self, bytes: &[u8], within: Duration) -> bool {
        let until = Instant::now() + within;
        let mut left = bytes;
        while !left.is_empty() {
            let wait = until.saturating_duration_since(Instant::now());
            if wait.is_zero() || self.stream.set_write_timeout(Some(wait)).is_err() {
                return false;
            }
            match self.stream.write(left) {
                Ok(count) if count > 0 => left = &left[count..],
                Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
                _ => return false,
            }
        }
        true
    }

    /// Whether the other side closed the connection (or sends what nobody asked for).
    fn left(&self) -> bool {
        if self.stream.set_nonblocking(true).is_err() {
            return true;
        }
        let peeked = self.stream.peek(&mut [0u8; 1]);
        let there = peeked.is_err_and(|why| why.kind() == std::io::ErrorKind::WouldBlock);
        self.stream.set_nonblocking(false).is_err() || !there
    }

    /// The end after an answer: what the other side still sends is taken for a moment, as a
    /// socket closed over it would take the answer back.
    fn end(mut self) {
        let _ = self.stream.shutdown(Shutdown::Write);
        let until = Instant::now() + Duration::from_millis(500);
        let mut taken = 0;
        while taken < 256 * 1024 && self.more(until) {
            taken += self.held.len();
            self.held.clear();
        }
    }
}

/// What may load on the page: its own files and nothing else. (`child-src`: what Safari before
/// 15.5 goes by for a worker.)
const PAGE_POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self' blob: data:; media-src 'self' blob:; font-src 'self'; connect-src 'self'; \
    worker-src 'self'; child-src 'self'; manifest-src 'self'; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'";
/// The page's worker runs the program, which is WebAssembly; browsers before 2022 (Safari 15:
/// the last of many an old iPad) count that as eval.
const WORKER_POLICY: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval' \
    'unsafe-eval'; connect-src 'self'";

/// The answer of a phone's video, to write into.
struct Pictures<'a> {
    shared: &'a Shared,
    phone: &'a str,
    wire: &'a mut Wire,
    seated: &'a Seated,
}

impl Pictures<'_> {
    fn over(&self) -> bool {
        self.seated.gate.closed.load(Ordering::Relaxed) || self.shared.silent(self.phone)
    }
}

impl Write for Pictures<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match !self.over() && self.wire.send(bytes, self.shared.times.answer) {
            true => Ok(bytes.len()),
            false => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Whether the phone is still there, for while there is nothing to write: each write is on
    /// its way as it returns.
    fn flush(&mut self) -> std::io::Result<()> {
        match !self.over() && !self.wire.left() {
            true => Ok(()),
            false => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }
}

/// An answer: its status, its headers and its body.
struct Answer {
    status: u16,
    kind: &'static str,
    /// more header lines, each with its line break
    more: String,
    body: Arc<Vec<u8>>,
}

impl Answer {
    fn of(status: u16, kind: &'static str, body: Vec<u8>) -> Answer {
        Answer {
            status,
            kind,
            more: "Cache-Control: no-store\r\n".into(),
            body: Arc::new(body),
        }
    }

    fn json(status: u16, told: &Value) -> Answer {
        let body = lp_py::json::dumps(told, &lp_py::json::Dumps::default());
        Answer::of(status, "application/json", body.into_bytes())
    }

    /// Refused: a word for the page (`reason`) and one for the person.
    fn refused(status: u16, reason: &str, why: &str) -> Answer {
        Answer::json(
            status,
            &dict([("error", text(why)), ("reason", text(reason))]),
        )
    }

    /// The status line and the headers; `length`: none for the answer that does not end.
    fn head(&self, length: Option<usize>, keep: bool) -> String {
        let phrase = crate::http::status_words(self.status).0;
        let length = length.map_or(String::new(), |n| format!("Content-Length: {n}\r\n"));
        let policy = match self.more.contains("Content-Security-Policy") {
            true => String::new(),
            false => format!("Content-Security-Policy: {PAGE_POLICY}\r\n"),
        };
        format!(
            "HTTP/1.1 {} {phrase}\r\nContent-Type: {}\r\n{length}{}{policy}\
             X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
             Cross-Origin-Resource-Policy: same-origin\r\nConnection: {}\r\n\r\n",
            self.status,
            self.kind,
            self.more,
            if keep { "keep-alive" } else { "close" },
        )
    }
}

/// The page's files: the name it asks for, the file in Libre Panel's own folder, its kind. No
/// other file is ever read for a phone.
const FILES: [(&str, &str, &str); 16] = [
    ("", "phone/index.html", "text/html; charset=utf-8"),
    ("phone.css", "phone/phone.css", "text/css; charset=utf-8"),
    (
        "phone.js",
        "phone/phone.js",
        "text/javascript; charset=utf-8",
    ),
    ("old.js", "phone/old.js", "text/javascript; charset=utf-8"),
    (
        "video.js",
        "phone/video.js",
        "text/javascript; charset=utf-8",
    ),
    (
        "worker.js",
        "phone/worker.js",
        "text/javascript; charset=utf-8",
    ),
    ("wasi.js", "phone/wasi.js", "text/javascript; charset=utf-8"),
    (
        "program.js",
        "phone/program.js",
        "text/javascript; charset=utf-8",
    ),
    ("panel.wasm.gz", "phone/panel.wasm.gz", "application/wasm"),
    ("awake.mp4", "phone/awake.mp4", "video/mp4"),
    ("awake.webm", "phone/awake.webm", "video/webm"),
    (
        "manifest.json",
        "phone/manifest.json",
        "application/manifest+json",
    ),
    ("icon.png", "assets/libre-panel.png", "image/png"),
    ("Barlow-Regular.ttf", "fonts/Barlow-Regular.ttf", "font/ttf"),
    ("Barlow-Medium.ttf", "fonts/Barlow-Medium.ttf", "font/ttf"),
    (
        "Barlow-SemiBold.ttf",
        "fonts/Barlow-SemiBold.ttf",
        "font/ttf",
    ),
];

/// What the page says (what data/phone/phone.js translates), in the app's language.
fn page_words() -> Value {
    let words = PAGE_WORDS.iter();
    Value::Dict(
        words
            .map(|word| (word.to_string(), Value::Str(t(word))))
            .collect(),
    )
}

const PAGE_WORDS: [&str; 26] = [
    "Android phone",
    "Android tablet",
    "Browser",
    "Code",
    "Connect",
    "Full screen, and a screen that stays on",
    "Full screen: once it runs, tap Share, then “Add to Home Screen”, and open Libre Panel from there.",
    "If the screen goes dark",
    "Leave it on its charger.",
    "Libre Panel is not running on the PC.",
    "Open in the app",
    "On the PC, open Libre Panel, Settings, Panel, “Phone or tablet as a panel”, and type the code it shows.",
    "Screen on: in this device's settings, Display & Brightness, set Auto-Lock to Never.",
    "Screen on: in this device's settings, under Display, choose the longest screen timeout. “Stay awake” in the developer options keeps it on while it charges.",
    "Start now",
    "Tap for the full screen.",
    "The PC does not answer. Is it on, and in the same Wi-Fi as this device?",
    "The PC does not answer. Trying again…",
    "The PC is asleep.",
    "The panel is open in another window of this device. Tap to show it here.",
    "This browser is too old to draw the panel. Update it, or try another one.",
    "This browser may let the screen go dark: set a longer screen timeout in this device's settings.",
    "This device becomes a panel of your PC and shows Libre Panel's screens.",
    "This device is a panel of your PC.",
    "This device is no longer paired. Make a new code on the PC.",
    "Waiting for the first picture…",
];

impl Shared {
    fn page_file(&self, name: &str, known: Option<&str>, range: Option<&str>) -> Answer {
        if name == "words.json" {
            let told = dict([
                ("language", text(lp_i18n::language().code())),
                ("words", page_words()),
            ]);
            return Answer::json(200, &told);
        }
        let found = FILES.iter().find(|(own, _, _)| *own == name);
        let read = found.and_then(|(_, place, kind)| {
            let bytes = std::fs::read(self.data.join(place)).ok()?;
            Some((*kind, bytes))
        });
        let Some((kind, bytes)) = read else {
            return Answer::refused(404, "", "not found");
        };
        // (asked for again each time, and sent only where it is another by now)
        let tag = format!("\"{}\"", &sha256(&bytes)[..20]);
        let mut more = format!("Cache-Control: no-cache\r\nETag: {tag}\r\n");
        if name.ends_with(".gz") {
            more.push_str("Content-Encoding: gzip\r\n");
        }
        if name == "worker.js" {
            more.push_str(&format!("Content-Security-Policy: {WORKER_POLICY}\r\n"));
        }
        let answer = |status: u16, more: String, body: Vec<u8>| Answer {
            status,
            kind,
            more,
            body: Arc::new(body),
        };
        if known == Some(&tag) {
            return answer(304, more, Vec::new());
        }
        if kind.starts_with("video/") {
            // (Safari plays a video only from a server that gives parts of it, and no browser
            // goes back to the beginning of one without)
            let all = bytes.len();
            more.push_str("Accept-Ranges: bytes\r\n");
            return match range.and_then(|range| part_of(range, all)) {
                None => answer(200, more, bytes),
                Some(part) if part.is_empty() => {
                    more.push_str(&format!("Content-Range: bytes */{all}\r\n"));
                    answer(416, more, Vec::new())
                }
                Some(part) => {
                    let (first, last) = (part.start, part.end - 1);
                    more.push_str(&format!("Content-Range: bytes {first}-{last}/{all}\r\n"));
                    answer(206, more, bytes[part].to_vec())
                }
            };
        }
        answer(200, more, bytes)
    }

    /// What the page's files are together, in one short text.
    fn build(&self) -> &str {
        self.build.get_or_init(|| {
            let mut all = sha2::Sha256::new();
            for (_, place, _) in FILES {
                all.update(std::fs::read(self.data.join(place)).unwrap_or_default());
            }
            hex(&all.finalize())[..20].to_string()
        })
    }
}

/// The part of `all` bytes a Range header asks for (empty: there is none such); None where it asks
/// for no one part, and gets all.
fn part_of(range: &str, all: usize) -> Option<std::ops::Range<usize>> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let number = |text: &str| -> Option<usize> {
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| text.parse().unwrap_or(usize::MAX))
    };
    match (number(first), number(last)) {
        // (the last so many)
        (None, Some(count)) if first.is_empty() => Some(all.saturating_sub(count)..all),
        (Some(first), None) if last.is_empty() => Some(first.min(all)..all),
        (Some(first), Some(last)) if first <= last => {
            Some(first.min(all)..last.saturating_add(1).min(all))
        }
        _ => None,
    }
}

fn number_in(told: &Dict, key: &str) -> f64 {
    match told.get(key) {
        Some(value @ (Value::Int(_) | Value::Float(_))) => value.to_f64().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

/// A phone's screen as it told it, where that is one.
fn screen_of(width: f64, height: f64, ratio: f64) -> Option<Screen> {
    let side = 80.0..=8192.0;
    let fits = side.contains(&width) && side.contains(&height) && (0.25..=8.0).contains(&ratio);
    fits.then_some(Screen {
        width,
        height,
        ratio,
    })
}

fn screen_in(told: &Dict) -> Option<Screen> {
    let of = |key: &str| number_in(told, key);
    screen_of(of("width"), of("height"), of("ratio"))
}

/// What a page says of itself, its numbers and texts cut to size.
fn told_in(told: &Dict) -> Told {
    let number = |key: &str, most: f64| match number_in(told, key) {
        n if n.is_finite() => n.clamp(0.0, most),
        _ => 0.0,
    };
    let warnings = told.get("warnings").and_then(Value::as_list).unwrap_or(&[]);
    let plain = |text: &str| -> String {
        let text = text.chars().map(|c| if c.is_control() { ' ' } else { c });
        text.take(200).collect()
    };
    Told {
        fps: number("fps", 240.0),
        frame_ms: number("frame_ms", 60_000.0),
        no_video: told.get("video") == Some(&Value::Bool(false)),
        warnings: (warnings.iter().filter_map(Value::as_str).take(8))
            .map(plain)
            .collect(),
    }
}

/// A connection from its first request to its last.
fn talk(shared: &Arc<Shared>, stream: TcpStream, seated: &Seated) {
    let times = &shared.times;
    let _ = stream.set_nodelay(true);
    let mut wire = Wire {
        stream,
        held: Vec::new(),
    };
    let mut idle = times.request;
    while !seated.gate.closed.load(Ordering::Relaxed) {
        let request = match wire.request(idle, times) {
            Ok(request) => request,
            Err(Unread::Gone) => return,
            Err(Unread::Refused(status)) => {
                let phrase = crate::http::status_words(status).0;
                let answer = Answer::refused(status, "", phrase);
                let mut bytes = answer.head(Some(answer.body.len()), false).into_bytes();
                bytes.extend_from_slice(&answer.body);
                wire.send(&bytes, times.answer);
                return wire.end();
            }
        };
        idle = times.idle;
        let Some(answer) = answered(shared, &request, &mut wire, seated) else {
            return; // (the answer that does not end has ended)
        };
        let asked_to_close = (request.header("connection"))
            .is_some_and(|value| value.to_ascii_lowercase().contains("close"));
        let keep = answer.status < 400 && !asked_to_close;
        let bodyless = answer.status == 304;
        let length = (!bodyless).then_some(answer.body.len());
        if !wire.send(answer.head(length, keep).as_bytes(), times.answer)
            || !wire.send(&answer.body, times.answer)
        {
            return;
        }
        if !keep {
            return wire.end();
        }
    }
}

/// What a request is answered with; None where that was done already (the line of messages).
fn answered(
    shared: &Arc<Shared>,
    request: &Request,
    wire: &mut Wire,
    seated: &Seated,
) -> Option<Answer> {
    let port = seated.gate.port;
    let host = request.header("host").unwrap_or("");
    if !addresses::host_is_own(host, port, &shared.own) {
        return Some(Answer::refused(403, "host", "forbidden host"));
    }
    // (a browser says which page asks: only this server's own)
    let own = format!("http://{host}");
    if request.header("origin").is_some_and(|origin| origin != own) {
        return Some(Answer::refused(403, "origin", "forbidden origin"));
    }
    let (method, path) = (request.method.as_str(), request.path.as_str());
    match method {
        "GET" => {}
        // (JSON said as such: a page elsewhere may not send that without asking first)
        "POST" => {
            let kind = request.header("content-type").unwrap_or("");
            if !kind.starts_with("application/json") {
                return Some(Answer::refused(415, "", "expected application/json"));
            }
        }
        _ => return Some(Answer::refused(501, "", "GET and POST only")),
    }
    if method == "GET" && (path == "/" || path.starts_with("/phone/")) {
        let name = path.strip_prefix("/phone/").unwrap_or("");
        let name = if name.is_empty() && path != "/" {
            "?"
        } else {
            name
        };
        return Some(shared.page_file(
            name,
            request.header("if-none-match"),
            request.header("range"),
        ));
    }
    if (method, path) == ("POST", "/pair") {
        let told = request.json().unwrap_or_default();
        let of = |key: &str| told.get(key).and_then(Value::as_str).unwrap_or("");
        // (a phone that comes in again may ask on a connection it had before: those end now,
        // and this one is to bring the answer)
        seated.is(None);
        return Some(match shared.pair(of("code"), of("name")) {
            Ok(told) => Answer::json(200, &told),
            Err((status, reason, why)) => Answer::refused(status, reason, &why),
        });
    }
    let stranger = || {
        let why = t("This phone is not paired, or was removed. Make a code on the PC.");
        Some(Answer::refused(403, "token", &why))
    };
    if (method, path) == ("GET", "/here") {
        let query = crate::http::parse_qs(&request.query);
        let of = |key: &str| crate::http::first(&query, key);
        return match shared.proof(of("phone"), of("ask")) {
            Some(proof) => Some(Answer::json(200, &dict([("here", text(&proof))]))),
            None => stranger(),
        };
    }
    let Some(phone) = shared.phone_of(request.header(HEADER)) else {
        return stranger();
    };
    seated.is(Some(&phone));
    let line = || phone_line::line(&phone);
    Some(match (method, path) {
        ("GET", "/live") => {
            let query = crate::http::parse_qs(&request.query);
            let of = |key: &str| crate::http::first(&query, key).parse().unwrap_or(f64::NAN);
            let Some(screen) = screen_of(of("width"), of("height"), of("ratio")) else {
                return Some(Answer::refused(400, "", "expected width, height and ratio"));
            };
            live(shared, &phone, screen, wire, seated);
            return None;
        }
        ("GET", "/video") => {
            let Some(video) = shared.video else {
                return Some(Answer::refused(404, "", "no video here"));
            };
            seated.is_video();
            let mut answer = Answer::of(200, "application/octet-stream", Vec::new());
            answer.more = "Cache-Control: no-store\r\n".into();
            if wire.send(answer.head(None, false).as_bytes(), shared.times.answer) {
                let mut out = Pictures {
                    shared,
                    phone: &phone,
                    wire,
                    seated,
                };
                video(&phone, &request.query, &mut out);
            }
            let _ = wire.stream.shutdown(Shutdown::Write);
            return None;
        }
        ("GET", path) if path.starts_with("/file/") => {
            let name = &path["/file/".len()..];
            let is_hash = name.len() == 64
                && (name.bytes()).all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            match is_hash.then(|| line().file(name)).flatten() {
                // (named by its content: the same for good)
                Some((body, kind)) => Answer {
                    status: 200,
                    kind,
                    more: "Cache-Control: private, max-age=31536000, immutable\r\n".into(),
                    body,
                },
                None => Answer::refused(404, "", "not found"),
            }
        }
        ("POST", "/screen") => match request.json().as_ref().and_then(screen_in) {
            Some(screen) => {
                line().turned(screen);
                if let Some(met) = shared.lock().met.get_mut(&phone) {
                    met.screen = Some(screen);
                }
                Answer::json(200, &dict([]))
            }
            None => Answer::refused(400, "", "expected width, height and ratio"),
        },
        ("POST", "/told") => match request.json() {
            Some(told) => {
                let told = told_in(&told);
                line().told(told.clone());
                if let Some(met) = shared.lock().met.get_mut(&phone) {
                    met.told = told;
                }
                Answer::json(200, &dict([]))
            }
            None => Answer::refused(400, "", "expected a table"),
        },
        ("POST", "/video") => match request.json() {
            Some(told) => {
                crate::phone_video::seen(&phone, &told);
                Answer::json(200, &dict([]))
            }
            None => Answer::refused(400, "", "expected a table"),
        },
        _ => Answer::refused(404, "", "not found"),
    })
}

/// The last word of a visit that a newer one ended.
const ELSEWHERE: &str = "{\"t\": \"bye\", \"why\": \"elsewhere\"}\n";

/// `GET /live`: the messages of the phone's panel, one a line, until either side goes.
fn live(shared: &Arc<Shared>, phone: &str, screen: Screen, wire: &mut Wire, seated: &Seated) {
    let times = &shared.times;
    // (counted first: a visit this one ends finds the phone still there)
    let number = shared.came(phone, screen);
    let line = phone_line::line(phone);
    line.can_stream(crate::phone_video::can());
    let visit = line.arrived(screen);
    let answer = Answer {
        status: 200,
        kind: "application/x-ndjson",
        more: format!(
            "Cache-Control: no-store\r\nX-Libre-Panel-Build: {}\r\n",
            shared.build()
        ),
        body: Arc::default(),
    };
    // (some browsers hold an answer's first kilobytes back: the first line is that long)
    let first = format!("{}{ALIVE:<2048}\n", answer.head(None, false));
    let mut there = wire.send(first.as_bytes(), times.answer);
    while there && !seated.gate.closed.load(Ordering::Relaxed) {
        there = match visit.next(times.alive) {
            Next::Line(line) => wire.send((line + "\n").as_bytes(), times.answer),
            Next::Nothing => wire.send(format!("{ALIVE}\n").as_bytes(), times.answer),
            Next::Over => {
                // (one that was removed was told so by its line)
                if shared.knows(phone) {
                    wire.send(ELSEWHERE.as_bytes(), times.answer);
                }
                false
            }
        };
        there = there && !shared.silent(phone);
    }
    drop(visit);
    shared.went(phone, number);
    let _ = wire.stream.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;
    use indexmap::IndexMap;
    use lp_phone::messages::Notice;
    use lp_render::overlays::Toast;
    use std::io::{BufRead, BufReader};
    use std::path::Path;

    const SHORT: Times = Times {
        code: Duration::from_secs(600),
        nobody: Duration::from_millis(100),
        // (long enough for a busy computer; what a slow request gets is a test of its own)
        request: Duration::from_secs(10),
        idle: Duration::from_secs(5),
        answer: Duration::from_millis(600),
        alive: Duration::from_millis(100),
        silent: Duration::from_secs(30),
        retry: Duration::from_millis(100),
        linger: Duration::from_millis(300),
    };

    /// What every visit hears: a page that was here before may have shown a video.
    const NO_VIDEO: &str = "{\"t\":\"video\",\"on\":false}";

    /// Phones in a settings folder of their own, on a port that is free.
    struct Here {
        phones: Phones,
        folder: PathBuf,
        port: u16,
        data: PathBuf,
    }

    impl Drop for Here {
        fn drop(&mut self) {
            self.phones.stop();
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    fn free_port() -> u16 {
        let held = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        held.local_addr().unwrap().port()
    }

    fn home(folder: &Path) -> Home {
        Home {
            data: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            settings: folder.to_path_buf(),
        }
    }

    /// A video of one picture, until its writer says that nobody is there any more.
    fn pictures(phone: &str, _query: &str, out: &mut dyn Write) {
        let _ = out.write_all(format!("a picture for {phone}\n").as_bytes());
        // (then one that rests: nothing changes, and it only looks whether somebody is there)
        while out.flush().is_ok() {
            std::thread::sleep(Duration::from_millis(5));
        }
        VIDEOS_OVER.fetch_add(1, Ordering::Relaxed);
    }
    static VIDEOS_OVER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    fn here(name: &str, config: &str, times: Times, admits: fn(IpAddr) -> bool) -> Here {
        let folder = std::env::temp_dir().join(format!("lp-phones-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let port = free_port();
        let config = format!("{config}\n[phones]\nport = {port}\n");
        std::fs::write(folder.join("config.toml"), config).unwrap();
        let home = home(&folder);
        let phones = Phones::with(
            &home,
            folder.join("config.toml"),
            Box::new(|_| false),
            Some(pictures),
            times,
            admits,
        );
        let here = Here {
            phones,
            folder,
            port,
            data: home.data,
        };
        here.phones.follow(&here.config());
        here
    }

    fn plain(name: &str) -> Here {
        here(name, "", SHORT, addresses::at_home)
    }

    /// Waits for something that comes by itself.
    fn comes(what: &str, mut there: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while !there() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    impl Here {
        fn config(&self) -> Config {
            lp_config::load_config(&self.folder.join("config.toml"), "linux").unwrap()
        }

        fn text(&self) -> String {
            std::fs::read_to_string(self.folder.join("config.toml")).unwrap()
        }

        fn act(&self, asked: &str) -> Result<Dict, String> {
            let told = self.phones.act(&lp_py::json::loads(asked).unwrap())?;
            Ok(told.as_dict().unwrap().clone())
        }

        fn state(&self) -> Dict {
            self.phones.state().as_dict().unwrap().clone()
        }

        fn code(&self) -> String {
            let told = self.act("{\"action\": \"pair\"}").unwrap();
            told["pairing"].as_dict().unwrap()["code"]
                .as_str()
                .unwrap()
                .to_string()
        }

        fn connect(&self) -> TcpStream {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            stream
        }

        fn listens(&self) -> bool {
            TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_ok()
        }

        /// What comes back for these bytes, until the connection ends.
        fn raw_bytes(&self, sent: &[u8]) -> Vec<u8> {
            let mut stream = self.connect();
            let _ = stream.write_all(sent);
            let mut back = Vec::new();
            let _ = stream.read_to_end(&mut back);
            back
        }

        fn raw(&self, sent: &[u8]) -> String {
            String::from_utf8_lossy(&self.raw_bytes(sent)).into_owned()
        }

        fn ask(&self, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
            let kind = match method {
                "POST" => "Content-Type: application/json\r\n",
                _ => "",
            };
            let back = self.raw(
                format!(
                    "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\
                     {kind}{headers}Content-Length: {}\r\n\r\n{body}",
                    self.port,
                    body.len()
                )
                .as_bytes(),
            );
            let status = back
                .split(' ')
                .nth(1)
                .and_then(|status| status.parse().ok());
            let body = back.split_once("\r\n\r\n").map_or("", |(_, body)| body);
            (status.unwrap_or(0), body.to_string())
        }

        fn try_code(&self, code: &str) -> (u16, Dict) {
            let body = format!("{{\"code\": \"{code}\", \"name\": \"  My\\nold phone \"}}");
            let (status, told) = self.ask("POST", "/pair", "", &body);
            let told = lp_py::json::loads(&told).unwrap();
            (status, told.as_dict().unwrap().clone())
        }

        /// A phone let in: its id and its token.
        fn paired(&self) -> (String, String) {
            let (status, told) = self.try_code(&self.code());
            assert_eq!(status, 200, "{told:?}");
            let of = |key: &str| told[key].as_str().unwrap().to_string();
            (of("id"), of("token"))
        }

        fn live(&self, token: &str) -> BufReader<TcpStream> {
            let mut stream = self.connect();
            let asked = format!(
                "GET /live?width=800&height=480&ratio=2 HTTP/1.1\r\nHost: localhost:{}\r\n\
                 X-Libre-Panel-Phone: {token}\r\n\r\n",
                self.port
            );
            stream.write_all(asked.as_bytes()).unwrap();
            BufReader::new(stream)
        }
    }

    fn with_token(token: &str) -> String {
        format!("X-Libre-Panel-Phone: {token}\r\n")
    }

    /// The next line that is no sign of life; None where the answer ended.
    fn next_line(live: &mut BufReader<TcpStream>) -> Option<String> {
        loop {
            let mut line = String::new();
            if live.read_line(&mut line).ok()? == 0 {
                return None;
            }
            if line.starts_with("{\"t\"") && !line.contains("\"alive\"") {
                return Some(line.trim_end().to_string());
            }
        }
    }

    #[test]
    fn nothing_listens_until_a_phone_is_let_in() {
        let here = plain("listens");
        assert!(!here.listens() && here.state()["on"] == Value::Bool(false));
        assert!(!here.phones.shared.lock().clock);
        // (switched on, and no phone there: still nothing)
        here.act("{\"action\": \"on\"}").unwrap();
        assert!(!here.listens() && !here.phones.shared.lock().clock);
        here.code();
        assert!(here.listens() && here.config().phones.on);
        here.act("{\"action\": \"cancel\"}").unwrap();
        assert!(!here.listens());
        comes("the clock ends", || !here.phones.shared.lock().clock);
        // the port moves with config.toml, and switched off nothing is left
        here.paired();
        let port = free_port();
        here.act(&format!("{{\"action\": \"port\", \"port\": {port}}}"))
            .unwrap();
        assert!(!here.listens() && TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok());
        here.act("{\"action\": \"off\"}").unwrap();
        assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
        assert!(here.act("{\"action\": \"port\", \"port\": 80}").is_err());
    }

    #[test]
    fn a_phone_let_in_is_the_panel_until_it_is_removed() {
        let set = "theme = \"slate\"\n[device]\n# as it hangs\ndriver = \"virtual\"\nrotate = 180\nbrightness = 60";
        let here = here("panel", set, SHORT, addresses::at_home);
        let before = here.config();
        assert_eq!(here.state()["place"], text("first"));
        let (id, token) = here.paired();
        assert!(is_id(&id) && token.len() == 43);
        let device = device_of(&here.phones.shared.raw());
        assert_eq!(string_of(&device, "driver"), Some("browser"));
        assert_eq!(string_of(&device, "phone"), Some(id.as_str()));
        assert_eq!(
            (here.config().device.rotate, here.config().device.brightness),
            (0, 100)
        );
        // the token itself is written down nowhere, and what is is this user's alone
        let known = here.folder.join(KNOWN_FILE);
        let kept = std::fs::read_to_string(&known).unwrap();
        assert!(kept.contains(&sha256(token.as_bytes())) && !kept.contains(&token));
        assert!(!here.text().contains(&token));
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(std::fs::metadata(&known).unwrap().mode() & 0o777, 0o600);
        }
        let phones = here.state()["phones"].as_list().unwrap().to_vec();
        let phone = phones[0].as_dict().unwrap();
        assert_eq!(
            (&phone["name"], &phone["panel"]),
            (&text("My old phone"), &Value::int(1))
        );
        // (Libre Panel started again knows it)
        let again = Phones::with(
            &home(&here.folder),
            here.folder.join("config.toml"),
            Box::new(|_| false),
            None,
            SHORT,
            addresses::at_home,
        );
        here.phones.stop();
        again.follow(&here.config());
        assert!(here.listens());
        assert_eq!(here.ask("POST", "/told", &with_token(&token), "{}").0, 200);
        // (without anything that makes a video there is none)
        assert_eq!(here.ask("GET", "/video", &with_token(&token), "").0, 404);
        let name = format!("{{\"action\": \"rename\", \"id\": \"{id}\", \"name\": \"Kitchen\"}}");
        let told = again.act(&lp_py::json::loads(&name).unwrap()).unwrap();
        assert!(told.repr().contains("Kitchen"));
        let gone = format!("{{\"action\": \"remove\", \"id\": \"{id}\"}}");
        again.act(&lp_py::json::loads(&gone).unwrap()).unwrap();
        let after = here.config();
        assert_eq!(after.device, before.device);
        assert!(!here.text().contains(&id) && here.text().contains("# as it hangs"));
        assert!(!std::fs::read_to_string(&known).unwrap().contains(&id));
        comes("the port is free", || !here.listens());
    }

    #[test]
    fn beside_a_real_panel_a_phone_is_one_of_the_others_as_far_as_there_is_room() {
        let set =
            "[device]\nmodel = \"turing-3.5\"\n[[panels]]\ntheme = \"lumen\"\nmodel = \"turing-5\"";
        let here = here("beside", set, SHORT, addresses::at_home);
        let first = here.config().device;
        assert_eq!(here.state()["place"], text("beside"));
        let (one, _) = here.paired();
        let (two, _) = here.paired();
        assert_eq!(
            phones_in(&here.phones.shared.raw()),
            [(3, one.clone()), (4, two.clone())]
        );
        assert_eq!(here.config().device.model, first.model);
        assert_eq!(here.config().panels[0].theme, "lumen");
        assert!(!here.config().panels[1].follow_brightness);
        // (four panels: no code is made for a fifth)
        assert_eq!(here.state()["place"], text("full"));
        assert!(here
            .act("{\"action\": \"pair\"}")
            .unwrap_err()
            .contains('4'));
        assert_eq!(here.state()["pairing"], Value::None);
        here.act(&format!("{{\"action\": \"remove\", \"id\": \"{one}\"}}"))
            .unwrap();
        assert_eq!(phones_in(&here.phones.shared.raw()), [(3, two)]);
        assert_eq!(here.config().panels[0].theme, "lumen");
    }

    #[test]
    fn a_real_panel_that_is_there_keeps_its_place() {
        let place = |text: &str, there: bool| {
            let data = lp_py::toml::loads(text).unwrap();
            place_for(
                &lp_config::parse_config(&data, None, "linux").unwrap(),
                |_| there,
            )
        };
        assert_eq!(place("", false), Place::First);
        assert_eq!(place("", true), Place::Beside);
        assert_eq!(place("[device]\ndriver = \"virtual\"", true), Place::First);
        assert_eq!(place("[device]\ndriver = \"turzx\"", false), Place::Beside);
        assert_eq!(
            place("[device]\nmodel = \"turing-3.5\"", false),
            Place::Beside
        );
        assert_eq!(place("[device]\nport = \"COM5\"", false), Place::Beside);
        assert_eq!(
            place("[device]\ndriver = \"browser\"", false),
            Place::Beside
        );
        let three = "[[panels]]\n".repeat(3);
        assert_eq!(place(&three, false), Place::First);
        assert_eq!(place(&three, true), Place::Full);
    }

    #[test]
    fn a_code_is_good_once_and_not_for_guessing() {
        let here = plain("code");
        let code = here.code();
        assert_eq!(code.len(), 9);
        // (typed as a person does)
        let typed = format!(" {} ", code.to_lowercase().replace('-', " "));
        for _ in 0..4 {
            let (status, told) = here.try_code("ABCD-EFGH");
            assert_eq!((status, &told["reason"]), (403, &text("code")));
        }
        assert_eq!(here.try_code(&typed).0, 200);
        let (status, told) = here.try_code(&code);
        assert_eq!((status, &told["reason"]), (403, &text("over")));
        // the fifth wrong one ends it, also for who has the right one
        let code = here.code();
        for n in 0..5 {
            let reason = if n < 4 { "code" } else { "over" };
            assert_eq!(here.try_code("ABCDEFGH").1["reason"], text(reason));
        }
        assert_eq!(here.try_code(&code).1["reason"], text("over"));
        assert_eq!(here.state()["pairing"], Value::None);
        // an old one: a newer one took its place
        let (old, new) = (here.code(), here.code());
        assert_eq!(here.try_code(&old).0, 403);
        // of many who hand it in at once, one comes in
        let known = here.phones.shared.lock().phones.len();
        let come: usize = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| usize::from(here.try_code(&new).0 == 200)))
                .collect();
            all.into_iter().map(|one| one.join().unwrap()).sum()
        });
        assert_eq!(
            (come, here.phones.shared.lock().phones.len()),
            (1, known + 1)
        );
        // (none of it a table: no code)
        for body in ["", "[]", "null", "{\"code\": 7}", "{", &"[".repeat(4000)] {
            assert_eq!(here.ask("POST", "/pair", "", body).0, 403, "{body}");
        }
    }

    #[test]
    fn a_code_ends_by_itself_and_the_server_with_it() {
        let times = Times {
            code: Duration::from_millis(300),
            ..SHORT
        };
        let here = here("ends", "", times, addresses::at_home);
        let code = here.code();
        assert!(here.listens());
        comes("the server ends", || !here.listens());
        assert_eq!(here.state()["pairing"], Value::None);
        assert!(here.phones.shared.pair(&code, "x").is_err());
        assert!(here.phones.shared.lock().phones.is_empty());
        comes("the clock ends", || !here.phones.shared.lock().clock);
    }

    #[test]
    fn codes_are_drawn_from_letters_that_look_like_no_other() {
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..400 {
            let code = new_code().unwrap();
            assert_eq!(code.len(), 8);
            seen.extend(code.bytes());
        }
        assert_eq!(seen, LETTERS.iter().copied().collect());
        assert!(!seen.iter().any(|b| b"01ILO".contains(b)));
        assert_eq!(typed_code(" k7mp-q2xw\n"), "K7MPQ2XW");
        assert_eq!(plain_name("\u{0}<b>\u{202e}x\r\n  y"), "<b>\u{202e}x y");
        assert_eq!(plain_name(&"ä".repeat(90)).chars().count(), 40);
        assert_eq!(plain_name("  "), "Phone");
    }

    #[test]
    fn an_address_that_is_not_of_this_home_is_not_answered() {
        let here = here("foreign", "", SHORT, |_| false);
        here.code();
        assert_eq!(here.raw(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n"), "");
    }

    #[test]
    fn a_name_that_is_not_this_computers_gets_nothing() {
        let here = plain("names");
        let (_, token) = here.paired();
        let port = here.port;
        let ask = |head: &str| here.raw(format!("{head}Connection: close\r\n\r\n").as_bytes());
        let good = ask(&format!("GET / HTTP/1.1\r\nHost: 192.168.1.5:{port}\r\n"));
        assert!(good.starts_with("HTTP/1.1 200 ") && good.contains("<title>Libre Panel</title>"));
        let hosts = [
            format!("evil.com:{port}"),
            format!("8.8.8.8:{port}"),
            "127.0.0.1".to_string(),
            "127.0.0.1:1".to_string(),
        ];
        for path in [
            "/",
            "/phone/phone.js",
            "/live?width=800&height=480&ratio=1",
            "/x",
        ] {
            for host in &hosts {
                let token = with_token(&token);
                let back = ask(&format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{token}"));
                assert!(back.starts_with("HTTP/1.1 403 "), "{path} {host}: {back}");
                assert!(back.contains("forbidden host"));
            }
            let back = ask(&format!("GET {path} HTTP/1.1\r\n{}", with_token(&token)));
            assert!(back.starts_with("HTTP/1.1 403 "), "{path}: no host");
        }
        // another page's request: refused, whatever it carries
        let origin = |origin: &str| format!("Origin: {origin}\r\n{}", with_token(&token));
        let own = format!("http://127.0.0.1:{port}");
        assert_eq!(here.ask("POST", "/told", &origin(&own), "{}").0, 200);
        for other in [
            "http://evil.com",
            "null",
            "http://127.0.0.1",
            "https://127.0.0.1",
        ] {
            assert_eq!(
                here.ask("POST", "/told", &origin(other), "{}").0,
                403,
                "{other}"
            );
        }
        // (a form's request, which a browser sends without asking first)
        let form = format!(
            "POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: text/plain\r\n\
             Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        assert!(here.raw(form.as_bytes()).starts_with("HTTP/1.1 415 "));
    }

    #[test]
    fn without_a_phones_token_there_is_only_the_page() {
        let here = plain("token");
        let (id, token) = here.paired();
        let before = here.text();
        let wrong = [
            String::new(),
            with_token(""),
            with_token(&token[1..]),
            with_token(&format!("{token}{token}")),
            with_token(&token.to_uppercase()),
            with_token(&sha256(token.as_bytes())),
            with_token(&id),
            format!("X-Libre-Panel: {token}\r\n"),
        ];
        let ways = [
            ("GET", "/live?width=800&height=480&ratio=1"),
            ("GET", "/file/abc"),
            ("POST", "/screen"),
            ("POST", "/told"),
            ("GET", "/api/settings"),
            ("GET", "/api/phones"),
            ("GET", "/no-such-thing"),
        ];
        for (method, path) in ways {
            for headers in &wrong {
                let (status, told) = here.ask(method, path, headers, "");
                assert_eq!(status, 403, "{method} {path} {headers}");
                assert!(told.contains("\"token\"") && told.len() < 300, "{told}");
            }
        }
        // (in the address it is none)
        let path = format!("/live?width=800&height=480&ratio=1&token={token}");
        assert_eq!(here.ask("GET", &path, "", "").0, 403);
        // with it: the app's own routes are not here, whatever is asked of them
        for path in [
            "/api/settings",
            "/api/app",
            "/api/phones",
            "/api/pages",
            "/api/themes",
            "/app/main.js",
            "/api/open",
            "/api/backup/file",
            "/static/token.js",
            "/plugins/x/",
            "/api/tray",
            "/api/notify?text=x",
            "/index.html",
            "/phones.json",
            "/config.toml",
            "/live/",
            "/file/",
        ] {
            for (method, body) in [("GET", ""), ("POST", "{\"set\": {\"fps\": 3}}")] {
                let (status, told) = here.ask(method, path, &with_token(&token), body);
                assert_eq!(status, 404, "{method} {path}: {told}");
            }
        }
        for method in [
            "PUT", "DELETE", "HEAD", "OPTIONS", "PATCH", "CONNECT", "get",
        ] {
            assert_eq!(
                here.ask(method, "/screen", &with_token(&token), "").0,
                501,
                "{method}"
            );
        }
        assert_eq!(here.text(), before); // (nothing asked here changed a setting)
                                         // removed, its token is worth nothing at once
        here.act("{\"action\": \"pair\"}").unwrap(); // (so that the server stays)
        here.act(&format!("{{\"action\": \"remove\", \"id\": \"{id}\"}}"))
            .unwrap();
        assert_eq!(here.ask("POST", "/told", &with_token(&token), "{}").0, 403);
    }

    #[test]
    fn no_file_is_reached_by_its_path() {
        let here = plain("paths");
        let (_, token) = here.paired();
        let secret = std::fs::read_to_string(here.data.join("themes/lumen/theme.json")).unwrap();
        for path in [
            "/phone/../themes/lumen/theme.json",
            "/phone/..%2fthemes%2flumen%2ftheme.json",
            "/phone/%2e%2e/themes/lumen/theme.json",
            "/phone/..\\themes\\lumen\\theme.json",
            "/phone//etc/passwd",
            "/phone/index.html",
            "/phone/",
            "/phone/phone/phone.js",
            "/phone/C:\\Windows\\win.ini",
            "/file/../../config.toml",
            "/file/..%2f..%2fconfig.toml",
            "/../config.toml",
            "//etc/passwd",
        ] {
            let (status, told) = here.ask("GET", path, &with_token(&token), "");
            assert_eq!(status, 404, "{path}");
            assert!(
                told.contains("not found") && !told.contains(&secret[..40]),
                "{told}"
            );
        }
        for target in ["http://127.0.0.1/", "phone.js", "*", "/a b", "/\u{1}"] {
            let back = here.raw(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes());
            assert!(back.starts_with("HTTP/1.1 400 "), "{target}: {back}");
        }
    }

    #[test]
    fn a_request_has_a_size_and_a_time() {
        let hasty = Times {
            request: Duration::from_secs(1),
            ..SHORT
        };
        let here = here("sizes", "", hasty, addresses::at_home);
        here.paired();
        let host = format!("Host: 127.0.0.1:{}\r\n", here.port);
        let status = |sent: String| {
            let back = here.raw(sent.as_bytes());
            back.split(' ').nth(1).unwrap_or("none").to_string()
        };
        let long = "x".repeat(MAX_HEAD);
        assert_eq!(status(format!("GET /{long} HTTP/1.1\r\n{host}\r\n")), "431");
        assert_eq!(
            status(format!("GET / HTTP/1.1\r\n{host}A: {long}\r\n\r\n")),
            "431"
        );
        assert_eq!(status(long.repeat(200)), "431"); // (no line's end at all)
        let post = |more: &str, body: &str| {
            let kind = "Content-Type: application/json\r\nConnection: close\r\n";
            format!("POST /pair HTTP/1.1\r\n{host}{kind}{more}\r\n{body}")
        };
        assert_eq!(status(post("Content-Length: 4097\r\n", "")), "413");
        assert_eq!(
            status(post("Content-Length: 99999999999999999999999\r\n", "")),
            "413"
        );
        assert_eq!(
            status(post("Content-Length: 5000000\r\n", &long.repeat(600))),
            "413"
        );
        for wrong in ["-1", "+2", "0x2", "", "2 2"] {
            assert_eq!(
                status(post(&format!("Content-Length: {wrong}\r\n"), "{}")),
                "400"
            );
        }
        let twice = "Content-Length: 2\r\nContent-Length: 3\r\n";
        assert_eq!(status(post(twice, "{} ")), "400");
        assert_eq!(
            status(post(
                "Transfer-Encoding: chunked\r\n",
                "2\r\n{}\r\n0\r\n\r\n"
            )),
            "501"
        );
        assert_eq!(status(format!("GET / HTTP/1.1\r\n{host}{host}\r\n")), "400");
        assert_eq!(
            status(format!("GET / HTTP/1.1\r\n{host}No colon\r\n\r\n")),
            "400"
        );
        assert_eq!(status(format!("GET / HTTP/2.0\r\n{host}\r\n")), "400");
        let began = Instant::now();
        assert_eq!(status("\u{16}\u{3}\u{1}\u{2}".into()), "400"); // (https tried here)
        assert!(began.elapsed() < Duration::from_millis(800)); // (and answered at once)
                                                               // one that never ends: closed, and nothing said, however it trickles
        let began = Instant::now();
        let mut slow = here.connect();
        let _ = slow.write_all(b"GET / HTTP/1.1\r\n");
        let mut open = true;
        while open && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(30));
            open = slow.write_all(b"A: b\r\n").is_ok() && here.phones.seated() > 0;
        }
        assert!(
            !open && began.elapsed() < Duration::from_secs(4),
            "{:?}",
            began.elapsed()
        );
        let short = post("Content-Length: 10\r\n", "{");
        assert_eq!(status(short), "none");
        assert_eq!(status(String::new()), "none"); // (one that says nothing)
    }

    impl Phones {
        /// Connections that are open.
        fn seated(&self) -> usize {
            let server = self.shared.lock().server.clone();
            server.map_or(0, |gate| gate.seats().len())
        }
    }

    #[test]
    fn a_connection_takes_more_than_one_request() {
        let here = plain("kept");
        let (_, token) = here.paired();
        let mut stream = here.connect();
        let one = format!(
            "POST /told HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
             {}Content-Length: 11\r\n\r\n{{\"fps\": 25}}",
            here.port,
            with_token(&token)
        );
        // (two at once, and a third after them)
        stream.write_all(format!("{one}{one}").as_bytes()).unwrap();
        let mut read = BufReader::new(stream.try_clone().unwrap());
        let mut answers = 0;
        for _ in 0..2 {
            loop {
                let mut line = String::new();
                assert!(read.read_line(&mut line).unwrap() > 0, "it was closed");
                if line == "\r\n" {
                    break;
                }
                answers += usize::from(line.starts_with("HTTP/1.1 200 "));
            }
            let mut body = [0u8; 2];
            read.read_exact(&mut body).unwrap();
        }
        assert_eq!(answers, 2);
        stream.write_all(one.as_bytes()).unwrap();
        let mut line = String::new();
        read.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200 "));
        comes("it was one all along", || here.phones.seated() == 1);
    }

    #[test]
    fn a_flood_is_closed_and_leaves_room_once_it_is_over() {
        let here = plain("flood");
        here.paired();
        comes("the seats are free", || here.phones.seated() == 0);
        let all: Vec<TcpStream> = (0..60).map(|_| here.connect()).collect();
        comes("a dozen are in", || here.phones.seated() == MOST_FROM_ONE);
        // (one more: closed without a word)
        assert_eq!(here.raw(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n"), "");
        assert_eq!(here.phones.seated(), MOST_FROM_ONE);
        drop(all);
        comes("they are gone", || here.phones.seated() == 0);
        assert_eq!(here.ask("GET", "/phone/phone.js", "", "").0, 200);
        // in all: whatever address they come from
        let gate = here.phones.shared.lock().server.clone().unwrap();
        comes("nobody is in", || here.phones.seated() == 0);
        let stream = here.connect();
        comes("it alone is in", || here.phones.seated() == 1);
        let come = |n: u8| {
            gate.seat(
                1000 + u64::from(n),
                Ipv4Addr::new(10, 0, 0, n).into(),
                &stream,
            )
        };
        let seats: Vec<_> = (0..60).filter_map(come).collect();
        assert_eq!(
            (seats.len(), here.phones.seated()),
            (MOST_SEATS - 1, MOST_SEATS)
        );
    }

    #[test]
    fn a_phone_is_told_line_by_line_until_a_newer_visit_or_its_removal() {
        let here = plain("live");
        let (id, token) = here.paired();
        let mut live = here.live(&token);
        comes("it is there", || {
            here.phones.shared.lock().met.contains_key(&id)
        });
        let line = phone_line::line(&id);
        assert_eq!(next_line(&mut live).unwrap(), NO_VIDEO);
        line.tell(|state| state.set_light(40));
        let light = "{\"t\":\"light\",\"brightness\":40}";
        assert_eq!(next_line(&mut live).unwrap(), light);
        // (nothing to say: a sign of life in time)
        let mut alive = String::new();
        live.read_line(&mut alive).unwrap();
        assert_eq!(alive, "{\"t\": \"alive\"}\n");
        // what it says of itself is what Settings shows
        let told = "{\"fps\": 24.6, \"frame_ms\": 1e400, \"warnings\": [\"a\\u0007b\", 7]}";
        assert_eq!(here.ask("POST", "/told", &with_token(&token), told).0, 200);
        let screen = "{\"width\": 480, \"height\": 800, \"ratio\": 2}";
        assert_eq!(
            here.ask("POST", "/screen", &with_token(&token), screen).0,
            200
        );
        let phones = here.state()["phones"].as_list().unwrap().to_vec();
        let phone = phones[0].as_dict().unwrap().clone();
        assert_eq!(phone["connected"], Value::Bool(true));
        assert_eq!(phone["fps"], Value::Float(24.6));
        assert_eq!(
            phone["screen"],
            Value::List(vec![Value::int(960), Value::int(1600)])
        );
        assert_eq!(
            told_in(&lp_py::json::loads(told).unwrap().as_dict().unwrap().clone()).warnings,
            ["a b"]
        );
        for screen in [
            "{}",
            "{\"width\": 1, \"height\": 800, \"ratio\": 2}",
            "[]",
            "nan",
        ] {
            assert_eq!(
                here.ask("POST", "/screen", &with_token(&token), screen).0,
                400
            );
        }
        assert_eq!(
            here.ask("GET", "/live?width=800", &with_token(&token), "")
                .0,
            400
        );
        // a file only by the content a message named
        let bytes = b"a font".to_vec();
        let name = sha256(&bytes);
        assert_eq!(
            here.ask("GET", &format!("/file/{name}"), &with_token(&token), "")
                .0,
            404
        );
        line.name_picture(lp_phone::files::here(bytes, "font/ttf"));
        let (status, body) = here.ask("GET", &format!("/file/{name}"), &with_token(&token), "");
        assert_eq!((status, body.as_str()), (200, "a font"));
        let upper = name.to_uppercase();
        assert_eq!(
            here.ask("GET", &format!("/file/{upper}"), &with_token(&token), "")
                .0,
            404
        );
        // a newer visit ends this one
        let mut newer = here.live(&token);
        assert_eq!(next_line(&mut newer).unwrap(), light);
        assert_eq!(next_line(&mut newer).unwrap(), NO_VIDEO);
        assert_eq!(
            next_line(&mut live).unwrap(),
            "{\"t\": \"bye\", \"why\": \"elsewhere\"}"
        );
        assert_eq!(next_line(&mut live), None);
        assert_eq!(
            here.state()["phones"].as_list().unwrap()[0]
                .as_dict()
                .unwrap()["connected"],
            Value::Bool(true)
        );
        // and so does the phone's removal
        here.act(&format!("{{\"action\": \"remove\", \"id\": \"{id}\"}}"))
            .unwrap();
        assert_eq!(
            next_line(&mut newer).unwrap(),
            "{\"t\":\"bye\",\"why\":\"removed\"}"
        );
        assert_eq!(next_line(&mut newer), None);
    }

    #[test]
    fn a_phones_video_is_one_and_ends_with_the_phone() {
        let here = plain("video");
        let (id, token) = here.paired();
        assert_eq!(here.ask("GET", "/video", "", "").0, 403);
        let video = || {
            let mut stream = here.connect();
            let asked = format!(
                "GET /video HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{}\r\n",
                here.port,
                with_token(&token)
            );
            stream.write_all(asked.as_bytes()).unwrap();
            BufReader::new(stream)
        };
        let picture = |from: &mut BufReader<TcpStream>| {
            let mut line = String::new();
            while from.read_line(&mut line).unwrap_or(0) > 0 {
                if line.starts_with("a picture") {
                    return line.contains(&id);
                }
                line.clear();
            }
            false
        };
        // (it is the visit's: without one there is nobody to show it to)
        assert!(!picture(&mut video()));
        let live = here.live(&token);
        comes("it is there", || {
            here.phones.shared.lock().met.contains_key(&id)
        });
        let mut one = video();
        assert!(picture(&mut one));
        // a newer one ends it, and only it
        let over = || VIDEOS_OVER.load(Ordering::Relaxed);
        let before = over();
        let mut two = video();
        assert!(picture(&mut two));
        comes("the first is over", || over() == before + 1);
        assert!(!picture(&mut one));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(over(), before + 1);
        // one the page closed is over too, though nothing is written
        drop(two);
        comes("the second is over", || over() == before + 2);
        let mut three = video();
        assert!(picture(&mut three));
        // the page says that it cannot: the loop is told so
        assert!(
            told_in(
                &lp_py::json::loads("{\"video\": false}")
                    .unwrap()
                    .as_dict()
                    .unwrap()
                    .clone()
            )
            .no_video
        );
        assert!(!told_in(&Dict::default()).no_video);
        // the phone removed: its video ends
        here.act(&format!("{{\"action\": \"remove\", \"id\": \"{id}\"}}"))
            .unwrap();
        comes("the third is over", || over() == before + 3);
        assert!(!picture(&mut three));
        drop(live);
    }

    #[test]
    fn a_phone_that_does_not_read_or_says_nothing_is_let_go() {
        let here = plain("slow");
        let (id, token) = here.paired();
        let there = || {
            let phones = here.state()["phones"].as_list().unwrap().to_vec();
            phones[0].as_dict().unwrap()["connected"] == Value::Bool(true)
        };
        let live = here.live(&token);
        comes("it is there", there);
        // (more than the sockets hold, and none of it is read: the line is not held up)
        let line = phone_line::line(&id);
        let began = Instant::now();
        for _ in 0..8 {
            line.tell(|state| {
                state.notice(Notice {
                    at: 0.0,
                    toast: Arc::new(Toast::new("y".repeat(8 << 20))),
                    pictures: IndexMap::new(),
                });
            });
        }
        assert!(began.elapsed() < Duration::from_secs(1));
        comes("it is let go", || !there());
        assert!(here.phones.shared.lock().phones[0].seen.is_some());
        drop(live);
        // one whose connection stands, and that says nothing: gone after a while
        let shared = &here.phones.shared;
        let _silent = here.live(&token);
        comes("it is there again", there);
        assert!(!shared.silent(&id));
        let long_ago = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
        shared.lock().met.get_mut(&id).unwrap().heard = long_ago;
        comes("it is let go too", || !there());
    }

    #[test]
    fn a_port_that_is_taken_is_said_and_tried_again() {
        let here = plain("taken");
        let other = TcpListener::bind((Ipv4Addr::UNSPECIFIED, here.port)).unwrap();
        let told = here.act("{\"action\": \"pair\"}").unwrap();
        assert_eq!(told["running"], Value::Bool(false));
        let problem = told["problem"].as_str().unwrap();
        assert!(problem.contains(&here.port.to_string()), "{problem}");
        drop(other);
        comes("it answers", || {
            here.state()["running"] == Value::Bool(true)
        });
        assert_eq!(here.state()["problem"], text(""));
        assert_eq!(here.ask("GET", "/", "", "").0, 200);
    }

    #[test]
    fn a_phone_can_tell_its_pc_from_another() {
        let here = plain("proof");
        let (id, token) = here.paired();
        let drawn = "00112233445566778899aabbccddeeff";
        let ask = |phone: &str, drawn: &str| {
            let (status, told) =
                here.ask("GET", &format!("/here?phone={phone}&ask={drawn}"), "", "");
            let told = lp_py::json::loads(&told).unwrap();
            (status, told.as_dict().unwrap().clone())
        };
        let proof = sha256(format!("{}:{drawn}", sha256(token.as_bytes())).as_bytes());
        assert_eq!(
            ask(&id, drawn),
            (200, Dict::from_iter([("here".into(), text(&proof))]))
        );
        // another question has another answer, and a phone that is not known none
        assert_ne!(ask(&id, &drawn.replace('0', "1")).1["here"], text(&proof));
        for (phone, drawn) in [
            ("0123456789abcdef", drawn),
            (id.as_str(), ""),
            (&id, "00:11"),
            ("", drawn),
        ] {
            let (status, told) = ask(phone, drawn);
            assert_eq!((status, &told["reason"]), (403, &text("token")));
            assert!(!told.contains_key("here"));
        }
    }

    #[test]
    fn a_known_phone_comes_in_again_with_a_token_of_its_own() {
        let here = plain("again");
        let (id, old) = here.paired();
        let mut live = here.live(&old);
        comes("it is there", || {
            here.phones.shared.lock().met.contains_key(&id)
        });
        assert_eq!(next_line(&mut live).unwrap(), NO_VIDEO);
        let config = here.text();
        let told = here
            .act(&format!("{{\"action\": \"pair\", \"id\": \"{id}\"}}"))
            .unwrap();
        let pairing = told["pairing"].as_dict().unwrap().clone();
        assert_eq!(pairing["again"], text(&id));
        // (on a connection it had before, as browsers do: the others end, this one answers)
        let mut kept = here.connect();
        let ask = |path: &str, headers: &str, body: &str| {
            let host = format!("Host: 127.0.0.1:{}\r\n{headers}", here.port);
            let kind = format!(
                "Content-Type: application/json\r\nContent-Length: {}",
                body.len()
            );
            format!("POST {path} HTTP/1.1\r\n{host}{kind}\r\n\r\n{body}")
        };
        let told = ask("/told", &with_token(&old), "{}");
        kept.write_all(told.as_bytes()).unwrap();
        // (its head and its body may come one after the other)
        let mut some = Vec::new();
        while !some.ends_with(b"\r\n\r\n{}") {
            let mut byte = [0u8];
            kept.read_exact(&mut byte).unwrap();
            some.push(byte[0]);
        }
        assert!(some.starts_with(b"HTTP/1.1 200 "));
        let code = pairing["code"].as_str().unwrap();
        let body = format!("{{\"code\": \"{code}\", \"name\": \"x\"}}");
        let last = ask("/pair", "Connection: close\r\n", &body);
        kept.write_all(last.as_bytes()).unwrap();
        let mut back = String::new();
        kept.read_to_string(&mut back).unwrap();
        assert!(back.starts_with("HTTP/1.1 200 "), "{back}");
        let told = back.split_once("\r\n\r\n").unwrap().1;
        let told = lp_py::json::loads(told).unwrap().as_dict().unwrap().clone();
        assert_eq!(told["id"], text(&id));
        let new = told["token"].as_str().unwrap();
        assert_eq!(here.text(), config); // (its panel, its theme and its name stay)
        assert_eq!(next_line(&mut live), None);
        assert_eq!(here.ask("POST", "/told", &with_token(&old), "{}").0, 403);
        assert_eq!(here.ask("POST", "/told", &with_token(new), "{}").0, 200);
        assert!(here
            .act("{\"action\": \"pair\", \"id\": \"0123456789abcdef\"}")
            .is_err());
        // a panel config.toml names whose phone nobody knows (a backup from another PC): shown,
        // and let in as itself
        std::fs::remove_file(here.folder.join(KNOWN_FILE)).unwrap();
        here.phones.shared.lock().phones.clear();
        let phones = here.state()["phones"].as_list().unwrap().to_vec();
        let phone = phones[0].as_dict().unwrap();
        assert_eq!(
            (&phone["id"], &phone["known"]),
            (&text(&id), &Value::Bool(false))
        );
        here.act(&format!("{{\"action\": \"pair\", \"id\": \"{id}\"}}"))
            .unwrap();
        let code = here
            .phones
            .shared
            .lock()
            .pairing
            .as_ref()
            .unwrap()
            .code
            .clone();
        assert_eq!(here.try_code(&code).1["id"], text(&id));
    }

    #[test]
    fn settings_shows_the_ways_in_and_when_nobody_came() {
        let here = plain("ways");
        let told = here.act("{\"action\": \"pair\"}").unwrap();
        let pairing = told["pairing"].as_dict().unwrap();
        assert_eq!(pairing["nobody"], Value::Bool(false));
        assert!((590..=600).contains(&(pairing["left_s"].to_f64().unwrap() as i64)));
        for way in pairing["ways"].as_list().unwrap() {
            let way = way.as_dict().unwrap();
            assert!(way["url"]
                .as_str()
                .unwrap()
                .ends_with(&format!(":{}/", here.port)));
            assert!(way["side"].to_f64().unwrap() >= 33.0 && way["path"].truthy());
        }
        // (this computer itself is nobody)
        assert_eq!(here.ask("GET", "/", "", "").0, 200);
        let nobody = || here.state()["pairing"].as_dict().unwrap()["nobody"].clone();
        comes("nobody came", || nobody() == Value::Bool(true));
        let gate = here.phones.shared.lock().server.clone().unwrap();
        *gate.knocked.lock().unwrap() = Some(Instant::now());
        assert_eq!(nobody(), Value::Bool(false));
    }

    #[test]
    fn a_video_is_given_in_parts() {
        let here = plain("parts");
        here.code();
        let all = std::fs::read(here.data.join("phone/awake.mp4")).unwrap();
        let ask = |range: &str| {
            let back = here.raw_bytes(
                format!(
                    "GET /phone/awake.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nRange: {range}\r\n\
                     Connection: close\r\n\r\n",
                    here.port
                )
                .as_bytes(),
            );
            let at = back
                .windows(4)
                .position(|four| four == b"\r\n\r\n")
                .unwrap();
            let head = String::from_utf8(back[..at].to_vec()).unwrap();
            let status = head.split(' ').nth(1).unwrap().to_string();
            let told = head
                .lines()
                .find_map(|line| line.strip_prefix("Content-Range: "));
            (
                status,
                told.unwrap_or("").to_string(),
                back[at + 4..].to_vec(),
            )
        };
        let size = all.len();
        // (what Safari asks first)
        let begins = ask("bytes=0-1");
        assert_eq!(
            (begins.0.as_str(), begins.1),
            ("206", format!("bytes 0-1/{size}"))
        );
        assert_eq!(begins.2, all[..2]);
        let rest = ask("bytes=100-");
        assert_eq!((rest.0.as_str(), &rest.2[..]), ("206", &all[100..]));
        assert_eq!(ask("bytes=-10").2, all[size - 10..]);
        assert_eq!(ask("bytes=5-99999999999999999999999").2, all[5..]);
        assert_eq!(ask("bytes=-99999999999").2, all);
        let beyond = ask(&format!("bytes={size}-"));
        assert_eq!(
            (beyond.0.as_str(), beyond.1),
            ("416", format!("bytes */{size}"))
        );
        for whole in [
            "bytes=9-3",
            "bytes=-",
            "bytes=0-1,5-6",
            "lines=0-1",
            "bytes=a-b",
            "bytes",
        ] {
            assert_eq!(
                (ask(whole).0.as_str(), ask(whole).2.len()),
                ("200", size),
                "{whole}"
            );
        }
    }

    /// What the page's scripts say is what the server has words for, and nothing else is.
    #[test]
    fn the_page_has_a_word_for_all_it_says() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/phone");
        let script = std::fs::read_to_string(folder.join("phone.js")).unwrap();
        let mut said = std::collections::BTreeSet::new();
        for (at, _) in script.match_indices("t(\"") {
            let before = script[..at].chars().next_back().unwrap_or(' ');
            if !before.is_alphanumeric() && before != '.' {
                let rest = &script[at + 3..];
                said.insert(&rest[..rest.find('"').unwrap()]);
            }
        }
        assert_eq!(said, PAGE_WORDS.into_iter().collect());
        let old = std::fs::read_to_string(folder.join("old.js")).unwrap();
        assert!(PAGE_WORDS
            .iter()
            .any(|word| old.contains(&format!("\"{word}\""))));
    }

    #[test]
    fn the_pages_files_are_the_few_there_are() {
        let here = plain("files");
        here.code();
        for (name, place, kind) in FILES {
            if name == "panel.wasm.gz" && !here.data.join(place).exists() {
                continue; // (the program: built elsewhere)
            }
            let path = if name.is_empty() {
                "/".to_string()
            } else {
                format!("/phone/{name}")
            };
            let back = here.raw(
                format!(
                    "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
                    here.port
                )
                .as_bytes(),
            );
            let (head, _) = back.split_once("\r\n\r\n").unwrap();
            assert!(
                head.starts_with("HTTP/1.1 200 ") && head.contains(kind),
                "{path}: {head}"
            );
            assert_eq!(
                head.matches("Content-Security-Policy: default-src 'none'")
                    .count(),
                1
            );
            assert_eq!(head.contains("eval"), name == "worker.js", "{path}: {head}");
            // (asked again with its tag: not sent again)
            let tag = head
                .lines()
                .find_map(|line| line.strip_prefix("ETag: "))
                .unwrap();
            let again = here.ask("GET", &path, &format!("If-None-Match: {tag}\r\n"), "");
            assert_eq!(again, (304, String::new()));
        }
        let (status, words) = here.ask("GET", "/phone/words.json", "", "");
        assert!(status == 200 && words.contains("\"language\"") && words.contains("\"words\""));
        assert_eq!(here.phones.shared.build().len(), 20);
    }
}
