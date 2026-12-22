//! The tests' own bus (LP_TEST_BUS): where it names a file, the panels plugged in are those the
//! file lists, in place of what the system lists, and none where it is not there. A line is a
//! model's id for a panel on USB, or a port, "=" and a model's id for one on a serial port
//! ("COM7=turing-3.5"); a USB screen another program has open has " held" after its id
//! ("lianli-universal-8.8 held": opening it is refused as the system refuses it). The file is
//! read each time the bus is asked, so a test can plug one in and pull it out while the app runs
//! (as the Python app's tests make up its bus in its process).

use crate::models::{find_model, PanelModel};
use crate::serial::PortInfo;
use crate::usb::Found;

/// What is plugged in, where the tests make up the bus: (port, model) for each line.
fn plugged() -> Option<Vec<(Option<String>, &'static PanelModel)>> {
    Some(listed()?.into_iter().map(|(port, model, _)| (port, model)).collect())
}

/// Each line's port, model and whether another program has it open (" held").
fn listed() -> Option<Vec<(Option<String>, &'static PanelModel, bool)>> {
    // (believed only where no program without this program's rights can have set it: rights)
    let file = crate::rights::believed_var_os("LP_TEST_BUS")?;
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut found = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (port, id) = match line.split_once('=') {
            Some((port, id)) => (Some(port.trim().to_string()), id.trim()),
            None => (None, line),
        };
        let (id, held) = match id.strip_suffix(" held") {
            Some(id) => (id.trim(), true),
            None => (id, false),
        };
        if let Some(model) = find_model(id) {
            found.push((port, model, held));
        }
    }
    Some(found)
}

/// The USB devices of the tests' bus, as usb::list makes them (every panel that is not on a
/// port, of the vendor `vendor`).
pub(crate) fn usb(vendor: u16) -> Option<Vec<Found>> {
    let plugged = plugged()?;
    let mut found = Vec::new();
    for (port, model) in plugged {
        let Some(&(vid, pid)) = model.usb_ids.first() else {
            continue;
        };
        if port.is_none() && vid == vendor {
            let address = u8::try_from(found.len() + 1).unwrap_or(u8::MAX);
            found.push(Found {
                pid,
                bus: "test".into(),
                busnum: None,
                address,
                ports: vec![address],
            });
        }
    }
    Some(found)
}

/// Whether the tests' bus has the USB screen of these ids held by another program; None where
/// the tests make up no bus.
pub(crate) fn held(vendor: u16, product: u16) -> Option<bool> {
    let listed = listed()?;
    Some(listed.iter().any(|(port, model, held)| {
        *held && port.is_none() && model.usb_ids.first() == Some(&(vendor, product))
    }))
}

/// The ids of every device of the tests' bus, as usb::all_ids lists them.
pub(crate) fn ids() -> Option<Vec<(u16, u16)>> {
    let plugged = plugged()?;
    Some(
        plugged
            .iter()
            .filter_map(|(_, model)| model.usb_ids.first().copied())
            .collect(),
    )
}

/// The devices of the tests' bus, as plugged::plugged has them: their ids and serial numbers.
pub(crate) fn devices() -> Option<Vec<crate::plugged::Device>> {
    let made = |(_, model): (_, &'static PanelModel)| {
        let &(vid, pid) = model.usb_ids.first()?;
        Some(crate::plugged::Device {
            vid,
            pid,
            serial: model.serial_numbers.first().map(|s| (*s).to_string()),
            ..Default::default()
        })
    };
    Some(plugged()?.into_iter().filter_map(made).collect())
}

/// The serial ports of the tests' bus, as serial::ports lists them.
pub(crate) fn ports() -> Option<Vec<PortInfo>> {
    let plugged = plugged()?;
    Some(
        plugged
            .into_iter()
            .filter_map(|(port, model)| {
                let device = port?;
                let ids = model.usb_ids.first().copied();
                Some(PortInfo {
                    device,
                    vid: ids.map(|(vid, _)| vid),
                    pid: ids.map(|(_, pid)| pid),
                    serial_number: model.serial_numbers.first().map(|s| (*s).to_string()),
                    description: "n/a".to_string(),
                })
            })
            .collect(),
    )
}
