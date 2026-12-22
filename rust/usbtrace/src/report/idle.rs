//! A device of a panel's ids that nothing was sent to; and a panel that is in the capture more
//! than once, because it was plugged in again or has two ports.

use super::*;
use crate::models::MODELS;

/// Whether two devices were on the bus at the same time.
pub fn together(a: &Told, b: &Told) -> bool {
    match (a.detail.seen, b.detail.seen) {
        (Some(a), Some(b)) => a.0 <= b.1 && b.0 <= a.1,
        _ => true,
    }
}

/// `opened and closed 52 times, about every 1.0 s; set to 115,200 baud, 8N1; nothing was sent to
/// it`: what there is to say of a device that got nothing.
fn quiet_words(told: &Told) -> String {
    let port = &told.device.port;
    let mut words = vec![port.opened_words(), port.words()];
    words.retain(|w| !w.is_empty());
    words.push("nothing was sent to it".into());
    words.join("; ")
}

/// The line on `other` in the part on `main`, where both are the same panel: at another address
/// (plugged in again, or opened once more), or another port of it; None where it is one of its
/// own.
fn line_of(main: &Told, other: &Told) -> Option<String> {
    let ids = |told: &Told| told.device.descriptors.ids();
    let (own, others) = (ids(main)?, ids(other)?);
    let silent = matches!(other.verdict, Verdict::Silent(_));
    let when = match other.detail.seen {
        Some((from, to)) if to - from < 0.1 => format!(", at {from:.1} s"),
        Some((from, to)) => format!(", from {from:.1} s to {to:.1} s"),
        None => String::new(),
    };
    if own != others {
        let both = |m: &&PanelModel| m.usb_ids.contains(&own) && m.usb_ids.contains(&others);
        let port = silent && MODELS.iter().any(|m| both(&m));
        return port.then(|| {
            format!(
                "it comes with a second port, `{:04x}:{:04x}`: {}",
                others.0,
                others.1,
                quiet_words(other)
            )
        });
    }
    if silent {
        return Some(format!(
            "the same ids at another address{when}: {}",
            quiet_words(other)
        ));
    }
    let protocol = other.protocol()?;
    if together(main, other) || main.protocol().map(|p| p.id) != Some(protocol.id) {
        return None;
    }
    Some(format!(
        "at another address too{when} (plugged in again in between): {} were sent to it",
        size_of(other.detail.sent)
    ))
}

/// What is new in the traffic of `other` and not in that of `main`.
fn new_there(main: &Told, other: &Told) -> Vec<String> {
    let known = main.strange();
    let new = other.strange().into_iter().filter(|w| !known.contains(w));
    new.map(|what| format!("at its other address: {}", clean_line(other, &what)))
        .collect()
}

/// Each panel once: what is the same one again becomes a line of the first.
pub fn folded(told: Vec<Told>) -> Vec<Told> {
    let mut out: Vec<Told> = Vec::new();
    for one in told {
        let line = out
            .iter()
            .enumerate()
            .find_map(|(n, main)| Some((n, line_of(main, &one)?)));
        match line {
            Some((n, line)) => {
                let new = new_there(&out[n], &one);
                out[n].again.push(line);
                out[n].again_new.extend(new);
            }
            None => out.push(one),
        }
    }
    out
}

/// The report of a device of a protocol's ids that nothing was sent to.
pub fn silent(told: &Told, protocol: &'static Protocol, panel: &mut Panel) -> Vec<Part> {
    panel.found = Found::Silent;
    panel.protocol = Some((protocol.id, protocol.name));
    let port = &told.device.port;
    let what = match port.opened {
        0 => "Its descriptors were read, and that is all.".to_string(),
        _ => format!(
            "Its serial port was {}, and not a byte went over it.",
            port.opened_words()
        ),
    };
    let lead = vec![
        format!(
            "**This has the USB ids of {}, but nothing was sent to it.** {what}",
            protocol.name
        ),
        String::new(),
        "Its maker's program did not get as far, or it speaks to the panel over another port, \
         which is not in this capture, or another program held this one. For a better capture: \
         quit every other program that uses the panel; let the capture take all devices, those \
         plugged in later too (some panels bring a second port once they are awake); start the \
         capture first and the maker's program after it, and wait until its picture is on the \
         panel."
            .into(),
    ];
    let mut rows = Vec::new();
    device_row(told, &mut rows);
    row(
        &mut rows,
        "Panels with its ids",
        all_labels(&detail::of_ids(told.device, protocol)),
    );
    transfer_rows(told, &mut rows);
    vec![
        Part::open(lead),
        table(rows),
        Part::folded(
            "The first exchanges, both ways",
            exchange_lines(FEW, told, None, None),
        ),
        Part::folded(
            "What the device says of itself (descriptors)",
            descriptor_lines(told.device),
        ),
    ]
}

/// How many lines of settings are enough to see how a port is opened.
const FEW: usize = 24;
