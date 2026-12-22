//! What a device says of itself when it is plugged in: its device and configuration
//! descriptors, its strings, and what a HID interface's reports are for.

use crate::usb::Transfer;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub usb: u16,
    pub class: (u8, u8, u8),
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    maker_string: u8,
    product_string: u8,
    serial_string: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub address: u8,
    /// 0 control, 1 isochronous, 2 bulk, 3 interrupt
    pub kind: u8,
    pub most: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub alternate: u8,
    pub class: (u8, u8, u8),
    pub endpoints: Vec<Endpoint>,
}

/// What one HID interface's reports are for, by its report descriptor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usages {
    pub keys: bool,
    pub pointer: bool,
    /// its first usage page
    pub page: u16,
}

/// Everything a device said of itself.
#[derive(Clone, Debug, Default)]
pub struct Descriptors {
    pub device: Option<Device>,
    pub interfaces: Vec<Interface>,
    pub maker: Option<String>,
    pub name: Option<String>,
    /// its serial number: never shown, and blanked wherever else it turns up
    pub serial: Option<String>,
    /// by the interface's number
    pub usages: Vec<(u8, Usages)>,
    strings: Vec<(u8, String)>,
}

fn text(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .chunks_exact(2)
        .map(|two| u16::from_le_bytes([two[0], two[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

fn device(data: &[u8]) -> Option<Device> {
    let d = data.get(..18)?;
    if d[0] < 18 || d[1] != 1 {
        return None;
    }
    let two = |at: usize| u16::from_le_bytes([d[at], d[at + 1]]);
    Some(Device {
        usb: two(2),
        class: (d[4], d[5], d[6]),
        vendor: two(8),
        product: two(10),
        release: two(12),
        maker_string: d[14],
        product_string: d[15],
        serial_string: d[16],
    })
}

fn interfaces(data: &[u8]) -> Vec<Interface> {
    let mut found: Vec<Interface> = Vec::new();
    let mut at = 0;
    while let Some(&length) = data.get(at) {
        let length = usize::from(length);
        let Some(d) = data.get(at..at + length).filter(|_| length >= 2) else {
            break;
        };
        match (d[1], length) {
            (4, 9..) if found.len() < 64 => found.push(Interface {
                number: d[2],
                alternate: d[3],
                class: (d[5], d[6], d[7]),
                endpoints: Vec::new(),
            }),
            (5, 7..) => {
                if let Some(last) = found.last_mut().filter(|i| i.endpoints.len() < 32) {
                    last.endpoints.push(Endpoint {
                        address: d[2],
                        kind: d[3] & 3,
                        most: u16::from_le_bytes([d[4], d[5]]) & 0x7FF,
                    });
                }
            }
            _ => {}
        }
        at += length;
    }
    found
}

/// What a report descriptor's collections are for.
fn usages(data: &[u8]) -> Usages {
    let mut found = Usages::default();
    let (mut page, mut at) = (0u16, 0);
    while let Some(&prefix) = data.get(at) {
        if prefix == 0xFE {
            break; // (a long item: none is in use)
        }
        let size = [0usize, 1, 2, 4][usize::from(prefix & 3)];
        let Some(value) = data.get(at + 1..at + 1 + size) else {
            break;
        };
        let value = value
            .iter()
            .rev()
            .fold(0u32, |n, b| (n << 8) | u32::from(*b));
        match prefix & 0xFC {
            0x04 => {
                page = value as u16;
                if found.page == 0 {
                    found.page = page;
                }
                // (a page of keys anywhere: its reports may be what is typed)
                found.keys |= page == 0x07;
            }
            0x08 => {
                let (page, usage) = match size {
                    4 => ((value >> 16) as u16, value & 0xFFFF),
                    _ => (page, value),
                };
                match (page, usage) {
                    (1, 6 | 7) => found.keys = true,
                    (1, 1 | 2) => found.pointer = true,
                    _ => {}
                }
            }
            _ => {}
        }
        at += 1 + size;
    }
    found
}

impl Descriptors {
    /// What a control transfer tells of the device; whether it was a descriptor.
    pub fn take(&mut self, transfer: &Transfer) -> bool {
        let Some(setup) = transfer.setup.filter(|s| s.asks_descriptor()) else {
            return false;
        };
        let (kind, index) = ((setup.value >> 8) as u8, setup.value as u8);
        let data = transfer.data;
        match (setup.request_type, kind) {
            (0x80, 1) => {
                if let Some(device) = device(data) {
                    self.device = Some(device);
                    self.name_strings();
                }
            }
            (0x80, 2) => {
                // (the first asking gets its head alone, nine bytes)
                let found = interfaces(data);
                if found.len() >= self.interfaces.len() && !found.is_empty() {
                    self.interfaces = found;
                }
            }
            (0x80, 3) if index != 0 && data.len() > 2 && data[1] == 3 => {
                let length = usize::from(data[0]).clamp(2, data.len());
                let said = text(&data[2..length]);
                self.strings.retain(|(n, _)| *n != index);
                if self.strings.len() < 64 {
                    self.strings.push((index, said));
                }
                self.name_strings();
            }
            (0x81, 0x22) => {
                let found = usages(data);
                let number = setup.index as u8;
                self.usages.retain(|(n, _)| *n != number);
                if self.usages.len() < 64 {
                    self.usages.push((number, found));
                }
            }
            _ => {}
        }
        true
    }

    fn name_strings(&mut self) {
        let Some(device) = &self.device else {
            return;
        };
        let string = |index: u8| {
            let found = self.strings.iter().find(|(n, _)| *n == index && index != 0);
            found
                .map(|(_, said)| said.clone())
                .filter(|said| !said.is_empty())
        };
        self.maker = string(device.maker_string).or(self.maker.take());
        self.name = string(device.product_string).or(self.name.take());
        self.serial = string(device.serial_string).or(self.serial.take());
    }

    pub fn ids(&self) -> Option<(u16, u16)> {
        self.device.as_ref().map(|d| (d.vendor, d.product))
    }

    /// The interface an endpoint belongs to.
    pub fn interface_of(&self, endpoint: u8) -> Option<&Interface> {
        self.interfaces
            .iter()
            .find(|i| i.endpoints.iter().any(|e| e.address == endpoint))
    }

    /// Whether interface `number` sends keys or a pointer's moves.
    pub fn sends_input(&self, number: u8) -> bool {
        let boot = self
            .interfaces
            .iter()
            .any(|i| i.number == number && i.class.0 == 3 && matches!(i.class.2, 1 | 2));
        let said = self.usages.iter().find(|(n, _)| *n == number);
        boot || said.is_some_and(|(_, u)| u.keys || u.pointer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_descriptor_says_whether_it_is_keys() {
        // (a boot keyboard's beginning, a mouse's, a maker's own page)
        let keys = usages(&[0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07]);
        assert!(keys.keys && !keys.pointer);
        assert!(usages(&[0x05, 0x01, 0x09, 0x02, 0xA1, 0x01]).pointer);
        let own = usages(&[0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01]);
        assert_eq!((own.keys, own.pointer, own.page), (false, false, 0xFF00));
        // cut short, and a long item: no more of it
        assert_eq!(usages(&[0x05]), Usages::default());
        assert_eq!(usages(&[0xFE, 0x05]), Usages::default());
    }
}
