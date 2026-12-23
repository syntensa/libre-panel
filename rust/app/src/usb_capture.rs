//! `libre-panel usb-capture FILE`: a capture of USB traffic (Wireshark's, with USBPcap or
//! usbmon) read, for an issue about a panel Libre Panel does not drive yet or drives wrongly:
//! which protocol it speaks, how that differs from the known one, or what a developer needs to
//! know of it. The same text as the website's page makes of the file (site/capture); both are
//! lp-usbtrace's. (capture.rs is another matter: the screen, shown on a panel.)

use std::fs::File;

use lp_usbtrace::Refusal;

use crate::doctor::REPORT_FORM;

/// Why the file is no use, in the person's language.
fn refused(why: Refusal) -> String {
    match why {
        Refusal::Empty => lp_i18n::t("The file is empty."),
        Refusal::Network(_) => lp_i18n::t(
            "This is a capture of a network, not of USB: choose USBPcap (Windows) or usbmon \
             (Linux) in Wireshark.",
        ),
        Refusal::Etl => lp_i18n::t(
            "This is a trace of Windows' own (ETL): capture with Wireshark and USBPcap instead.",
        ),
        Refusal::Zip | Refusal::Gzip => lp_i18n::t(
            "The file is packed: unpack it first, or save the capture without compression.",
        ),
        Refusal::Text => lp_i18n::t(
            "This is text, not a capture: save the capture itself in Wireshark, as pcapng or pcap.",
        ),
        Refusal::Other => lp_i18n::t("This is no capture of Wireshark (pcapng or pcap)."),
        Refusal::NoPackets => lp_i18n::t("There is no USB transfer in this capture."),
    }
}

/// The report of the file `args` name, printed; and, beside it, where it goes.
pub fn command(args: &[String]) -> Result<(), String> {
    let [name] = args else {
        return Err("usb-capture: one file is wanted (a capture: pcapng or pcap)".into());
    };
    if name.starts_with("--") {
        return Err(format!("usb-capture: unrecognized argument: {name}"));
    }
    let read = File::open(name).and_then(|mut file| lp_usbtrace::read(&mut file));
    match read {
        Ok(Ok(found)) => {
            print!("{}", found.report);
            // (beside the report, so that `> report.md` holds the report alone)
            eprintln!("\nPut this text into a \"Panel support\" issue: {REPORT_FORM}");
            Ok(())
        }
        Ok(Err(why)) => Err(refused(why)),
        Err(why) => Err(format!("cannot read {name}: {why}")),
    }
}
