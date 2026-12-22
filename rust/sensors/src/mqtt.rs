//! MQTT: values your devices publish, as readings (sensors/mqtt.py).
//!
//! A message on `home/kitchen/temperature` becomes `mqtt.home.kitchen.temperature`. A JSON
//! object is taken apart: `{"temperature": 21.5, "humidity": 40}` on `zigbee2mqtt/sensor`
//! gives `mqtt.zigbee2mqtt.sensor.temperature` and `...humidity`; an object or a list in it
//! too, each to its own reading: `{"memory": {"percent": 83}}` gives `...memory.percent`,
//! `{"volumes": [{"used": 40}]}` `...volumes.0.used` (sensors/mqtt.py took one level). An
//! empty message takes a topic's readings away, as an empty retained one clears the topic on
//! the broker: for what comes and goes, a virtual machine that stops (issue #54). A broker's
//! `prefix` comes after `mqtt.`: with `nas`, `mqtt.nas.home.kitchen.temperature`, so that two
//! brokers that publish the same topic stay apart.
//!
//! The broker is spoken to here as the Python app's client (paho) speaks to it: MQTT 3.1.1,
//! a clean session, the topics subscribed at quality 0, a ping every minute, and after a
//! lost connection another try after 1, 2, 4 ... 60 seconds.
//!
//! The connection itself ([`Link`]) and the tries ([`keep`]) also serve the way out: the
//! service that sends this computer's readings to a broker (lp-services' mqtt).

use std::io::{Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use lp_net::stream::Stream;
use lp_py::Value;
use lp_render::Reading;

use crate::homeassistant::as_float;
use crate::lhm::Readings;

pub const MAX_KEYS: usize = 2000;
/// how deep a JSON message is taken apart, and how many of a list's items
const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 64;
const KEEPALIVE_S: u16 = 60;
/// the largest packet read (a message's topic and payload)
const MAX_PACKET: usize = 1 << 20;

/// topic_matches: MQTT's wildcards, `+` one level, `#` the rest.
pub fn topic_matches(pattern: &str, topic: &str) -> bool {
    let want: Vec<&str> = pattern.split('/').collect();
    let have: Vec<&str> = topic.split('/').collect();
    for (i, part) in want.iter().enumerate() {
        if *part == "#" {
            return true;
        }
        if i >= have.len() || (*part != "+" && *part != have[i]) {
            return false;
        }
    }
    want.len() == have.len()
}

fn key_of(prefix: &str, topic: &str) -> String {
    let parts: Vec<String> = topic
        .split('/')
        .map(|part| part.replace(['.', ' '], "_"))
        .collect();
    if prefix.is_empty() {
        format!("mqtt.{}", parts.join("."))
    } else {
        format!("mqtt.{prefix}.{}", parts.join("."))
    }
}

/// _scalar: a value a reading can hold: a number, a text (a number where it reads as one),
/// true and false as 1 and 0.
fn scalar(value: &Value) -> Option<Value> {
    match value {
        Value::Bool(on) => Some(Value::Float(f64::from(u8::from(*on)))),
        Value::Int(_) | Value::Float(_) => as_float(value).map(Value::Float),
        Value::Str(text) => {
            let text = lp_py::strip(text);
            Some(match lp_py::float_of_str(text) {
                Some(number) => Value::Float(number),
                None => Value::Str(text.chars().take(200).collect()),
            })
        }
        _ => None,
    }
}

/// readings_from_message: what a message on `topic` gives. A JSON object or list is taken
/// apart, what is in it too (`MAX_DEPTH` levels, `MAX_ITEMS` of a list), a reading for each
/// number or text: its key and its name follow the path to it. Its unit is that of the first
/// pattern of `units` that matches the topic or the path as a topic of its own
/// (`macos/+/memory/memory/percent`).
pub fn readings_from_message(
    topic: &str,
    payload: &[u8],
    units: &IndexMap<String, String>,
) -> Readings {
    readings_of(topic, payload, units, "")
}

/// readings_from_message for a broker with a `prefix` ("" for none): it is put into each name
/// here, as the message is taken apart in the broker's own thread, so once per message; a
/// read, every round, copies the names as they are.
fn readings_of(
    topic: &str,
    payload: &[u8],
    units: &IndexMap<String, String>,
    prefix: &str,
) -> Readings {
    let text = String::from_utf8_lossy(payload);
    let text = lp_py::strip(&text);
    let data = lp_py::json::loads(text).unwrap_or_else(|_| Value::Str(text.to_string()));
    let mut out = Readings::new();
    match &data {
        Value::Dict(_) | Value::List(_) => {
            let mut at = Path {
                topic,
                units,
                key: key_of(prefix, topic),
                names: Vec::new(),
            };
            take_apart(&data, &mut at, &mut out);
        }
        other => {
            if let Some(value) = scalar(other) {
                let unit = unit_of(units, topic, None);
                let key = key_of(prefix, topic);
                out.insert(key, reading(value, unit, topic.to_string()));
            }
        }
    }
    out
}

/// Where in a message a value is: its topic, the key so far, the names on the way.
struct Path<'a> {
    topic: &'a str,
    units: &'a IndexMap<String, String>,
    key: String,
    names: Vec<String>,
}

fn take_apart(data: &Value, at: &mut Path, out: &mut Readings) {
    let parts: Vec<(String, &Value)> = match data {
        Value::Dict(table) => table.iter().map(|(name, v)| (name.clone(), v)).collect(),
        Value::List(items) => items
            .iter()
            .take(MAX_ITEMS)
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        _ => return,
    };
    for (name, value) in parts {
        let length = at.key.len();
        at.key.push('.');
        at.key.push_str(&name.replace(' ', "_"));
        at.names.push(name);
        match value {
            Value::Dict(_) | Value::List(_) => {
                if at.names.len() < MAX_DEPTH {
                    take_apart(value, at, out);
                }
            }
            _ => {
                if let Some(value) = scalar(value) {
                    let unit = unit_of(at.units, at.topic, Some(&at.names));
                    let label = format!("{} {}", at.topic, at.names.join("."));
                    out.insert(at.key.clone(), reading(value, unit, label));
                }
            }
        }
        at.names.pop();
        at.key.truncate(length);
    }
}

/// The unit of the first pattern that matches the topic, or the path in the message after it.
fn unit_of<'a>(
    units: &'a IndexMap<String, String>,
    topic: &str,
    names: Option<&[String]>,
) -> &'a str {
    if units.is_empty() {
        return "";
    }
    let path = names.map(|names| format!("{topic}/{}", names.join("/")));
    units
        .iter()
        .find(|(pattern, _)| {
            topic_matches(pattern, topic)
                || path
                    .as_deref()
                    .is_some_and(|path| topic_matches(pattern, path))
        })
        .map_or("", |(_, unit)| unit.as_str())
}

fn reading(value: Value, unit: &str, label: String) -> Reading {
    Reading {
        unit: unit.into(),
        label,
        ..Reading::of(value)
    }
}

/// A text as MQTT sends one: its length in two bytes, then its bytes.
fn text_field(out: &mut Vec<u8>, text: &[u8]) {
    let length = text.len().min(usize::from(u16::MAX));
    out.extend((length as u16).to_be_bytes());
    out.extend(&text[..length]);
}

/// A packet: its first byte, the length of the rest as MQTT writes lengths, the rest.
fn packet(first: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![first];
    let mut length = body.len();
    loop {
        let mut byte = (length % 128) as u8;
        length /= 128;
        if length > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if length == 0 {
            break;
        }
    }
    out.extend(body);
    out
}

/// CONNECT: MQTT 3.1.1, a clean session, a ping expected every `KEEPALIVE_S` seconds.
pub fn connect_packet(client: &str, username: &str, password: &str) -> Vec<u8> {
    connect_with_will(client, username, password, None)
}

/// What the broker says for this computer where the connection ends without a goodbye: a
/// topic and its message, kept for who comes later (retained).
pub type Will<'a> = (&'a str, &'a str);

/// CONNECT with a last will (none: as `connect_packet`).
pub fn connect_with_will(
    client: &str,
    username: &str,
    password: &str,
    will: Option<Will>,
) -> Vec<u8> {
    let mut body = Vec::new();
    text_field(&mut body, b"MQTT");
    body.push(4); // the protocol's level: 3.1.1
    let mut flags = 0x02; // a clean session
    if will.is_some() {
        flags |= 0x04 | 0x20; // a will, at quality 0, retained
    }
    if !username.is_empty() {
        flags |= 0x80 | 0x40; // (paho sends the password with the name, empty or not)
    }
    body.push(flags);
    body.extend(KEEPALIVE_S.to_be_bytes());
    text_field(&mut body, client.as_bytes());
    if let Some((topic, message)) = will {
        text_field(&mut body, topic.as_bytes());
        text_field(&mut body, message.as_bytes());
    }
    if !username.is_empty() {
        text_field(&mut body, username.as_bytes());
        text_field(&mut body, password.as_bytes());
    }
    packet(0x10, &body)
}

/// SUBSCRIBE to one topic at quality 0, as the packet numbered `id`.
pub fn subscribe_packet(id: u16, topic: &str) -> Vec<u8> {
    let mut body = Vec::from(id.to_be_bytes());
    text_field(&mut body, topic.as_bytes());
    body.push(0);
    packet(0x82, &body)
}

/// PUBLISH at quality 0, retained where `retain` says so (an empty retained message clears
/// the topic on the broker).
pub fn publish_packet(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(2 + topic.len() + payload.len());
    text_field(&mut body, topic.as_bytes());
    body.extend(payload);
    packet(0x30 | u8::from(retain), &body)
}

/// What the broker sent.
#[derive(Clone, Debug, PartialEq)]
pub enum Incoming {
    /// CONNACK with its return code (0: accepted)
    Connected(u8),
    /// PUBLISH: the topic and the payload
    Message(String, Vec<u8>),
    /// SUBACK, PINGRESP and what else needs no answer
    Other,
}

/// The first whole packet of `data` and how many bytes it takes; none while it is not all
/// there; an error for one that is no MQTT.
pub fn parse_packet(data: &[u8]) -> Result<Option<(Incoming, usize)>, String> {
    let Some(&first) = data.first() else {
        return Ok(None);
    };
    let mut length = 0usize;
    let mut at = 1;
    loop {
        let Some(&byte) = data.get(at) else {
            return Ok(None);
        };
        length |= usize::from(byte & 0x7f) << (7 * (at - 1));
        at += 1;
        if byte & 0x80 == 0 {
            break;
        }
        if at > 4 {
            return Err("a packet's length of more than four bytes".into());
        }
    }
    if length > MAX_PACKET {
        return Err(format!("a packet of {length} bytes"));
    }
    let Some(body) = data.get(at..at + length) else {
        return Ok(None);
    };
    let incoming = match first >> 4 {
        2 => Incoming::Connected(*body.get(1).ok_or("a short CONNACK")?),
        3 => {
            let size = body.get(..2).ok_or("a short PUBLISH")?;
            let size = usize::from(u16::from_be_bytes([size[0], size[1]]));
            let topic = body.get(2..2 + size).ok_or("a short PUBLISH")?;
            // (a message of quality 1 or 2 carries its number after the topic)
            let skip = if first & 0x06 != 0 { 2 } else { 0 };
            let payload = body.get(2 + size + skip..).ok_or("a short PUBLISH")?;
            Incoming::Message(
                String::from_utf8_lossy(topic).into_owned(),
                payload.to_vec(),
            )
        }
        _ => Incoming::Other,
    };
    Ok(Some((incoming, at + length)))
}

/// `[sensors.mqtt]`, or one of its `[[sensors.mqtt.brokers]]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub host: String,
    pub port: u16,
    /// if the broker wants one
    pub username: String,
    pub password: String,
    pub tls: bool,
    pub topics: Vec<String>,
    /// by topic pattern
    pub units: IndexMap<String, String>,
    /// after `mqtt.` in its readings' names ("" for none)
    pub prefix: String,
    /// how its notes name it among other brokers (where it is, and its prefix); "" for
    /// `[sensors.mqtt]` alone, whose notes stay as they always were
    pub name: String,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            host: "localhost".into(),
            port: 1883,
            username: String::new(),
            password: String::new(),
            tls: false,
            topics: Vec::new(),
            units: IndexMap::new(),
            prefix: String::new(),
            name: String::new(),
        }
    }
}

/// A connection to a broker, both ways: what is read (`MqttSource`) and what is sent
/// (lp-services' mqtt) talk through one.
pub struct Link {
    stream: Stream,
    /// what came and is no whole packet yet
    data: Vec<u8>,
    /// when it was last pinged, and when it last said anything
    pinged: Instant,
    heard: Instant,
}

/// how long a ping may wait, and a broker be silent
const KEEPALIVE: Duration = Duration::from_secs(KEEPALIVE_S as u64);
/// how long the broker may take to end the connection after a goodbye
const GOODBYE: Duration = Duration::from_millis(500);

impl Link {
    /// Opens the connection and says CONNECT; the answer comes as the first of `receive`.
    pub fn open(options: &Options, client: &str, will: Option<Will>) -> Result<Link, String> {
        let stream = Stream::connect(&options.host, options.port, options.tls, 10.0)
            .map_err(|why| why.to_string())?;
        let now = Instant::now();
        let mut link = Link {
            stream,
            data: Vec::new(),
            pinged: now,
            heard: now,
        };
        let (username, password) = (&options.username, &options.password);
        link.send(&connect_with_will(client, username, password, will))?;
        (link.stream.set_read_timeout(0.5)).map_err(|why| why.to_string())?;
        Ok(link)
    }

    pub fn send(&mut self, packet: &[u8]) -> Result<(), String> {
        self.stream.write_all(packet).map_err(|why| why.to_string())
    }

    /// When the next ping is due.
    pub fn next_ping(&self) -> Instant {
        self.pinged + KEEPALIVE
    }

    /// PINGREQ once a minute; an error for a broker that says nothing any more.
    pub fn keep_alive(&mut self) -> Result<(), String> {
        if self.pinged.elapsed() >= KEEPALIVE {
            self.ping()?;
        }
        if self.heard.elapsed() > KEEPALIVE + KEEPALIVE / 2 {
            return Err("the broker is silent".into());
        }
        Ok(())
    }

    /// PINGREQ: the broker answers it after what was sent before it.
    pub fn ping(&mut self) -> Result<(), String> {
        self.pinged = Instant::now();
        self.send(&[0xc0, 0])
    }

    /// The packets that came: waits half a second at most for the next bytes.
    pub fn receive(&mut self) -> Result<Vec<Incoming>, String> {
        self.read()?;
        self.whole_packets()
    }

    /// The packets that came, without waiting for more.
    pub fn arrived(&mut self) -> Result<Vec<Incoming>, String> {
        let failed = |why: std::io::Error| why.to_string();
        self.stream.set_nonblocking(true).map_err(failed)?;
        let mut read = Ok(true);
        while read == Ok(true) {
            read = self.read();
        }
        self.stream.set_nonblocking(false).map_err(failed)?;
        read?;
        self.whole_packets()
    }

    /// One read; whether anything came.
    fn read(&mut self) -> Result<bool, String> {
        let mut buffer = [0u8; 4096];
        match self.stream.read(&mut buffer) {
            Ok(0) => Err("the broker closed the connection".into()),
            Ok(count) => {
                self.data.extend(&buffer[..count]);
                self.heard = Instant::now();
                Ok(true)
            }
            Err(why)
                if matches!(
                    why.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(why) => Err(why.to_string()),
        }
    }

    fn whole_packets(&mut self) -> Result<Vec<Incoming>, String> {
        let mut found = Vec::new();
        while let Some((incoming, used)) = parse_packet(&self.data)? {
            self.data.drain(..used);
            found.push(incoming);
        }
        Ok(found)
    }

    /// DISCONNECT: a goodbye, after which the broker does not say the will. The broker ends the
    /// connection then, which is waited for, so that the goodbye is heard.
    pub fn close(&mut self) {
        let _ = self.send(&[0xe0, 0]);
        self.stream.finish(GOODBYE);
    }
}

/// Why a broker did not take the connection, by CONNACK's code.
pub fn refusal(code: u8) -> String {
    format!("the broker refused the connection ({code})")
}

/// Who holds a connection through its failures.
pub trait Keeper {
    /// A line for the log.
    fn note(&self, text: String);
    /// Waits so long, or until something else is to be done; whether the connection is to
    /// end for good.
    fn wait(&self, pause: Duration) -> bool;
}

#[derive(Default)]
struct State {
    stop: bool,
    /// the broker took the topics, or the first try failed
    settled: bool,
    latest: Readings,
    /// the topic each of them came with
    topic_of: std::collections::HashMap<String, String>,
    notes: Vec<String>,
}

/// What a message brought: its topic and its readings, none where it was empty.
type Message = (String, Option<Readings>);

impl State {
    /// take_in: the messages that came, in turn; a topic's empty one takes away what it gave.
    /// No new key past `MAX_KEYS` (a message of keys there are still counts).
    fn take_in(&mut self, messages: Vec<Message>) {
        for (topic, found) in messages {
            let Some(found) = found else {
                let topic_of = &mut self.topic_of;
                self.latest
                    .retain(|key, _| topic_of.get(key).is_none_or(|of| *of != topic));
                topic_of.retain(|_, of| *of != topic);
                continue;
            };
            let known = found.keys().all(|key| self.latest.contains_key(key));
            if self.latest.len() < MAX_KEYS || known {
                for key in found.keys() {
                    if self.topic_of.get(key) != Some(&topic) {
                        self.topic_of.insert(key.clone(), topic.clone());
                    }
                }
                self.latest.extend(found);
            }
        }
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.state.lock().map(|state| state.stop).unwrap_or(true)
    }

    fn settle(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.settled = true;
        }
        self.changed.notify_all();
    }
}

impl Keeper for Shared {
    fn note(&self, text: String) {
        if let Ok(mut state) = self.state.lock() {
            state.notes.push(text);
        }
    }

    fn wait(&self, pause: Duration) -> bool {
        self.settle();
        let Ok(state) = self.state.lock() else {
            return true;
        };
        self.changed
            .wait_timeout_while(state, pause, |state| !state.stop)
            .map(|(state, _)| state.stop)
            .unwrap_or(true)
    }
}

/// One connection to the broker, to its end: why it ended (none: asked to stop).
fn session(shared: &Shared, options: &Options, client: &str) -> Result<(), String> {
    let mut link = Link::open(options, client, None)?;
    let mut pending: Vec<Message> = Vec::new();
    loop {
        if shared.stopped() {
            link.close();
            return Ok(());
        }
        link.keep_alive()?;
        let mut subscribed = false;
        for incoming in link.receive()? {
            match incoming {
                Incoming::Connected(0) => {
                    for (n, topic) in options.topics.iter().enumerate() {
                        let id = (n % 65535) as u16 + 1;
                        link.send(&subscribe_packet(id, topic))?;
                    }
                    subscribed = true;
                }
                Incoming::Connected(code) => return Err(refusal(code)),
                Incoming::Message(topic, payload) => {
                    let found = if lp_py::strip(&String::from_utf8_lossy(&payload)).is_empty() {
                        None
                    } else {
                        Some(readings_of(
                            &topic,
                            &payload,
                            &options.units,
                            &options.prefix,
                        ))
                    };
                    pending.push((topic, found));
                }
                Incoming::Other => {}
            }
        }
        if !pending.is_empty() {
            if let Ok(mut state) = shared.state.lock() {
                state.take_in(std::mem::take(&mut pending));
            }
        }
        if subscribed {
            shared.settle();
        }
    }
}

/// What a broker's failure adds where its port and `tls` do not go together as brokers mostly
/// have them: 1883 without TLS, 8883 with it (issue #54: `tls = true` on 1883, and the broker
/// never answered).
fn port_hint(port: u16, tls: bool) -> &'static str {
    match (port, tls) {
        (1883, true) => {
            " (1883 is MQTT's port without TLS: leave tls out, or give the broker's \
                         TLS port, mostly 8883)"
        }
        (8883, false) => " (8883 is MQTT's port with TLS: tls = true?)",
        _ => "",
    }
}

/// A connection to the broker of `options` for as long as `keeper` wants one: `session` is one
/// of them to its end (Ok: asked to end), given the name this computer goes by there. After a
/// failure another try, 1, 2, 4 ... 60 seconds later; why it failed goes to the log once, until
/// a connection held for a while.
pub fn keep(
    options: &Options,
    keeper: &dyn Keeper,
    session: &mut dyn FnMut(&str) -> Result<(), String>,
) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    let client = format!("libre-panel-{:08x}", nanos ^ std::process::id());
    let mut delay = 1u64;
    // said once, until the broker answers again
    let mut failed = false;
    loop {
        let began = Instant::now();
        match session(&client) {
            Ok(()) => return,
            Err(why) => {
                if !failed {
                    let place = match options.name.as_str() {
                        "" => format!("{}:{}", options.host, options.port),
                        name => name.to_string(),
                    };
                    let hint = port_hint(options.port, options.tls);
                    keeper.note(format!("MQTT: {place}: {why}{hint}"));
                    failed = true;
                }
            }
        }
        if began.elapsed() > Duration::from_secs(120) {
            // (it held for a while: start anew, and say it again if it fails)
            delay = 1;
            failed = false;
        }
        if keeper.wait(Duration::from_secs(delay)) {
            return;
        }
        delay = (delay * 2).min(60);
    }
}

/// `mqtt.*` from a broker's messages (MqttProvider).
pub struct MqttSource {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl MqttSource {
    pub fn new(options: Options) -> MqttSource {
        let mut state = State::default();
        let idle = options.topics.is_empty();
        if idle {
            state.notes.push(match options.name.as_str() {
                "" => "MQTT: no topics in [sensors.mqtt]".into(),
                name => format!("MQTT: {name}: no topics"),
            });
            state.settled = true;
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        let mut thread = None;
        if !idle {
            let theirs = Arc::clone(&shared);
            thread = std::thread::Builder::new()
                .name("sensors-mqtt".into())
                .spawn(move || {
                    keep(&options, &*theirs, &mut |client| {
                        session(&theirs, &options, client)
                    });
                })
                .ok();
        }
        MqttSource { shared, thread }
    }

    pub fn read(&mut self) -> Readings {
        self.shared
            .state
            .lock()
            .map(|state| state.latest.clone())
            .unwrap_or_default()
    }

    /// What it said since it was last asked.
    pub fn notes(&self) -> Vec<String> {
        self.shared
            .state
            .lock()
            .map(|mut state| std::mem::take(&mut state.notes))
            .unwrap_or_default()
    }

    /// Waits until the broker took the topics (or the first try failed), `seconds` at most.
    pub fn wait_ready(&self, seconds: f64) {
        let until = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        let Ok(mut state) = self.shared.state.lock() else {
            return;
        };
        while !state.settled {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = match self.shared.changed.wait_timeout(state, left) {
                Ok((state, _)) => state,
                Err(_) => return,
            };
        }
    }

    pub fn close(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.stop = true;
        }
        self.shared.changed.notify_all();
        drop(self.thread.take());
    }
}

impl Drop for MqttSource {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(
        topic: &str,
        payload: &str,
        units: &[(&str, &str)],
    ) -> Vec<(String, Value, String, String)> {
        let units = units
            .iter()
            .map(|(p, u)| (p.to_string(), u.to_string()))
            .collect();
        readings_from_message(topic, payload.as_bytes(), &units)
            .into_iter()
            .map(|(key, r)| (key, r.value, r.unit, r.label))
            .collect()
    }

    fn row(key: &str, value: Value, unit: &str, label: &str) -> (String, Value, String, String) {
        (key.into(), value, unit.into(), label.into())
    }

    #[test]
    fn an_object_in_a_message_gives_a_reading_for_each_of_its_fields() {
        let payload = r#"{"schema_version": 1, "hostname": "mac.local",
            "memory": {"percent": 83.0, "used_bytes": 4107206656}}"#;
        let topic = "macos/mac-studio/memory";
        let units = [("macos/+/memory/memory/percent", "%")];
        assert_eq!(
            read(topic, payload, &units),
            vec![
                row(
                    "mqtt.macos.mac-studio.memory.schema_version",
                    Value::Float(1.0),
                    "",
                    "macos/mac-studio/memory schema_version"
                ),
                row(
                    "mqtt.macos.mac-studio.memory.hostname",
                    Value::Str("mac.local".into()),
                    "",
                    "macos/mac-studio/memory hostname"
                ),
                row(
                    "mqtt.macos.mac-studio.memory.memory.percent",
                    Value::Float(83.0),
                    "%",
                    "macos/mac-studio/memory memory.percent"
                ),
                row(
                    "mqtt.macos.mac-studio.memory.memory.used_bytes",
                    Value::Float(4107206656.0),
                    "",
                    "macos/mac-studio/memory memory.used_bytes"
                ),
            ]
        );
    }

    #[test]
    fn a_list_gives_its_items_by_their_place() {
        let payload =
            r#"{"volumes": [{"name": "volume 1", "used": 40}, 7], "empty": [], "none": {}}"#;
        assert_eq!(
            read("nas/storage", payload, &[]),
            vec![
                row(
                    "mqtt.nas.storage.volumes.0.name",
                    Value::Str("volume 1".into()),
                    "",
                    "nas/storage volumes.0.name"
                ),
                row(
                    "mqtt.nas.storage.volumes.0.used",
                    Value::Float(40.0),
                    "",
                    "nas/storage volumes.0.used"
                ),
                row(
                    "mqtt.nas.storage.volumes.1",
                    Value::Float(7.0),
                    "",
                    "nas/storage volumes.1"
                ),
            ]
        );
        let keys: Vec<String> = read("a", "[1, [2], 3]", &[])
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(keys, ["mqtt.a.0", "mqtt.a.1.0", "mqtt.a.2"]);
    }

    #[test]
    fn a_topics_unit_holds_for_all_its_fields_where_the_first_pattern_is_the_topics() {
        let units = [("home/+/temperature", "°C"), ("#", "?")];
        let rows = read(
            "home/kitchen/temperature",
            r#"{"value": 21.5, "my room": {"a b": 1}}"#,
            &units,
        );
        assert_eq!(
            rows,
            vec![
                row(
                    "mqtt.home.kitchen.temperature.value",
                    Value::Float(21.5),
                    "°C",
                    "home/kitchen/temperature value"
                ),
                row(
                    "mqtt.home.kitchen.temperature.my_room.a_b",
                    Value::Float(1.0),
                    "°C",
                    "home/kitchen/temperature my room.a b"
                ),
            ]
        );
        let rows = read(
            "x/y",
            r#"{"t": 1, "h": 2}"#,
            &[("x/y/h", "%"), ("x/#", "W")],
        );
        assert_eq!(
            rows.iter().map(|r| r.2.as_str()).collect::<Vec<_>>(),
            ["W", "%"]
        );
    }

    #[test]
    fn a_message_is_taken_apart_so_deep_and_so_many_items_of_a_list() {
        let deep = format!(
            "{}1{}",
            "[".repeat(MAX_DEPTH + 2),
            "]".repeat(MAX_DEPTH + 2)
        );
        assert!(read("d", &deep, &[]).is_empty());
        let deep = format!("{}1{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert_eq!(
            read("d", &deep, &[])[0].0,
            format!("mqtt.d{}", ".0".repeat(MAX_DEPTH))
        );
        let long = format!("[{}]", vec!["1"; MAX_ITEMS + 10].join(","));
        assert_eq!(read("l", &long, &[]).len(), MAX_ITEMS);
    }

    #[test]
    fn a_plain_message_is_one_reading() {
        assert_eq!(
            read("a/b c.d", " 21.5 ", &[("a/#", "V")]),
            vec![row("mqtt.a.b_c_d", Value::Float(21.5), "V", "a/b c.d")]
        );
        assert!(read("a", "null", &[]).is_empty());
    }

    #[test]
    fn a_brokers_prefix_comes_after_mqtt_and_its_units_still_match_its_own_topics() {
        let units = IndexMap::from([("home/#".to_string(), "°C".to_string())]);
        let named = |payload: &str, prefix: &str| {
            readings_of("home/kitchen", payload.as_bytes(), &units, prefix)
                .into_iter()
                .map(|(key, r)| (key, r.unit, r.label))
                .collect::<Vec<_>>()
        };
        let row = |key: &str, label: &str| (key.to_string(), "°C".to_string(), label.to_string());
        assert_eq!(
            named("21.5", "nas"),
            [row("mqtt.nas.home.kitchen", "home/kitchen")]
        );
        assert_eq!(
            named(r#"{"t": 1}"#, "nas"),
            [row("mqtt.nas.home.kitchen.t", "home/kitchen t")]
        );
        assert_eq!(
            named("21.5", ""),
            [row("mqtt.home.kitchen", "home/kitchen")]
        );
    }

    #[test]
    fn a_port_and_tls_that_do_not_go_together_are_said_with_the_failure() {
        assert_eq!(
            port_hint(1883, true),
            " (1883 is MQTT's port without TLS: leave tls out, or give the broker's TLS port, \
             mostly 8883)"
        );
        assert_eq!(
            port_hint(8883, false),
            " (8883 is MQTT's port with TLS: tls = true?)"
        );
        for (port, tls) in [(1883, false), (8883, true), (8884, true), (1884, false)] {
            assert_eq!(port_hint(port, tls), "");
        }
    }

    #[test]
    fn a_will_and_a_message_are_written_as_mqtt_has_them() {
        let will = Some(("pc/status", "offline"));
        let packet = connect_with_will("me", "ada", "pw", will);
        let mut wanted = b"\x10\x2b\x00\x04MQTT\x04\xe6\x00\x3c\x00\x02me".to_vec();
        wanted.extend(b"\x00\x09pc/status\x00\x07offline\x00\x03ada\x00\x02pw");
        assert_eq!(packet, wanted);
        assert_eq!(connect_packet("me", "", "")[9], 0x02); // (no will, no name)
        assert_eq!(publish_packet("a/b", b"12", true), b"\x31\x07\x00\x03a/b12");
        assert_eq!(publish_packet("a/b", b"", false), b"\x30\x05\x00\x03a/b");
        let long = publish_packet("t", &[b'x'; 300], true);
        assert_eq!(long[..3], [0x31, 0xaf, 0x02]); // (303 bytes, in two of seven bits)
        let read = parse_packet(&long).unwrap().unwrap();
        assert_eq!(read, (Incoming::Message("t".into(), vec![b'x'; 300]), 306));
    }

    #[test]
    fn a_goodbye_is_heard_whatever_the_broker_said_that_was_not_read() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let options = Options {
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            ..Options::default()
        };
        let broker = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            // (CONNACK and the answer to a ping, which the client does not read any more)
            client.write_all(&[0x20, 2, 0, 0, 0xd0, 0]).unwrap();
            // (slower than the goodbye: it and what came before it wait to be read)
            std::thread::sleep(Duration::from_millis(250));
            let mut heard = Vec::new();
            client.read_to_end(&mut heard).map(|_| heard)
        });
        let mut link = Link::open(&options, "me", None).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        link.send(&publish_packet("pc/status", b"offline", true))
            .unwrap();
        let began = Instant::now();
        link.close();
        drop(link);
        // (the broker's end is waited for, not for ever)
        let took = began.elapsed();
        assert!(took >= Duration::from_millis(100), "{took:?}");
        assert!(took < Duration::from_secs(1), "{took:?}");
        let mut wanted = connect_packet("me", "", "");
        wanted.extend(publish_packet("pc/status", b"offline", true));
        wanted.extend([0xe0, 0]);
        // (its end is an end, no connection reset)
        assert_eq!(broker.join().unwrap().unwrap(), wanted);
    }

    #[test]
    fn a_broker_without_topics_is_said_by_its_name_where_there_are_others() {
        let alone = MqttSource::new(Options::default());
        assert_eq!(alone.notes(), ["MQTT: no topics in [sensors.mqtt]"]);
        let among = MqttSource::new(Options {
            name: "10.8.0.5:1883 (nas)".into(),
            ..Options::default()
        });
        assert_eq!(among.notes(), ["MQTT: 10.8.0.5:1883 (nas): no topics"]);
        assert!(alone.thread.is_none() && among.thread.is_none());
    }

    #[test]
    fn an_empty_message_takes_its_topics_readings_away_and_none_of_another_topic() {
        let message = |topic: &str, payload: &str| -> Message {
            let found = (!payload.is_empty())
                .then(|| readings_from_message(topic, payload.as_bytes(), &IndexMap::new()));
            (topic.to_string(), found)
        };
        let mut state = State::default();
        state.take_in(vec![
            message("pve/vm/101", r#"{"name": "web", "cpu": 12}"#),
            message("pve/vm/102", r#"{"name": "db", "cpu": 30}"#),
            message("pve/vm", r#"{"101": {"disk": 4}}"#),
        ]);
        let keys = |state: &State| state.latest.keys().cloned().collect::<Vec<_>>();
        state.take_in(vec![message("pve/vm/101", "")]);
        assert_eq!(
            keys(&state),
            [
                "mqtt.pve.vm.102.name",
                "mqtt.pve.vm.102.cpu",
                "mqtt.pve.vm.101.disk"
            ]
        );
        // (in turn: what comes after an empty one stays, what came before it goes)
        state.take_in(vec![
            message("pve/vm/101", r#"{"cpu": 5}"#),
            message("pve/vm/102", ""),
            message("pve/vm/101", ""),
            message("pve/vm/101", r#"{"cpu": 7}"#),
        ]);
        assert_eq!(
            keys(&state),
            ["mqtt.pve.vm.101.disk", "mqtt.pve.vm.101.cpu"]
        );
        assert_eq!(state.latest["mqtt.pve.vm.101.cpu"].value, Value::Float(7.0));
        assert_eq!(state.topic_of.len(), 2);
    }
}
