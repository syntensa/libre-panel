//! Bytes as they may be shown: a serial number in them left out.

/// Bytes for the report, None where one is left out.
pub type Shown = Vec<Option<u8>>;

/// What the names of values that are a device's own say (JSON's `"sn":"..."`).
const OWN: [&str; 14] = [
    "sn", "serial", "uid", "uuid", "udid", "guid", "hwid", "chipid", "cpuid", "mac", "imei",
    "token", "licen", "deviceid",
];

/// The forms a serial number is found in elsewhere: as it is, and as UTF-16.
pub fn forms(serial: Option<&str>) -> Vec<Vec<u8>> {
    let Some(serial) = serial.filter(|s| s.len() >= 4) else {
        return Vec::new();
    };
    let wide = serial.encode_utf16().flat_map(u16::to_le_bytes).collect();
    vec![serial.as_bytes().to_vec(), wide]
}

/// Whether a serial number is not one: what the catalog knows a whole kind of panel by
/// ("CT21INCH", "20080411").
pub fn is_the_model_s(serial: &str) -> bool {
    crate::models::MODELS
        .iter()
        .any(|m| m.serial_numbers.contains(&serial))
}

/// `data` without what may be a serial number: `private` (forms), the values JSON names so,
/// and runs of digits and letters as long as only such numbers are.
pub fn masked(data: &[u8], private: &[Vec<u8>]) -> Shown {
    let mut out: Shown = data.iter().copied().map(Some).collect();
    let mut blank = |from: usize, to: usize| {
        for byte in out.iter_mut().take(to).skip(from) {
            *byte = None;
        }
    };
    for form in private.iter().filter(|f| !f.is_empty()) {
        for at in 0..data.len() {
            if data[at..].starts_with(form) {
                blank(at, at + form.len());
            } else if data.len() - at < form.len()
                && form.starts_with(&data[at..])
                && data.len() - at >= 4
            {
                blank(at, data.len()); // (its beginning, where the bytes were cut)
            }
        }
    }
    // "name" : "value" and name=value
    let lower: Vec<u8> = data.to_ascii_lowercase();
    for name in OWN {
        let mut at = 0;
        while let Some(found) = find(&lower[at..], name.as_bytes()) {
            let from = at + found + name.len();
            at = from;
            let begins = found_at_word(&lower, from - name.len());
            let mut rest = from;
            // (the rest of the name: "serialNumber")
            while lower
                .get(rest)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                rest += 1;
            }
            // (a short name stands alone: "sn", not "snow")
            let within = name.len() <= 4 && (!begins || rest != from);
            let sign = lower.get(rest..).unwrap_or(&[]).iter();
            let gap = sign
                .take_while(|b| matches!(b, b'"' | b'\'' | b' ' | b':' | b'='))
                .count();
            let named = lower[rest..rest + gap]
                .iter()
                .any(|b| matches!(b, b':' | b'='));
            if within || !named {
                continue;
            }
            let value = rest + gap;
            let quote = lower[..value].last().filter(|b| matches!(b, b'"' | b'\''));
            // (in quotes all of it, whatever is in it: a protocol may escape some of its bytes)
            let length = lower[value..]
                .iter()
                .take_while(|b| match quote {
                    Some(quote) => *b != quote,
                    None => b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'),
                })
                .count();
            blank(value, value + length);
        }
    }
    // runs of letters and digits: eight digits on end or more; or twelve signs of which eight
    // are digits (but the height in "462*1920S012345678", which stands before the number)
    let mut at = 0;
    while at < data.len() {
        let run = data[at..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric())
            .count();
        let part = &data[at..at + run];
        if part.iter().filter(|b| b.is_ascii_digit()).count() >= 8 && run >= 12 {
            let digits = part.iter().take_while(|b| b.is_ascii_digit()).count();
            let height = digits == 4 && at > 0 && data[at - 1] == b'*';
            blank(if height { at + 4 } else { at }, at + run);
        }
        let mut n = 0;
        while n < run {
            let digits = part[n..].iter().take_while(|b| b.is_ascii_digit()).count();
            if digits >= 8 {
                blank(at + n, at + n + digits);
            }
            n += digits.max(1);
        }
        at += run.max(1);
    }
    // addresses and UUIDs: two hexadecimal digits or more between five separators
    let mut at = 0;
    while at < data.len() {
        let run = data[at..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'-'))
            .count();
        let signs = data[at..at + run]
            .iter()
            .filter(|b| matches!(b, b':' | b'-'))
            .count();
        let parts = data[at..at + run].split(|b| matches!(b, b':' | b'-'));
        if signs >= 4 && run >= 17 && parts.into_iter().all(|p| p.len() >= 2) {
            blank(at, at + run);
        }
        at += run.max(1);
    }
    out
}

fn found_at_word(data: &[u8], at: usize) -> bool {
    at == 0 || !data[at - 1].is_ascii_alphanumeric()
}

pub fn find(data: &[u8], what: &[u8]) -> Option<usize> {
    if what.is_empty() || data.len() < what.len() {
        return None;
    }
    let first = what[0];
    let last = data.len() - what.len();
    let mut at = 0;
    while at <= last {
        at += data[at..=last].iter().position(|b| *b == first)?;
        if data[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// `01 02 ··`: the bytes, two dots for one left out.
pub fn hex(shown: &[Option<u8>]) -> String {
    let words: Vec<String> = shown
        .iter()
        .map(|b| b.map_or("··".to_string(), |b| format!("{b:02X}")))
        .collect();
    words.join(" ")
}

pub fn hex_of(data: &[u8]) -> String {
    let words: Vec<String> = data.iter().map(|b| format!("{b:02X}")).collect();
    words.join(" ")
}

/// The bytes as text, where they are text, or are it after a head of up to 16 bytes: that in
/// numbers, and the text behind it.
pub fn text(shown: &[Option<u8>]) -> Option<String> {
    let strange = |b: &Option<u8>| {
        b.is_some_and(|b| !(b.is_ascii_graphic() || matches!(b, b' ' | b'\r' | b'\n' | b'\t')))
    };
    let head = shown
        .iter()
        .take(16)
        .rposition(strange)
        .map_or(0, |n| n + 1);
    if head > 0 {
        if let Some(words) = words(&shown[head..]) {
            return Some(format!("{} {words}", hex(&shown[..head])));
        }
    }
    words(shown)
}

/// Text alone (what fills it up at the end left away): in quotes, a line's end as \r\n, a dot
/// for a byte left out.
pub fn words(shown: &[Option<u8>]) -> Option<String> {
    let end = shown
        .iter()
        .rposition(|b| *b != Some(0))
        .map_or(0, |n| n + 1);
    let shown = &shown[..end];
    let is_text = |b: &Option<u8>| {
        b.is_none_or(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\r' | b'\n' | b'\t'))
    };
    let good = shown.iter().filter(|b| is_text(b)).count();
    let mut letters: Vec<u8> = shown.iter().flatten().copied().collect();
    letters.retain(u8::is_ascii_alphabetic);
    letters.sort_unstable();
    letters.dedup();
    if shown.len() < 6 || good * 10 < shown.len() * 9 || letters.len() < 4 {
        return None;
    }
    let mut out = String::from("\"");
    for byte in shown {
        match byte {
            None => out.push('·'),
            Some(b'\r') => out.push_str("\\r"),
            Some(b'\n') => out.push_str("\\n"),
            Some(b'\t') => out.push_str("\\t"),
            Some(b'"') => out.push('"'),
            Some(b) if b.is_ascii_graphic() || *b == b' ' => out.push(char::from(*b)),
            Some(b) => out.push_str(&format!("\\x{b:02X}")),
        }
    }
    out.push('"');
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(data: &str, serial: Option<&str>) -> String {
        let shown = masked(data.as_bytes(), &forms(serial));
        shown.iter().map(|b| b.map_or('·', char::from)).collect()
    }

    #[test]
    fn a_serial_number_is_left_out_and_what_a_panel_calls_itself_stays() {
        for kept in [
            "chs_88inch.dev1_rom1.88",
            "turzx_0001_0015",
            "D215-NOR-FL7707N-9.16inch-hor",
            "t113udisp1_R480x480_Ejpg5_Ergb16_Ergb32",
            "{\"width\":480,\"height\":960,\"version\":\"5.3\"}",
        ] {
            assert_eq!(said(kept, None), kept);
        }
        assert_eq!(
            said("VMAXB160462*1920S012345678", None),
            "VMAXB160462*1920··········"
        );
        assert_eq!(
            said("{\"sn\":\"0a-1\",\"w\":1}", None),
            "{\"sn\":\"····\",\"w\":1}"
        );
        assert_eq!(said("{\"sn\":\"a[\u{1}b", None), "{\"sn\":\"····");
        assert_eq!(said("serialNumber = X7Y", None), "serialNumber = ···");
        // (all of it, whatever it begins with; a height before a number is no part of it)
        assert_eq!(
            said("{\"uid\":\"7316A1B2C3D4E5F6\",\"width\":1920}", None),
            "{\"uid\":\"················\",\"width\":1920}"
        );
        assert_eq!(said("{\"uid\":\"kQrt\"}", None), "{\"uid\":\"····\"}");
        assert_eq!(
            said("id=9Z 7316A1B2C3D4E5F6", None),
            "id=9Z ················"
        );
        assert_eq!(said("id AA:BB:CC:DD:EE:FF.", None), "id ·················.");
        // (its own, wherever it turns up, also where it is cut)
        assert_eq!(
            said("hello QX-77a and QX-7", Some("QX-77a")),
            "hello ······ and ····"
        );
        let wide: Vec<u8> = "QX-77a".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(masked(&wide, &forms(Some("QX-77a")))
            .iter()
            .all(Option::is_none));
    }

    #[test]
    fn bytes_that_are_text_are_shown_as_it() {
        let shown = |data: &[u8]| text(&masked(data, &[]));
        assert_eq!(
            shown(b"POST conn 1\r\n\0\0").as_deref(),
            Some("\"POST conn 1\\r\\n\"")
        );
        assert_eq!(shown(&[1, 2, 3, 4, 5, 6, 7]), None);
        // (a head of numbers before it stays one)
        assert_eq!(
            shown(b"\x55\xAA\x63\x01\x06{\"cmd\":\"info\"}").as_deref(),
            Some("55 AA 63 01 06 \"{\"cmd\":\"info\"}\"")
        );
        assert_eq!(shown(b"EEEEEE"), None); // (rev. A's HELLO is no word)
        assert_eq!(hex(&[Some(1), None, Some(0xAB)]), "01 ·· AB");
    }
}
