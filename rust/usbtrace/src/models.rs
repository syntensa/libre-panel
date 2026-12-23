//! The catalog of panels, as the app has it: rust/devices' own table, compiled in here a second
//! time, so that a panel added there is known here without a word (lp-devices itself brings
//! the drivers and the pixels, which a web page has no use for).

pub use table::MODELS;

/// A panel's size in inches as the table gives it (lp-devices' Inch).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Inch {
    Int(i64),
    Float(f64),
}

impl std::fmt::Display for Inch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Inch::Int(n) => write!(f, "{n}"),
            Inch::Float(x) => write!(f, "{x}"),
        }
    }
}

/// One panel model, with the fields the table fills (lp-devices' PanelModel; what is not asked
/// for here is there because the table names it).
#[allow(dead_code)]
#[derive(Debug)]
pub struct PanelModel {
    pub id: &'static str,
    pub vendor: &'static str,
    pub name: &'static str,
    pub size_inch: Inch,
    pub native_width: i64,
    pub native_height: i64,
    pub protocol: &'static str,
    pub shape: &'static str,
    pub usb_ids: &'static [(u16, u16)],
    pub serial_numbers: &'static [&'static str],
    pub driver: &'static str,
    pub notes: &'static str,
    pub limits: &'static str,
    pub hidden: [i64; 4],
    pub portrait_clear: Option<[i64; 4]>,
    pub video: bool,
    pub video_range: &'static str,
    pub video_range_seen: bool,
}

impl PanelModel {
    /// `Turing 2.1" round`, as the app calls it.
    pub fn label(&self) -> String {
        let shape = if self.shape == "round" { " round" } else { "" };
        format!("{} {}\"{shape}", self.name, self.size_inch)
    }

    /// Its size, the shorter side first.
    pub fn size(&self) -> (u32, u32) {
        let (w, h) = (self.native_width as u32, self.native_height as u32);
        (w.min(h), w.max(h))
    }
}

#[allow(dead_code)] // (the protocols' names: proto/mod.rs has its own, said for a report)
#[path = "../../devices/src/table.rs"]
mod table;
