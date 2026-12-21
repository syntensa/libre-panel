//! Frames per second of the game you play, through Intel's PresentMon (Windows;
//! sensors/presentmon.py's source and its looking after the program).
//!
//! PresentMon (MIT license) is a separate program. The Windows downloads carry its console
//! version in their `tools` folder; otherwise it is named in `[sensors.presentmon]` (`path`)
//! or found on the PATH. It reads the frames Windows shows, which needs administrator rights
//! or membership in the "Performance Log Users" group. It never touches the game: no hook, no
//! memory read, no overlay.
//!
//! The recording session must exist *before* the game starts: the anti-cheat of some games
//! refuses to let a new session begin while the game runs, but leaves one that is already
//! running alone. So PresentMon runs for as long as a theme shows `game.*` readings (it stops
//! a minute after none does; the `game` service asks for them for as long as it runs), and is
//! started again only slowly while a game runs. When it ends and why, the log says. It sits in
//! a Windows job that ends it with Libre Panel, whatever way Libre Panel ends. While Windows
//! ends the session it is not started again, nor to stop its recording session: Windows
//! refuses new programs then, with a box that names PresentMon.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::frames::{csv_row, Columns, FrameCounter, Noted};
use crate::lhm::Readings;
use crate::service::{wanted, Wanted};

/// the one Windows recording session of Libre Panel
pub const SESSION_NAME: &str = "LibrePanel";
/// how often the session is looked after
pub const SUPERVISE_SECONDS: f64 = 1.0;
/// nobody reads game.* for this long: PresentMon ends, and starts on demand
pub const IDLE_SECONDS: f64 = 60.0;
/// a PresentMon that lives this long has its session: old complaints are over
pub const STEADY_SECONDS: f64 = 3.0;
/// it ended after it had worked: start it again after this long
pub const RESTART_SECONDS: f64 = 2.0;
/// it ended at once: wait this long, doubling up to the second value
pub const RETRY_SECONDS: (f64, f64) = (2.0, 60.0);
/// the anti-cheat blocks a new session, or a game runs: try this seldom
pub const BLOCKED_SECONDS: f64 = 15.0;
/// PresentMon is not there: look again after this long
pub const NOT_FOUND_SECONDS: f64 = 30.0;
/// a PresentMon that does not end when asked is killed after this long
pub const STOP_SECONDS: f64 = 5.0;

/// find_presentmon: the PresentMon program: the path named in the settings, the one a
/// download carries (its `tools` folder), PATH, or Intel's folder under Program Files. With
/// the highest rights only one from a safe place: a named one elsewhere is passed over for
/// the others (and said in `notes`).
/// The game the `game` service found, as the file name PresentMon reports it. Kept here so
/// that a source made after the game was found knows it too.
static TARGET: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// set_target: say which program is the game, as the `game` service finds it: only its
/// frames count from now on. None takes it back (the program with the most frames counts).
pub fn set_target(exe: Option<&str>) {
    if let Ok(mut target) = TARGET.lock() {
        *target = exe.filter(|exe| !exe.is_empty()).map(lp_py::lower);
    }
}

/// target: the game the `game` service found (`set_target`), lower case; None for none.
pub fn target() -> Option<String> {
    TARGET.lock().ok().and_then(|target| target.clone())
}

/// The programs the person never counts as games (`[services.game] ignore`), kept here as the
/// target is, for every source of frame rates: the app sets them as it reads config.toml,
/// whether the `game` service runs or not (the frame rates are there without it).
static IGNORED: std::sync::Mutex<Option<std::sync::Arc<[String]>>> = std::sync::Mutex::new(None);

/// set_ignored: the programs the person never counts as games, as config.toml names them:
/// from now on their frames count only where one is the game the `game` service found
/// (FrameCounter::set_ignored).
pub fn set_ignored(names: &[String]) {
    if let Ok(mut ignored) = IGNORED.lock() {
        *ignored = Some(names.into());
    }
}

/// ignored: the programs set_ignored named last.
pub fn ignored() -> std::sync::Arc<[String]> {
    let held = IGNORED.lock().ok().and_then(|ignored| ignored.clone());
    held.unwrap_or_else(|| std::sync::Arc::from(Vec::new()))
}

pub fn find_presentmon(path: &str, notes: &mut Vec<String>) -> Option<PathBuf> {
    // (the program's folder as a person writes it: on Windows not `\\?\C:\...`)
    find_presentmon_beside(path, notes, lp_devices::rights::program_folder())
}

/// find_presentmon of a program in the folder `beside`.
fn find_presentmon_beside(
    path: &str,
    notes: &mut Vec<String>,
    beside: Option<PathBuf>,
) -> Option<PathBuf> {
    use lp_devices::rights;
    let mut passed = Vec::new();
    if !path.is_empty() {
        let named = if Path::new(path).is_file() {
            Some(PathBuf::from(path))
        } else {
            rights::which(path, &mut passed)
        };
        match named {
            // (with the highest rights the path judged, its links followed, is the one started)
            Some(named) => match rights::checked(&named) {
                Some(judged) => return Some(judged),
                None => passed.push(named),
            },
            None if passed.is_empty() => return None,
            None => {}
        }
        for program in passed.drain(..) {
            notes.push(format!(
                "PresentMon {} is not started: Libre Panel runs with the highest rights",
                program.display()
            ));
        }
    }
    let name = if cfg!(windows) {
        "PresentMon.exe"
    } else {
        "PresentMon"
    };
    let own = beside.map(|folder| folder.join("tools").join(name));
    if let Some(own) = own.filter(|own| own.is_file()) {
        return Some(own);
    }
    for name in ["PresentMon", "PresentMon-x64", "presentmon"] {
        if let Some(found) = rights::which(name, &mut passed) {
            return Some(found);
        }
    }
    // Only where installing needs administrator rights: Libre Panel may run elevated, and a
    // PresentMon*.exe anyone can drop into the downloads must not be started with that.
    let folder = Path::new("C:/Program Files/Intel/PresentMon");
    let mut matches: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("PresentMon") && n.to_ascii_lowercase().ends_with(".exe")
            })
        })
        .collect();
    matches.sort();
    matches.pop()
}

/// A Windows job that ends everything in it when its last handle closes, which is when this
/// process ends, however it ends. Without it a PresentMon would run on after a Libre Panel
/// that was killed, until its output pipe is full.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// The one job of this process, made on first use; none if Windows will not make it.
    fn shared() -> Option<isize> {
        static JOB: OnceLock<Option<isize>> = OnceLock::new();
        *JOB.get_or_init(|| {
            // SAFETY: the job's handle is this process's own, kept until it ends; the
            // limits are a structure of this frame, of the size given.
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                {
                    CloseHandle(handle);
                    return None;
                }
                Some(handle as isize)
            }
        })
    }

    /// Puts a started program in the job. False if that is not possible (it may be in a job
    /// whose rules do not allow it): it then runs without this safeguard.
    pub fn add(process: &std::process::Child) -> bool {
        let Some(job) = shared() else {
            return false;
        };
        // SAFETY: both handles are open: the job's for good, the child's while it is held.
        unsafe { AssignProcessToJobObject(job as _, process.as_raw_handle() as _) != 0 }
    }
}

/// One PresentMon process and what is known about its output.
struct Run {
    process: Child,
    started: Instant,
    /// what its readers tell: the last lines of stderr, whether a header row came (the
    /// session works), and whether this source ended it
    told: Arc<Told>,
    /// it has lived long enough to have its session
    steady: bool,
    readers: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct Told {
    errors: Mutex<VecDeque<String>>,
    header: AtomicBool,
    ended_by_us: AtomicBool,
}

struct Shared {
    counter: Mutex<FrameCounter>,
    /// (stop, the thread runs)
    flags: Mutex<(bool, bool)>,
    changed: Condvar,
    notes: Mutex<Vec<String>>,
    /// the problem the log has told, so that it says it once; why there is no data, for a
    /// status display; the anti-cheat of a game refuses the session
    said: Mutex<Option<String>>,
    problem: Mutex<Option<String>>,
    blocked: AtomicBool,
    wanted: Wanted,
    path: String,
    began: Instant,
}

impl Shared {
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn wants(&self) -> bool {
        wanted(&self.wanted.keys(), "game.")
    }

    fn note(&self, line: String) {
        if let Ok(mut notes) = self.notes.lock() {
            notes.push(line);
        }
    }

    /// Tell a problem in the log once, and again only if its cause is another (the words may
    /// differ from try to try).
    fn say(&self, problem: &str, cause: &str) {
        if let Ok(mut held) = self.problem.lock() {
            *held = Some(problem.to_string());
        }
        let cause = if cause.is_empty() { problem } else { cause };
        if let Ok(mut said) = self.said.lock() {
            if said.as_deref() != Some(cause) {
                *said = Some(cause.to_string());
                self.note(problem.to_string());
            }
        }
    }

    /// PresentMon lives: whatever was said before is over.
    fn recording(&self) {
        if let Ok(mut said) = self.said.lock() {
            if said.take().is_some() {
                self.note("PresentMon is recording".into());
            }
        }
        if let Ok(mut held) = self.problem.lock() {
            *held = None;
        }
        self.blocked.store(false, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.flags.lock().map(|flags| flags.0).unwrap_or(true)
    }

    /// Waits `seconds`, or until the source is closed: true then.
    fn wait(&self, seconds: f64) -> bool {
        let Ok(flags) = self.flags.lock() else {
            return true;
        };
        self.changed
            .wait_timeout_while(flags, Duration::from_secs_f64(seconds), |flags| !flags.0)
            .map(|(flags, _)| flags.0)
            .unwrap_or(true)
    }
}

/// Ends a PresentMon and waits for it.
fn end(process: &mut Child) {
    if matches!(process.try_wait(), Ok(None)) {
        let _ = process.kill();
        let until = Instant::now() + Duration::from_secs_f64(STOP_SECONDS);
        while matches!(process.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// PresentMon's lines as frames. It prints one for every frame of every program that shows
/// any, hundreds a second, most of them of programs that never count (the compositor, a
/// browser): such a line costs a look at its first field, and a frame that counts no string.
fn read_frames(shared: &Shared, told: &Told, out: impl std::io::Read) {
    let mut columns: Option<Columns> = None;
    let mut noted = Noted::default();
    let mut out = BufReader::new(out);
    let mut line = Vec::new(); // (the one buffer of every line)
    loop {
        line.clear();
        match out.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break, // the pipe closed under us
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        if shared.stopped() || told.ended_by_us.load(Ordering::Relaxed) {
            break;
        }
        // (what from_utf8_lossy gives, without its slow look at each byte where all is UTF-8)
        let text = match std::str::from_utf8(&line) {
            Ok(text) => Cow::Borrowed(text),
            Err(_) => String::from_utf8_lossy(&line),
        };
        let Some(known) = &columns else {
            let row = csv_row(&text);
            columns = Columns::of(&row);
            if columns.is_some() {
                told.header.store(true, Ordering::Relaxed);
            } else if row.iter().any(|column| column == "Application") {
                // a header, but not one with a frame time
                let shown: Vec<&String> = row.iter().take(12).collect();
                shared.say(
                    &format!("PresentMon: no frame time column in {shown:?}"),
                    "",
                );
                told.ended_by_us.store(true, Ordering::Relaxed);
                break;
            }
            continue;
        };
        let counts = |app: &str| noted.counts(app, &shared.counter);
        if let Some((app, ms, waits)) = known.frame_in(&text, counts) {
            if let Ok(mut counter) = shared.counter.lock() {
                counter.add(&app, ms, shared.now(), waits);
            }
        }
    }
}

fn read_errors(told: &Told, errors: impl std::io::Read) {
    for line in BufReader::new(errors).split(b'\n') {
        let Ok(line) = line else {
            break;
        };
        let line = String::from_utf8_lossy(&line);
        let line = lp_py::strip(&line);
        if !line.is_empty() {
            if let Ok(mut kept) = told.errors.lock() {
                if kept.len() == 4 {
                    kept.pop_front();
                }
                kept.push_back(line.to_string());
            }
        }
    }
}

fn begin(shared: &Arc<Shared>, program_of: &mut Option<PathBuf>) -> Option<Run> {
    let mut notes = Vec::new();
    let program = find_presentmon(&shared.path, &mut notes);
    for note in notes {
        shared.note(note);
    }
    let Some(program) = program else {
        shared.say("PresentMon not found: set path in [sensors.presentmon]", "");
        return None;
    };
    // Frames of every program: which one counts is decided here, so that a game that starts
    // later is no reason to start PresentMon again.
    let mut command = Command::new(&program);
    command
        .args(["--output_stdout", "--no_console_stats", "--session_name"])
        .args([SESSION_NAME, "--stop_existing_session"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008); // (DETACHED_PROCESS: no console host beside it)
    }
    let mut process = match command.spawn() {
        Ok(process) => process,
        Err(why) => {
            shared.say(&format!("PresentMon could not start: {why}"), "");
            return None;
        }
    };
    *program_of = Some(program);
    #[cfg(windows)]
    {
        let _ = job::add(&process); // (without the job it runs without the safeguard)
    }
    let told = Arc::new(Told::default());
    let mut readers = Vec::new();
    if let Some(out) = process.stdout.take() {
        let (shared, told) = (shared.clone(), told.clone());
        readers.extend(
            std::thread::Builder::new()
                .name("presentmon-frames".into())
                .spawn(move || read_frames(&shared, &told, out)),
        );
    }
    if let Some(errors) = process.stderr.take() {
        let told = told.clone();
        readers.extend(
            std::thread::Builder::new()
                .name("presentmon-errors".into())
                .spawn(move || read_errors(&told, errors)),
        );
    }
    Some(Run {
        process,
        started: Instant::now(),
        told,
        steady: false,
        readers,
    })
}

/// A PresentMon ended: say why, and (how long to wait, how often it failed in a row).
fn ended(shared: &Shared, run: Run, failures: u32, game_runs: bool) -> (f64, u32) {
    let lived = run.started.elapsed().as_secs_f64();
    for reader in run.readers {
        let _ = reader.join(); // the last lines of its output
    }
    if run.told.header.load(Ordering::Relaxed) {
        // it worked: start it again soon (said, and that it records again, once it does)
        shared.blocked.store(false, Ordering::Relaxed);
        let wait = if game_runs {
            BLOCKED_SECONDS
        } else {
            RESTART_SECONDS
        };
        shared.say(
            &format!("PresentMon ended after {lived:.0} s; it starts again in {wait:.0} s"),
            "ended",
        );
        return (wait, 0);
    }
    let lines: Vec<String> = run
        .told
        .errors
        .lock()
        .map(|kept| kept.iter().cloned().collect())
        .unwrap_or_default();
    // The cause is in the "error:" line; before it there is always the same note on rights.
    let named: Vec<&String> = lines
        .iter()
        .filter(|line| lp_py::lower(line).starts_with("error"))
        .collect();
    let error = if named.is_empty() {
        lines.join(" / ")
    } else {
        named
            .iter()
            .map(|line| line.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let blocked = lp_py::lower(&error).contains("access denied");
    shared.blocked.store(blocked, Ordering::Relaxed);
    let failures = failures + 1;
    if blocked {
        shared.say(
            "PresentMon cannot start a session while a game with an anti-cheat runs; it tries \
             again until the game is over",
            "blocked",
        );
        return (BLOCKED_SECONDS, failures);
    }
    if !run.told.ended_by_us.load(Ordering::Relaxed) {
        // (else it was said, and the cause is the header)
        let why = if error.is_empty() {
            String::new()
        } else {
            format!(": {error}")
        };
        shared.say(
            &format!(
                "PresentMon ended at once: it needs administrator rights or the \"Performance \
                 Log Users\" group{why}"
            ),
            "rights",
        );
    }
    let delay = (RETRY_SECONDS.0 * 2f64.powi(failures as i32 - 1)).min(RETRY_SECONDS.1);
    let delay = if game_runs {
        delay.max(BLOCKED_SECONDS)
    } else {
        delay
    };
    (delay, failures)
}

/// A recording session of Windows outlives its program when that is killed: stop it by name
/// (the next start would do so too). Windows only.
fn release_session(program: Option<&Path>) {
    #[cfg(windows)]
    if let Some(program) = program {
        use std::os::windows::process::CommandExt;
        let spawned = Command::new(program)
            .args([
                "--session_name",
                SESSION_NAME,
                "--terminate_existing_session",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // (CREATE_NO_WINDOW)
            .spawn();
        if let Ok(mut tool) = spawned {
            end_after(&mut tool, STOP_SECONDS);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = program;
    }
}

/// Waits for a program `seconds`, and ends it if it has not ended by then.
#[cfg(windows)]
fn end_after(process: &mut Child, seconds: f64) {
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    while matches!(process.try_wait(), Ok(None)) {
        if Instant::now() >= until {
            let _ = process.kill();
            let _ = process.wait();
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Keeps a PresentMon running while somebody reads `game.*`: starts it, starts it again when
/// it ended (slowly while it keeps failing, or a game runs), and ends it when nobody has read
/// for a minute.
fn supervise(shared: &Arc<Shared>) {
    let mut run: Option<Run> = None;
    let mut program: Option<PathBuf> = None;
    let mut next_start = Instant::now();
    let mut failures = 0;
    let mut idle_since: Option<Instant> = None;
    while !shared.stopped() {
        let now = Instant::now();
        if shared.wants() {
            idle_since = None;
        } else {
            match idle_since {
                None => idle_since = Some(now),
                Some(since) if now.duration_since(since).as_secs_f64() > IDLE_SECONDS => {
                    if run.is_some() {
                        shared.note(
                            "PresentMon ends: for a minute no theme or service read game.*".into(),
                        );
                    }
                    break;
                }
                Some(_) => {}
            }
        }
        if let Some(mut live) = run.take() {
            if matches!(live.process.try_wait(), Ok(None)) {
                if live.told.ended_by_us.load(Ordering::Relaxed) {
                    end(&mut live.process); // (its header had no frame time)
                }
                if !live.steady && live.started.elapsed().as_secs_f64() >= STEADY_SECONDS {
                    live.steady = true;
                    shared.recording();
                }
                run = Some(live);
            } else {
                let game_runs = shared
                    .counter
                    .lock()
                    .is_ok_and(|counter| counter.target().is_some());
                let (delay, failed) = ended(shared, live, failures, game_runs);
                failures = failed;
                next_start = now + Duration::from_secs_f64(delay);
            }
        }
        if run.is_none() && now >= next_start && !crate::session::ending() {
            run = begin(shared, &mut program);
            if run.is_none() {
                // not there, or it would not start
                next_start = now + Duration::from_secs_f64(NOT_FOUND_SECONDS);
            }
        }
        if shared.wait(SUPERVISE_SECONDS) {
            break;
        }
    }
    if let Some(mut live) = run {
        live.told.ended_by_us.store(true, Ordering::Relaxed);
        end(&mut live.process);
        for reader in live.readers {
            let _ = reader.join();
        }
    }
    if !crate::session::ending() {
        // (Windows ends the recording session with itself)
        release_session(program.as_deref());
    }
    if let Ok(mut flags) = shared.flags.lock() {
        flags.1 = false;
    }
}

/// `game.*` readings from PresentMon, while a theme or a service reads them.
pub struct PresentMonSource {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl PresentMonSource {
    /// `path`: `[sensors.presentmon] path`, "" for none.
    pub fn new(path: &str, wanted: Wanted) -> PresentMonSource {
        PresentMonSource {
            shared: Arc::new(Shared {
                counter: Mutex::new(FrameCounter::new(true)),
                flags: Mutex::new((false, false)),
                changed: Condvar::new(),
                notes: Mutex::new(Vec::new()),
                said: Mutex::new(None),
                problem: Mutex::new(None),
                blocked: AtomicBool::new(false),
                wanted,
                path: path.to_string(),
                began: Instant::now(),
            }),
            thread: None,
        }
    }

    /// Which program is the game, as the `game` service finds it: only its frames count from
    /// now on. None takes it back (the program with the most frames counts).
    pub fn set_target(&self, exe: Option<&str>) {
        if let Ok(mut counter) = self.shared.counter.lock() {
            counter.set_target(exe);
        }
    }

    /// The programs the person never counts as games (FrameCounter::set_ignored).
    pub fn set_ignored(&self, names: &[String]) {
        if let Ok(mut counter) = self.shared.counter.lock() {
            counter.set_ignored(names);
        }
    }

    /// What the frames say now; PresentMon is started where a theme reads `game.*` and it is
    /// not looked after.
    pub fn read(&mut self) -> Readings {
        let (stopped, runs) = self
            .shared
            .flags
            .lock()
            .map(|f| *f)
            .unwrap_or((true, false));
        if stopped || !self.shared.wants() {
            return Readings::new();
        }
        if !runs {
            if let Some(ended) = self.thread.take() {
                let _ = ended.join();
            }
            if let Ok(mut flags) = self.shared.flags.lock() {
                flags.1 = true;
            }
            let shared = self.shared.clone();
            self.thread = std::thread::Builder::new()
                .name("sensors-presentmon".into())
                .spawn(move || supervise(&shared))
                .ok();
        }
        let now = self.shared.now();
        self.shared
            .counter
            .lock()
            .map(|mut counter| counter.readings(now))
            .unwrap_or_default()
    }

    /// Why there is no data, for a status display; and whether the anti-cheat of a game
    /// refuses the session.
    pub fn problem(&self) -> Option<String> {
        self.shared
            .problem
            .lock()
            .ok()
            .and_then(|held| held.clone())
    }

    pub fn blocked(&self) -> bool {
        self.shared.blocked.load(Ordering::Relaxed)
    }

    /// What the source noted for the log since it was last asked.
    pub fn notes(&self) -> Vec<String> {
        self.shared
            .notes
            .lock()
            .map(|mut notes| std::mem::take(&mut *notes))
            .unwrap_or_default()
    }

    pub fn close(&mut self) {
        if let Ok(mut flags) = self.shared.flags.lock() {
            flags.0 = true;
        }
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for PresentMonSource {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_presentmon_a_download_carries_comes_first_and_a_named_one_before_it() {
        // (as bundled.py found it: the download's tools folder before PATH, the one the
        // settings name before both, a named one that is not there none at all, not another)
        let folder = std::env::temp_dir().join(format!("lp-presentmon-{}", std::process::id()));
        let tools = folder.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let name = if cfg!(windows) {
            "PresentMon.exe"
        } else {
            "PresentMon"
        };
        let carried = tools.join(name);
        std::fs::write(&carried, b"").unwrap();
        let named = folder.join("mine");
        std::fs::write(&named, b"").unwrap();
        let mut notes = Vec::new();
        let found = find_presentmon_beside("", &mut notes, Some(folder.clone()));
        assert_eq!(found, Some(carried.clone()));
        // (with the highest rights, as on a Windows runner, one from a folder others may change
        // is passed over for the next, and said)
        let safe = lp_devices::rights::safe_place(&named);
        let found =
            find_presentmon_beside(named.to_str().unwrap(), &mut notes, Some(folder.clone()));
        // (and the one started is the path judged: rights::checked)
        let judged = lp_devices::rights::checked(&named);
        assert_eq!(found, Some(judged.unwrap_or_else(|| carried.clone())));
        assert_eq!(notes.len(), usize::from(!safe), "{notes:?}");
        notes.clear();
        let gone = folder.join("missing");
        assert_eq!(
            find_presentmon_beside(gone.to_str().unwrap(), &mut notes, Some(folder.clone())),
            None
        );
        assert!(notes.is_empty(), "{notes:?}");
        // a download without it, and PresentMon among the user's downloads: never that one
        std::fs::remove_file(&carried).unwrap();
        let downloads = folder.join("Downloads");
        std::fs::create_dir(&downloads).unwrap();
        for file in ["PresentMon.exe", "PresentMon-2.6.0-x64.exe", "PresentMon"] {
            std::fs::write(downloads.join(file), b"MZ").unwrap();
        }
        let found = find_presentmon_beside("", &mut notes, Some(folder.clone()));
        assert!(!found.is_some_and(|found| found.starts_with(&downloads)));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A PresentMon of the test's own: a shell script in a folder of its own.
    #[cfg(unix)]
    fn script(name: &str, body: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("lp-pm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("PresentMon");
        std::fs::write(
            &program,
            format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        (folder, program)
    }

    #[cfg(unix)]
    fn game() -> Wanted {
        let wanted = Wanted::default();
        wanted.set(["game.*".to_string()]);
        wanted
    }

    #[cfg(unix)]
    fn until(seconds: f64, mut done: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        while !done() {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    #[cfg(unix)]
    fn alive(folder: &Path) -> bool {
        let pid = std::fs::read_to_string(folder.join("pid")).unwrap_or_default();
        let pid = pid.trim();
        !pid.is_empty()
            && Command::new("kill")
                .args(["-0", pid])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
    }

    #[cfg(unix)]
    #[test]
    fn it_starts_when_somebody_reads_game_its_frames_become_readings_and_close_ends_it() {
        let (folder, program) = script(
            "frames",
            r#"echo $$ > pid
echo "Application,ProcessID,MsBetweenPresents,MsCPUBusy,MsCPUWait,MsGPUBusy,MsGPUWait"
while :; do echo "Game.exe,12,16.6,5,1,9,0.5"; sleep 0.02; done"#,
        );
        let wanted = Wanted::default();
        let mut source = PresentMonSource::new(program.to_str().unwrap(), wanted.clone());
        assert!(source.read().is_empty());
        std::thread::sleep(Duration::from_millis(300));
        assert!(!folder.join("pid").exists()); // (nobody reads game.*: not started)
        wanted.set(["game.*".to_string()]);
        assert!(until(10.0, || source.read().contains_key("game.fps")));
        let readings = source.read();
        let shown = lp_py::Value::Str("Game".into()); // (the program's name, as it is shown)
        assert_eq!(readings["game.app"].value, shown);
        assert!(alive(&folder));
        source.close();
        assert!(!alive(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_session_the_anti_cheat_refuses_is_said_once_and_tried_again_slowly() {
        let (folder, program) = script(
            "blocked",
            r#"echo x >> tries
echo "error: Access denied (0x5)" >&2
exit 1"#,
        );
        let mut source = PresentMonSource::new(program.to_str().unwrap(), game());
        source.read();
        assert!(until(10.0, || source.blocked()));
        let said = "PresentMon cannot start a session while a game with an anti-cheat runs; \
                    it tries again until the game is over";
        assert_eq!(source.problem().as_deref(), Some(said));
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(source.notes(), [said]);
        let tries = std::fs::read_to_string(folder.join("tries")).unwrap();
        assert_eq!(tries.lines().count(), 1); // (again only after BLOCKED_SECONDS)
        source.close();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_that_cannot_run_without_rights_says_so_and_one_that_works_clears_it() {
        let (folder, program) = script(
            "rights",
            r#"if [ ! -e tried ]; then
  touch tried
  echo "warning: PresentMon requires elevated privilege" >&2
  echo "error: failed to start trace session" >&2
  exit 1
fi
echo "Application,ProcessID,MsBetweenPresents"
while :; do echo "Game.exe,12,16.6"; sleep 0.02; done"#,
        );
        let mut source = PresentMonSource::new(program.to_str().unwrap(), game());
        source.read();
        let rights = "PresentMon ended at once: it needs administrator rights or the \
                      \"Performance Log Users\" group: error: failed to start trace session";
        assert!(until(10.0, || source.problem().as_deref() == Some(rights)));
        assert!(!source.blocked());
        // (started again after RETRY_SECONDS, recording once steady)
        assert!(until(15.0, || source.problem().is_none()));
        assert_eq!(source.notes(), [rights, "PresentMon is recording"]);
        assert!(until(5.0, || source.read().contains_key("game.fps")));
        source.close();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_that_ends_after_it_worked_is_said_and_started_again() {
        let (folder, program) = script(
            "restart",
            r#"echo "Application,ProcessID,MsBetweenPresents"
if [ ! -e ran ]; then
  touch ran
  for i in 1 2 3 4 5 6 7 8 9 10; do echo "Game.exe,12,16.6"; sleep 0.02; done
  exit 0
fi
while :; do echo "Game.exe,12,16.6"; sleep 0.02; done"#,
        );
        let mut source = PresentMonSource::new(program.to_str().unwrap(), game());
        source.read();
        // (how long it lived as the supervisor saw it end: at most a look later)
        let ended = |said: &str| {
            said.starts_with("PresentMon ended after ")
                && said.ends_with(" s; it starts again in 2 s")
        };
        assert!(until(10.0, || source
            .problem()
            .is_some_and(|said| ended(&said))));
        // (started again after RESTART_SECONDS, recording once steady)
        assert!(until(15.0, || source.problem().is_none()));
        let notes = source.notes();
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            ended(&notes[0]) && notes[1] == "PresentMon is recording",
            "{notes:?}"
        );
        assert!(until(5.0, || source.read().contains_key("game.fps")));
        source.close();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_output_without_a_frame_time_ends_it_and_one_not_there_is_said() {
        let (folder, program) = script(
            "columns",
            r#"echo $$ > pid
echo "Application,ProcessID,Foo"
exec sleep 30"#,
        );
        let mut source = PresentMonSource::new(program.to_str().unwrap(), game());
        source.read();
        let none = "PresentMon: no frame time column in ";
        assert!(until(10.0, || source
            .problem()
            .is_some_and(|said| said.starts_with(none))));
        assert!(until(10.0, || !alive(&folder)));
        source.close();
        std::fs::remove_dir_all(&folder).unwrap();
        let mut missing = PresentMonSource::new("/nowhere/PresentMon", game());
        missing.read();
        let said = "PresentMon not found: set path in [sensors.presentmon]";
        assert!(until(10.0, || missing.problem().as_deref() == Some(said)));
        missing.close();
    }

    /// read_frames as it was at f4a9e052: a new buffer and a string for every field of every
    /// line, and every frame's program copied into five maps (frames::add_before): what the
    /// tests and the benchmark hold the new one against.
    fn read_frames_before(shared: &Shared, told: &Told, out: impl std::io::Read) {
        let mut columns: Option<Columns> = None;
        let mut kinds = crate::frames::KindsBefore::default();
        for line in BufReader::new(out).split(b'\n') {
            let Ok(line) = line else {
                break; // the pipe closed under us
            };
            if shared.stopped() || told.ended_by_us.load(Ordering::Relaxed) {
                break;
            }
            let row = csv_row(&String::from_utf8_lossy(&line));
            let Some(known) = &columns else {
                columns = Columns::of(&row);
                if columns.is_some() {
                    told.header.store(true, Ordering::Relaxed);
                } else if row.iter().any(|column| column == "Application") {
                    // a header, but not one with a frame time
                    let shown: Vec<&String> = row.iter().take(12).collect();
                    shared.say(
                        &format!("PresentMon: no frame time column in {shown:?}"),
                        "",
                    );
                    told.ended_by_us.store(true, Ordering::Relaxed);
                    break;
                }
                continue;
            };
            if let Some((app, ms, waits)) = known.frame_of(&row) {
                if let Ok(mut counter) = shared.counter.lock() {
                    let at = shared.now();
                    crate::frames::add_before(&mut counter, &mut kinds, &app, ms, at, waits);
                }
            }
        }
    }

    /// The pieces of a pipe's output (`Pipe`).
    type Pieces<'a> = Vec<(Option<Change>, &'a [u8])>;

    /// What changes in the counter before a piece of the output is read.
    #[derive(Clone)]
    enum Change {
        Target(Option<&'static str>),
        Ignore(&'static [&'static str]),
    }

    /// PresentMon's output as its pipe gives it: piece by piece (a read never gives more than
    /// one), what changes before a piece, and, at the end, the pipe that closes under the
    /// reader (`broken`) or its end. What the counter held before each change is kept in
    /// `held`.
    struct Pipe {
        pieces: VecDeque<(Option<Change>, Vec<u8>)>,
        shared: Arc<Shared>,
        broken: bool,
        held: Arc<Mutex<String>>,
    }

    impl std::io::Read for Pipe {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let Some((change, piece)) = self.pieces.front_mut() else {
                return match self.broken {
                    true => Err(std::io::ErrorKind::BrokenPipe.into()),
                    false => Ok(0),
                };
            };
            if let Some(change) = change.take() {
                let mut counter = self.shared.counter.lock().unwrap();
                *self.held.lock().unwrap() += &counter.summary(false);
                match change {
                    Change::Target(exe) => counter.set_target(exe),
                    Change::Ignore(names) => {
                        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
                        counter.set_ignored(&names);
                    }
                }
            }
            let n = piece.len().min(into.len());
            into[..n].copy_from_slice(&piece[..n]);
            piece.drain(..n);
            if piece.is_empty() {
                self.pieces.pop_front();
            }
            Ok(n)
        }
    }

    /// What a reader of lines made of `pieces`: what the counter held before each change and
    /// holds at the end (but when the frames came), whether a header came and whether it
    /// ended PresentMon, and what it said.
    fn read_with(
        read: fn(&Shared, &Told, Pipe),
        pieces: &[(Option<Change>, &[u8])],
        broken: bool,
    ) -> String {
        let source = PresentMonSource::new("", Wanted::default());
        let told = Told::default();
        let pipe = Pipe {
            pieces: pieces
                .iter()
                .map(|(c, p)| (c.clone(), p.to_vec()))
                .collect(),
            shared: source.shared.clone(),
            broken,
            held: Arc::default(),
        };
        let before = pipe.held.clone();
        read(&source.shared, &told, pipe);
        let held = source.shared.counter.lock().unwrap().summary(false);
        let header = told.header.load(Ordering::Relaxed);
        let ended = told.ended_by_us.load(Ordering::Relaxed);
        let before = before.lock().unwrap();
        format!(
            "{before}{held}header {header}, ended {ended}, said {:?}",
            source.notes()
        )
    }

    #[test]
    fn its_lines_reach_the_counter_as_they_did_before() {
        let head: &[u8] =
            b"Application,ProcessID,MsBetweenPresents,MsCPUBusy,MsCPUWait,MsGPUBusy,MsGPUWait\n";
        let lines: &[u8] = b"warning: not a header\n\
            Game.exe,12,16.6,5,1,9,0.5\n\
            dwm.exe,4,6.9,0.3,6.6,0.1,0.2\n\
            \"My, Game.exe\",12, 8.25 ,NA,1,9,0.5\n\
            \"a\"\"b\",1,1e1,1,2,3,4\n\
            Game.exe,12,\"16.6\",5,1,9,0.5\n\
            Game.exe,12,16.6,5,1,9,0.5\r\n\
            Gam\xffe.exe,12,16.6,5,1,9,0.5\n\
            Game.exe,12,1\xff6.6,5,1,9,0.5\n\
            Game.exe,12,16.6,5,1,9,0.5,\xfe\xff\n\
            Application,ProcessID,MsBetweenPresents,MsCPUBusy,MsCPUWait,MsGPUBusy,MsGPUWait\n\
            Game.exe,12,16.6\n\
            Game.exe,12\n\
            ,12,16.6,5,1,9,0.5\n\
            \n\
            \r\n\
            Game.exe,12,NA,5,1,9,0.5\n\
            Game.exe,12,0,5,1,9,0.5\n\
            Game.exe,12,5000,5,1,9,0.5\n\
            Other,1,33.3,1_0,\xd9\xa3,9,0.5\n\
            Game.exe,12,16.7,5,1,9,0.5";
        let all = [head, lines].concat();
        let cases: Vec<(Pieces, bool)> = vec![
            // as one piece (the last line without a newline), and a byte at a time
            (vec![(None, &all[..])], false),
            (all.chunks(1).map(|b| (None, b)).collect(), false),
            // the pipe closes in the middle of a line, and after a line
            (vec![(None, &all[..all.len() - 9])], true),
            (
                vec![(None, head), (None, b"Game.exe,12,16.6,5,1,9,0.5\n")],
                true,
            ),
            // lines with "\r\n" from the header on
            (
                vec![(
                    None,
                    &b"Application,ProcessID,MsBetweenPresents\r\nGame.exe,1,16.6\r\n\
                            dwm.exe,2,6.9\r\nGame.exe,1,17\r"[..],
                )],
                false,
            ),
            // a header without a frame time: it ends PresentMon
            (
                vec![(
                    None,
                    &b"warning: x\nApplication,ProcessID,Foo\nGame.exe,1,2\n"[..],
                )],
                false,
            ),
        ];
        // the game found, the person's list changed between lines: the notes go with them
        let chrome: &[u8] = b"chrome.exe,7,6.9,1,2,3,4\nGame.exe,12,16.6,5,1,9,0.5\n";
        let changes = vec![
            (None, head),
            (None, chrome),
            (Some(Change::Target(Some("Chrome.exe"))), chrome),
            (Some(Change::Ignore(&["game", "chrome"])), chrome),
            (Some(Change::Target(None)), chrome),
            (Some(Change::Ignore(&[])), chrome),
            (Some(Change::Target(Some("game.exe"))), chrome),
        ];
        for (pieces, broken) in cases.into_iter().chain([(changes, false)]) {
            let now = read_with(read_frames, &pieces, broken);
            let before = read_with(read_frames_before, &pieces, broken);
            assert_eq!(now, before);
            assert!(
                now.contains("frames") || now.contains("ended true"),
                "{now}"
            );
        }
    }

    /// PresentMon 2.x's lines (its default columns since 2.6) for `seconds` of the programs
    /// `drawing` (name, process, present mode, frames a second), in the order they come.
    fn presentmon_lines(drawing: &[(&str, u32, &str, f64)], lines: usize) -> Vec<u8> {
        const HEAD: &str = "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,\
            PresentFlags,AllowsTearing,PresentMode,FrameType,CPUStartTime,\
            MsBetweenSimulationStart,MsPCLatency,MsBetweenPresents,MsBetweenAppStart,MsCPUBusy,\
            MsCPUWait,MsInPresentAPI,MsGPULatency,MsGPUTime,MsGPUBusy,MsGPUWait,MsVideoBusy,\
            MsAnimationError,AnimationTime,MsFlipDelay,MsBetweenDisplayChange,MsUntilDisplayed,\
            MsRenderPresentLatency,MsAllInputToPhotonLatency,MsClickToPhotonLatency";
        let mut dice = 0x9E37_79B9_7F4A_7C15_u64;
        let mut jitter = move || {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice % 2001) as f64 / 1000.0 - 1.0 // -1 to 1
        };
        let mut out = format!("{HEAD}\n");
        let mut next: Vec<f64> = drawing.iter().map(|d| 1000.0 / d.3).collect();
        for _ in 0..lines {
            let (k, at) = next
                .iter()
                .copied()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            let (app, process, mode, rate) = drawing[k];
            let ms = 1000.0 / rate * (1.0 + 0.08 * jitter());
            next[k] = at + ms;
            let gpu = ms * (0.55 + 0.2 * jitter());
            let cpu = ms * (0.35 + 0.1 * jitter());
            let (runtime, sync, flags, tearing) = match app {
                "dwm.exe" => ("Other", 0, 0, 0),
                "Cyberpunk2077.exe" => ("DXGI", 0, 512, 1),
                _ => ("DXGI", 1, 0, 0),
            };
            out += &format!(
                "{app},{process},0x0000{process:012X}0,{runtime},{sync},{flags},{tearing},{mode},\
                 Application,{:.4},NA,NA,{ms:.4},{:.4},{cpu:.4},{:.4},{:.4},{:.4},{:.4},\
                 {gpu:.4},{:.4},0.0000,{:.4},{:.4},NA,{ms:.4},{:.4},{:.4},NA,NA\n",
                at / 1000.0,
                ms * (1.0 + 0.01 * jitter()),
                ms - cpu,
                0.05 + 0.02 * jitter(),
                cpu * 0.9,
                gpu + 0.2,
                (ms - gpu).max(0.0),
                0.1 * jitter(),
                at,
                ms * 1.2,
                ms * 1.4,
            );
        }
        out.into_bytes()
    }

    /// How long a line of PresentMon takes to read: before (f4a9e052) and now, the median of
    /// 9 runs of each and their spread, per line of a mix of the compositor and a browser
    /// (144 a second each), a game (117) and an overlay (60); of the lines of the programs that
    /// never count alone; and of the game's alone. Run it with `cargo test --release -p
    /// lp-sensors what_a_line_of_presentmon_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn what_a_line_of_presentmon_costs() {
        const LINES: usize = 300_000;
        let (dwm, chrome, game, overlay) = (
            ("dwm.exe", 1468, "Composed: Flip", 144.0),
            (
                "chrome.exe",
                10236,
                "Hardware Composed: Independent Flip",
                144.0,
            ),
            (
                "Cyberpunk2077.exe",
                8840,
                "Hardware: Independent Flip",
                117.0,
            ),
            ("NVIDIA Overlay.exe", 7712, "Composed: Flip", 60.0),
        );
        let mixes = [
            ("mix", vec![dwm, chrome, game, overlay]),
            ("dropped", vec![dwm, chrome, overlay]),
            ("counted", vec![game]),
        ];
        for (name, drawing) in mixes {
            let data = presentmon_lines(&drawing, LINES);
            let lines = LINES + 1;
            let mut took: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
            let mut held: [String; 2] = [String::new(), String::new()];
            for run in 0..18 {
                let new = (run % 2 == 0) == (run % 4 < 2); // (each first as often)
                let source = PresentMonSource::new("", Wanted::default());
                let told = Told::default();
                let start = Instant::now();
                if new {
                    read_frames(&source.shared, &told, &data[..]);
                } else {
                    read_frames_before(&source.shared, &told, &data[..]);
                }
                let ns = start.elapsed().as_secs_f64() * 1e9 / lines as f64;
                took[usize::from(new)].push(ns);
                held[usize::from(new)] = source.shared.counter.lock().unwrap().summary(false);
            }
            assert_eq!(held[0], held[1], "the same frames counted");
            let said = |times: &mut Vec<f64>| {
                times.sort_by(f64::total_cmp);
                let median = times[times.len() / 2];
                (median, times[0], times[times.len() - 1])
            };
            let (before, now) = (said(&mut took[0]), said(&mut took[1]));
            println!(
                "{name:>8}: {} lines, {:.0} bytes each; ns per line, median (min-max) of {}: \
                 before {:.0} ({:.0}-{:.0}), now {:.1} ({:.1}-{:.1}): {:.1}x",
                lines,
                data.len() as f64 / lines as f64,
                took[0].len(),
                before.0,
                before.1,
                before.2,
                now.0,
                now.1,
                now.2,
                before.0 / now.0
            );
        }
    }
}
