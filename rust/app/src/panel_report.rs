//! `libre-panel devices --report` and Status → Diagnose → "My panel is not found": what is plugged
//! in, told well enough to see what kind of panel an unknown one is, as a block for an issue
//! (lp_devices::plugged: nothing is sent to a device for it). In English, as the doctor's report
//! is: the project reads it.

use lp_devices::plugged::{block, plugged, Block};
use lp_py::Value;

use crate::doctor::REPORT_FORM;

/// GitHub answers a longer address with an error; the block is then copied instead.
const LONGEST_ADDRESS: usize = 8000;

/// Libre Panel's version and the system, as the doctor's report has them.
pub fn system_line() -> String {
    let (system, release, machine) = crate::settings::platform();
    format!(
        "libre-panel {} (Rust), {system} {release} ({machine})",
        lp_py::VERSION
    )
}

/// What is plugged in, as lines: what could be a panel, or `all`.
pub fn devices(all: bool) -> Block {
    match plugged(&crate::linux_setup::root()) {
        Some(devices) => block(&devices, all),
        None => Block {
            text: "The system does not say what is plugged in on USB.\n".into(),
            listed: 0,
            left_out: 0,
            known: false,
        },
    }
}

/// The whole report, with what it is and of which system.
pub fn report(all: bool) -> (String, Block) {
    let found = devices(all);
    let what = "What is plugged in on USB, as the system lists it (nothing was sent to a device)";
    let text = format!("{}\n{what}\n\n{}", system_line(), found.text);
    (text, found)
}

/// The form for a panel on GitHub, with `fields` filled in as far as an address takes them: the
/// last is left out first.
pub fn form(fields: &[(&str, &str)]) -> String {
    let mut address = REPORT_FORM.to_string();
    for (name, value) in fields {
        let quote = crate::notify::quote_plus;
        let field = format!("&{}={}", quote(name), quote(value));
        if address.len() + field.len() > LONGEST_ADDRESS {
            break;
        }
        address += &field;
    }
    address
}

/// `GET /api/devices` (`?all=1`): the report for the app, and the form with it (`filled`: it fits
/// into the form's address).
pub fn told(all: bool) -> Value {
    let (text, found) = report(all);
    let form = form(&[("devices", &text)]);
    let pairs = [
        ("filled", Value::Bool(form != REPORT_FORM)),
        ("form", Value::Str(form)),
        ("text", Value::Str(text)),
        ("listed", Value::int(found.listed as i64)),
        ("left_out", Value::int(found.left_out as i64)),
    ];
    Value::Dict((pairs.into_iter().map(|(k, v)| (k.to_string(), v))).collect())
}

/// What `libre-panel devices` was asked for: its listing (None), or the report, of `all`.
pub fn asked(args: &[String]) -> Result<Option<bool>, String> {
    let (mut report, mut all) = (false, false);
    for arg in args {
        match arg.as_str() {
            "--report" => report = true,
            "--all" => all = true,
            other => return Err(format!("unrecognized argument: {other}")),
        }
    }
    Ok((report || all).then_some(all))
}

/// The report in a terminal, and where to put it.
pub fn print(all: bool) {
    print!("{}", report(all).0);
    println!(
        "\nPut these lines into a \"Panel support\" issue: {REPORT_FORM}\nWhat helps too: the \
         name of the program the maker has for the panel, a photo of the panel and of the label \
         on its back, its size in inches and in pixels."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_options_are_the_report_and_all() {
        let asked =
            |args: &[&str]| asked(&args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>());
        assert_eq!(asked(&[]), Ok(None));
        assert_eq!(asked(&["--report"]), Ok(Some(false)));
        assert_eq!(asked(&["--report", "--all"]), Ok(Some(true)));
        assert_eq!(asked(&["--all"]), Ok(Some(true)));
        let refused = Err("unrecognized argument: --reports".to_string());
        assert_eq!(asked(&["--reports"]), refused);
    }

    #[test]
    fn the_form_s_address_stays_as_short_as_github_takes_it() {
        assert_eq!(
            form(&[("doctor", "a b"), ("devices", "1. ab12:0c01")]),
            format!("{REPORT_FORM}&doctor=a+b&devices=1.+ab12%3A0c01")
        );
        let long = "\n".repeat(LONGEST_ADDRESS / 3);
        assert_eq!(form(&[("devices", &long)]), REPORT_FORM);
        let short = form(&[("doctor", "a"), ("devices", &long)]);
        assert_eq!(short, format!("{REPORT_FORM}&doctor=a"));
    }
}
