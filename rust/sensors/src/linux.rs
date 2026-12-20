//! Linux sensors, read without root: the kernel's hwmon chips, the graphics card, the power
//! (sensors/linux.py).
//!
//! - **Temperatures and fans** of every hwmon chip: the processor (k10temp, coretemp,
//!   zenpower), the mainboard's Super I/O chip (nct6775, it87, ...: `fan.lpc.fan_1` as
//!   Windows names it), the board's embedded controller (asus_ec_sensors), NVMe and SATA
//!   drives (nvme, drivetemp) and the memory modules (spd5118, jc42: `mem.temp`). The keys
//!   are those the psutil source always gave (`temp.k10temp.tctl`); `cpu.temp` and
//!   `mem.temp` repeat the one that counts.
//! - **The processor's power** (`cpu.power`) from the energy counters of RAPL, where the user
//!   may read them (`libre-panel system-setup --linux` can allow it), else from the chips
//!   that report it (zenpower, fam15h_power, amd_energy).
//! - **The graphics card** (`gpu.*`): AMD's amdgpu driver (temperature edge, junction and
//!   memory, fan, power, clocks, load, video memory), Intel's i915 and xe (power, clock,
//!   temperatures where the driver has them), NVIDIA's proprietary driver through NVML. A PC
//!   with more than one card has the same readings of each other card as `gpu2.*`, `gpu3.*`
//!   ..., with its name (`gpu2.name`), in the order gpus::others gives.
//!
//! Reading is cheap: the files are found once, a rescan every few seconds finds chips that
//! appear (a module loaded by `system-setup`, a USB cooler), and a reading is one tiny file.
//! What can take long or wake something (drives, memory on the SMBus) is read by a thread of
//! its own, and a card that is powered down to save energy is left alone.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use lp_py::Value;
use lp_render::Reading;

use crate::gpus::{self, Card};
use crate::hardware::Adapter;
use crate::hwmon::{self, Channel, Chip, ChipKind, Item};
use crate::hwnames::tidy_gpu;
use crate::lhm::Readings;
use crate::nvml::{self, Nvml};
use crate::rapl::{self, Joules};
use crate::service::{wanted, Wanted};
use crate::sysfs::read_text;

/// chips come and go: a module loaded, a cooler plugged in
pub const RESCAN_SECONDS: f64 = 10.0;
/// how often the drives' and the memory's temperatures are read
pub const SLOW_SECONDS: f64 = 5.0;
/// an older reading of those is dropped, not shown standing still
pub const SLOW_FRESH: f64 = 30.0;
/// the first reading waits this long for the slow ones
pub const FIRST_PASS_SECONDS: f64 = 0.25;
const MIB: f64 = 1024.0 * 1024.0;

// Where cpu.temp comes from: the chips in order, and in them the sensors in order ("" is a
// sensor without a label). Tdie is the temperature of the die where a chip gives Tctl as
// well, which on some processors has an offset added to it. After the chips the thermal
// zones: where no chip has a temperature.
const CPU_TEMP_CHIPS: [&str; 8] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "zenpower3",
    "cpu_thermal",
    "cpu-thermal",
    "x86_pkg_temp",
    "acpitz",
];
const CPU_TEMP_LABELS: [&str; 4] = ["Package id 0", "Tdie", "Tctl", ""];
/// chips with power channels of their own
const POWER_CHIPS: [&str; 3] = ["zenpower", "zenpower3", "fam15h_power"];

/// The channels of a card's hwmon chip that make its `gpu.*` (`gpu2.*` ...) readings.
#[derive(Clone, Debug)]
struct GpuChannels {
    temp: Option<Channel>,
    hotspot: Option<Channel>,
    memory_temp: Option<Channel>,
    fan: Option<Channel>,
    pwm: Option<Channel>,
    power: Option<Channel>,
    /// a card that counts energy (Intel's) instead of telling power
    energy: Option<Joules>,
    clock: Option<Channel>,
    memory_clock: Option<Channel>,
}

fn gpu_channels(chip: &Chip) -> GpuChannels {
    let first = |kind: &str| chip.of(kind).first().map(|channel| (*channel).clone());
    let labelled = |kind: &str, labels: &[&str]| chip.labelled(kind, labels).cloned();
    GpuChannels {
        temp: labelled("temp", &["edge", "gpu", "pkg", "core", ""]).or_else(|| first("temp")),
        hotspot: labelled("temp", &["junction", "hotspot", "hot spot"]),
        memory_temp: labelled("temp", &["mem", "vram", "memory"]),
        fan: first("fan"),
        pwm: first("pwm"),
        power: first("power"),
        energy: first("energy").map(|energy| {
            Joules::new(vec![rapl::Counter {
                path: energy.path,
                wrap: 0,
            }])
        }),
        clock: labelled("freq", &["sclk", "gfx"]).or_else(|| first("freq")),
        memory_clock: labelled("freq", &["mclk", "mem"]),
    }
}

/// What a card's keys and labels start with: "gpu" and "GPU" for the chosen one, "gpu2" and
/// "GPU 2" for the next ...
#[derive(Clone, Debug)]
struct Named {
    prefix: String,
    called: String,
}

impl Named {
    fn of(number: usize) -> Named {
        match number {
            1 => Named {
                prefix: "gpu".into(),
                called: "GPU".into(),
            },
            number => Named {
                prefix: format!("gpu{number}"),
                called: format!("GPU {number}"),
            },
        }
    }

    /// "gpu.load", "gpu2.load"
    fn key(&self, what: &str) -> String {
        format!("{}.{what}", self.prefix)
    }

    /// "GPU load", "GPU 2 load"
    fn label(&self, what: &str) -> String {
        format!("{} {what}", self.called)
    }
}

/// A card the readings come from: the chosen one (`gpu.*`) or another (`gpu2.*` ...).
#[derive(Clone, Debug)]
struct Graphics {
    /// its place in the plan's cards
    card: usize,
    named: Named,
    /// its hwmon chip's
    channels: Option<GpuChannels>,
    /// its name for a panel, as the hardware source names the cards (the others' only: the
    /// chosen card's is the hardware source's own `gpu.name`)
    name: Option<String>,
}

/// What a scan looks at to see whether anything is new.
#[derive(Clone, Debug, Default, PartialEq)]
struct Signature {
    chips: Vec<(PathBuf, String, usize)>,
    cards: Vec<(String, String, String)>,
    library: bool,
    prefer: String,
    counters: Vec<PathBuf>,
}

/// What the last scan found: the chips with their keys, and where the `cpu.*` and `gpu.*`
/// (`gpu2.*` ...) readings come from. Replaced as a whole, so that a reading never sees half of
/// one.
#[derive(Default)]
struct Plan {
    signature: Option<Signature>,
    chips: Vec<Chip>,
    items: Vec<Item>,
    /// places in `items`
    fast: Vec<usize>,
    slow: Vec<usize>,
    /// the slow ones' names (drive models)
    names: HashMap<String, String>,
    keys: HashMap<Channel, String>,
    cpu_temp: Option<usize>,
    memory: Vec<usize>,
    cards: Vec<Card>,
    /// the cards the readings come from: the one of the gpu.* readings first, then the others
    graphics: Vec<Graphics>,
    nvidia: Vec<(usize, nvml::Device)>,
    /// the processor's power from RAPL ...
    package_power: Option<Joules>,
    /// ... or from amd_energy's sockets ...
    socket_power: Option<Joules>,
    /// ... or from a chip that tells it
    chip_power: Vec<Channel>,
}

/// The sensor behind cpu.temp: the first processor chip there is, and its package sensor.
fn cpu_temp_item(items: &[Item], chips: &[Chip]) -> Option<usize> {
    for chip_name in CPU_TEMP_CHIPS {
        let found: Vec<usize> = (0..items.len())
            .filter(|n| chips[items[*n].chip].name == chip_name && items[*n].channel.kind == "temp")
            .collect();
        if found.is_empty() {
            continue;
        }
        for label in CPU_TEMP_LABELS {
            let label = lp_py::lower(label);
            let labelled = found
                .iter()
                .find(|n| lp_py::lower(&items[**n].channel.label) == label);
            if let Some(n) = labelled {
                return Some(*n);
            }
        }
        return Some(found[0]);
    }
    None
}

/// What the app and `libre-panel sensors` say about the source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub chips: usize,
    pub temperatures: usize,
    pub fans: usize,
    /// the driver of the card the gpu.* readings come from
    pub graphics: Option<String>,
    /// NVIDIA's library answers
    pub nvml: bool,
    /// "RAPL", "chip" or nothing
    pub cpu_power: Option<&'static str>,
}

/// What the thread of the slow ones and the source share.
struct Shared {
    /// the slow items of the plan, each with whether its chip is drivetemp
    items: Mutex<Vec<(Item, bool)>>,
    /// key -> (when read, value)
    found: Mutex<HashMap<String, (f64, f64)>>,
    /// the slow thread has read once
    first: (Mutex<bool>, Condvar),
    stop: (Mutex<bool>, Condvar),
    wanted: Wanted,
    began: Instant,
}

impl Shared {
    fn stopped(&self) -> bool {
        self.stop.0.lock().map(|stop| *stop).unwrap_or(true)
    }

    /// One round over the drives and memory modules (the thread makes one every few
    /// seconds). A drive in standby may wake up when it is asked, so SATA drives are read
    /// only while a theme shows them.
    fn read_slow(&self) {
        let items = self.items.lock().map(|items| items.clone());
        for (item, drive) in items.unwrap_or_default() {
            if self.stopped() {
                return;
            }
            let value = match drive && !wanted(&self.wanted.keys(), &item.key) {
                true => None,
                false => item.read(),
            };
            if let Ok(mut found) = self.found.lock() {
                match value {
                    None => found.remove(&item.key),
                    Some(value) => {
                        found.insert(item.key, (self.began.elapsed().as_secs_f64(), value))
                    }
                };
            }
        }
    }

    fn run(&self) {
        while !self.stopped() {
            self.read_slow();
            if let Ok(mut first) = self.first.0.lock() {
                *first = true;
            }
            self.first.1.notify_all();
            let Ok(stop) = self.stop.0.lock() else {
                return;
            };
            let wait = Duration::from_secs_f64(SLOW_SECONDS);
            if self
                .stop
                .1
                .wait_timeout_while(stop, wait, |stop| !*stop)
                .is_ok_and(|(stop, _)| *stop)
            {
                return;
            }
        }
    }
}

/// Gives NVIDIA's library, started; none where there is none.
pub type Opener = Box<dyn Fn() -> Option<Arc<Nvml>> + Send>;
/// Gives the cards by the names `gpu.name` gives them: their PCI slots tie a name to the
/// folders of the kernel, so that the readings are those of the card that is named.
pub type Adapters = Box<dyn Fn() -> Vec<Adapter> + Send>;

/// Temperatures, fans, power, clocks and video memory of this Linux PC; see the module.
pub struct LinuxSource {
    root: PathBuf,
    opener: Opener,
    adapters: Adapters,
    prefer: String,
    use_nvml: bool,
    plan: Plan,
    scanned_at: Option<f64>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl LinuxSource {
    /// `prefer`: `gpu` under `[sensors.linux]` (or, as everywhere else, under
    /// `[sensors.librehardwaremonitor]`) picks the card by a part of its name; `nvidia`:
    /// `[sensors.linux] nvidia`, "off" for no NVML.
    pub fn new(prefer: &str, nvidia: &str, wanted: Wanted) -> LinuxSource {
        let adapters = || crate::hardware::scan().adapters.clone();
        LinuxSource::at(
            Path::new("/"),
            prefer,
            nvidia,
            wanted,
            Box::new(nvml::shared),
            Box::new(adapters),
        )
    }

    /// The source of a machine laid out in a folder, with a library and names of its own.
    pub fn at(
        root: &Path,
        prefer: &str,
        nvidia: &str,
        wanted: Wanted,
        opener: Opener,
        adapters: Adapters,
    ) -> LinuxSource {
        LinuxSource {
            root: root.to_path_buf(),
            opener,
            adapters,
            prefer: lp_py::strip(prefer).to_string(),
            use_nvml: lp_py::lower(lp_py::strip(nvidia)) != "off",
            plan: Plan::default(),
            scanned_at: None,
            shared: Arc::new(Shared {
                items: Mutex::new(Vec::new()),
                found: Mutex::new(HashMap::new()),
                first: (Mutex::new(false), Condvar::new()),
                stop: (Mutex::new(false), Condvar::new()),
                wanted,
                began: Instant::now(),
            }),
            thread: None,
        }
    }

    // -- finding what there is ---------------------------------------------------------

    /// Look at the chips and cards again; the plan is replaced if anything is new.
    pub fn scan(&mut self, now: f64) {
        self.scanned_at = Some(now);
        let mut chips = hwmon::scan(&self.root);
        if !chips.iter().any(|chip| !chip.of("temp").is_empty()) {
            chips.extend(hwmon::thermal_zones(&self.root));
        }
        let cards = gpus::find_cards(&self.root);
        let library = self.library(&cards);
        let counters = rapl::package_counters(&self.root);
        let signature = Signature {
            chips: chips
                .iter()
                .map(|chip| (chip.path.clone(), chip.name.clone(), chip.channels.len()))
                .collect(),
            cards: cards
                .iter()
                .map(|card| (card.slot.clone(), card.driver.clone(), card.hwmon.clone()))
                .collect(),
            library: library.is_some(),
            prefer: self.prefer.clone(),
            counters: counters
                .iter()
                .map(|counter| counter.path.clone())
                .collect(),
        };
        if self.plan.signature.as_ref() != Some(&signature) {
            self.plan = self.make_plan(signature, chips, cards, library, counters);
            self.start_slow();
        }
    }

    fn make_plan(
        &self,
        signature: Signature,
        chips: Vec<Chip>,
        cards: Vec<Card>,
        library: Option<Arc<Nvml>>,
        counters: Vec<rapl::Counter>,
    ) -> Plan {
        let items = hwmon::name_items(&chips);
        let places = |slow: bool| -> Vec<usize> {
            (0..items.len())
                .filter(|n| chips[items[*n].chip].slow() == slow)
                .collect()
        };
        let (fast, slow) = (places(false), places(true));
        let names = slow
            .iter()
            .map(|n| (items[*n].key.clone(), slow_name(&items[*n], &chips)))
            .collect();
        let keys = items
            .iter()
            .map(|item| (item.channel.clone(), item.key.clone()))
            .collect();
        let memory = (0..items.len())
            .filter(|n| {
                chips[items[*n].chip].kind() == ChipKind::Memory && items[*n].channel.kind == "temp"
            })
            .collect();
        let adapters = (self.adapters)();
        let card = gpus::primary(&cards, &adapters, &self.prefer)
            .and_then(|best| cards.iter().position(|card| std::ptr::eq(card, best)));
        let channels = |n: usize| {
            Some(cards[n].hwmon.as_str())
                .filter(|folder| !folder.is_empty())
                .and_then(|folder| chips.iter().find(|chip| chip.folder() == folder))
                .map(gpu_channels)
        };
        let mut graphics: Vec<Graphics> = card
            .map(|n| Graphics {
                card: n,
                named: Named::of(1),
                channels: channels(n),
                name: None,
            })
            .into_iter()
            .collect();
        for (place, n) in gpus::others(&cards, card).into_iter().enumerate() {
            let slot = cards[n].slot.as_str();
            let name = adapters
                .iter()
                .find(|adapter| !slot.is_empty() && adapter.slot == slot)
                .map(|adapter| tidy_gpu(&adapter.name))
                .filter(|name| !name.is_empty());
            graphics.push(Graphics {
                card: n,
                named: Named::of(place + 2),
                channels: channels(n),
                name,
            });
        }
        let mut nvidia = Vec::new();
        if let Some(library) = &library {
            let mine = (0..cards.len())
                .filter(|n| cards[*n].vendor == gpus::NVIDIA && cards[*n].driver == "nvidia");
            for (index, n) in mine.enumerate() {
                let by_slot = match cards[n].slot.as_str() {
                    "" => None,
                    slot => library.by_slot(slot),
                };
                // (the library lists them in bus order)
                if let Some(device) = by_slot.or_else(|| library.by_index(index as u32)) {
                    nvidia.push((n, device));
                }
            }
        }
        let sockets: Vec<rapl::Counter> = chips
            .iter()
            .filter(|chip| chip.name == "amd_energy")
            .flat_map(|chip| chip.of("energy"))
            .filter(|channel| lp_py::lower(&channel.label).starts_with("esocket"))
            .map(|channel| rapl::Counter {
                path: channel.path.clone(),
                wrap: 0,
            })
            .collect();
        let chip_power = chips
            .iter()
            .filter(|chip| POWER_CHIPS.contains(&chip.name.as_str()))
            .flat_map(|chip| chip.of("power"))
            .cloned()
            .collect();
        Plan {
            signature: Some(signature),
            cpu_temp: cpu_temp_item(&items, &chips),
            fast,
            slow,
            names,
            keys,
            memory,
            graphics,
            nvidia,
            package_power: (!counters.is_empty()).then(|| Joules::new(counters)),
            socket_power: (!sockets.is_empty()).then(|| Joules::new(sockets)),
            chip_power,
            chips,
            items,
            cards,
        }
    }

    /// NVIDIA's library, asked for only where the proprietary driver runs a card that is on
    /// (starting the library would wake a card that sleeps).
    fn library(&self, cards: &[Card]) -> Option<Arc<Nvml>> {
        let awake = cards.iter().any(|card| {
            card.vendor == gpus::NVIDIA && card.driver == "nvidia" && !gpus::suspended(card)
        });
        if !self.use_nvml || !awake {
            return None;
        }
        (self.opener)()
    }

    // -- the thread of the slow ones ---------------------------------------------------

    fn start_slow(&mut self) {
        let slow: Vec<(Item, bool)> = self
            .plan
            .slow
            .iter()
            .map(|n| {
                let item = self.plan.items[*n].clone();
                let drive = self.plan.chips[item.chip].name == "drivetemp";
                (item, drive)
            })
            .collect();
        let none = slow.is_empty();
        if let Ok(mut items) = self.shared.items.lock() {
            *items = slow;
        }
        if none || self.shared.stopped() {
            return;
        }
        if self
            .thread
            .as_ref()
            .is_none_or(|thread| thread.is_finished())
        {
            let shared = self.shared.clone();
            self.thread = std::thread::Builder::new()
                .name("sensors-linux".into())
                .spawn(move || shared.run())
                .ok();
        }
    }

    // -- reading -----------------------------------------------------------------------

    pub fn read(&mut self) -> Readings {
        let now = self.shared.began.elapsed().as_secs_f64();
        self.read_at(now)
    }

    /// The readings at `now`, seconds on the source's clock.
    pub fn read_at(&mut self, now: f64) -> Readings {
        if self.scanned_at.is_none_or(|at| now - at >= RESCAN_SECONDS) {
            self.scan(now);
        }
        if !self.plan.slow.is_empty() && self.thread.is_some() {
            if let Ok(first) = self.shared.first.0.lock() {
                let wait = Duration::from_secs_f64(FIRST_PASS_SECONDS);
                let _ = self
                    .shared
                    .first
                    .1
                    .wait_timeout_while(first, wait, |first| !*first);
            }
        }
        let mut out = Readings::new();
        self.chips(&mut out);
        self.slow_readings(&mut out, now);
        self.temperatures(&mut out);
        self.power(&mut out, now);
        self.graphics(&mut out, now);
        out
    }

    /// Every temperature and fan, each under the key of its own.
    fn chips(&self, out: &mut Readings) {
        let plan = &self.plan;
        // (asking a card that is off would switch it on)
        let asleep: Vec<&str> = plan
            .cards
            .iter()
            .filter(|card| !card.hwmon.is_empty() && gpus::suspended(card))
            .map(|card| card.hwmon.as_str())
            .collect();
        for n in &plan.fast {
            let item = &plan.items[*n];
            if asleep.contains(&plan.chips[item.chip].folder().as_str()) {
                continue;
            }
            put(out, &item.key, item.read(), item.unit, &item.name);
        }
    }

    /// What the thread of the slow ones read last, unless that is too long ago.
    fn slow_readings(&self, out: &mut Readings, now: f64) {
        let found = self.shared.found.lock().map(|found| found.clone());
        let found = found.unwrap_or_default();
        for n in &self.plan.slow {
            let item = &self.plan.items[*n];
            if let Some((stamp, value)) = found.get(&item.key) {
                if now - stamp <= SLOW_FRESH {
                    put(
                        out,
                        &item.key,
                        Some(*value),
                        item.unit,
                        &self.plan.names[&item.key],
                    );
                }
            }
        }
    }

    fn temperatures(&self, out: &mut Readings) {
        let plan = &self.plan;
        if let Some(n) = plan.cpu_temp {
            alias(out, "cpu.temp", "CPU temperature", Some(&plan.items[n].key));
        }
        let mut top: Option<(&str, f64)> = None;
        for n in &plan.memory {
            let key = plan.items[*n].key.as_str();
            if let Some(Value::Float(value)) = out.get(key).map(|reading| &reading.value) {
                if top.is_none_or(|(_, best)| *value > best) {
                    top = Some((key, *value));
                }
            }
        }
        if let Some((key, value)) = top {
            let reading = Reading {
                unit: "°C".into(),
                label: "Memory temperature".into(),
                origin: key.to_string(),
                ..Reading::of(Value::Float(value))
            };
            out.insert("mem.temp".into(), reading);
        }
    }

    /// The processor's power: RAPL, else the sockets of amd_energy, else a chip's own.
    fn power(&mut self, out: &mut Readings, now: f64) {
        let plan = &mut self.plan;
        let mut watts = plan
            .package_power
            .as_mut()
            .and_then(|power| power.watts(now));
        if watts.is_none() {
            watts = plan
                .socket_power
                .as_mut()
                .and_then(|power| power.watts(now));
        }
        if watts.is_none() && !plan.chip_power.is_empty() {
            let values: Option<Vec<f64>> = plan.chip_power.iter().map(Channel::read).collect();
            watts = values.map(|values| values.into_iter().fold(0.0, |sum, value| sum + value));
        }
        put(out, "cpu.power", watts, "W", "CPU power");
    }

    // -- the graphics card -------------------------------------------------------------

    /// The chosen card's readings, then each other card's: NVIDIA's through the library (each
    /// card's temperature and fan under keys of its own as well), the others' from their hwmon
    /// chip and the driver's files. A card that sleeps is not asked: it has no readings then.
    fn graphics(&mut self, out: &mut Readings, now: f64) {
        let plan = &mut self.plan;
        for (number, (n, device)) in plan.nvidia.iter().enumerate() {
            if gpus::suspended(&plan.cards[*n]) {
                continue;
            }
            let values = device.read();
            nvidia_raw(out, number, &values);
            if let Some(gpu) = plan.graphics.iter().find(|gpu| gpu.card == *n) {
                nvidia_main(out, &gpu.named, number, &values);
            }
        }
        for gpu in &mut plan.graphics {
            let named = &gpu.named;
            if let Some(name) = &gpu.name {
                let reading = Reading {
                    label: named.called.clone(),
                    ..Reading::of(Value::Str(name.clone()))
                };
                out.insert(named.key("name"), reading);
            }
            let card = &plan.cards[gpu.card];
            if plan.nvidia.iter().any(|(n, _)| *n == gpu.card) || gpus::suspended(card) {
                continue;
            }
            if let Some(channels) = &mut gpu.channels {
                hwmon_graphics(channels, named, &plan.keys, out, now);
            }
            if card.driver == "amdgpu" {
                let load = gpus::busy_percent(card);
                put(out, &named.key("load"), load, "%", &named.label("load"));
                if let Some((used, total)) = gpus::video_memory(card) {
                    let (used, total) = (used as f64, total as f64);
                    put(
                        out,
                        &named.key("mem.used"),
                        Some(used / MIB),
                        "MB",
                        &named.label("memory used"),
                    );
                    put(
                        out,
                        &named.key("mem.total"),
                        Some(total / MIB),
                        "MB",
                        &named.label("memory"),
                    );
                    put(
                        out,
                        &named.key("mem.load"),
                        Some(100.0 * used / total),
                        "%",
                        &named.label("memory"),
                    );
                }
            }
            let freq = named.key("freq");
            if !out.contains_key(&freq) {
                // Intel's drivers keep the clock in the card's folder
                put(
                    out,
                    &freq,
                    gpus::clock_mhz(card),
                    "MHz",
                    &named.label("clock"),
                );
            }
        }
    }

    pub fn status(&self) -> Status {
        let plan = &self.plan;
        let count = |kind: &str| plan.items.iter().filter(|i| i.channel.kind == kind).count();
        Status {
            chips: plan.chips.len(),
            temperatures: count("temp"),
            fans: count("fan"),
            graphics: plan
                .graphics
                .first()
                .map(|gpu| plan.cards[gpu.card].driver.clone()),
            nvml: !plan.nvidia.is_empty(),
            cpu_power: if plan.package_power.is_some() {
                Some("RAPL")
            } else if plan.socket_power.is_some() || !plan.chip_power.is_empty() {
                Some("chip")
            } else {
                None
            },
        }
    }

    pub fn close(&mut self) {
        if let Ok(mut stop) = self.shared.stop.0.lock() {
            *stop = true;
        }
        self.shared.stop.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for LinuxSource {
    fn drop(&mut self) {
        self.close();
    }
}

/// A drive is named by what it is, its model, as Windows does; the kernel tells it.
fn slow_name(item: &Item, chips: &[Chip]) -> String {
    let chip = &chips[item.chip];
    if chip.kind() != ChipKind::Drive {
        return item.name.clone();
    }
    let text = |path: PathBuf| read_text(&path).filter(|text| !text.is_empty());
    let model =
        text(chip.base.join("device").join("model")).or_else(|| text(chip.base.join("model")));
    let Some(model) = model else {
        return item.name.clone();
    };
    let label = &item.channel.label;
    if !label.is_empty() && lp_py::lower(label) != "composite" {
        format!("{model} {label}")
    } else {
        model
    }
}

fn put(out: &mut Readings, key: &str, value: Option<f64>, unit: &str, label: &str) {
    if let Some(value) = value {
        let reading = Reading {
            unit: unit.into(),
            label: label.into(),
            ..Reading::of(Value::Float(value))
        };
        out.insert(key.to_string(), reading);
    }
}

/// `key` repeats the reading `source` under a friendlier name; lists show it once.
fn alias(out: &mut Readings, key: &str, label: &str, source: Option<&String>) {
    let Some(source) = source else {
        return;
    };
    if let Some(reading) = out.get(source) {
        let reading = Reading {
            unit: reading.unit.clone(),
            label: label.into(),
            origin: source.clone(),
            ..Reading::of(reading.value.clone())
        };
        out.insert(key.to_string(), reading);
    }
}

fn hwmon_graphics(
    channels: &mut GpuChannels,
    named: &Named,
    keys: &HashMap<Channel, String>,
    out: &mut Readings,
    now: f64,
) {
    for (key, label, channel) in [
        ("temp", "temperature", &channels.temp),
        ("hotspot", "hot spot", &channels.hotspot),
        ("mem.temp", "memory temperature", &channels.memory_temp),
        ("fan", "Fan", &channels.fan),
    ] {
        if let Some(channel) = channel {
            alias(out, &named.key(key), &named.label(label), keys.get(channel));
        }
    }
    let read = |channel: &Option<Channel>| channel.as_ref().and_then(Channel::read);
    if channels.pwm.is_some() {
        put(
            out,
            &named.key("fan.percent"),
            read(&channels.pwm),
            "%",
            &named.label("fan speed"),
        );
    }
    let mut watts = read(&channels.power);
    if watts.is_none() {
        watts = channels
            .energy
            .as_mut()
            .and_then(|energy| energy.watts(now));
    }
    put(out, &named.key("power"), watts, "W", &named.label("power"));
    let clock = read(&channels.clock);
    put(out, &named.key("freq"), clock, "MHz", &named.label("clock"));
    let clock = read(&channels.memory_clock);
    put(
        out,
        &named.key("mem.freq"),
        clock,
        "MHz",
        &named.label("memory clock"),
    );
}

fn suffix(number: usize) -> String {
    match number {
        0 => String::new(),
        number => format!("_{}", number + 1),
    }
}

/// A card's temperature (and its fan, where the driver tells RPM) under keys of their own,
/// as a hwmon chip's would be: `temp.nvidia.gpu`, `fan.nvidia.0`.
fn nvidia_raw(out: &mut Readings, number: usize, values: &nvml::Values) {
    let key = format!("temp.nvidia.gpu{}", suffix(number));
    put(out, &key, values.temp, "°C", "GPU temperature");
    let key = format!("fan.nvidia.{number}");
    put(out, &key, values.fan_rpm, "RPM", "GPU Fan");
}

/// What the library tells of a card the readings come from, as `gpu.*` (`gpu2.*` ...).
fn nvidia_main(out: &mut Readings, named: &Named, number: usize, values: &nvml::Values) {
    let source = format!("temp.nvidia.gpu{}", suffix(number));
    let label = |what: &str| named.label(what);
    alias(
        out,
        &named.key("temp"),
        &label("temperature"),
        Some(&source),
    );
    let source = format!("fan.nvidia.{number}");
    alias(out, &named.key("fan"), &label("Fan"), Some(&source));
    for (key, value, unit, what) in [
        ("fan.percent", values.fan_percent, "%", "fan speed"),
        ("power", values.power, "W", "power"),
        ("load", values.load, "%", "load"),
        ("mem.load", values.mem_load, "%", "memory"),
        ("mem.used", values.mem_used, "MB", "memory used"),
        ("mem.total", values.mem_total, "MB", "memory"),
        ("freq", values.freq, "MHz", "clock"),
        ("mem.freq", values.mem_freq, "MHz", "memory clock"),
    ] {
        put(out, &named.key(key), value, unit, &label(what));
    }
}

// (folders laid out as Linux names them: "intel-rapl:0" is no name on Windows)
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn machine(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lp-linux-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sys/class/hwmon")).unwrap();
        root
    }

    fn chip(root: &Path, number: u32, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder = root.join(format!("sys/class/hwmon/hwmon{number}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("name"), format!("{name}\n")).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join(file), format!("{text}\n")).unwrap();
        }
        folder
    }

    fn value(readings: &Readings, key: &str) -> Option<f64> {
        match readings.get(key).map(|reading| &reading.value) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        }
    }

    fn source(root: &Path, wanted: &[&str]) -> LinuxSource {
        let keys = Wanted::default();
        keys.set(wanted.iter().map(|key| key.to_string()));
        LinuxSource::at(root, "", "off", keys, Box::new(|| None), Box::new(Vec::new))
    }

    #[test]
    fn a_chip_that_goes_takes_its_readings_with_it_at_the_next_scan() {
        let root = machine("gone");
        let folder = chip(
            &root,
            0,
            "k10temp",
            &[("temp1_input", "49125"), ("temp1_label", "Tctl")],
        );
        let mut linux = source(&root, &[]);
        assert_eq!(value(&linux.read_at(0.0), "cpu.temp"), Some(49.125));
        std::fs::remove_dir_all(&folder).unwrap();
        // (until the rescan it is a reading that cannot be read: left out, not an error)
        assert!(!linux.read_at(1.0).contains_key("cpu.temp"));
        let later = linux.read_at(RESCAN_SECONDS + 1.0);
        assert!(!later.contains_key("cpu.temp") && !later.contains_key("temp.k10temp.tctl"));
        assert_eq!(linux.status().chips, 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn counters_that_cannot_be_read_give_no_power_and_no_error() {
        // (energy_uj is root's alone on newer kernels; here a folder in its place)
        let root = machine("rapl");
        let zone = root.join("sys/class/powercap/intel-rapl:0");
        std::fs::create_dir_all(zone.join("energy_uj")).unwrap();
        std::fs::write(zone.join("name"), "package-0\n").unwrap();
        let mut linux = source(&root, &[]);
        for now in [0.0, 1.0, 2.0, 3.0] {
            assert!(!linux.read_at(now).contains_key("cpu.power"));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_slow_reading_that_is_too_old_is_dropped() {
        let root = machine("slow");
        chip(
            &root,
            0,
            "nvme",
            &[("temp1_input", "38850"), ("temp1_label", "Composite")],
        );
        let mut linux = source(&root, &[]);
        let first = linux.read_at(0.0); // (the thread's first pass is waited for)
        let key = first
            .keys()
            .find(|key| key.starts_with("temp.nvme"))
            .cloned();
        let key = key.expect("the drive's temperature");
        assert_eq!(value(&first, &key), Some(38.85));
        assert!(linux.read_at(SLOW_FRESH - 1.0).contains_key(&key));
        assert!(!linux.read_at(SLOW_FRESH + 2.0).contains_key(&key)); // (its thread hangs)
        linux.close();
        std::fs::remove_dir_all(&root).unwrap();
    }

    // -- more than one graphics card ----------------------------------------------------

    const GIB: i128 = 1 << 30;

    /// A graphics card as the kernel lists it: `card<number>` with its PCI device (`vendor`,
    /// the driver and slot in its uevent), awake.
    fn card(root: &Path, number: u32, vendor: &str, driver: &str, slot: &str) -> PathBuf {
        let card = root.join(format!("sys/class/drm/card{number}"));
        let device = card.join("device");
        std::fs::create_dir_all(device.join("power")).unwrap();
        std::fs::write(device.join("vendor"), format!("{vendor}\n")).unwrap();
        std::fs::write(device.join("device"), "0x744c\n").unwrap();
        let uevent = format!("DRIVER={driver}\nPCI_SLOT_NAME={slot}\n");
        std::fs::write(device.join("uevent"), uevent).unwrap();
        sleeps(&card, false);
        card
    }

    /// Files of a card, relative to its folder.
    fn files(card: &Path, files: &[(&str, String)]) {
        for (file, text) in files {
            let path = card.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("{text}\n")).unwrap();
        }
    }

    /// The card's hwmon chip is `hwmon<n>`.
    fn owns(card: &Path, hwmon: u32) {
        std::fs::create_dir_all(card.join(format!("device/hwmon/hwmon{hwmon}"))).unwrap();
    }

    fn sleeps(card: &Path, asleep: bool) {
        let status = if asleep { "suspended" } else { "active" };
        std::fs::write(card.join("device/power/runtime_status"), status).unwrap();
    }

    /// An AMD card with its chip: the load, the video memory (`used` of `total` GiB) and the
    /// chip's temperatures (edge, junction, memory), fan, power and clocks, all from `base`.
    fn amd(root: &Path, number: u32, slot: &str, hwmon: u32, used: i128, total: i128, base: i128) {
        let card = card(root, number, "0x1002", "amdgpu", slot);
        files(
            &card,
            &[
                ("device/gpu_busy_percent", format!("{base}")),
                ("device/mem_info_vram_used", format!("{}", used * GIB)),
                ("device/mem_info_vram_total", format!("{}", total * GIB)),
            ],
        );
        owns(&card, hwmon);
        let temps = [base * 1000, (base + 7) * 1000, (base + 15) * 1000].map(|t| t.to_string());
        let power = format!("{}", base * 2_000_000);
        let (clock, memory) = (
            format!("{}", base * 50_000_000),
            format!("{}", base * 20_000_000),
        );
        let fan = format!("{}", base * 30);
        chip(
            root,
            hwmon,
            "amdgpu",
            &[
                ("temp1_input", &temps[0]),
                ("temp1_label", "edge"),
                ("temp2_input", &temps[1]),
                ("temp2_label", "junction"),
                ("temp3_input", &temps[2]),
                ("temp3_label", "mem"),
                ("fan1_input", &fan),
                ("pwm1", "102"),
                ("power1_average", &power),
                ("freq1_input", &clock),
                ("freq1_label", "sclk"),
                ("freq2_input", &memory),
                ("freq2_label", "mclk"),
            ],
        );
    }

    fn adapter(name: &str, gib: u64, discrete: bool, slot: &str) -> Adapter {
        Adapter {
            name: name.into(),
            memory: gib << 30,
            discrete,
            slot: slot.into(),
        }
    }

    fn cards_source(
        root: &Path,
        prefer: &str,
        library: Option<Arc<Nvml>>,
        adapters: Vec<Adapter>,
    ) -> LinuxSource {
        let (opener, names): (Opener, Adapters) = (
            Box::new(move || library.clone()),
            Box::new(move || adapters.clone()),
        );
        LinuxSource::at(root, prefer, "auto", Wanted::default(), opener, names)
    }

    /// A text reading; "" where there is none.
    fn text(readings: &Readings, key: &str) -> String {
        match readings.get(key).map(|reading| &reading.value) {
            Some(Value::Str(text)) => text.clone(),
            _ => String::new(),
        }
    }

    fn label(readings: &Readings, key: &str) -> String {
        readings[key].label.clone()
    }

    /// NVIDIA's library as a test has it: one card at a PCI address, with every value.
    struct OneCard(&'static str);

    impl nvml::Api for OneCard {
        fn init(&self) -> Option<i32> {
            Some(0)
        }
        fn shutdown(&self) {}
        fn count(&self) -> u32 {
            1
        }
        fn handle_by_slot(&self, slot: &str) -> Option<nvml::Handle> {
            (slot == self.0).then_some(1)
        }
        fn handle_by_index(&self, index: u32) -> Option<nvml::Handle> {
            (index == 0).then_some(1)
        }
        fn temperature(&self, _: nvml::Handle) -> Option<u32> {
            Some(54)
        }
        fn fan_speed(&self, _: nvml::Handle) -> Option<u32> {
            Some(38)
        }
        fn fan_rpm(&self, _: nvml::Handle) -> Option<u32> {
            Some(1240)
        }
        fn power(&self, _: nvml::Handle) -> Option<u32> {
            Some(187_340)
        }
        fn utilization(&self, _: nvml::Handle) -> Option<(u32, u32)> {
            Some((71, 0))
        }
        fn memory(&self, _: nvml::Handle) -> Option<(u64, u64, u64)> {
            Some((12 << 30, 9 << 30, 3 << 30))
        }
        fn clock(&self, _: nvml::Handle, kind: i32) -> Option<u32> {
            Some(if kind == nvml::CLOCK_GRAPHICS {
                2610
            } else {
                10501
            })
        }
    }

    #[test]
    fn a_second_amd_card_has_the_readings_the_chosen_one_has_as_gpu2() {
        let root = machine("two-amd");
        amd(&root, 0, "0000:03:00.0", 0, 2, 8, 37);
        amd(&root, 1, "0000:0B:00.0", 1, 4, 16, 61);
        let adapters = vec![
            adapter("AMD Radeon RX 7600", 8, false, "0000:03:00.0"),
            adapter("AMD Radeon RX 7900 XT", 16, false, "0000:0b:00.0"),
        ];
        // (the one with more memory of its own is chosen)
        let mut linux = cards_source(&root, "", None, adapters.clone());
        let readings = linux.read_at(0.0);
        assert_eq!(value(&readings, "gpu.load"), Some(61.0));
        assert_eq!(value(&readings, "gpu.temp"), Some(61.0));
        let second = [
            ("gpu2.load", 37.0, "GPU 2 load"),
            ("gpu2.temp", 37.0, "GPU 2 temperature"),
            ("gpu2.hotspot", 44.0, "GPU 2 hot spot"),
            ("gpu2.mem.temp", 52.0, "GPU 2 memory temperature"),
            ("gpu2.fan", 1110.0, "GPU 2 Fan"),
            ("gpu2.fan.percent", 40.0, "GPU 2 fan speed"),
            ("gpu2.power", 74.0, "GPU 2 power"),
            ("gpu2.freq", 1850.0, "GPU 2 clock"),
            ("gpu2.mem.freq", 740.0, "GPU 2 memory clock"),
            ("gpu2.mem.used", 2048.0, "GPU 2 memory used"),
            ("gpu2.mem.total", 8192.0, "GPU 2 memory"),
            ("gpu2.mem.load", 25.0, "GPU 2 memory"),
        ];
        for (key, number, said) in second {
            assert_eq!(value(&readings, key), Some(number), "{key}");
            assert_eq!(label(&readings, key), said, "{key}");
        }
        // (the chip's own keys: the first chip's edge is the second card's)
        assert_eq!(readings["gpu2.temp"].origin, "temp.amdgpu.edge");
        assert_eq!(readings["gpu.temp"].origin, "temp.amdgpu.edge_2");
        assert_eq!(text(&readings, "gpu2.name"), "Radeon RX 7600");
        assert_eq!(label(&readings, "gpu2.name"), "GPU 2");
        // (the chosen card's name is the hardware source's, and there is no third card)
        assert!(!readings.contains_key("gpu.name"));
        assert!(!readings.keys().any(|key| key.starts_with("gpu3.")));
        // named, the other one is chosen: the first becomes gpu2
        let mut linux = cards_source(&root, "7600", None, adapters);
        let readings = linux.read_at(0.0);
        assert_eq!(value(&readings, "gpu.load"), Some(37.0));
        assert_eq!(value(&readings, "gpu2.load"), Some(61.0));
        assert_eq!(value(&readings, "gpu2.mem.total"), Some(16384.0));
        assert_eq!(text(&readings, "gpu2.name"), "Radeon RX 7900 XT");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_nvidia_card_beside_the_chosen_one_is_read_through_its_library_and_keeps_its_number() {
        let root = machine("nvidia-amd");
        let nvidia = card(&root, 0, "0x10de", "nvidia", "0000:01:00.0");
        amd(&root, 1, "0000:0c:00.0", 2, 1, 8, 40);
        let intel = card(&root, 2, "0x8086", "i915", "0000:00:02.0");
        files(&intel, &[("gt_cur_freq_mhz", "1150".into())]);
        let adapters = vec![
            adapter("NVIDIA GeForce RTX 4070", 0, true, "0000:01:00.0"),
            adapter("AMD Radeon RX 7600", 8, false, "0000:0c:00.0"),
            adapter("Intel(R) UHD Graphics 770", 0, false, "0000:00:02.0"),
        ];
        let library = || Some(Nvml::of(Box::new(OneCard("0000:01:00.0"))));
        // NVIDIA's first: the AMD card is gpu2, Intel's gpu3
        let mut linux = cards_source(&root, "", library(), adapters.clone());
        let readings = linux.read_at(0.0);
        assert_eq!(value(&readings, "gpu.load"), Some(71.0));
        assert_eq!(value(&readings, "gpu2.load"), Some(40.0));
        assert_eq!(value(&readings, "gpu2.mem.used"), Some(1024.0));
        assert_eq!(value(&readings, "gpu3.freq"), Some(1150.0));
        assert_eq!(label(&readings, "gpu3.freq"), "GPU 3 clock");
        assert_eq!(text(&readings, "gpu3.name"), "UHD Graphics 770");
        // the AMD card named: the NVIDIA card is gpu2, all of what its library tells
        let mut linux = cards_source(&root, "radeon", library(), adapters);
        let readings = linux.read_at(0.0);
        assert_eq!(value(&readings, "gpu.load"), Some(40.0));
        let second = [
            ("gpu2.temp", 54.0, "GPU 2 temperature"),
            ("gpu2.fan", 1240.0, "GPU 2 Fan"),
            ("gpu2.fan.percent", 38.0, "GPU 2 fan speed"),
            ("gpu2.power", 187.34, "GPU 2 power"),
            ("gpu2.load", 71.0, "GPU 2 load"),
            ("gpu2.mem.load", 25.0, "GPU 2 memory"),
            ("gpu2.mem.used", 3072.0, "GPU 2 memory used"),
            ("gpu2.mem.total", 12288.0, "GPU 2 memory"),
            ("gpu2.freq", 2610.0, "GPU 2 clock"),
            ("gpu2.mem.freq", 10501.0, "GPU 2 memory clock"),
        ];
        for (key, number, said) in second {
            assert_eq!(value(&readings, key), Some(number), "{key}");
            assert_eq!(label(&readings, key), said, "{key}");
        }
        assert_eq!(readings["gpu2.temp"].origin, "temp.nvidia.gpu");
        assert_eq!(value(&readings, "temp.nvidia.gpu"), Some(54.0));
        assert_eq!(text(&readings, "gpu2.name"), "GeForce RTX 4070");
        assert_eq!(value(&readings, "gpu3.freq"), Some(1150.0));
        // the NVIDIA card goes to sleep: no readings of it, and Intel's stays gpu3
        sleeps(&nvidia, true);
        for now in [1.0, RESCAN_SECONDS + 1.0] {
            let readings = linux.read_at(now);
            let second: Vec<&String> = readings
                .keys()
                .filter(|key| key.starts_with("gpu2.") && *key != "gpu2.name")
                .collect();
            assert!(second.is_empty(), "{second:?}");
            assert_eq!(value(&readings, "gpu.load"), Some(40.0));
            assert_eq!(value(&readings, "gpu3.freq"), Some(1150.0));
        }
        assert!(!linux.status().nvml); // (the library is not asked while it sleeps)
        sleeps(&nvidia, false);
        let readings = linux.read_at(2.0 * RESCAN_SECONDS + 2.0);
        assert_eq!(value(&readings, "gpu2.load"), Some(71.0));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_intel_card_beside_an_amd_one_has_its_power_from_its_energy_counter() {
        let root = machine("intel-amd");
        amd(&root, 0, "0000:03:00.0", 0, 2, 8, 37);
        let arc = card(&root, 1, "0x8086", "xe", "0000:04:00.0");
        files(
            &arc,
            &[
                ("lmem_total_bytes", format!("{}", 4 * GIB)),
                ("device/tile0/gt0/freq0/cur_freq", "2000".into()),
            ],
        );
        owns(&arc, 1);
        let energy = chip(
            &root,
            1,
            "xe",
            &[
                ("energy1_input", "1000000"),
                ("temp1_input", "48500"),
                ("temp1_label", "pkg"),
            ],
        )
        .join("energy1_input");
        let mut linux = cards_source(&root, "", None, Vec::new());
        let readings = linux.read_at(0.0);
        // (the AMD card has more memory of its own: it is chosen)
        assert_eq!(value(&readings, "gpu.load"), Some(37.0));
        assert_eq!(value(&readings, "gpu2.temp"), Some(48.5));
        assert_eq!(value(&readings, "gpu2.freq"), Some(2000.0));
        assert!(!readings.contains_key("gpu2.power")); // (one count is no power yet)
        assert!(!readings.contains_key("gpu2.load") && !readings.contains_key("gpu2.name"));
        std::fs::write(&energy, "31000000\n").unwrap();
        let readings = linux.read_at(2.0);
        assert_eq!(value(&readings, "gpu2.power"), Some(15.0));
        assert_eq!(value(&readings, "gpu.power"), Some(74.0));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
