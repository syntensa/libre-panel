//! This computer's readings sent to an MQTT broker, ready for Home Assistant: the other way
//! round from `[sensors.mqtt]`, over the same client (lp-sensors' mqtt).
//!
//! `[services.mqtt]`:
//!
//! ```toml
//! host = ""            # the broker; "": the first of [sensors.mqtt], with its name and TLS
//! port = 1883
//! username = ""
//! password = ""
//! tls = false
//! prefix = ""          # the topics' beginning; "": libre-panel/<this computer's name>
//! readings = [...]     # keys and patterns (CHOSEN); a pattern takes numbers alone
//! every_s = 10
//! discovery = true     # tell Home Assistant of each reading
//! discovery_prefix = "homeassistant"
//! ```
//!
//! What goes out, every message kept by the broker for who comes later (retained):
//!
//! - `<prefix>/state`: one JSON object, `{"cpu.temp": 61, "gpu.load": 98}`, rounded as the
//!   panel shows the numbers; at the pace set, only where something in it changed, and once a
//!   minute all the same, so that `expire_after` never runs out while this computer runs. A
//!   reading that is not there now is `null`.
//! - `<prefix>/status`: `online`, and `offline` as Libre Panel quits, the service stops, the
//!   computer sleeps or no readings come any more (a paused panel); the broker says it for a
//!   computer that is gone without a word (the last will).
//! - `<discovery_prefix>/sensor/<node>/<reading>/config`: what Home Assistant makes a sensor
//!   of; emptied for a reading that is not chosen any more. Which of them the broker may hold
//!   is kept in the service's folder (`sent.json`), so that it is known after a restart.
//!
//! What came from a broker or from Home Assistant (`mqtt.*`, `ha.*`) never goes back: it would
//! go round in circles. A pattern takes numbers alone, so that no title, name or address goes
//! out unless its key is written out.
//!
//! The readings are the ones the panel's loop took last (ServiceHost::snapshot): the loop does
//! nothing for this service, whose one thread sleeps until something is due.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use lp_i18n::{t, t_format};
use lp_py::fnmatch::Pattern;
use lp_py::{round_digits, Dict, Value};
use lp_render::{Reading, Snapshot};
use lp_sensors::mqtt::{self, Incoming, Keeper, Link, Options};

use crate::host::ServiceHost;
use crate::manager::{Part, Schema, Service};

/// The readings sent unless `readings` names others: what the hardware does, and the game's
/// frame rate. Each core's load, today's traffic, the ping, the UPS and the game's other
/// figures are a pattern away; a title, a name, an address and a place are not in it.
pub const CHOSEN: [&str; 15] = [
    "cpu.load",
    "cpu.temp",
    "cpu.power",
    "cpu.freq",
    "gpu*",
    "mem.*",
    "disk.*",
    "net.down",
    "net.up",
    "temp.*",
    "fan.*",
    "power.*",
    "battery.*",
    "game.fps",
    "game.frametime",
];
/// Of those, what is asked for although nobody shows it: on Windows the sensor service reads
/// a processor or a graphics card only while one of its readings is asked for (else once a
/// minute, and nothing at all where none is). Nothing else of `CHOSEN` is: the load ten times
/// a second, PresentMon, a sleeping hard drive's temperature stay as they are.
const ASKED: [&str; 2] = ["cpu.temp", "gpu.temp"];
/// Never sent: what came in from a broker or from Home Assistant.
const NEVER: [&str; 2] = ["mqtt.", "ha."];
/// the most readings sent
const MOST: usize = 200;
const LONGEST_KEY: usize = 120;
/// (Home Assistant takes no state of more than 255)
const LONGEST_TEXT: usize = 200;
/// the paces allowed, in seconds
const PACE_S: (f64, f64) = (2.0, 3600.0);
/// at least this often the state is sent, changed or not
const REPEAT_S: f64 = 60.0;
/// how long the broker may take to answer CONNECT
const ANSWER_S: f64 = 10.0;
/// after the computer woke, before the broker is tried: the network comes back first
const WOKE_S: f64 = 2.0;
/// how long a stop waits for the goodbye
const STOP_S: f64 = 2.0;
const FILE: &str = "sent.json";
const URL: &str = "https://github.com/syntensa/libre-panel";

const ONLINE: &str = "online";
const OFFLINE: &str = "offline";

// -- names of topics --------------------------------------------------------------------------

/// `text` as a part of a topic and of an id: letters, digits, "-" and "_"; "" for none.
fn plain_name(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            c if c.is_ascii_alphanumeric() || c == '_' => out.push(c),
            _ if out.is_empty() || out.ends_with('-') => {}
            _ => out.push('-'),
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A topic as a person wrote it, without what a topic to send to cannot have (wildcards) and
/// without empty levels at its ends; "" where nothing is left.
fn topic_of(text: &str) -> String {
    let kept: String = (text.chars())
        .filter(|c| !matches!(c, '+' | '#') && !c.is_control())
        .take(200)
        .collect();
    lp_py::strip(&kept).trim_matches('/').to_string()
}

/// The part of an id a reading's key makes: "gpu.mem.load" is "gpu-mem-load". A key with other
/// signs than small letters, digits, "_" and "." has a few digits of its own at the end, so
/// that no two keys make the same.
fn object_id(key: &str) -> String {
    let simple = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.');
    if key.chars().all(simple) {
        return key.replace('.', "-");
    }
    use sha2::Digest;
    let digest = sha2::Sha256::digest(key.as_bytes());
    let own: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{}-{own}", plain_name(key))
}

/// A reading's name in the state: its key, or where that has signs a template would trip over
/// its id.
fn field_of(key: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-:/ ".contains(c);
    match key.chars().all(plain) {
        true => key.to_string(),
        false => object_id(key),
    }
}

/// This computer's name ("" where the system does not say).
pub fn computer_name() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{
            ComputerNamePhysicalDnsHostname, GetComputerNameExW,
        };
        let mut name = [0u16; 256];
        let mut size = name.len() as u32;
        // SAFETY: the name is written into a buffer of the size given.
        let told = unsafe {
            GetComputerNameExW(
                ComputerNamePhysicalDnsHostname,
                name.as_mut_ptr(),
                &mut size,
            )
        };
        match told != 0 {
            true => String::from_utf16_lossy(&name[..(size as usize).min(name.len())]),
            false => String::new(),
        }
    }
    #[cfg(unix)]
    {
        let mut name = [0u8; 256];
        // SAFETY: the name is written into a buffer of the size given.
        let told = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        match told == 0 {
            true => String::from_utf8_lossy(&name[..end]).into_owned(),
            false => String::new(),
        }
    }
    #[cfg(not(any(windows, unix)))]
    String::new()
}

// -- what is sent -----------------------------------------------------------------------------

/// What of a reading a person's list takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    Nothing,
    /// a pattern matches its key
    Numbers,
    /// its key is written out
    Everything,
}

/// The readings chosen: keys and patterns.
struct Choice {
    keys: HashSet<String>,
    patterns: Vec<Pattern>,
    /// what was found of each key met, so that the patterns are asked once
    met: HashMap<String, Takes>,
}

fn is_pattern(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

fn comes_back(key: &str) -> bool {
    NEVER.iter().any(|start| key.starts_with(start))
}

impl Choice {
    fn new(readings: &[String]) -> Choice {
        let (patterns, keys): (Vec<&String>, Vec<&String>) =
            readings.iter().partition(|text| is_pattern(text));
        Choice {
            keys: keys.into_iter().cloned().collect(),
            patterns: (patterns.into_iter())
                .filter_map(|text| Pattern::new(text).ok())
                .collect(),
            met: HashMap::new(),
        }
    }

    fn takes(&mut self, key: &str) -> Takes {
        if let Some(found) = self.met.get(key) {
            return *found;
        }
        let found = if comes_back(key) || key.len() > LONGEST_KEY {
            Takes::Nothing
        } else if self.keys.contains(key) {
            Takes::Everything
        } else if self.patterns.iter().any(|pattern| pattern.matches(key)) {
            Takes::Numbers
        } else {
            Takes::Nothing
        };
        if self.met.len() >= 4096 {
            self.met.clear(); // (keys that come and go, a source's of thousands)
        }
        self.met.insert(key.to_string(), found);
        found
    }
}

/// The readings the sources are asked for although nobody shows them: two of `CHOSEN`
/// (`ASKED`), and what a person added to it. A pattern that begins with a wildcard asks for
/// nothing: it would start every source there is.
fn wants(readings: &[String]) -> Vec<String> {
    let mut choice = Choice::new(readings);
    let asked = (ASKED.iter())
        .filter(|key| choice.takes(key) != Takes::Nothing)
        .map(|key| (*key).to_string());
    let mut wants: Vec<String> = asked.collect();
    let theirs = readings.iter().filter(|text| {
        !CHOSEN.contains(&text.as_str()) && !comes_back(text) && !text.starts_with(['*', '?', '['])
    });
    wants.extend(theirs.cloned());
    let hardware = ["gpu", "mem.", "temp.", "fan."];
    let read = |text: &String| hardware.iter().any(|start| text.starts_with(start));
    if wants.is_empty() && readings.iter().any(read) {
        // (the once a minute of the others comes only while something is asked for)
        wants.push(ASKED[0].to_string());
    }
    wants
}

/// A number as it is sent: rounded about as the panel shows it (a decimal below 10, whole from
/// there on), so that what looks the same is no news. Amounts of data go in steps of a tenth of
/// the unit they are shown in.
fn rounded(value: f64, unit: &str) -> Value {
    if !value.is_finite() {
        return Value::None;
    }
    let size = value.abs();
    let number = match unit {
        "B/s" | "B" if size >= 1000.0 => {
            let shown = match size {
                s if s < 1e6 => 1e3, // (519 KB/s)
                s if s < 1e9 => 1e5, // (2.4 MB/s)
                s if s < 1e12 => 1e8,
                _ => 1e11,
            };
            (value / shown).round() * shown
        }
        "B/s" | "B" => value.round(),
        "GiB" | "GB" | "ms" => round_digits(value, 1),
        "%" | "°C" | "°F" | "W" | "MHz" | "MB" | "MT/s" | "Mbit/s" | "RPM" | "fps" | "s"
        | "min" => match size < 10.0 {
            true => round_digits(value, 1),
            false => value.round(),
        },
        // (energy, volts, a price, a share of 1, a unit of the person's own)
        _ => round_digits(value, 2),
    };
    match number.fract() == 0.0 && number.abs() < 1e15 {
        true => Value::int(number as i64),
        false => Value::Float(number),
    }
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(on) => Some(f64::from(u8::from(*on))),
        Value::Int(_) | Value::Float(_) => value.to_f64(),
        _ => None,
    }
}

// -- what Home Assistant is told --------------------------------------------------------------

/// `n` and `what` of a key such as "gpu2.load" or "disk.1.used".
fn numbered<'a>(key: &'a str, start: &str) -> Option<(&'a str, &'a str)> {
    let (n, what) = key.strip_prefix(start)?.split_once('.')?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).then_some((n, what))
}

/// What a reading is called in Home Assistant, in the app's language. The hardware's go by the
/// names the app gives them, else by their own; any other by its key, as its own name may tell
/// more than its number does (a program's, a mounted drive's with the person's name in it).
fn name_of(key: &str, label: &str) -> String {
    let tf = |text: &str, n: &str| {
        t_format(text, &[("n", Value::Str(n.to_string()))]).unwrap_or_else(|_| key.to_string())
    };
    let known = match key {
        "cpu.load" => t("CPU load"),
        "cpu.temp" => t("CPU temperature"),
        "cpu.freq" => t("CPU clock"),
        "cpu.power" => t("CPU power"),
        "gpu.load" => t("GPU load"),
        "gpu.temp" => t("GPU temperature"),
        "gpu.hotspot" => t("GPU hot spot"),
        "gpu.freq" => t("GPU clock"),
        "gpu.power" => t("GPU power"),
        "gpu.fan" => t("GPU fan"),
        "gpu.fan.percent" => t("GPU fan speed"),
        "gpu.mem.load" => t("GPU memory"),
        "gpu.mem.used" => t("GPU memory used"),
        "gpu.mem.total" => t("GPU memory size"),
        "gpu.mem.temp" => t("GPU memory temperature"),
        "gpu.mem.freq" => t("GPU memory clock"),
        "mem.load" => t("Memory"),
        "mem.used" => t("Memory used"),
        "mem.free" => t("Memory free"),
        "mem.total" => t("Memory size"),
        "mem.temp" => t("Memory temperature"),
        "mem.speed" => t("Memory speed"),
        "swap.load" => t("Swap"),
        "disk.load" => t("Disk"),
        "disk.used" => t("Disk used"),
        "disk.total" => t("Disk size"),
        "disk.read" => t("Disk read"),
        "disk.write" => t("Disk write"),
        "net.down" => t("Download"),
        "net.up" => t("Upload"),
        "net.today.down" => t("Received today"),
        "net.today.up" => t("Sent today"),
        "battery.load" => t("Battery"),
        "battery.left" => t("Battery time left"),
        "battery.plugged" => t("Plugged in"),
        "power.watts" => t("Power"),
        "power.today" => t("Energy today"),
        "power.month" => t("Energy this month"),
        "game.fps" => t("Game frame rate"),
        "game.frametime" => t("Frame time"),
        "sys.uptime" => t("Uptime"),
        _ => String::new(),
    };
    if !known.is_empty() {
        return known;
    }
    if let Some((n, what)) = numbered(key, "gpu") {
        return match what {
            "load" => tf("GPU {n} load", n),
            "temp" => tf("GPU {n} temperature", n),
            "freq" => tf("GPU {n} clock", n),
            "power" => tf("GPU {n} power", n),
            "fan" => tf("GPU {n} fan", n),
            _ => {
                let own = label.strip_prefix("GPU ").unwrap_or(label);
                let own = own.strip_prefix(&format!("{n} ")).unwrap_or(own);
                format!("GPU {n} {own}")
            }
        };
    }
    if let Some((n, what)) = numbered(key, "disk.") {
        match what {
            "load" => return tf("Drive {n}", n),
            "used" => return tf("Drive {n} used", n),
            "free" => return tf("Drive {n} free", n),
            "total" => return tf("Drive {n} size", n),
            _ => {}
        }
    }
    const OWN: [&str; 9] = [
        "cpu.", "gpu.", "mem.", "temp.", "fan.", "power.", "battery.", "ups.", "game.",
    ];
    match OWN.iter().any(|start| key.starts_with(start)) && !label.is_empty() {
        true => t(label),
        false => key.to_string(),
    }
}

/// The unit, `device_class` and `state_class` of a number for Home Assistant, which refuses a
/// class whose units do not include the one given: only pairs its documentation lists.
fn classes_of<'a>(key: &str, unit: &'a str) -> (&'a str, &'static str, &'static str) {
    const NOW: &str = "measurement";
    const COUNTS_UP: &str = "total_increasing";
    match unit {
        "°C" | "°F" => (unit, "temperature", NOW),
        "W" => (unit, "power", NOW),
        "kWh" => (unit, "energy", COUNTS_UP),
        "MHz" => (unit, "frequency", NOW),
        "V" => (unit, "voltage", NOW),
        "A" => (unit, "current", NOW),
        "B/s" | "Mbit/s" => (unit, "data_rate", NOW),
        "B" if key.starts_with("net.today.") => (unit, "data_size", COUNTS_UP),
        "B" | "MB" | "GB" | "MiB" | "GiB" => (unit, "data_size", NOW),
        "ms" | "s" | "min" | "h" | "d" => (unit, "duration", NOW),
        "%" if matches!(key, "battery.load" | "ups.charge") => (unit, "battery", NOW),
        "RPM" => ("rpm", "", NOW), // (as Home Assistant writes it)
        _ => (unit, "", NOW),
    }
}

/// One message, retained: its topic and its payload.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub topic: String,
    pub payload: String,
}

impl Message {
    fn packet(&self) -> Vec<u8> {
        mqtt::publish_packet(&self.topic, self.payload.as_bytes(), true)
    }
}

/// `[services.mqtt]`, understood.
#[derive(Clone)]
struct Settings {
    /// the first part of the topics, and what it makes of the ids
    prefix: String,
    node: String,
    /// this computer's name, as Home Assistant shows the device
    device: String,
    readings: Vec<String>,
    every: Duration,
    repeat: Duration,
    /// `discovery_prefix`; none where Home Assistant is not told
    discovery: Option<String>,
}

impl Settings {
    fn of(options: &Dict, computer: &str) -> Settings {
        let text = |key: &str| {
            let given = options.get(key).map(Value::str).unwrap_or_default();
            topic_of(&given)
        };
        let computer = lp_py::strip(computer);
        let prefix = match text("prefix") {
            given if !given.is_empty() => given,
            _ => match plain_name(computer) {
                name if !name.is_empty() => format!("libre-panel/{name}"),
                _ => "libre-panel/pc".to_string(),
            },
        };
        let discovery = match text("discovery_prefix") {
            given if !given.is_empty() => given,
            _ => "homeassistant".to_string(),
        };
        let every = options.get("every_s").and_then(Value::to_f64);
        let every = every.filter(|s| s.is_finite()).unwrap_or(10.0);
        let readings = options.get("readings").and_then(Value::as_list);
        Settings {
            node: match plain_name(&prefix) {
                node if !node.is_empty() => node,
                _ => "libre-panel".to_string(),
            },
            prefix,
            device: match computer.is_empty() {
                true => "Libre Panel".to_string(),
                false => computer.to_string(),
            },
            readings: (readings.unwrap_or(&[]).iter())
                .map(|text| lp_py::strip(&text.str()).to_string())
                .filter(|text| !text.is_empty())
                .collect(),
            every: Duration::from_secs_f64(every.clamp(PACE_S.0, PACE_S.1)),
            repeat: Duration::from_secs_f64(REPEAT_S),
            discovery: (options.get("discovery"))
                .is_none_or(Value::truthy)
                .then_some(discovery),
        }
    }

    fn state_topic(&self) -> String {
        format!("{}/state", self.prefix)
    }

    fn status_topic(&self) -> String {
        format!("{}/status", self.prefix)
    }

    /// Without a new state for this long a reading counts as gone: two of the states sent
    /// changed or not may be lost on the way.
    fn expires(&self) -> Duration {
        self.repeat.max(self.every) * 2 + self.every
    }

    fn config_topic(&self, key: &str) -> Option<String> {
        let start = self.discovery.as_ref()?;
        Some(format!(
            "{start}/sensor/{}/{}/config",
            self.node,
            object_id(key)
        ))
    }
}

/// What Home Assistant was told of a reading: news only where that changes.
#[derive(Clone, Debug, PartialEq)]
struct Told {
    unit: String,
    label: String,
    number: bool,
}

/// What is sent, without the connection: the readings sent so far, what the broker holds of
/// them, and the state as it was sent last.
struct Core {
    settings: Settings,
    choice: Choice,
    /// the readings of the state, in the order they came; none told for one of an earlier run
    /// that has not come yet in this one
    sent: IndexMap<String, Option<Told>>,
    /// the topics of an earlier run that nothing is sent to any more
    stale: Vec<String>,
    /// what is in the file (`kept`)
    written: String,
    /// where the broker is, so that another one's topics are not taken for its own
    broker: String,
    last: String,
    language: String,
    /// more readings are chosen than are sent: whether that is so, and still to be said
    full: (bool, bool),
}

fn compact(value: &Value) -> String {
    let how = lp_py::json::Dumps {
        ensure_ascii: false,
        separators: Some((",".into(), ":".into())),
        ..Default::default()
    };
    lp_py::json::dumps(value, &how)
}

fn dict<const N: usize>(pairs: [(&str, Value); N]) -> Dict {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn text(value: &str) -> Value {
    Value::Str(value.to_string())
}

impl Core {
    /// `kept`: the file's text, where there is one.
    fn new(settings: Settings, broker: &str, kept: Option<&str>) -> Core {
        let mut core = Core {
            choice: Choice::new(&settings.readings),
            settings,
            sent: IndexMap::new(),
            stale: Vec::new(),
            written: kept.unwrap_or("").to_string(),
            broker: broker.to_string(),
            last: String::new(),
            language: String::new(),
            full: (false, false),
        };
        let Some(Ok(Value::Dict(kept))) = kept.map(lp_py::json::loads) else {
            return core;
        };
        if kept.get("broker").and_then(Value::as_str) != Some(broker) {
            return core;
        }
        let own = [core.settings.state_topic(), core.settings.status_topic()];
        let topics = kept.get("topics").and_then(Value::as_dict);
        for (topic, key) in topics.into_iter().flatten() {
            let key = key.as_str().unwrap_or("");
            let told = core.settings.config_topic(key);
            if !key.is_empty()
                && told.as_ref() == Some(topic)
                && core.choice.takes(key) != Takes::Nothing
            {
                core.sent.insert(key.to_string(), None);
            } else if !own.contains(topic) {
                core.stale.push(topic.clone());
            }
        }
        core
    }

    /// Every topic the broker may hold a message of, and the reading each is of: what the file
    /// keeps.
    fn kept(&self) -> String {
        let own = [self.settings.state_topic(), self.settings.status_topic()];
        let topics = (own.into_iter())
            .chain(self.stale.iter().cloned())
            .map(|topic| (topic, text("")))
            .chain(
                (self.sent.keys())
                    .filter_map(|key| Some((self.settings.config_topic(key)?, text(key)))),
            )
            .collect();
        compact(&Value::Dict(dict([
            ("broker", text(&self.broker)),
            ("topics", Value::Dict(topics)),
        ])))
    }

    /// The file's text where it says something else than the file does: written before what it
    /// speaks of is sent, so that no message is left with the broker that nobody knows of.
    fn unwritten(&mut self) -> Option<String> {
        let kept = self.kept();
        (kept != self.written).then(|| {
            self.written = kept.clone();
            kept
        })
    }

    /// A new connection: the topics nothing is sent to any more emptied, and Home Assistant
    /// told of every reading again (a broker that started anew may have forgotten).
    fn opening(&mut self) -> Vec<Message> {
        self.last.clear();
        let empty = |topic: &String| Message {
            topic: topic.clone(),
            payload: String::new(),
        };
        let mut messages: Vec<Message> = self.stale.iter().map(empty).collect();
        messages.extend(self.all_told());
        messages
    }

    /// The broker has taken what `opening` emptied.
    fn taken(&mut self) {
        self.stale.clear();
    }

    fn all_told(&mut self) -> Vec<Message> {
        self.language = lp_i18n::language().code().to_string();
        (self.sent.iter())
            .filter_map(|(key, told)| self.config(key, told.as_ref()?))
            .collect()
    }

    /// What Home Assistant makes a sensor of.
    fn config(&self, key: &str, told: &Told) -> Option<Message> {
        let settings = &self.settings;
        let topic = settings.config_topic(key)?;
        let field = field_of(key);
        let mut config = dict([
            ("name", Value::Str(name_of(key, &told.label))),
            (
                "unique_id",
                Value::Str(format!("{}_{}", settings.node, object_id(key))),
            ),
            ("state_topic", Value::Str(settings.state_topic())),
            (
                "value_template",
                Value::Str(format!("{{{{ value_json['{field}'] }}}}")),
            ),
            ("availability_topic", Value::Str(settings.status_topic())),
            (
                "expire_after",
                Value::int(settings.expires().as_secs() as i64),
            ),
        ]);
        if told.number {
            let (unit, class, state) = classes_of(key, &told.unit);
            for (name, value) in [
                ("unit_of_measurement", unit),
                ("device_class", class),
                ("state_class", state),
            ] {
                if !value.is_empty() {
                    config.insert(name.into(), text(value));
                }
            }
        }
        config.insert(
            "device".into(),
            Value::Dict(dict([
                ("identifiers", Value::List(vec![text(&settings.node)])),
                ("name", text(&settings.device)),
                ("manufacturer", text("Libre Panel")),
                ("sw_version", text(lp_py::VERSION)),
            ])),
        );
        config.insert(
            "origin".into(),
            Value::Dict(dict([
                ("name", text("Libre Panel")),
                ("sw_version", text(lp_py::VERSION)),
                ("support_url", text(URL)),
            ])),
        );
        Some(Message {
            topic,
            payload: compact(&Value::Dict(config)),
        })
    }

    /// The readings as they are now: what Home Assistant is told of new ones (and of those
    /// whose unit or name changed), and the state where it is another than the last, or
    /// `again`.
    fn round(&mut self, readings: &IndexMap<String, Reading>, again: bool) -> Vec<Message> {
        let mut messages = Vec::new();
        if self.language != lp_i18n::language().code() {
            messages = self.all_told(); // (their names are in the app's language)
        }
        for (key, reading) in readings {
            let takes = self.choice.takes(key);
            let number = match &reading.value {
                _ if takes == Takes::Nothing => continue,
                Value::Str(_) if takes == Takes::Everything => false,
                value if number_of(value).is_some() => true,
                _ => continue,
            };
            let known = self.sent.get(key);
            let same = |told: &Told| {
                told.number == number && told.unit == reading.unit && told.label == reading.label
            };
            if known.is_some_and(|told| told.as_ref().is_some_and(same)) {
                continue;
            }
            if known.is_none() && self.sent.len() >= MOST {
                if !std::mem::replace(&mut self.full.0, true) {
                    self.full.1 = true;
                }
                continue;
            }
            let told = Told {
                unit: reading.unit.clone(),
                label: reading.label.clone(),
                number,
            };
            messages.extend(self.config(key, &told));
            self.sent.insert(key.clone(), Some(told));
        }
        let state: Dict = (self.sent.iter())
            .map(|(key, told)| {
                let reading = readings.get(key);
                let value = match (reading.map(|r| (&r.value, &r.unit)), told) {
                    (Some((Value::Str(said), _)), Some(told)) if !told.number => {
                        Value::Str(said.chars().take(LONGEST_TEXT).collect())
                    }
                    (Some((value, unit)), Some(told)) if told.number => {
                        number_of(value).map_or(Value::None, |number| rounded(number, unit))
                    }
                    _ => Value::None,
                };
                (field_of(key), value)
            })
            .collect();
        let state = compact(&Value::Dict(state));
        if !self.sent.is_empty() && (again || state != self.last) {
            self.last.clone_from(&state);
            messages.push(Message {
                topic: self.settings.state_topic(),
                payload: state,
            });
        }
        messages
    }

    /// Whether Home Assistant says here that it has just started.
    fn is_birth(&self, topic: &str, payload: &[u8]) -> bool {
        let start = self.settings.discovery.as_deref();
        payload == ONLINE.as_bytes() && start.is_some_and(|s| topic == format!("{s}/status"))
    }
}

// -- the service ------------------------------------------------------------------------------

#[derive(Default)]
struct Held {
    ending: bool,
    asleep: bool,
    /// the thread is done
    ended: bool,
    /// for the card: "connecting", "connected", "refused" or "failed", and why
    state: &'static str,
    reason: String,
    readings: usize,
}

/// What a wait ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// the time has come
    Due,
    Asleep,
    Ending,
}

struct Shared {
    host: ServiceHost,
    held: Mutex<Held>,
    changed: Condvar,
}

impl Shared {
    fn with<T>(&self, work: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = (self.held.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        work(&mut held)
    }

    /// Something the thread, or who waits for its end, is to hear of at once.
    fn tell(&self, work: impl FnOnce(&mut Held)) {
        self.with(work);
        self.changed.notify_all();
    }

    fn say(&self, state: &'static str, reason: &str) {
        self.with(|held| {
            held.state = state;
            held.reason = reason.to_string();
        });
    }

    /// Sleeps until `until`, or until the service ends or the computer goes to sleep.
    fn rest(&self, until: Instant) -> Next {
        let held = (self.held.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let pause = until.saturating_duration_since(Instant::now());
        let rested = self
            .changed
            .wait_timeout_while(held, pause, |held| !held.ending && !held.asleep);
        match rested {
            Ok((held, _)) if held.asleep && !held.ending => Next::Asleep,
            Ok((held, _)) if !held.ending => Next::Due,
            _ => Next::Ending,
        }
    }

    /// Sleeps until the computer is awake, and a moment more; whether the service ends.
    fn wake(&self) -> bool {
        let held = (self.held.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let awake = (self.changed).wait_while(held, |held| held.asleep && !held.ending);
        drop(awake);
        self.rest(Instant::now() + Duration::from_secs_f64(WOKE_S)) == Next::Ending
    }

    /// The file written where it is out of date.
    fn write(&self, core: &mut Core) {
        let Some(kept) = core.unwritten() else {
            return;
        };
        let Some(folder) = self.host.data_dir() else {
            return;
        };
        if let Err(why) = std::fs::write(folder.join(FILE), kept) {
            self.host
                .note(&format!("MQTT: what was sent cannot be kept: {why}"));
        }
    }

    /// The broker's answer to CONNECT, waited for; whether the service ends meanwhile.
    fn accepted(&self, link: &mut Link) -> Result<bool, String> {
        let until = Instant::now() + Duration::from_secs_f64(ANSWER_S);
        loop {
            if self.rest(Instant::now()) != Next::Due {
                return Ok(false);
            }
            for incoming in link.receive()? {
                match incoming {
                    Incoming::Connected(0) => return Ok(true),
                    Incoming::Connected(code) => return Err(mqtt::refusal(code)),
                    _ => {}
                }
            }
            if Instant::now() >= until {
                return Err("the broker does not answer".into());
            }
        }
    }

    /// One connection to its end: Ok where the service ends or the computer sleeps.
    fn session(&self, core: &mut Core, options: &Options, client: &str) -> Result<(), String> {
        let status = core.settings.status_topic();
        let says = |word: &str| mqtt::publish_packet(&status, word.as_bytes(), true);
        let mut link = Link::open(options, client, Some((&status, OFFLINE)))?;
        if !self.accepted(&mut link)? {
            link.close();
            return Ok(());
        }
        self.say("connected", "");
        for message in core.opening() {
            link.send(&message.packet())?;
        }
        if let Some(start) = &core.settings.discovery {
            // (Home Assistant's word that it has started)
            link.send(&mqtt::subscribe_packet(1, &format!("{start}/status")))?;
        }
        // (answered after what was sent before it was taken)
        link.ping()?;
        let mut taken = false;
        let mut due = Instant::now();
        // the snapshot sent last (by its place alone: its readings are let go), when it came
        let mut last: Weak<Snapshot> = Weak::new();
        let mut came = due;
        // when the state was sent last; none: it is sent, changed or not
        let mut sent: Option<Instant> = None;
        let mut told = due;
        let mut online = false;
        loop {
            if self.rest(due.min(link.next_ping())) != Next::Due {
                link.send(&says(OFFLINE))?;
                link.close();
                return Ok(());
            }
            for incoming in link.arrived()? {
                match incoming {
                    Incoming::Message(topic, payload) if core.is_birth(&topic, &payload) => {
                        // (not twice in a row: a word the broker kept comes with the topic)
                        if told.elapsed() > core.settings.every {
                            told = Instant::now();
                            for message in core.all_told() {
                                link.send(&message.packet())?;
                            }
                        }
                        sent = None;
                    }
                    Incoming::Other if !taken => {
                        taken = true;
                        core.taken();
                        self.write(core);
                    }
                    _ => {}
                }
            }
            link.keep_alive()?;
            let now = Instant::now();
            if now < due {
                continue;
            }
            let Some(snapshot) = self.host.snapshot() else {
                due = now + Duration::from_secs(1).min(core.settings.every);
                continue;
            };
            due = match due + core.settings.every {
                next if next > now => next,
                _ => now + core.settings.every,
            };
            if !std::ptr::eq(last.as_ptr(), Arc::as_ptr(&snapshot)) {
                last = Arc::downgrade(&snapshot);
                came = now;
            }
            if now.duration_since(came) >= core.settings.expires() {
                // the panel is paused: what it read last says nothing of now
                if online {
                    link.send(&says(OFFLINE))?;
                    online = false;
                }
                continue;
            }
            let again = sent.is_none_or(|at| now.duration_since(at) >= core.settings.repeat);
            let messages = core.round(&snapshot.readings, again);
            drop(snapshot);
            self.write(core);
            let state = core.settings.state_topic();
            if messages.last().is_some_and(|last| last.topic == state) {
                sent = Some(now);
            }
            for message in &messages {
                link.send(&message.packet())?;
            }
            if !online && sent.is_some() {
                link.send(&says(ONLINE))?;
                online = true;
            }
            let count = core.sent.len();
            self.with(|held| held.readings = count);
            if std::mem::take(&mut core.full.1) {
                self.host.note(&format!(
                    "MQTT: more than {MOST} readings are chosen: the first {MOST} are sent"
                ));
            }
        }
    }

    /// The thread: a connection for as long as the service runs and the computer is awake.
    fn run(&self, mut core: Core, options: &Options) {
        mqtt::keep(options, self, &mut |client| loop {
            if let Err(why) = self.session(&mut core, options, client) {
                // (a wrong name or password, or none that may do so)
                let refused = [4, 5].iter().any(|code| why == mqtt::refusal(*code));
                self.say(if refused { "refused" } else { "failed" }, &why);
                return Err(why);
            }
            // (the service ends, or the computer went to sleep: on it goes as it wakes)
            if self.rest(Instant::now()) == Next::Ending || self.wake() {
                return Ok(());
            }
        });
        self.tell(|held| held.ended = true);
    }
}

impl Keeper for Shared {
    fn note(&self, text: String) {
        self.host.note(&text);
    }

    fn wait(&self, pause: Duration) -> bool {
        match self.rest(Instant::now() + pause) {
            Next::Due => false,
            Next::Ending => true,
            Next::Asleep => self.wake(),
        }
    }
}

/// This computer's readings to a broker and Home Assistant, as a kind of service.
pub struct Mqtt {
    shared: Arc<Shared>,
    settings: Settings,
    /// none: neither the service nor `[sensors.mqtt]` names one
    broker: Option<Options>,
}

fn options() -> Schema {
    let chosen = CHOSEN.map(text).to_vec();
    vec![
        ("host", "string", text("")),
        ("port", "int", Value::int(1883)),
        ("username", "string", text("")),
        ("password", "string", text("")),
        ("tls", "bool", Value::Bool(false)),
        ("prefix", "string", text("")),
        ("readings", "list", Value::List(chosen)),
        ("every_s", "number", Value::Float(10.0)),
        ("discovery", "bool", Value::Bool(true)),
        ("discovery_prefix", "string", text("homeassistant")),
    ]
}

/// The broker the options name (the app has put `[sensors.mqtt]`'s in where they name none).
fn broker_of(options: &Dict) -> Result<Option<Options>, String> {
    let given = |key: &str| options.get(key).map(Value::str).unwrap_or_default();
    let host = lp_py::strip(&given("host")).to_string();
    if host.is_empty() {
        return Ok(None);
    }
    let port = match options.get("port") {
        Some(Value::Int(port)) => u16::try_from(port).ok().filter(|port| *port > 0),
        _ => Some(1883),
    };
    let port = port.ok_or("port: expected 1 to 65535")?;
    Ok(Some(Options {
        name: format!("the readings to {host}:{port}"),
        host,
        port,
        username: given("username"),
        password: given("password"),
        tls: options.get("tls").is_some_and(Value::truthy),
        ..Options::default()
    }))
}

/// make: the service of `options` on a computer called `computer`.
fn make(host: ServiceHost, options: &Dict, computer: &str) -> Result<Mqtt, String> {
    Ok(Mqtt {
        broker: broker_of(options)?,
        settings: Settings::of(options, computer),
        shared: Arc::new(Shared {
            host,
            held: Mutex::new(Held {
                state: "connecting",
                ..Held::default()
            }),
            changed: Condvar::new(),
        }),
    })
}

pub fn part() -> Part {
    Part {
        options,
        make: |host, options| Ok(Box::new(make(host, &options, &computer_name())?)),
    }
}

impl Service for Mqtt {
    fn start(&mut self) -> Result<(), String> {
        let Some(broker) = self.broker.clone() else {
            self.shared.say("no-broker", "");
            return Ok(());
        };
        let host = &self.shared.host;
        let wants = wants(&self.settings.readings);
        host.want(&wants.iter().map(String::as_str).collect::<Vec<_>>());
        let kept =
            (host.data_dir()).and_then(|folder| std::fs::read_to_string(folder.join(FILE)).ok());
        let place = format!("{}:{}", broker.host, broker.port);
        let core = Core::new(self.settings.clone(), &place, kept.as_deref());
        let shared = Arc::clone(&self.shared);
        let thread = std::thread::Builder::new().name("mqtt-out".into());
        (thread.spawn(move || shared.run(core, &broker)))
            .map(drop)
            .map_err(|why| format!("the thread to the broker did not start: {why}"))
    }

    fn stop(&mut self) {
        if self.broker.is_none() {
            return;
        }
        self.shared.tell(|held| held.ending = true);
        // (the goodbye is waited for; a broker that is being looked for is not: the thread ends
        // as soon as it hears of it)
        let held = (self.shared.held.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        let wait = Duration::from_secs_f64(STOP_S);
        let _ = (self.shared.changed)
            .wait_timeout_while(held, wait, |held| !held.ended && held.state == "connected");
    }

    fn sleep(&mut self) {
        self.shared.tell(|held| held.asleep = true);
    }

    fn wake(&mut self) {
        self.shared.tell(|held| held.asleep = false);
    }

    fn summary(&self) -> Option<Value> {
        let broker = self.broker.as_ref();
        let place = broker.map_or(String::new(), |b| format!("{}:{}", b.host, b.port));
        Some(Value::Dict(self.shared.with(|held| {
            dict([
                ("state", text(held.state)),
                ("reason", text(&held.reason)),
                ("broker", Value::Str(place)),
                ("topic", Value::Str(self.settings.state_topic())),
                ("readings", Value::int(held.readings as i64)),
            ])
        })))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    use super::*;
    use crate::host::PluginHost;

    /// What the broker of the tests heard: a client that came (its CONNECT's flags, then its
    /// texts: name, the will's topic and message, user, password), a message (its topic, its
    /// payload, whether it is to be kept), a topic asked for, a goodbye.
    #[derive(Clone, Debug, PartialEq)]
    enum Heard {
        Client(u8, Vec<String>),
        Message(String, String, bool),
        Topic(String),
        Goodbye,
    }

    /// A broker on a port of its own that takes one client after another, answers as MQTT
    /// says and notes what it hears, each with when.
    struct Broker {
        port: u16,
        heard: Arc<Mutex<Vec<(Instant, Heard)>>>,
        /// the connection there is, to say something on it or to end it
        link: Arc<Mutex<Option<TcpStream>>>,
        ended: Arc<Mutex<bool>>,
    }

    fn texts_of(mut body: &[u8]) -> Vec<String> {
        let mut texts = Vec::new();
        while body.len() >= 2 {
            let size = usize::from(u16::from_be_bytes([body[0], body[1]]));
            texts.push(String::from_utf8(body[2..2 + size].to_vec()).unwrap());
            body = &body[2 + size..];
        }
        texts
    }

    fn packet_of(link: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
        let mut byte = [0u8; 1];
        link.read_exact(&mut byte)?;
        let first = byte[0];
        let (mut size, mut shift) = (0usize, 0);
        loop {
            link.read_exact(&mut byte)?;
            size |= usize::from(byte[0] & 0x7f) << shift;
            shift += 7;
            if byte[0] & 0x80 == 0 {
                break;
            }
        }
        let mut body = vec![0; size];
        link.read_exact(&mut body)?;
        Ok((first, body))
    }

    impl Broker {
        fn new(code: u8) -> Broker {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let broker = Broker {
                port,
                heard: Arc::default(),
                link: Arc::default(),
                ended: Arc::default(),
            };
            let (heard, link) = (Arc::clone(&broker.heard), Arc::clone(&broker.link));
            let ended = Arc::clone(&broker.ended);
            std::thread::spawn(move || {
                for client in listener.incoming() {
                    if *ended.lock().unwrap() {
                        return;
                    }
                    let mut client = client.unwrap();
                    *link.lock().unwrap() = Some(client.try_clone().unwrap());
                    let _ = serve(&mut client, code, &heard);
                    *link.lock().unwrap() = None;
                }
            });
            broker
        }

        fn heard(&self) -> Vec<Heard> {
            let heard = self.heard.lock().unwrap();
            heard.iter().map(|(_, what)| what.clone()).collect()
        }

        fn messages(&self, topic: &str) -> Vec<(Instant, String)> {
            let heard = self.heard.lock().unwrap();
            (heard.iter())
                .filter_map(|(at, what)| match what {
                    Heard::Message(to, payload, true) if to == topic => {
                        Some((*at, payload.clone()))
                    }
                    _ => None,
                })
                .collect()
        }

        /// The topics that hold a message, and it, as a broker keeps them.
        fn held(&self) -> IndexMap<String, String> {
            let mut held = IndexMap::new();
            for what in self.heard() {
                match what {
                    Heard::Message(topic, payload, true) if payload.is_empty() => {
                        held.shift_remove(&topic);
                    }
                    Heard::Message(topic, payload, true) => {
                        held.insert(topic, payload);
                    }
                    _ => {}
                }
            }
            held
        }

        fn wait(&self, what: &str, done: impl Fn(&Broker) -> bool) {
            let until = Instant::now() + Duration::from_secs(20);
            while !done(self) {
                assert!(Instant::now() < until, "{what}: {:#?}", self.heard());
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn says(&self, topic: &str, payload: &str) {
            let packet = mqtt::publish_packet(topic, payload.as_bytes(), false);
            let link = self.link.lock().unwrap();
            link.as_ref().unwrap().write_all(&packet).unwrap();
        }

        /// The connection ended without a word.
        fn drops(&self) {
            let link = self.link.lock().unwrap();
            let _ = (link.as_ref().unwrap()).shutdown(std::net::Shutdown::Both);
        }
    }

    impl Drop for Broker {
        fn drop(&mut self) {
            *self.ended.lock().unwrap() = true;
            let _ = TcpStream::connect(("127.0.0.1", self.port));
        }
    }

    fn serve(
        link: &mut TcpStream,
        code: u8,
        heard: &Mutex<Vec<(Instant, Heard)>>,
    ) -> std::io::Result<()> {
        let note = |what: Heard| heard.lock().unwrap().push((Instant::now(), what));
        loop {
            let (first, body) = packet_of(link)?;
            match first >> 4 {
                1 => {
                    assert_eq!(&body[..7], b"\x00\x04MQTT\x04");
                    note(Heard::Client(body[7], texts_of(&body[10..])));
                    link.write_all(&[0x20, 2, 0, code])?;
                }
                3 => {
                    let size = usize::from(u16::from_be_bytes([body[0], body[1]]));
                    let topic = String::from_utf8(body[2..2 + size].to_vec()).unwrap();
                    let payload = String::from_utf8(body[2 + size..].to_vec()).unwrap();
                    note(Heard::Message(topic, payload, first & 1 == 1));
                }
                8 => {
                    let topic = texts_of(&body[2..body.len() - 1]).remove(0);
                    note(Heard::Topic(topic));
                    link.write_all(&[0x90, 3, body[0], body[1], 0])?;
                }
                12 => link.write_all(&[0xd0, 0])?,
                14 => {
                    note(Heard::Goodbye);
                    return Ok(());
                }
                other => panic!("a packet of kind {other}"),
            }
        }
    }

    fn reading(value: Value, unit: &str, label: &str) -> Reading {
        Reading {
            unit: unit.into(),
            label: label.into(),
            ..Reading::of(value)
        }
    }

    fn float(value: f64, unit: &str, label: &str) -> Reading {
        reading(Value::Float(value), unit, label)
    }

    /// A computer's readings: what is chosen by itself, and what must never be.
    fn readings() -> IndexMap<String, Reading> {
        let rows = [
            ("cpu.load", float(12.4, "%", "CPU load")),
            ("cpu.temp", float(61.25, "°C", "Core (Tctl/Tdie)")),
            ("cpu.core.1.load", float(50.0, "%", "Core 1")),
            ("cpu.name", reading(text("Ryzen 5 7600"), "", "CPU")),
            ("gpu.temp", float(55.0, "°C", "GPU Core")),
            ("gpu2.load", float(3.0, "%", "GPU Core")),
            ("disk.1.used", float(43.16, "GiB", "/run/media/ada/STICK")),
            ("net.down", float(2_412_345.0, "B/s", "Network download")),
            ("net.ip", reading(text("192.0.2.7"), "", "IP address")),
            ("fan.lpc.fan_1", float(812.0, "RPM", "Intake")),
            ("game.fps", float(143.6, "fps", "Frame rate")),
            ("game.name", reading(text("Half-Life"), "", "Game")),
            ("media.title", reading(text("A song"), "", "Title")),
            ("media.position", float(12.0, "s", "Position")),
            ("weather.temperature", float(7.0, "°C", "Ada's place")),
            ("calendar.1.title", reading(text("Dentist"), "", "Event")),
            ("mqtt.home.kitchen", float(21.0, "°C", "home/kitchen")),
            ("ha.sensor.door", float(1.0, "", "Door")),
        ];
        let rows = rows.into_iter().map(|(key, r)| (key.to_string(), r));
        rows.collect()
    }

    /// The keys of `readings` that are sent by themselves.
    const SENT: [&str; 8] = [
        "cpu.load",
        "cpu.temp",
        "gpu.temp",
        "gpu2.load",
        "disk.1.used",
        "net.down",
        "fan.lpc.fan_1",
        "game.fps",
    ];

    fn given(pairs: &[(&str, Value)]) -> Dict {
        let schema = options().into_iter();
        let mut given: Dict = schema.map(|(k, _, v)| (k.to_string(), v)).collect();
        for (key, value) in pairs {
            given.insert((*key).to_string(), value.clone());
        }
        given
    }

    fn list(items: &[&str]) -> Value {
        Value::List(items.iter().map(|item| text(item)).collect())
    }

    fn core(pairs: &[(&str, Value)], kept: Option<&str>) -> Core {
        let settings = Settings::of(&given(pairs), "Desk PC");
        Core::new(settings, "broker:1883", kept)
    }

    fn json(text: &str) -> Dict {
        match lp_py::json::loads(text) {
            Ok(Value::Dict(dict)) => dict,
            other => panic!("{text}: {other:?}"),
        }
    }

    /// The service of a test: its host and settings folder, at a quick pace.
    struct Bench {
        hub: Arc<PluginHost>,
        folder: std::path::PathBuf,
        service: Mqtt,
    }

    impl Bench {
        fn new(name: &str, port: u16, pairs: &[(&str, Value)]) -> Bench {
            let folder =
                std::env::temp_dir().join(format!("lp-mqtt-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            let hub = PluginHost::new(Box::new(|| 0.0));
            hub.set_data_dir(folder.clone());
            let mut bench = Bench {
                service: make(ServiceHost::new(&hub, "mqtt"), &given(&[]), "").unwrap(),
                hub,
                folder,
            };
            bench.again(port, pairs);
            bench
        }

        /// The service made anew, as after a change of its settings or a restart of the app.
        fn again(&mut self, port: u16, pairs: &[(&str, Value)]) {
            let mut all = vec![
                ("host", text("127.0.0.1")),
                ("port", Value::int(i64::from(port))),
            ];
            all.extend(pairs.iter().cloned());
            let host = ServiceHost::new(&self.hub, "mqtt");
            self.service = make(host, &given(&all), "Desk PC").unwrap();
            self.service.settings.every = Duration::from_millis(100);
            self.service.settings.repeat = Duration::from_secs(60);
        }

        fn read(&self, readings: IndexMap<String, Reading>) {
            self.hub.set_latest(Arc::new(Snapshot {
                readings,
                ..Snapshot::default()
            }));
        }

        fn state(&self) -> String {
            let summary = self.service.summary().unwrap();
            summary.as_dict().unwrap()["state"].str()
        }
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            self.service.stop();
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    const STATE: &str = "libre-panel/Desk-PC/state";
    const STATUS: &str = "libre-panel/Desk-PC/status";

    fn config_of(key: &str) -> String {
        format!("homeassistant/sensor/libre-panel-Desk-PC/{key}/config")
    }

    #[test]
    fn a_broker_gets_the_will_the_name_the_sensors_the_state_and_a_goodbye() {
        let broker = Broker::new(0);
        let name = [("username", text("ada")), ("password", text("s3cret"))];
        let mut bench = Bench::new("whole", broker.port, &name);
        bench.read(readings());
        bench.service.start().unwrap();
        broker.wait("online", |b| !b.messages(STATUS).is_empty());
        // CONNECT: a name, a password, a will that is kept, a clean session
        let Heard::Client(flags, texts) = &broker.heard()[0] else {
            panic!("{:?}", broker.heard())
        };
        assert_eq!(*flags, 0x80 | 0x40 | 0x20 | 0x04 | 0x02);
        assert!(texts[0].starts_with("libre-panel-"), "{texts:?}");
        assert_eq!(texts[1..], [STATUS, "offline", "ada", "s3cret"]);
        let birth = Heard::Topic("homeassistant/status".into());
        assert!(broker.heard().contains(&birth));

        // a sensor for each reading chosen, and for no other
        let held = broker.held();
        let mut topics: Vec<String> = SENT.map(|key| config_of(&key.replace('.', "-"))).to_vec();
        topics.extend([STATE.to_string(), STATUS.to_string()]);
        assert_eq!(held.keys().cloned().collect::<Vec<_>>(), topics);
        assert_eq!(held[STATUS], "online");
        let config = json(&held[&config_of("cpu-temp")]);
        let of = |key: &str| config[key].clone();
        assert_eq!(of("name"), text("CPU temperature"));
        assert_eq!(of("unique_id"), text("libre-panel-Desk-PC_cpu-temp"));
        assert_eq!(of("state_topic"), text(STATE));
        assert_eq!(of("availability_topic"), text(STATUS));
        assert_eq!(of("value_template"), text("{{ value_json['cpu.temp'] }}"));
        assert_eq!(of("unit_of_measurement"), text("°C"));
        assert_eq!(of("device_class"), text("temperature"));
        assert_eq!(of("state_class"), text("measurement"));
        let device = of("device").as_dict().unwrap().clone();
        assert_eq!(device["name"], text("Desk PC"));
        assert_eq!(device["identifiers"], list(&["libre-panel-Desk-PC"]));
        assert_eq!(of("origin").as_dict().unwrap()["name"], text("Libre Panel"));

        // the state, rounded as the panel shows it; and nothing that is nobody's business
        assert_eq!(
            held[STATE],
            "{\"cpu.load\":12,\"cpu.temp\":61,\"gpu.temp\":55,\"gpu2.load\":3,\
             \"disk.1.used\":43.2,\"net.down\":2400000,\"fan.lpc.fan_1\":812,\"game.fps\":144}"
        );
        let all = format!("{:?}", broker.heard());
        for word in [
            "Half-Life",
            "A song",
            "192.0.2.7",
            "ada/STICK",
            "Ada's",
            "Dentist",
        ] {
            assert!(!all.contains(word), "{word}");
        }
        for word in ["kitchen", "door", "Ryzen", "media.", "cpu.core"] {
            assert!(!all.contains(word), "{word}");
        }
        assert_eq!(bench.state(), "connected");

        let began = Instant::now();
        bench.service.stop();
        assert!(began.elapsed() < Duration::from_secs(2));
        broker.wait("a goodbye", |b| b.heard().contains(&Heard::Goodbye));
        let heard = broker.heard();
        let last = Heard::Message(STATUS.into(), "offline".into(), true);
        assert_eq!(heard[heard.len() - 2..], [last, Heard::Goodbye]);
        // the password is in no note, and not in what the card is told
        let told = format!("{:?}{:?}", bench.hub.notes(), bench.service.summary());
        assert!(!told.contains("s3cret"), "{told}");
    }

    #[test]
    fn the_state_goes_at_its_pace_when_it_changed_and_now_and_then_all_the_same() {
        let broker = Broker::new(0);
        let mut bench = Bench::new("pace", broker.port, &[("discovery", Value::Bool(false))]);
        bench.service.settings.repeat = Duration::from_millis(600);
        let temp = |value: f64| {
            let one = ("cpu.temp".to_string(), float(value, "°C", ""));
            IndexMap::from([one])
        };
        bench.read(temp(60.0));
        bench.service.start().unwrap();
        broker.wait("a state", |b| !b.messages(STATE).is_empty());
        // (new readings that look the same are no news)
        for tenth in 1..5 {
            bench.read(temp(60.0 + 0.05 * f64::from(tenth)));
            std::thread::sleep(Duration::from_millis(100));
        }
        broker.wait("a second state", |b| b.messages(STATE).len() >= 2);
        let states = broker.messages(STATE);
        assert!(states.iter().all(|(_, s)| s == "{\"cpu.temp\":60}"));
        let apart = states[1].0 - states[0].0;
        assert!(apart >= Duration::from_millis(400), "{apart:?}");
        // (a change every few milliseconds goes at the pace)
        let before = broker.messages(STATE).len();
        let began = Instant::now();
        for n in 0..40 {
            bench.read(temp(61.0 + f64::from(n)));
            std::thread::sleep(Duration::from_millis(20));
        }
        let most = began.elapsed().as_millis() / 100 + 2;
        let more = (broker.messages(STATE).len() - before) as u128;
        assert!(more >= 2 && more <= most, "{more} of {most}");
        // without discovery nothing is said to Home Assistant, and nothing asked
        for heard in broker.heard() {
            match heard {
                Heard::Message(topic, _, _) => assert!(topic.starts_with("libre-panel/")),
                Heard::Topic(topic) => panic!("{topic}"),
                _ => {}
            }
        }
    }

    #[test]
    fn a_reading_that_goes_is_null_and_one_that_comes_later_is_told_then() {
        let mut core = core(&[], None);
        core.opening();
        let mut now = readings();
        let first = core.round(&now, true);
        assert_eq!(first.len(), SENT.len() + 1);
        assert!(core.round(&now, false).is_empty());
        now.shift_remove("game.fps");
        now.insert("gpu.power".into(), float(210.4, "W", "GPU Package"));
        let next = core.round(&now, false);
        assert_eq!(next.len(), 2);
        assert_eq!(next[0].topic, config_of("gpu-power"));
        assert_eq!(json(&next[0].payload)["device_class"], text("power"));
        let state = json(&next[1].payload);
        assert_eq!(state["game.fps"], Value::None);
        assert_eq!(state["gpu.power"], Value::int(210));
        // another unit or name (a fan the person named): told again
        now.insert(
            "fan.lpc.fan_1".into(),
            float(812.0, "RPM", "Front of the case"),
        );
        let named = core.round(&now, false);
        assert_eq!(named.len(), 1);
        assert_eq!(json(&named[0].payload)["name"], text("Front of the case"));
        // no value just now, or none a number can have: null, and it stays
        now.insert("cpu.temp".into(), reading(Value::None, "°C", "x"));
        now.insert("cpu.load".into(), float(f64::NAN, "%", "CPU load"));
        let gone = core.round(&now, false);
        assert_eq!(gone.len(), 1);
        let state = json(&gone[0].payload);
        assert_eq!(state["cpu.temp"], Value::None);
        assert_eq!(state["cpu.load"], Value::None);
    }

    #[test]
    fn a_connection_that_breaks_comes_back_and_home_assistant_is_told_again() {
        let broker = Broker::new(0);
        let mut bench = Bench::new("again", broker.port, &[]);
        bench.read(readings());
        bench.service.start().unwrap();
        broker.wait("online", |b| b.messages(STATUS).len() == 1);
        let topic = config_of("cpu-temp");
        assert_eq!(broker.messages(&topic).len(), 1);
        // Home Assistant has started: every sensor again, over the same connection
        std::thread::sleep(Duration::from_millis(150));
        broker.says("homeassistant/status", "offline");
        broker.says("homeassistant/status", "online");
        broker.wait("told again", |b| b.messages(&topic).len() == 2);
        broker.drops();
        broker.wait("a second client", |b| b.messages(STATUS).len() == 2);
        assert_eq!(broker.messages(&topic).len(), 3);
        let clients = broker.heard();
        let clients = clients.iter().filter(|h| matches!(h, Heard::Client(..)));
        assert_eq!(clients.count(), 2);
        // (said once in the log, with where it is and nothing more)
        let place = format!("MQTT: the readings to 127.0.0.1:{}: ", broker.port);
        let notes = bench.hub.notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].starts_with(&place), "{notes:?}");
    }

    #[test]
    fn what_is_chosen_no_more_is_emptied_after_a_restart_too() {
        let broker = Broker::new(0);
        let mut bench = Bench::new("fewer", broker.port, &[]);
        bench.read(readings());
        bench.service.start().unwrap();
        broker.wait("online", |b| b.messages(STATUS).len() == 1);
        bench.service.stop();
        broker.wait("a goodbye", |b| b.heard().contains(&Heard::Goodbye));
        assert!(broker.held().contains_key(&config_of("gpu-temp")));

        // fewer readings, one of them not there now: its sensor stays, the others go
        let fewer = [("readings", list(&["cpu.*", "game.fps"]))];
        bench.again(broker.port, &fewer);
        let mut now = readings();
        now.shift_remove("game.fps");
        bench.read(now);
        bench.service.start().unwrap();
        broker.wait("online again", |b| b.messages(STATUS).len() == 3);
        let sensors = |held: &IndexMap<String, String>| -> Vec<String> {
            let mut of: Vec<String> = (held.keys())
                .filter_map(|topic| topic.strip_prefix("homeassistant/sensor/"))
                .map(str::to_string)
                .collect();
            of.sort();
            of
        };
        let node = |key: &str| format!("libre-panel-Desk-PC/{key}/config");
        let wanted = ["cpu-core-1-load", "cpu-load", "cpu-temp", "game-fps"].map(node);
        // (the others are emptied after the word that it is online, and its readings follow)
        broker.wait("the others gone", |b| sensors(&b.held()) == wanted);
        broker.wait("no frame rate", |b| {
            json(&b.held()[STATE]).get("game.fps") == Some(&Value::None)
        });
        let file = bench.folder.join("mqtt").join(FILE);
        let kept = || std::fs::read_to_string(&file).unwrap();
        // (one that is just being written is not whole yet)
        broker.wait("the file", |_| {
            let kept = kept();
            kept.contains("game-fps") && !kept.contains("gpu-temp")
        });
        assert!(!kept().contains("s3cret"));
        bench.service.stop();
        broker.wait("a goodbye", |b| b.messages(STATUS).len() == 4);

        // another beginning of the topics, and Home Assistant no longer told: nothing is left
        let away = [
            ("discovery", Value::Bool(false)),
            ("prefix", text("/pcs/ada+#/")),
        ];
        bench.again(broker.port, &away);
        bench.read(readings());
        bench.service.start().unwrap();
        broker.wait("online there", |b| {
            let held = b.held();
            held.keys().eq(["pcs/ada/state", "pcs/ada/status"])
        });
        // (another broker's topics are none of this one's)
        broker.wait("the file", |_| kept().contains("pcs/ada/state"));
        let core = Core::new(
            Settings::of(&given(&[]), "x"),
            "elsewhere:1883",
            Some(&kept()),
        );
        assert!(core.stale.is_empty() && core.sent.is_empty());
    }

    #[test]
    fn offline_is_said_as_the_computer_sleeps_and_while_no_readings_come() {
        let broker = Broker::new(0);
        let mut bench = Bench::new("sleep", broker.port, &[]);
        bench.service.settings.repeat = Duration::from_millis(100);
        bench.read(readings());
        bench.service.start().unwrap();
        let status = |b: &Broker| -> Vec<String> {
            let said = b.messages(STATUS).into_iter();
            said.map(|(_, word)| word).collect()
        };
        // (the same snapshot for longer than expire_after: the panel is paused)
        broker.wait("offline", |b| status(b).len() >= 2);
        assert_eq!(status(&broker)[..2], ["online", "offline"]);
        let states = broker.messages(STATE).len();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(broker.messages(STATE).len(), states);
        bench.read(readings());
        let online = |b: &Broker| status(b).iter().filter(|word| *word == "online").count();
        broker.wait("online again", |b| online(b) == 2);
        bench.service.sleep();
        broker.wait("a goodbye", |b| b.heard().contains(&Heard::Goodbye));
        assert_eq!(status(&broker).last().unwrap(), "offline");
        let heard = broker.heard().len();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(broker.heard().len(), heard); // (nothing while it sleeps)
        bench.read(readings());
        bench.service.wake();
        broker.wait("back", |b| online(b) == 3);
        bench.service.sleep();
        bench.service.stop(); // (and a stop in its sleep ends it)
        assert!(bench.service.shared.with(|held| held.ended));
    }

    #[test]
    fn a_name_that_is_refused_is_the_cards_to_say() {
        let broker = Broker::new(5);
        let mut bench = Bench::new("refused", broker.port, &[("password", text("s3cret"))]);
        bench.service.start().unwrap();
        broker.wait("a refusal", |_| bench.state() == "refused");
        broker.wait("a second try", |b| b.heard().len() >= 2);
        bench.service.stop();
        let notes = bench.hub.notes();
        assert_eq!(
            notes,
            [format!(
                "MQTT: the readings to 127.0.0.1:{}: the broker refused the connection (5)",
                broker.port
            )]
        );
    }

    #[test]
    fn without_a_broker_nothing_runs_and_nothing_is_asked_for() {
        let hub = PluginHost::new(Box::new(|| 0.0));
        let host = ServiceHost::new(&hub, "mqtt");
        let mut service = make(host, &given(&[]), "Desk PC").unwrap();
        service.start().unwrap();
        let summary = service.summary().unwrap().as_dict().unwrap().clone();
        assert_eq!(summary["state"], text("no-broker"));
        assert!(hub.wanted().is_empty());
        assert_eq!(Arc::strong_count(&service.shared), 1); // (no thread has it)
        service.stop();
        let wrong = given(&[("host", text("broker")), ("port", Value::int(70000))]);
        assert!(make(ServiceHost::new(&hub, "mqtt"), &wrong, "").is_err());
        // (the options as they are when the service is switched on are its own defaults)
        let made = Settings::of(&given(&[]), "Desk PC");
        assert_eq!(made.readings, CHOSEN);
        assert_eq!(made.every, Duration::from_secs(10));
        assert_eq!(made.expires(), Duration::from_secs(130));
    }

    #[test]
    fn only_what_a_person_added_is_asked_for_of_the_sources() {
        let of = |more: &[&str]| {
            let mut list: Vec<String> = CHOSEN.map(String::from).to_vec();
            list.extend(more.iter().map(|text| text.to_string()));
            wants(&list)
        };
        assert_eq!(of(&[]), ASKED);
        // (the game's frame rate is in the list by itself, and PresentMon not started for it)
        let sources = |keys: &[String], prefix: &str| {
            let keys = keys.iter().cloned().collect();
            lp_sensors::service::wanted(&keys, prefix)
        };
        for heavy in [
            "game.", "proc.", "net.ping", "cpu.load", "gpu.load", "audio.", "media.",
        ] {
            assert!(!sources(&of(&[]), heavy), "{heavy}");
            assert!(
                !sources(&of(&["*", "*.load", "mqtt.*", "ha.x"]), heavy),
                "{heavy}"
            );
        }
        assert!(sources(&of(&["game.*"]), "game."));
        assert_eq!(of(&["ups.*", "mqtt.*"]), ["cpu.temp", "gpu.temp", "ups.*"]);
        assert_eq!(wants(&["fan.*".to_string()]), ["cpu.temp"]);
        assert_eq!(wants(&["net.down".to_string()]), Vec::<String>::new());
    }

    #[test]
    fn a_pattern_takes_numbers_and_a_whole_key_a_text_and_nothing_comes_back_round() {
        let mut all = core(&[("readings", list(&["*", "mqtt.home.kitchen"]))], None);
        let found = all.round(&readings(), true);
        let state = json(&found.last().unwrap().payload);
        assert!(state.contains_key("media.position") && state.contains_key("cpu.core.1.load"));
        for key in [
            "media.title",
            "cpu.name",
            "net.ip",
            "mqtt.home.kitchen",
            "ha.sensor.door",
        ] {
            assert!(!state.contains_key(key), "{key}");
        }
        // (a reading whose own name may tell more than its number goes by its key)
        let config = |key: &str, found: &[Message]| {
            let topic = config_of(key);
            json(&found.iter().find(|m| m.topic == topic).unwrap().payload)
        };
        let weather = config("weather-temperature", &found);
        assert_eq!(weather["name"], text("weather.temperature"));
        assert_eq!(config("disk-1-used", &found)["name"], text("Drive 1 used"));

        let mut named = core(&[("readings", list(&["game.name", "media.title"]))], None);
        let found = named.round(&readings(), true);
        assert_eq!(
            found.last().unwrap().payload,
            "{\"game.name\":\"Half-Life\",\"media.title\":\"A song\"}"
        );
        let game = config("game-name", &found);
        for class in ["unit_of_measurement", "device_class", "state_class"] {
            assert!(!game.contains_key(class), "{class}");
        }
        let long = reading(text(&"é".repeat(300)), "", "Game");
        let one = IndexMap::from([("game.name".to_string(), long)]);
        let found = named.round(&one, true);
        let state = json(&found.last().unwrap().payload);
        assert_eq!(state["game.name"].str().chars().count(), LONGEST_TEXT);
    }

    #[test]
    fn so_many_readings_and_no_more() {
        let mut core = core(&[("readings", list(&["x.*"]))], None);
        let many: IndexMap<String, Reading> = (0..MOST + 50)
            .map(|n| (format!("x.{n}"), float(1.0, "", "")))
            .chain([(format!("x.{}", "y".repeat(LONGEST_KEY)), float(1.0, "", ""))])
            .collect();
        let found = core.round(&many, true);
        assert_eq!(found.len(), MOST + 1);
        assert_eq!(core.full, (true, true));
        core.full.1 = false;
        assert!(core.round(&many, false).is_empty());
        assert_eq!(core.full, (true, false)); // (said once)
    }

    #[test]
    fn numbers_are_rounded_as_they_are_shown() {
        let rows = [
            (61.4, "°C", "61"),
            (9.46, "°C", "9.5"),
            (0.0, "%", "0"),
            (99.96, "%", "100"),
            (143.6, "fps", "144"),
            (6.944, "ms", "6.9"),
            (519_432.0, "B/s", "519000"),
            (2_412_345.0, "B/s", "2400000"),
            (412.4, "B/s", "412"),
            (3_456_789_012.0, "B", "3500000000"),
            (43.16, "GiB", "43.2"),
            (12.0531, "V", "12.05"),
            (1.2345, "kWh", "1.23"),
            (0.347, "€", "0.35"),
            (0.5, "", "0.5"),
            (-3.24, "°C", "-3.2"),
        ];
        for (value, unit, shown) in rows {
            assert_eq!(compact(&rounded(value, unit)), shown, "{value} {unit}");
        }
        assert_eq!(rounded(f64::INFINITY, "W"), Value::None);
    }

    /// The units Home Assistant's documentation lists for each device class used here
    /// (home-assistant.io/integrations/sensor).
    #[test]
    fn a_class_goes_with_a_unit_home_assistant_takes_for_it() {
        let listed = |class: &str| -> &[&str] {
            match class {
                "battery" => &["%"],
                "current" => &["A", "mA"],
                "data_rate" => &["bit/s", "kbit/s", "Mbit/s", "B/s", "kB/s", "MB/s"],
                "data_size" => &["B", "kB", "MB", "GB", "KiB", "MiB", "GiB"],
                "duration" => &["d", "h", "min", "s", "ms"],
                "energy" => &["Wh", "kWh"],
                "frequency" => &["Hz", "kHz", "MHz", "GHz"],
                "power" => &["W", "kW"],
                "temperature" => &["°C", "°F", "K"],
                "voltage" => &["V", "mV"],
                other => panic!("{other}"),
            }
        };
        let units = [
            "°C", "°F", "W", "kWh", "MHz", "V", "A", "B/s", "Mbit/s", "B", "MB", "GB", "MiB",
            "GiB", "ms", "s", "min", "h", "d", "%", "RPM", "fps", "MT/s", "€", "", "km/h",
        ];
        for key in ["battery.load", "net.today.up", "cpu.load"] {
            for unit in units {
                let (told, class, state) = classes_of(key, unit);
                assert!(
                    class.is_empty() || listed(class).contains(&told),
                    "{key} {unit}"
                );
                // (what only counts up is no measurement for Home Assistant)
                let counts = class == "energy" || (key == "net.today.up" && unit == "B");
                assert_eq!(state == "total_increasing", counts, "{key} {unit}");
            }
        }
        assert_eq!(classes_of("cpu.load", "%").1, "");
        assert_eq!(classes_of("battery.load", "%").1, "battery");
    }

    #[test]
    fn names_of_topics_and_ids_stay_the_same_and_are_ones_mqtt_takes() {
        assert_eq!(plain_name("Ada's PC (new)"), "Ada-s-PC-new");
        assert_eq!(plain_name("日本"), "");
        assert_eq!(object_id("gpu.mem.load"), "gpu-mem-load");
        // (keys that differ only in what an id cannot have stay apart)
        let odd = ["json.Küche", "json.Kuche", "a/b", "a-b", "a.b", "A.b"].map(object_id);
        let apart: HashSet<&String> = odd.iter().collect();
        assert_eq!(apart.len(), odd.len(), "{odd:?}");
        let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        assert!(odd.iter().all(|id| id.chars().all(fits)), "{odd:?}");
        assert_eq!(object_id("json.Küche"), "json-K-che-e798c616");
        assert_eq!(field_of("lhm:/cpu/0/load/1"), "lhm:/cpu/0/load/1");
        assert_eq!(field_of("json.it's"), object_id("json.it's"));
        let of = |computer: &str| Settings::of(&given(&[]), computer);
        assert_eq!(of("Desk PC").prefix, "libre-panel/Desk-PC");
        assert_eq!(of("").prefix, "libre-panel/pc");
        assert_eq!(of("日本").device, "日本");
        assert!(!computer_name().contains('\0'));
        let pace = |every: f64| {
            let given = given(&[("every_s", Value::Float(every))]);
            Settings::of(&given, "x").every.as_secs_f64()
        };
        assert_eq!([0.1, 7.5, 1e9].map(pace), [2.0, 7.5, 3600.0]);
    }

    /// What the service costs: a round with nothing new, a round whose state is sent, and
    /// Home Assistant told of everything. `cargo test --release -p lp-services mqtt -- --ignored
    /// --nocapture`
    #[test]
    #[ignore]
    fn cost() {
        let mut many = readings();
        for n in 0..32 {
            many.insert(format!("cpu.core.{n}.load"), float(3.0, "%", "Core"));
            many.insert(format!("temp.lpc.t{n}"), float(40.0, "°C", "Board"));
        }
        for n in 0..300 {
            many.insert(format!("lhm:/board/{n}"), float(1.0, "V", "Rail"));
        }
        let mut core = core(&[], None);
        let told: usize = core
            .round(&many, true)
            .iter()
            .map(|m| m.payload.len())
            .sum();
        let time = |rounds: u32, work: &mut dyn FnMut(u32)| {
            let began = Instant::now();
            (0..rounds).for_each(work);
            began.elapsed() / rounds
        };
        let same = time(20_000, &mut |_| {
            assert!(core.round(&many, false).is_empty())
        });
        let mut size = 0;
        let news = time(20_000, &mut |n| {
            many["cpu.temp"].value = Value::Float(40.0 + f64::from(n % 2));
            let messages = core.round(&many, false);
            size = messages[0].packet().len();
        });
        let all = time(200, &mut |_| {
            assert_eq!(core.all_told().len(), core.sent.len())
        });
        let hub = PluginHost::new(Box::new(|| 0.0));
        hub.set_latest(Arc::new(Snapshot {
            readings: many.clone(),
            ..Snapshot::default()
        }));
        let host = ServiceHost::new(&hub, "mqtt");
        let taking = time(1_000_000, &mut |_| assert!(host.snapshot().is_some()));
        println!(
            "{} readings, {} sent: taking the snapshot {taking:?}, a round with nothing new \
             {same:?}, a round with a state of {size} bytes {news:?}, all sensors told \
             ({told} bytes with the state) {all:?}",
            many.len(),
            core.sent.len()
        );
    }
}
