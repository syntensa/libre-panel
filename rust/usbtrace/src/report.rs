//! What was found, as text for an issue (in English: developers read it) and as the few words
//! a page makes its own sentence of. No picture's bytes, no serial number, nothing of the
//! devices beside the panel but what kind they are, and not the file's name.

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::detail::{self, Detail, Line, Models, Verdict};
use crate::log::{Known, Log, Pictures};
use crate::models::PanelModel;
use crate::picture::{Form, Picture};
use crate::port;
use crate::proto::Protocol;
use crate::shown::{self, Shown};
use crate::survey::{Device, Other, LEAST_UNKNOWN};
use crate::unknown::Anatomy;
use crate::usb::Kind;
use crate::Seen;

/// Of the reader: another number where it reads or tells something else than before.
const REVISION: u32 = 1;

mod idle;
/// GitHub takes 65,536 characters in an issue's text; the form's other fields want some.
pub const MOST: usize = 55_000;

/// How well a panel's protocol is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// it speaks a protocol Libre Panel knows
    Known,
    /// it has the ids of one, and speaks another way
    Like,
    /// it has the ids of one, and nothing was sent to it
    Silent,
    Unknown,
}

/// A panel of the capture, in the words a page needs.
#[derive(Debug)]
pub struct Panel {
    pub ids: Option<(u16, u16)>,
    pub found: Found,
    /// the protocol's id in the catalog, and its name in English
    pub protocol: Option<(&'static str, &'static str)>,
    /// others that fit as well, where the traffic does not tell them apart
    pub also: Vec<(&'static str, &'static str)>,
    /// the catalog's models it can be (none: the size is another; see `nearest`)
    pub models: Vec<String>,
    pub nearest: Option<String>,
    pub form: Option<Form>,
    pub size: Option<(u32, u32)>,
    pub rate: Option<f64>,
    /// how many things differ from the known protocol
    pub news: usize,
    /// for the page alone: they are not in the report
    pub pictures: Vec<Picture>,
}

/// What a capture was found to hold.
#[derive(Debug, Default)]
pub struct Outcome {
    pub report: String,
    pub panels: Vec<Panel>,
    /// what else is in the capture, and how many of each
    pub others: Vec<(Other, usize)>,
    pub seconds: f64,
    pub cut_off: bool,
}

/// Foreign words (what a device calls itself) in the report's text: nothing in them that
/// Markdown or GitHub takes for its own.
fn foreign(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| match c {
            '`' => '\'',
            '|' => '/',
            '<' | '>' | '\\' | '@' | '#' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(80)
        .collect();
    format!("`{}`", clean.trim())
}

/// In a fenced block nothing is Markdown but the fence.
fn fenced(text: &str) -> String {
    text.replace("```", "'''")
}

pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 transfer`, `2,000 transfers`.
pub fn count(n: u64, what: &str) -> String {
    format!("{} {what}{}", thousands(n), if n == 1 { "" } else { "s" })
}

fn size_of(bytes: u64) -> String {
    match bytes {
        0..=9999 => format!("{} bytes", thousands(bytes)),
        10_000..=9_999_999 => format!("{} KB", thousands((bytes + 500) / 1000)),
        _ => format!("{:.0} MB", bytes as f64 / 1e6),
    }
}

/// A list cut after `most`: the rest is counted, not left out unsaid.
fn some(items: &[String], most: usize, between: &str) -> String {
    let mut out = items[..items.len().min(most)].join(between);
    if items.len() > most {
        let _ = write!(out, "{between}and {} more", items.len() - most);
    }
    out
}

fn class_name(class: u8) -> &'static str {
    match class {
        0x00 => "said by its interfaces",
        0x01 => "audio",
        0x02 => "communications (a serial port)",
        0x03 => "HID",
        0x08 => "storage",
        0x0A => "serial data",
        0x0E => "video",
        0xE0 => "wireless",
        0xEF => "several functions",
        0xFE => "application specific",
        0xFF => "vendor specific",
        _ => "another",
    }
}

fn endpoint_name(endpoint: u8, kind: Kind) -> String {
    let way = if endpoint & 0x80 != 0 { "in" } else { "out" };
    format!("{endpoint:02X} ({}, {way})", kind.name())
}

struct Told<'a> {
    device: &'a Device,
    detail: Detail,
    verdict: Verdict,
    private: Vec<Vec<u8>>,
    /// how many devices more are the same (its ids, its protocol)
    more: usize,
    /// the same panel at another address, or another port of it: a line for each
    again: Vec<String>,
    /// what was new there and is not here
    again_new: Vec<String>,
}

impl Told<'_> {
    fn protocol(&self) -> Option<&'static Protocol> {
        match &self.verdict {
            Verdict::Known(protocol, _) => Some(protocol),
            _ => None,
        }
    }

    /// What is new in its traffic, to tell two of a kind apart.
    fn strange(&self) -> Vec<String> {
        let log = self.protocol().and_then(|p| self.detail.log(p));
        log.map_or(Vec::new(), |log| {
            let commands = log.commands.iter().filter(|c| c.known == Known::New);
            let commands = commands.map(|c| c.key.clone());
            commands
                .chain(log.news.iter().map(|n| n.0.clone()))
                .chain(log.strays.iter().map(|s| shown::hex_of(&s.head)))
                .collect()
        })
    }

    fn masked(&self, data: &[u8]) -> Shown {
        shown::masked(data, &self.private)
    }
}

pub fn outcome(devices: &[Device], details: Vec<Option<Detail>>, seen: &Seen) -> Outcome {
    let mut told: Vec<Told> = Vec::new();
    let mut others: BTreeMap<Other, usize> = BTreeMap::new();
    for device in devices {
        if let Some(what) = device.other() {
            *others.entry(what).or_default() += 1;
        }
    }
    for (device, detail) in devices.iter().zip(details) {
        let Some(mut detail) = detail else {
            continue;
        };
        let verdict = detail.end(device);
        // (hardly any data, and nothing known in it: it is not looked at any further)
        if matches!(verdict, Verdict::Unknown) && device.sent() < LEAST_UNKNOWN {
            *others.entry(Other::Quiet).or_default() += 1;
            continue;
        }
        let new = Told {
            device,
            private: shown::forms(device.descriptors.serial.as_deref()),
            detail,
            verdict,
            more: 0,
            again: Vec::new(),
            again_new: Vec::new(),
        };
        // (three screens of a ZC-360 are told once)
        let ids = device.descriptors.ids();
        let same = told.iter_mut().find(|old| {
            ids.is_some()
                && idle::together(old, &new)
                && old.device.descriptors.ids() == ids
                && old.protocol().map(|p| p.id) == new.protocol().map(|p| p.id)
                && old.protocol().is_some()
                && old.strange() == new.strange()
        });
        match same {
            Some(old) => old.more += 1,
            None => told.push(new),
        }
    }
    // the known first, and then those that got the most
    told.sort_by_key(|t| {
        let rank = match t.verdict {
            Verdict::Known(..) => 0,
            Verdict::Like(_) => 1,
            Verdict::Unknown => 2,
            Verdict::Silent(_) => 3,
        };
        (rank, u64::MAX - t.detail.sent)
    });
    let mut told = idle::folded(told);
    told.truncate(crate::PANELS);
    let others: Vec<(Other, usize)> = others.into_iter().collect();
    let mut out = String::new();
    let _ = writeln!(
        out,
        "### A USB capture, read by Libre Panel (reader {REVISION})\n"
    );
    let mut capture = vec![
        format!("{:.1} s", seen.seconds),
        count(seen.packets, "packet"),
        size_of(seen.bytes),
    ];
    if seen.failed > 0 {
        capture.push(format!("{} failed", count(seen.failed, "transfer")));
    }
    if seen.cut_off {
        capture.push("the file ends in the middle of a packet".into());
    }
    let _ = writeln!(out, "Capture: {}.", capture.join(", "));
    if !others.is_empty() {
        let names: Vec<String> = others
            .iter()
            .map(|(what, n)| match n {
                1 => what.name().to_string(),
                n => format!("{} ({n} of them)", what.name()),
            })
            .collect();
        let _ = writeln!(
            out,
            "Also on the bus, left out and not read: {}.",
            names.join(", ")
        );
    }
    out.push('\n');
    if told.is_empty() {
        out.push_str(
            "**No device in it could be a panel.** None got the data of a picture. Was the panel \
             on the bus that was captured (USBPcap records one USB controller at a time: the \
             gear beside each lists what is on it), and its maker's program showing something \
             on it?\n",
        );
    }
    let mut panels = Vec::new();
    let room = (MOST - out.chars().count() - 400) / told.len().max(1);
    for one in &told {
        let (text, panel) = section(one, room);
        out.push_str(&text);
        panels.push(panel);
    }
    out.push_str(
        "\n<sub>Left out of this text: serial numbers, the pictures' bytes, and everything of \
         the other devices. `··` stands for a byte that was left out.</sub>\n",
    );
    Outcome {
        report: out,
        panels,
        others,
        seconds: seen.seconds,
        cut_off: seen.cut_off,
    }
}

fn label(model: &PanelModel) -> String {
    format!("{} (`{}`)", model.label(), model.id)
}

/// The report of one panel, within `room` characters, and its words for a page.
fn section(told: &Told, room: usize) -> (String, Panel) {
    let mut panel = Panel {
        ids: told.device.descriptors.ids(),
        found: Found::Unknown,
        protocol: None,
        also: Vec::new(),
        models: Vec::new(),
        nearest: None,
        form: None,
        size: None,
        rate: None,
        news: 0,
        pictures: Vec::new(),
    };
    let parts = match &told.verdict {
        Verdict::Known(protocol, also) => {
            let log = told.detail.log(protocol).expect("(its reader read)");
            known(told, protocol, also, log, &mut panel)
        }
        Verdict::Like(protocol) => unknown(told, Some(protocol), &mut panel),
        Verdict::Silent(protocol) => idle::silent(told, protocol, &mut panel),
        Verdict::Unknown => unknown(told, None, &mut panel),
    };
    // the parts in order, as many as there is room for: a folded one that does not fit is cut
    let mut out = String::new();
    let mut left = room;
    for part in parts {
        let whole = part.text();
        let length = whole.chars().count();
        if length <= left {
            left -= length;
            out.push_str(&whole);
        } else if left > 1500 {
            let cut = part.cut(left - 200);
            left = left.saturating_sub(cut.chars().count());
            out.push_str(&cut);
        }
    }
    (out, panel)
}

/// A part of the report: open, or folded away under a heading.
struct Part {
    heading: Option<String>,
    /// its lines stand in a fenced block
    code: bool,
    lines: Vec<String>,
}

impl Part {
    fn open(lines: Vec<String>) -> Part {
        Part {
            heading: None,
            code: false,
            lines,
        }
    }

    fn folded(heading: impl Into<String>, lines: Vec<String>) -> Part {
        Part {
            heading: Some(heading.into()),
            code: true,
            lines,
        }
    }

    fn text(&self) -> String {
        if self.lines.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        if let Some(heading) = &self.heading {
            let _ = write!(out, "<details><summary>{heading}</summary>\n\n");
        }
        if self.code {
            out.push_str("```text\n");
        }
        for line in &self.lines {
            out.push_str(&if self.code {
                fenced(line)
            } else {
                line.clone()
            });
            out.push('\n');
        }
        if self.code {
            out.push_str("```\n");
        }
        if self.heading.is_some() {
            out.push_str("\n</details>\n");
        }
        out.push('\n');
        out
    }

    /// As many of its lines as `room` characters take.
    fn cut(&self, room: usize) -> String {
        let mut used = 0;
        let fits = self.lines.iter().take_while(|line| {
            used += line.chars().count() + 1;
            used + 120 < room
        });
        let mut lines: Vec<String> = fits.cloned().collect();
        lines.push(format!(
            "... ({} lines more, left out for length)",
            self.lines.len() - lines.len()
        ));
        Part {
            heading: self.heading.clone(),
            code: self.code,
            lines,
        }
        .text()
    }
}

fn row(rows: &mut Vec<String>, name: &str, what: impl AsRef<str>) {
    if !what.as_ref().is_empty() {
        rows.push(format!("| {name} | {} |", what.as_ref()));
    }
}

fn table(rows: Vec<String>) -> Part {
    let mut lines = vec!["| | |".to_string(), "|---|---|".to_string()];
    lines.extend(rows);
    Part::open(lines)
}

/// What the device is on the bus.
fn device_row(told: &Told, rows: &mut Vec<String>) {
    let d = &told.device.descriptors;
    let mut words = Vec::new();
    match &d.device {
        Some(device) => {
            words.push(format!("`{:04x}:{:04x}`", device.vendor, device.product));
            let class = match (device.class.0, d.interfaces.first()) {
                (0 | 0xEF, Some(interface)) => interface.class.0,
                (class, _) => class,
            };
            words.push(format!("class {class:02X}, {}", class_name(class)));
            words.push(format!(
                "release {:x}.{:02x}",
                device.release >> 8,
                device.release & 0xFF
            ));
        }
        None => words.push(
            "its ids are not in the capture (it was plugged in before; plug it in while the \
             capture runs, or let USBPcap put in the descriptors of the devices there are)"
                .into(),
        ),
    }
    let name = d.name.as_deref().map(foreign);
    let maker = d.maker.as_deref().map(foreign);
    match (name, maker) {
        (Some(name), Some(maker)) => words.push(format!("calls itself {name} of {maker}")),
        (Some(name), None) | (None, Some(name)) => words.push(format!("calls itself {name}")),
        _ => {}
    }
    match d.serial.as_deref() {
        Some(serial) if shown::is_the_model_s(serial) => {
            words.push(format!(
                "serial number `{serial}`, which every panel of the kind has"
            ));
        }
        Some(serial)
            if told
                .device
                .descriptors
                .ids()
                .is_some_and(|ids| ids.0 == 0x1A86) =>
        {
            // (WeAct's say the model with their first two letters)
            let kind = match serial.get(..2) {
                Some(two @ ("AB" | "AD")) => format!(" (begins with {two})"),
                _ => String::new(),
            };
            words.push(format!("has a serial number, left out{kind}"));
        }
        Some(_) => words.push("has a serial number, left out".into()),
        None => {}
    }
    if told.more > 0 {
        words.push(format!(
            "and {} more like it on the bus, with the same traffic",
            told.more
        ));
    }
    row(rows, "Device", words.join("; "));
}

/// How its data goes: over which endpoints, in what lengths, how it is set up.
fn transfer_rows(told: &Told, rows: &mut Vec<String>) {
    let mut words = Vec::new();
    for traffic in &told.device.traffic {
        if traffic.kind == Kind::Control || traffic.bytes == 0 {
            continue;
        }
        let mut lengths = traffic.lengths.clone();
        lengths.sort_by_key(|(_, n)| u64::MAX - n);
        let shown: Vec<String> = lengths
            .iter()
            .take(4)
            .map(|(length, n)| format!("{} of {length}", thousands(*n)))
            .collect();
        words.push(format!(
            "{}: {} in {} ({}{} bytes)",
            endpoint_name(traffic.endpoint, traffic.kind),
            size_of(traffic.bytes),
            count(traffic.count, "transfer"),
            shown.join(", "),
            if lengths.len() > 4 { ", others," } else { "" },
        ));
    }
    row(rows, "Transfers", words.join("<br>"));
    row(rows, "Serial port", told.device.port.words());
    row(rows, "The same panel", told.again.join("<br>"));
}

fn pictures_words(p: &Pictures, log: &Log) -> String {
    let size = match (p.width, p.height) {
        (0, _) if p.part => "parts".to_string(),
        (0, _) => "of a size it does not say".to_string(),
        (w, h) if p.part => format!("parts of up to {w} x {h}"),
        (w, h) => format!("{w} x {h}"),
    };
    let detail = match p.detail.as_str() {
        "" => String::new(),
        detail => format!(" ({detail})"),
    };
    let bytes = match (p.least, p.most) {
        (least, most) if least == most => format!("{} bytes", thousands(most as u64)),
        (least, most) => format!(
            "{} to {} bytes",
            thousands(least as u64),
            thousands(most as u64)
        ),
    };
    let mut words = format!(
        "{}{detail}, {size}: {} of {bytes}",
        p.form.name(),
        thousands(p.count)
    );
    if p.again > 0 {
        let kept = if log.cut > 0 {
            ", as far as the capture kept them"
        } else {
            ""
        };
        let _ = write!(
            words,
            ", {} of them the one before once more{kept}",
            thousands(p.again)
        );
    }
    if p.form == Form::H264 {
        let v = &log.video;
        let slices = v.slices.checked_div(v.pictures).unwrap_or(0);
        let _ = write!(
            words,
            ", level {:.1}, {}, {} a picture",
            f64::from(v.level) / 10.0,
            count(v.keyframes, "keyframe"),
            count(slices, "slice"),
        );
    }
    words
}

/// How often pictures come.
fn pace_words(log: &Log, seconds_more: &mut Vec<String>) -> String {
    let mut words = Vec::new();
    for p in log.pictures.iter().filter(|p| p.count > 1) {
        let what = if p.part { "parts" } else { "pictures" };
        let (form, longest) = (p.form.name(), p.longest());
        words.push(match p.rate() {
            Some(rate) => format!(
                "about {rate:.1} {what} a second ({form}), the longest pause {longest:.1} s"
            ),
            None => format!(
                "{} {what} in all ({form}), up to {longest:.1} s apart",
                thousands(p.count)
            ),
        });
    }
    // commands that come at a steady beat beside the pictures
    for c in &log.commands {
        let every = c.beat().unwrap_or(0.0);
        let pictures = ["picture", "JPEG", "frame", "BITMAP", "box", "video"];
        if every >= 0.05 && !c.name.is_empty() && !pictures.iter().any(|w| c.name.contains(w)) {
            seconds_more.push(format!("{} every {every:.2} s", c.name));
        }
    }
    some(&words, 3, "; ")
}

/// The report of a panel whose protocol is known.
fn known(
    told: &Told,
    protocol: &'static Protocol,
    also: &[&'static Protocol],
    log: &Log,
    panel: &mut Panel,
) -> Vec<Part> {
    let models = detail::models(told.device, protocol, log);
    let mut news = news_of(told, protocol, log, &models);
    let ids_fit = told.device.by_ids().iter().any(|p| p.id == protocol.id);
    let (first, others) = names(protocol, also);
    panel.found = Found::Known;
    panel.protocol = Some((protocol.id, protocol.name));
    panel.also = also.iter().map(|p| (p.id, p.name)).collect();
    let labels: Vec<String> = models.found.iter().map(|m| m.label()).collect();
    if models.other_size.is_some() {
        panel.nearest = labels.first().cloned();
    } else {
        panel.models = labels;
    }
    let main = log.main_picture();
    panel.form = main.map(|p| p.form);
    panel.size = log
        .size
        .or(main.map(|p| (p.width, p.height)))
        .filter(|s| s.0 > 0);
    panel.rate = main.and_then(Pictures::rate);
    panel.pictures = log.shown.clone();

    let mut lead = vec![format!("**This speaks {first}.**{others}")];
    let mut rows = Vec::new();
    device_row(told, &mut rows);
    let share = log.share() * 100.0;
    let sure = match (ids_fit, share >= 90.0, also.is_empty()) {
        (true, true, _) => "sure",
        (false, true, true) => "by its bytes alone",
        (_, _, false) => "by its bytes alone, which fit the others named as well",
        _ => "as it seems",
    };
    let mut from = vec![format!(
        "{share:.1} % of the {} are the protocol's commands and pictures",
        match told.detail.lost {
            0 => format!("{} sent to it", size_of(told.detail.sent)),
            // (what the capture cut off is neither its nor foreign)
            lost => format!(
                "{} in the capture, of {} sent to it,",
                size_of(told.detail.sent - lost),
                size_of(told.detail.sent)
            ),
        }
    )];
    from.push(match (ids_fit, told.device.descriptors.ids()) {
        (true, _) => "its USB ids are the protocol's".into(),
        (false, Some(_)) => "its USB ids are new for it".into(),
        (false, None) => "its USB ids are not in the capture".into(),
    });
    row(
        &mut rows,
        "Protocol",
        format!("{}: {sure} ({})", protocol.name, from.join("; ")),
    );
    row(&mut rows, "Model", model_words(&models));
    let pictures: Vec<String> = log
        .pictures
        .iter()
        .map(|p| pictures_words(p, log))
        .collect();
    row(&mut rows, "Pictures", some(&pictures, 6, "<br>"));
    let mut beats = Vec::new();
    let pace = pace_words(log, &mut beats);
    row(&mut rows, "Pace", pace);
    row(&mut rows, "Beats", some(&beats, 4, "; "));
    row(
        &mut rows,
        "Libre Panel's own",
        format!("it sends {}", protocol.pace),
    );
    row(&mut rows, "Brightness", some(&log.brightness, 8, "; "));
    row(&mut rows, "Orientation", some(&log.orientation, 6, "; "));
    transfer_rows(told, &mut rows);
    let said: Vec<String> = log.said.iter().map(|s| clean_line(told, s)).collect();
    row(&mut rows, "It says", some(&said, 12, "<br>"));

    if log.before > 0 {
        lead.push(format!(
            "\nThe capture begins in the middle: {} came before the first command that could be read.",
            size_of(log.before)
        ));
    }
    news.extend(told.again_new.iter().cloned());
    if log.share() < 0.98 {
        news.push(format!(
            "{} of what was sent to it ({:.1} %) could not be placed",
            size_of(log.unexplained - log.before),
            100.0 - share
        ));
    }
    if log.astray.0 > 0 {
        let first: Vec<String> = log
            .strays
            .iter()
            .map(|s| {
                let head = bytes_words(&told.masked(&s.head), s.ends, 24).replace('`', " ");
                format!(
                    "{} bytes at {:.3} s: `{head}`",
                    thousands(s.length as u64),
                    s.at
                )
            })
            .collect();
        news.push(format!(
            "{} ({} bytes) sent to it held what is neither a command Libre Panel knows nor a \
             picture's: {}",
            count(log.astray.0, "transfer"),
            thousands(log.astray.1),
            first.join("; ")
        ));
    }
    if log.cut > 0 {
        lead.push(format!(
            "\nThe capture did not keep {} of its pictures whole (with USBPcap, 4000000 at \
             \"Snapshot length\", behind the gear in Wireshark, keeps them in a second capture).",
            thousands(log.cut)
        ));
    }
    panel.news = news.len();
    let mut difference = vec![
        "**What is new against the known protocol**".to_string(),
        String::new(),
    ];
    if news.is_empty() {
        difference.push(
            "Nothing: every command, every header and the pictures' size are ones Libre Panel knows."
                .into(),
        );
    }
    difference.extend(news.iter().take(40).map(|n| format!("- {n}")));
    vec![
        Part::open(lead),
        table(rows),
        Part::open(difference),
        Part::folded(
            "The commands, in the order of their first use",
            command_lines(told, log),
        ),
        Part::folded(
            "The first exchanges",
            exchange_lines(EXCHANGES, told, Some(protocol), None),
        ),
        Part::folded(
            "What the device says of itself (descriptors)",
            descriptor_lines(told.device),
        ),
    ]
}

/// The protocol's name for the first sentence, and a second sentence where others fit too.
fn names(protocol: &Protocol, also: &[&Protocol]) -> (String, String) {
    if also.is_empty() {
        return (protocol.name.to_string(), String::new());
    }
    let mut all = vec![protocol.name.to_string()];
    all.extend(also.iter().map(|p| p.name.to_string()));
    (
        format!("one of these: {}", all.join("; ")),
        " Its bytes alone do not tell them apart; its USB ids would.".into(),
    )
}

/// A line made of what a panel said, in a table's cell.
fn clean_line(told: &Told, line: &str) -> String {
    let masked = told.masked(line.as_bytes());
    let bytes: Vec<u8> = masked.iter().map(|b| b.unwrap_or(b'.')).collect();
    String::from_utf8_lossy(&bytes)
        .replace(['|', '`', '@', '<', '>', '\r', '\n'], " ")
        .chars()
        .take(300)
        .collect()
}

fn model_words(models: &Models) -> String {
    let labels: Vec<String> = models.found.iter().map(|m| label(m)).collect();
    let Some(first) = labels.first() else {
        return "no model of the catalog speaks it with a picture (this is no panel)".into();
    };
    if let Some((w, h)) = models.other_size {
        return format!(
            "none of the catalog's: its pictures are {w} x {h}. The nearest is {first}"
        );
    }
    match labels.len() {
        1 => format!("{first}, by {}", models.by),
        n if n <= 6 => format!(
            "one of these (by {}, which are not enough to tell them apart): {}",
            models.by,
            labels.join(", ")
        ),
        n => format!(
            "one of {n} of the catalog ({}, ...)",
            labels[..3].join(", ")
        ),
    }
}

/// The catalog's names of these models.
fn all_labels(models: &[&PanelModel]) -> String {
    let labels: Vec<String> = models.iter().map(|m| label(m)).collect();
    some(&labels, 8, ", ")
}

/// What differs from the protocol as Libre Panel knows it.
fn news_of(told: &Told, protocol: &Protocol, log: &Log, models: &Models) -> Vec<String> {
    let mut news = Vec::new();
    if let Some((vendor, product)) = told.device.descriptors.ids() {
        let known = crate::models::MODELS
            .iter()
            .any(|m| m.protocol == protocol.id && m.usb_ids.contains(&(vendor, product)));
        if !known && !matches!(protocol.id, "waveshare-values" | "lianli-ring") {
            news.push(format!(
                "its USB ids, `{vendor:04x}:{product:04x}`, are in no model of the catalog"
            ));
        }
    }
    if let Some((w, h)) = models.other_size {
        let near = models.found.first().map_or(String::new(), |m| {
            format!(
                " (the nearest, {}, has {} x {})",
                m.label(),
                m.native_width,
                m.native_height
            )
        });
        news.push(format!(
            "its pictures are {w} x {h}, a size no panel of this protocol in the catalog has{near}"
        ));
    }
    for command in log.commands.iter().filter(|c| c.known == Known::New) {
        let shown = told.masked(&command.head);
        let answered = match &command.answer {
            Some((answer, _)) if !answer.is_empty() => {
                format!(
                    ", answered {}",
                    shown::hex(&told.masked(&answer[..answer.len().min(16)]))
                )
            }
            _ => String::new(),
        };
        let also = if command.name.is_empty() {
            String::new()
        } else {
            format!(", {}", command.name)
        };
        let end = shown
            .iter()
            .rposition(|b| *b != Some(0))
            .map_or(1, |n| n + 1);
        news.push(format!(
            "a command Libre Panel does not know: `{}`{also}, {}, {} bytes, first at {:.3} s: `{}`{}",
            clean_line(told, &command.key),
            count(command.count, "time"),
            command.most,
            command.first,
            shown::hex(&shown[..end.min(24).min(shown.len())]),
            clean_line(told, &answered)
        ));
    }
    for (what, n) in &log.news {
        let often = if *n > 1 {
            format!(" ({} times)", thousands(*n))
        } else {
            String::new()
        };
        news.push(format!("{}{often}", clean_line(told, what)));
    }
    news
}

/// Bytes as text or as numbers, at most `most` of them; `ends`: what comes after them is
/// nothing, or zeros.
fn bytes_words(shown: &[Option<u8>], ends: bool, most: usize) -> String {
    if let Some(text) = shown::text(shown) {
        return if ends { text } else { format!("{text} ...") };
    }
    // (a short one as it is, its zeros too)
    if ends && shown.len() <= 16 {
        return shown::hex(&shown[..shown.len().min(most)]);
    }
    if shown.len() > 16 && shown[0] != Some(0) && shown.iter().all(|b| *b == shown[0]) {
        return format!(
            "{} ... ({} times and more)",
            shown::hex(&shown[..4]),
            shown.len()
        );
    }
    let last = shown.iter().rposition(|b| *b != Some(0));
    let used = last.map_or(1, |n| n + 1).min(shown.len());
    let end = used.min(most);
    let mut out = shown::hex(&shown[..end]);
    if end < used || !ends {
        out.push_str(" ...");
    } else if used < shown.len() {
        out.push_str(" (then zeros)");
    }
    out
}

fn command_lines(told: &Told, log: &Log) -> Vec<String> {
    let mut lines = vec!["first at (s)     times  bytes          command".to_string()];
    for c in &log.commands {
        let bytes = match (c.least, c.most) {
            (least, most) if least == most => most.to_string(),
            (least, most) => format!("{least}-{most}"),
        };
        let name = if c.name.is_empty() {
            c.key.clone()
        } else {
            c.name.clone()
        };
        let known = match c.known {
            Known::Sent => "",
            Known::NotSent => "   (known; Libre Panel does not send it)",
            Known::New => "   (NEW)",
        };
        lines.push(format!(
            "{:>12.3} {:>9}  {bytes:<13}  {}{known}",
            c.first,
            thousands(c.count),
            clean_line(told, &name)
        ));
        if !c.head.is_empty() {
            let shown = told.masked(&c.head);
            lines.push(format!("{:27}-> {}", "", bytes_words(&shown, c.ends, 32)));
        }
        match &c.answer {
            Some((answer, _)) if answer.is_empty() => {
                lines.push(format!(
                    "{:27}<- (its answer is the panel's own: left out)",
                    ""
                ));
            }
            Some((answer, ends)) => {
                let shown = told.masked(answer);
                lines.push(format!("{:27}<- {}", "", bytes_words(&shown, *ends, 32)));
            }
            None => {}
        }
    }
    lines
}

/// The first exchanges, both ways: at most this many lines.
const EXCHANGES: usize = 110;

fn exchange_lines(
    most: usize,
    told: &Told,
    protocol: Option<&Protocol>,
    anatomy: Option<&Anatomy>,
) -> Vec<String> {
    let mut lines = vec!["    at (s)  way  endpoint           bytes  data".to_string()];
    let mut quiet = 0u64;
    for line in &told.detail.lines {
        if lines.len() > most {
            lines.push("... (and so on)".into());
            break;
        }
        let said = protocol.and_then(|p| told.detail.told(line, p));
        // (a picture's later pieces: how many, once)
        if said.is_some_and(|t| {
            t.upto == 0
                && matches!(
                    t.note.as_str(),
                    "pixels"
                        | "more of the picture"
                        | "more of the JPEG"
                        | "more of it"
                        | "a picture's bytes"
                )
        }) {
            quiet += 1 + line.again;
            continue;
        }
        if quiet > 0 {
            lines.push(skipped(quiet));
            quiet = 0;
        }
        lines.push(exchange(told, line, said, anatomy));
    }
    if quiet > 0 {
        lines.push(skipped(quiet));
    }
    if lines.len() == 1 {
        lines.clear();
    }
    lines
}

/// Transfers of a picture that are not written down.
fn skipped(n: u64) -> String {
    format!(
        "{:>10}  out  ... {} of the picture's bytes",
        "",
        count(n, "transfer")
    )
}

fn exchange(
    told: &Told,
    line: &Line,
    said: Option<&crate::proto::Told>,
    anatomy: Option<&Anatomy>,
) -> String {
    let comes_in = line.endpoint & 0x80 != 0;
    let way = if comes_in { "in " } else { "out" };
    let mut shown = told.masked(&line.head);
    let (mut upto, mut note, mut rest) = (usize::MAX, "", "the picture");
    if let Some(said) = said {
        (upto, note, rest) = (said.upto, &said.note, said.rest);
        for range in &said.private {
            for byte in shown.iter_mut().take(range.end).skip(range.start) {
                *byte = None;
            }
        }
    }
    let mut data = String::new();
    // (an answer the protocol's reader knows is no key)
    let hidden = line.hidden && !note.starts_with("answer");
    if hidden {
        data.push_str("(left out: without its descriptors it could be keys)");
    } else {
        if let Some(anatomy) = anatomy {
            // of a protocol nobody knows: a picture's bytes are not shown, only what stands
            // before them
            if !comes_in {
                upto = before_picture(line.at, &line.head, line.length, anatomy);
            }
        }
        let most = if shown::text(&shown).is_some() {
            256
        } else {
            64
        };
        let here = upto.min(most).min(shown.len());
        if here > 0 {
            let ends = line.ends && shown[here..].iter().all(|b| *b == Some(0));
            data = bytes_words(&shown[..here], ends || here == upto, most);
        }
        if here == upto && upto < line.length {
            let _ = match here {
                0 => write!(data, "({rest})"),
                _ => write!(data, " + {rest}"),
            };
        }
    }
    let kind = match line.setup {
        Some(s) => {
            format!(
                "control {:02X} {:02X} value {:04X} index {:04X}",
                s.request_type, s.request, s.value, s.index
            )
        }
        None => format!("{:02X} {}", line.endpoint, line.kind.name()),
    };
    let mut out = format!(
        "{:>10.4}  {way}  {kind:<15} {:>8}  {data}",
        line.at, line.length
    );
    let port = line.setup.as_ref().and_then(|s| port::note(s, &line.head));
    let note = match &port {
        Some(port) => port,
        None if line.notice => "the serial port's word on its lines",
        None => note,
    };
    if !note.is_empty() && note != "answer" {
        let note = clean_line(told, note);
        // (what the bytes already say as text is not said twice)
        if !data.contains(&note) {
            let _ = write!(out, "   [{note}]");
        }
    }
    if line.again > 0 {
        let _ = write!(out, "   and {} more like it", thousands(line.again));
    }
    out
}

/// How much of a transfer of an unknown protocol (sent at `at`) stands before a picture's bytes.
fn before_picture(at: f64, head: &[u8], length: usize, anatomy: &Anatomy) -> usize {
    use crate::picture::{JPEG_START, PNG_START};
    if let Some(at) = shown::find(head, &JPEG_START).or(shown::find(head, &PNG_START)) {
        return at;
    }
    // (words are a command, however long)
    if length < 256 || shown::words(&shown::masked(head, &[])).is_some() {
        return usize::MAX;
    }
    if anatomy.frames > 0 && at >= anatomy.begins {
        // (a long transfer goes on with a picture, or is one)
        let raw = matches!(anatomy.form, Some(Form::Raw(_)));
        let first = if raw { anatomy.first_header.min(64) } else { 0 };
        return anatomy.next_header.max(first);
    }
    // (what fills a command up is zeros; what is none may be pixels)
    if head.iter().skip(32).all(|b| *b == 0) {
        return usize::MAX;
    }
    32
}

fn descriptor_lines(device: &Device) -> Vec<String> {
    let d = &device.descriptors;
    let Some(own) = &d.device else {
        return Vec::new();
    };
    let mut lines = vec![format!(
        "device {:04x}:{:04x}, release {:x}.{:02x}, USB {:x}.{:x}, class {:02X} {:02X} {:02X}",
        own.vendor,
        own.product,
        own.release >> 8,
        own.release & 0xFF,
        own.usb >> 8,
        own.usb >> 4 & 0xF,
        own.class.0,
        own.class.1,
        own.class.2
    )];
    for i in d.interfaces.iter().take(24) {
        let (a, b, c) = i.class;
        let said = d.usages.iter().find(|(n, _)| *n == i.number);
        let page = said.map_or(String::new(), |(_, u)| {
            format!(", usage page {:04X}", u.page)
        });
        lines.push(format!(
            "interface {}{}: class {a:02X} {b:02X} {c:02X} ({}){page}",
            i.number,
            if i.alternate > 0 {
                format!(", alternate {}", i.alternate)
            } else {
                String::new()
            },
            class_name(a)
        ));
        for e in &i.endpoints {
            let kind = ["control", "isochronous", "bulk", "interrupt"][usize::from(e.kind)];
            let way = if e.address & 0x80 != 0 { "in" } else { "out" };
            lines.push(format!(
                "  endpoint {:02X}: {kind} {way}, packets of {} bytes",
                e.address, e.most
            ));
        }
    }
    lines
}

/// The report of a panel whose protocol nobody knows (`like`: the one its ids name).
fn unknown(told: &Told, like: Option<&'static Protocol>, panel: &mut Panel) -> Vec<Part> {
    let anatomy = told.detail.unknown.anatomy();
    panel.found = if like.is_some() {
        Found::Like
    } else {
        Found::Unknown
    };
    panel.protocol = like.map(|p| (p.id, p.name));
    panel.form = anatomy.form;
    panel.size = anatomy.size;
    panel.rate = anatomy.rate;
    panel.pictures = anatomy.pictures.clone();
    let vendor = told.device.descriptors.ids().map(|ids| ids.0);
    let of_vendor: Vec<&PanelModel> = crate::models::MODELS
        .iter()
        .filter(|m| vendor.is_some_and(|v| m.usb_ids.iter().any(|ids| ids.0 == v)))
        .collect();
    let own = like.map(|protocol| detail::of_ids(told.device, protocol));
    let near = match (anatomy.size, &of_vendor[..]) {
        // (one of the ids' protocol, and only by a size: its ids name them all)
        (size, _) if own.is_some() => detail::nearest(
            own.iter().flatten().copied().filter(|_| size.is_some()),
            size.unwrap_or_default(),
        )
        .map(|m| (m, "of those with its ids, by its pictures' size")),
        (Some(size), []) => detail::nearest(crate::models::MODELS.iter(), size)
            .map(|m| (m, "by its pictures' size")),
        (Some(size), some) => detail::nearest(some.iter().copied(), size)
            .map(|m| (m, "of the same maker's id and by its pictures' size")),
        (None, [first, ..]) => Some((*first, "by the maker's id")),
        (None, []) => None,
    };
    panel.nearest = near.map(|(m, _)| m.label());
    let lead = match like {
        Some(protocol) => format!(
            "**This has the USB ids of {}, and speaks another way.** Here is what a developer needs.",
            protocol.name
        ),
        None => "**No protocol Libre Panel knows. Here is what a developer needs.**".to_string(),
    };
    let mut rows = Vec::new();
    device_row(told, &mut rows);
    let picture = match (anatomy.form, anatomy.size) {
        (Some(form), Some((w, h))) => {
            let detail = match anatomy.detail.as_str() {
                "" => String::new(),
                detail => format!(" ({detail})"),
            };
            format!(
                "{}{detail}, {w} x {h}; {} frames looked at",
                form.name(),
                anatomy.frames
            )
        }
        (Some(form), None) => format!("{}, of a size that could not be read", form.name()),
        _ => "none found".into(),
    };
    row(&mut rows, "Pictures", picture);
    if let Some(own) = &own {
        row(&mut rows, "Panels with its ids", all_labels(own));
    }
    if let Some(rate) = anatomy.rate {
        row(
            &mut rows,
            "Pace",
            format!("about {rate:.1} frames a second"),
        );
    }
    if let Some((model, why)) = near {
        row(
            &mut rows,
            "Nearest",
            format!(
                "{}, {why}{}",
                label(model),
                if like.is_some() {
                    ""
                } else {
                    ": another protocol, but a panel to compare with"
                }
            ),
        );
    }
    transfer_rows(told, &mut rows);
    let mut frame = vec!["**What a frame is made of**".to_string(), String::new()];
    frame.extend(anatomy.lines.iter().cloned());
    let mut parts = vec![Part::open(vec![lead]), table(rows), Part::open(frame)];
    if let Some(log) = like.and_then(|p| told.detail.log(p)) {
        // what of the ids' protocol was there after all
        if !log.commands.is_empty() {
            parts.push(Part::folded(
                "What could be read as the ids' protocol all the same",
                command_lines(told, log),
            ));
        }
    }
    parts.push(Part::folded(
        "The first exchanges, both ways",
        exchange_lines(EXCHANGES, told, None, Some(&anatomy)),
    ));
    parts.push(Part::folded(
        "The transfers to it, by their length and first bytes",
        repeat_lines(told, &anatomy),
    ));
    parts.push(Part::folded(
        "What the device says of itself (descriptors)",
        descriptor_lines(told.device),
    ));
    parts
}

fn repeat_lines(told: &Told, anatomy: &Anatomy) -> Vec<String> {
    let unknown = &told.detail.unknown;
    let mut lines = vec!["first at (s)     times   bytes  endpoint  first bytes".to_string()];
    for r in &unknown.repeats {
        let upto = before_picture(r.first, &r.head, r.length, anatomy).min(r.head.len());
        let data = match upto {
            0 => "(a picture's bytes)".to_string(),
            upto => bytes_words(
                &told.masked(&r.head[..upto]),
                r.ends || upto < r.head.len(),
                32,
            ),
        };
        let every = r.beat().map_or(String::new(), |every| {
            format!("   (one every {every:.3} s)")
        });
        lines.push(format!(
            "{:>12.3} {:>9} {:>7}  {:02X} {:<9} {data}{every}",
            r.first,
            thousands(r.count),
            r.length,
            r.endpoint,
            r.kind.name()
        ));
    }
    if unknown.more > 0 {
        lines.push(format!(
            "... and {} of other kinds",
            count(unknown.more, "transfer")
        ));
    }
    if lines.len() == 1 {
        lines.clear();
    }
    lines
}

// -- for a page -------------------------------------------------------------------------------------

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn quoted_all(texts: impl Iterator<Item = impl AsRef<str>>) -> String {
    let all: Vec<String> = texts.map(|t| quoted(t.as_ref())).collect();
    format!("[{}]", all.join(","))
}

impl Outcome {
    /// What a page needs to say it in its own language, as JSON: the report in it, the
    /// pictures as where they are in what `picture_bytes` gives.
    pub fn json(&self) -> String {
        let mut at = 0;
        let panels: Vec<String> = self
            .panels
            .iter()
            .map(|p| {
                let pictures: Vec<String> = p
                    .pictures
                    .iter()
                    .map(|picture| {
                        let kind = match picture.form {
                            Form::Jpeg => "jpeg",
                            Form::Png => "png",
                            Form::H264 => "h264",
                            Form::Raw(_) => "rgba",
                        };
                        let from = at;
                        at += picture.data.len();
                        format!(
                            "{{\"kind\":\"{kind}\",\"width\":{},\"height\":{},\"at\":{from},\"length\":{}}}",
                            picture.width,
                            picture.height,
                            picture.data.len()
                        )
                    })
                    .collect();
                let found = match p.found {
                    Found::Known => "known",
                    Found::Like => "like",
                    Found::Silent => "silent",
                    Found::Unknown => "unknown",
                };
                let (w, h) = p.size.unwrap_or((0, 0));
                format!(
                    "{{\"ids\":{},\"found\":\"{found}\",\"protocols\":{},\"names\":{},\"models\":{},\
                     \"nearest\":{},\"form\":{},\"width\":{w},\"height\":{h},\"rate\":{:.2},\
                     \"news\":{},\"pictures\":[{}]}}",
                    quoted(&p.ids.map_or(String::new(), |(v, i)| format!("{v:04x}:{i:04x}"))),
                    quoted_all(p.protocol.iter().chain(&p.also).map(|x| x.0)),
                    quoted_all(p.protocol.iter().chain(&p.also).map(|x| x.1)),
                    quoted_all(p.models.iter()),
                    quoted(p.nearest.as_deref().unwrap_or("")),
                    quoted(p.form.map_or("", Form::name)),
                    p.rate.unwrap_or(0.0),
                    p.news,
                    pictures.join(",")
                )
            })
            .collect();
        let others: Vec<String> = self
            .others
            .iter()
            .map(|(what, n)| format!("[{},{n}]", quoted(what.code())))
            .collect();
        format!(
            "{{\"panels\":[{}],\"others\":[{}],\"seconds\":{:.1},\"cut\":{},\"report\":{}}}",
            panels.join(","),
            others.join(","),
            self.seconds,
            self.cut_off,
            quoted(&self.report)
        )
    }

    /// The pictures' bytes, one after the other, as `json` says where each is.
    pub fn picture_bytes(&self) -> Vec<u8> {
        let all = self.panels.iter().flat_map(|p| &p.pictures);
        all.flat_map(|picture| picture.data.iter().copied())
            .collect()
    }
}
