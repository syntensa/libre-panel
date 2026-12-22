//! A serial port on USB (its class' own requests): the speed it is set to, the lines that say it
//! is open. None of it is a panel's protocol, and yet it is how some panels are woken.

use crate::usb::{Setup, Transfer};

/// The speed and the form of what goes over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coding {
    pub baud: u32,
    stop: u8,
    parity: u8,
    bits: u8,
}

const GET_CODING: (u8, u8) = (0xA1, 0x21);
const SET_CODING: (u8, u8) = (0x21, 0x20);
const SET_LINES: (u8, u8) = (0x21, 0x22);
const SEND_BREAK: (u8, u8) = (0x21, 0x23);

fn request(setup: &Setup) -> (u8, u8) {
    (setup.request_type, setup.request)
}

impl Coding {
    fn read(data: &[u8]) -> Option<Coding> {
        let baud = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
        let at = |n: usize| data.get(n).copied().unwrap_or(0);
        Some(Coding {
            baud,
            stop: at(4),
            parity: at(5),
            bits: at(6),
        })
    }

    /// `115,200 baud, 8N1`; the form only where it is set at all.
    pub fn words(&self) -> String {
        let baud = crate::report::thousands(u64::from(self.baud));
        let parity = ["N", "O", "E", "M", "S"].get(usize::from(self.parity));
        let stop = ["1", "1.5", "2"].get(usize::from(self.stop));
        match (self.bits, parity, stop) {
            (5..=16, Some(parity), Some(stop)) => {
                format!("{baud} baud, {}{parity}{stop}", self.bits)
            }
            _ => format!("{baud} baud"),
        }
    }
}

/// `DTR 1, RTS 0`.
fn lines_words(lines: u16) -> String {
    format!("DTR {}, RTS {}", lines & 1, lines >> 1 & 1)
}

/// What a port was set to.
#[derive(Clone, Debug, Default)]
pub struct Port {
    /// the settings, each once, in the order they came (the first few)
    set: Vec<Coding>,
    now: Option<Coding>,
    lines: Option<u16>,
    /// what it said of itself before it was set
    own: Option<Coding>,
    /// what held when data last went to it
    held: (Option<Coding>, Option<u16>),
    data: bool,
    /// how often it was opened (its lines raised), and when first and last
    pub opened: u64,
    first: i64,
    last: i64,
}

impl Port {
    pub fn take(&mut self, transfer: &Transfer) {
        let Some(setup) = &transfer.setup else {
            if !transfer.is_in() && transfer.length > 0 {
                self.held = (self.now, self.lines);
                self.data = true;
            }
            return;
        };
        match request(setup) {
            SET_CODING => {
                self.now = Coding::read(transfer.data).or(self.now);
                if let Some(now) = self.now {
                    let known = self.set.iter().any(|c| c.baud == now.baud);
                    if !known && self.set.len() < 4 {
                        self.set.push(now);
                    }
                }
            }
            GET_CODING if self.now.is_none() && self.own.is_none() => {
                self.own = Coding::read(transfer.data);
            }
            SET_LINES => {
                let raised = setup.value & 3 != 0 && self.lines.unwrap_or(0) & 3 == 0;
                if raised {
                    if self.opened == 0 {
                        self.first = transfer.at;
                    }
                    self.last = transfer.at;
                    self.opened += 1;
                }
                self.lines = Some(setup.value);
            }
            _ => {}
        }
    }

    /// The report's line: what was set when data went; where none went, all that was set.
    pub fn words(&self) -> String {
        if self.data {
            let coding = self.held.0.map(|c| c.words());
            let lines = self.held.1.map(lines_words);
            let both: Vec<String> = coding.into_iter().chain(lines).collect();
            return both.join(", ");
        }
        let set: Vec<String> = self
            .set
            .iter()
            .map(|c| match self.own {
                // (Windows gives a port back what it answered before)
                Some(own) if own.baud == c.baud => {
                    format!("{} (what the port itself answers)", c.words())
                }
                _ => c.words(),
            })
            .collect();
        match (set.is_empty(), self.own) {
            (false, _) => format!("set to {}", set.join(", then to ")),
            (true, Some(own)) => format!("not set; it answers {}", own.words()),
            (true, None) => String::new(),
        }
    }

    /// `opened and closed 52 times, every 1.04 s`.
    pub fn opened_words(&self) -> String {
        match self.opened {
            0 => String::new(),
            1 => "opened once".into(),
            n => format!(
                "opened and closed {n} times, about every {:.1} s",
                self.last.saturating_sub(self.first) as f64 / 1e9 / (n - 1) as f64
            ),
        }
    }
}

/// Whether a request sets a device up and says nothing to it: a serial port's, a HID device's
/// idle rate.
pub fn is_setting(setup: &Setup) -> bool {
    setup.is_standard()
        || setup.request_type & 0xE0 == 0xA0
        || matches!(
            request(setup),
            SET_CODING | SET_LINES | SEND_BREAK | (0x21, 0x0A | 0x0B)
        )
}

/// What a request of a serial port's is, for the list of the first exchanges.
pub fn note(setup: &Setup, data: &[u8]) -> Option<String> {
    let coding = || Coding::read(data).map_or(String::new(), |c| format!(": {}", c.words()));
    Some(match request(setup) {
        GET_CODING => format!("the port is asked its speed{}", coding()),
        SET_CODING => format!("the port's speed is set{}", coding()),
        SET_LINES => format!("the port's lines are set: {}", lines_words(setup.value)),
        _ => return None,
    })
}

/// Whether what came in is a serial port's word on its lines (its class' notification, over
/// the interrupt endpoint), not an answer of what is behind it.
pub fn is_notice(data: &[u8]) -> bool {
    data.len() >= 8 && data[..2] == [0xA1, 0x20]
}
