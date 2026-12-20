//! The drives and how full they are (the psutil source's disk.*), asked on threads of their
//! own. Windows waits for a drive's answer however long it takes, and nothing cuts such a
//! call short: a network drive whose server was gone took 13 seconds to say so, and the
//! panel stood still all that time (#88). So the panel never asks a drive itself: it takes
//! what the drives said last and asks them again here, where each question is a job for a
//! thread. A drive that hangs keeps one thread, and is not asked again until it answers; the
//! others go on with another.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use indexmap::IndexMap;

use crate::osinfo::{self, Partition, Usage};

/// how long after the drives were last listed they are listed again, in seconds (a drive put
/// in or taken out)
const LIST_EVERY_S: f64 = 30.0;
/// The most threads that ask drives at once, in the whole program. One asks every drive that
/// answers at once; a drive that hangs keeps one more until it answers (never two: a drive is
/// asked one thing at a time). So up to three drives may hang at the same time (three letters
/// of one server that is gone, say) and the others still say how full they are, while the
/// threads stay few; one that waits for a drive uses no processor time.
const MOST_THREADS: usize = 4;
/// how long a job may wait while every thread is busy before one more thread is started
const PATIENCE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 500 });
/// a thread that had nothing to do for so long ends
const IDLE_END: Duration = Duration::from_secs(60);

/// The system's calls that tell of the drives. A test puts in its own: a drive that hangs, or
/// fails.
pub trait Volumes: Send + Sync {
    /// The drives the system lists, none of them asked (Windows: the letters; Linux: the
    /// mounts' table, which tells all there is).
    fn list(&self) -> Vec<Partition>;
    /// A listed drive as it tells of itself; none where there is no drive to show. Windows
    /// asks the drive its kind and file system (no file system where it did not answer);
    /// elsewhere the list told all.
    fn volume(&self, listed: &Partition) -> Option<Partition>;
    /// How full the drive at `path` is: none where it did not say.
    fn usage(&self, path: &str) -> Option<Usage>;
}

/// The system's own calls (osinfo.rs).
struct Own;

impl Volumes for Own {
    fn list(&self) -> Vec<Partition> {
        osinfo::listed()
    }

    fn volume(&self, listed: &Partition) -> Option<Partition> {
        osinfo::volume(listed)
    }

    fn usage(&self, path: &str) -> Option<Usage> {
        osinfo::usage(path)
    }
}

/// What a thread does.
#[derive(Clone, Debug, PartialEq)]
enum Job {
    /// lists the drives
    List,
    /// asks a listed drive of itself
    Volume(Partition),
    /// asks the drive at a path how full it is
    Usage(String),
}

impl Job {
    /// The drive the job asks: none for the list, which asks none.
    fn drive(&self) -> Option<&str> {
        match self {
            Job::List => None,
            Job::Volume(listed) => Some(&listed.mountpoint),
            Job::Usage(path) => Some(path),
        }
    }
}

/// What a job found.
enum Found {
    Listed(Vec<Partition>),
    Told(Option<Partition>),
    Usage(Option<Usage>),
}

#[derive(Default)]
struct State {
    /// the drives as they were last listed, and when
    listed: Vec<Partition>,
    listed_at: Option<Instant>,
    /// each listed drive as it last told of itself, by how it was listed
    told: IndexMap<Partition, Partition>,
    /// how full each drive was when it last said, by its path
    usage: IndexMap<String, Usage>,
    /// goes up with every change to the drives there are (a reader makes its list anew then)
    changes: u64,
    /// the jobs asked for, in their turn, each with when it was asked
    queue: VecDeque<(Job, Instant)>,
    /// the jobs the threads do now
    running: Vec<Job>,
    /// the threads, and how many of them wait for a job (or start: they take one at once)
    threads: usize,
    idle: usize,
}

impl State {
    /// `job` in its turn, unless it is asked for already or runs.
    fn ask(&mut self, job: Job) {
        let asked = self.queue.iter().any(|(queued, _)| *queued == job);
        if !asked && !self.running.contains(&job) {
            self.queue.push_back((job, Instant::now()));
        }
    }

    /// Where in the queue the first job is that a thread may do now: the list while no
    /// thread lists, a drive while no thread asks it (a drive is asked one thing at a time).
    fn next(&self) -> Option<usize> {
        self.queue.iter().position(|(job, _)| match job.drive() {
            None => !self.running.contains(job),
            Some(drive) => !self.running.iter().any(|on| on.drive() == Some(drive)),
        })
    }

    /// The drives as listed, each as it last told of itself (one that has not yet is left
    /// out).
    fn partitions(&self) -> Vec<Partition> {
        (self.listed.iter())
            .filter_map(|listed| self.told.get(listed).cloned())
            .collect()
    }

    /// What `job` found, kept: a drive that hangs keeps what it told and said last; one that
    /// failed drops out, as a drive that is gone.
    fn keep(&mut self, job: &Job, found: Found) {
        match (job, found) {
            (Job::List, Found::Listed(listed)) => {
                self.listed_at = Some(Instant::now());
                if listed != self.listed {
                    self.listed = listed;
                    self.changes += 1;
                }
                // (what a drive no more listed told goes with it)
                let still = &self.listed;
                self.told.retain(|listed, _| still.contains(listed));
                for listed in self.listed.clone() {
                    self.ask(Job::Volume(listed));
                }
            }
            (Job::Volume(listed), Found::Told(told)) => {
                let shown = told.as_ref().is_some_and(|told| !told.fstype.is_empty());
                match told {
                    Some(told) => {
                        if self.listed.contains(listed) && self.told.get(listed) != Some(&told) {
                            self.told.insert(listed.clone(), told);
                            self.changes += 1;
                        }
                    }
                    None => {
                        if self.told.shift_remove(listed).is_some() {
                            self.changes += 1;
                        }
                    }
                }
                if !shown {
                    // (a drive that did not answer is not shown: not asked how full it is)
                    let drive = &listed.mountpoint;
                    (self.queue)
                        .retain(|(job, _)| !matches!(job, Job::Usage(path) if path == drive));
                }
            }
            (Job::Usage(path), Found::Usage(usage)) => match usage {
                Some(usage) => {
                    self.usage.insert(path.clone(), usage);
                }
                None => {
                    self.usage.shift_remove(path);
                }
            },
            _ => {}
        }
    }
}

/// What the drives said last, and the threads that ask them.
pub struct Drives {
    volumes: Arc<dyn Volumes>,
    state: Mutex<State>,
    /// a job for a thread that waits
    wake: Condvar,
}

impl Drives {
    pub fn new(volumes: Arc<dyn Volumes>) -> Arc<Drives> {
        Arc::new(Drives {
            volumes,
            state: Mutex::default(),
            wake: Condvar::new(),
        })
    }

    /// The system's drives, the same for the whole program: a drive that hangs is asked by
    /// one thread, also when config.toml read again makes a new source.
    pub fn system() -> Arc<Drives> {
        static OWN: OnceLock<Arc<Drives>> = OnceLock::new();
        Arc::clone(OWN.get_or_init(|| Drives::new(Arc::new(Own))))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The count of changes to the drives there are: a reader's list is made anew when it
    /// moved.
    pub fn changes(&self) -> u64 {
        self.state().changes
    }

    /// The drives as listed, each as it last told of itself, and the count of changes they
    /// are of; none where they did not change since `seen`.
    pub fn partitions(&self, seen: Option<u64>) -> Option<(u64, Vec<Partition>)> {
        let state = self.state();
        (seen != Some(state.changes)).then(|| (state.changes, state.partitions()))
    }

    /// Asks the drives at `paths` how full they are, and lists the drives where that is due
    /// (`empty`: the reader has none, they are listed every time then); each on a thread,
    /// never what is asked already. Gives what each said last, none where it said nothing
    /// yet (or failed): nothing here waits for a drive.
    pub fn ask(self: &Arc<Self>, paths: &[String], empty: bool) -> Vec<Option<Usage>> {
        let mut state = self.state();
        let due = (state.listed_at).is_none_or(|at| at.elapsed().as_secs_f64() > LIST_EVERY_S);
        if due || empty {
            state.ask(Job::List);
        }
        for path in paths {
            state.ask(Job::Usage(path.clone()));
        }
        self.help(&mut state);
        (paths.iter())
            .map(|path| state.usage.get(path).copied())
            .collect()
    }

    /// Whether nothing is asked for and no thread asks a drive; a job that waits gets a
    /// thread meanwhile, as when the drives are asked.
    pub fn settled(self: &Arc<Self>) -> bool {
        let mut state = self.state();
        self.help(&mut state);
        state.queue.is_empty() && state.running.is_empty()
    }

    /// The threads there are.
    #[cfg(test)]
    pub fn threads(&self) -> usize {
        self.state().threads
    }

    /// A job a thread may do now: a thread that waits is woken; where none waits, the first
    /// is started, or one more where the job waited for its turn (the threads there are hang
    /// on drives), MOST_THREADS in all.
    fn help(self: &Arc<Self>, state: &mut State) {
        let Some(at) = state.next() else {
            return;
        };
        if state.idle > 0 {
            self.wake.notify_one();
            return;
        }
        let waited = state.queue[at].1.elapsed() >= PATIENCE;
        if state.threads == 0 || (waited && state.threads < MOST_THREADS) {
            let drives = Arc::clone(self);
            let thread = std::thread::Builder::new().name("sensors-drives".into());
            if thread.spawn(move || drives.work()).is_ok() {
                state.threads += 1;
                state.idle += 1;
            }
        }
    }

    /// A thread's: the jobs in their turn, until none came for a while.
    fn work(&self) {
        let mut state = self.state();
        state.idle -= 1; // (it started)
        loop {
            if let Some((job, _)) = state.next().and_then(|at| state.queue.remove(at)) {
                state.running.push(job.clone());
                if state.idle > 0 && state.next().is_some() {
                    self.wake.notify_one(); // (another thread takes the next)
                }
                drop(state);
                // (no lock held while the system takes its time; a call that panicked
                // found nothing)
                let found = catch_unwind(AssertUnwindSafe(|| self.run(&job)));
                state = self.state();
                if let Some(at) = state.running.iter().position(|on| *on == job) {
                    state.running.swap_remove(at);
                }
                if let Ok(found) = found {
                    state.keep(&job, found);
                }
                continue;
            }
            state.idle += 1;
            let (back, waited) =
                (self.wake.wait_timeout(state, IDLE_END)).unwrap_or_else(PoisonError::into_inner);
            state = back;
            state.idle -= 1;
            if waited.timed_out() && state.next().is_none() {
                break;
            }
        }
        state.threads -= 1;
    }

    fn run(&self, job: &Job) -> Found {
        match job {
            Job::List => Found::Listed(self.volumes.list()),
            Job::Volume(listed) => Found::Told(self.volumes.volume(listed)),
            Job::Usage(path) => Found::Usage(self.volumes.usage(path)),
        }
    }

    /// The drives listed again at the next question, as 30 seconds later.
    #[cfg(test)]
    pub fn list_again(&self) {
        self.state().listed_at = None;
    }
}

/// Drives of a test's own: each answers at once, or hangs until the test lets it go (a
/// network drive whose server is gone), or fails as Windows' did after it (error 64).
#[cfg(test)]
pub mod fake {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use super::Volumes;
    use crate::osinfo::{usage_percent, Partition, Usage};

    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    /// the longest a drive hangs where the test does not let it go (Windows' 13 seconds,
    /// shortened): a reader that waited for it would take this long
    pub const HANG_S: f64 = 10.0;

    #[derive(Default)]
    pub struct Fake {
        /// the drives' mount points ("": the list, which can hang too)
        drives: Vec<String>,
        hanging: Mutex<HashSet<String>>,
        failing: Mutex<HashSet<String>>,
        /// a drive let go
        gone: Condvar,
        /// every call: what was asked of which drive
        calls: Mutex<Vec<(&'static str, String)>>,
        /// the calls that wait for an answer now, and the most that did at once
        now: AtomicUsize,
        most: AtomicUsize,
        /// the GiB a drive has used: one more with every answer, so its numbers move
        used: AtomicUsize,
    }

    fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl Fake {
        pub fn with(drives: &[&str]) -> Fake {
            Fake {
                drives: drives.iter().map(|drive| drive.to_string()).collect(),
                ..Fake::default()
            }
        }

        /// What is asked of `drive` waits from now on, until it is let go.
        pub fn hang(&self, drive: &str) {
            locked(&self.hanging).insert(drive.to_string());
        }

        /// `drive` answers again, with an error where it `fails`.
        pub fn let_go(&self, drive: &str, fails: bool) {
            if fails {
                locked(&self.failing).insert(drive.to_string());
            }
            locked(&self.hanging).remove(drive);
            self.gone.notify_all();
        }

        /// How often `what` was asked of `drive`.
        pub fn calls(&self, what: &str, drive: &str) -> usize {
            (locked(&self.calls).iter())
                .filter(|(asked, of)| *asked == what && of == drive)
                .count()
        }

        /// The calls that wait for an answer now.
        pub fn waiting(&self) -> usize {
            self.now.load(Ordering::SeqCst)
        }

        /// The most calls that waited at once.
        pub fn most(&self) -> usize {
            self.most.load(Ordering::SeqCst)
        }

        /// Whether `drive` answered (it waits while it hangs).
        fn call(&self, what: &'static str, drive: &str) -> bool {
            locked(&self.calls).push((what, drive.to_string()));
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            let end = Instant::now() + Duration::from_secs_f64(HANG_S);
            let mut hanging = locked(&self.hanging);
            while hanging.contains(drive) {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                hanging = (self.gone.wait_timeout(hanging, left))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            drop(hanging);
            self.now.fetch_sub(1, Ordering::SeqCst);
            !locked(&self.failing).contains(drive)
        }
    }

    impl Volumes for Fake {
        fn list(&self) -> Vec<Partition> {
            self.call("list", "");
            (self.drives.iter())
                .map(|drive| Partition {
                    device: drive.clone(),
                    mountpoint: drive.clone(),
                    fstype: String::new(),
                    opts: String::new(),
                })
                .collect()
        }

        fn volume(&self, listed: &Partition) -> Option<Partition> {
            let answered = self.call("volume", &listed.mountpoint);
            Some(Partition {
                fstype: if answered { "ext4" } else { "" }.into(),
                opts: "rw".into(),
                ..listed.clone()
            })
        }

        fn usage(&self, path: &str) -> Option<Usage> {
            if !self.call("usage", path) {
                return None;
            }
            let used = (self.used.fetch_add(1, Ordering::SeqCst) + 1) as f64 * GIB;
            let total = 1000.0 * GIB;
            Some(Usage {
                total,
                used,
                free: total - used,
                percent: usage_percent(used, total),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Fake, HANG_S};
    use super::*;

    /// Asks as the panel does at every snapshot, until `done` or seconds are up; each
    /// question answered at once (none waits for a drive).
    fn ask_until(drives: &Arc<Drives>, paths: &[&str], mut done: impl FnMut() -> bool) {
        let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        let end = Instant::now() + Duration::from_secs_f64(HANG_S / 2.0);
        while !done() {
            assert!(Instant::now() < end, "not done in time");
            let start = Instant::now();
            drives.ask(&paths, false);
            assert!(
                start.elapsed() < Duration::from_secs(1),
                "the question waited"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_list_that_hangs_holds_up_no_question_and_is_asked_once() {
        let fake = Arc::new(Fake::with(&["/", "/data"]));
        fake.hang("");
        let drives = Drives::new(fake.clone());
        let start = Instant::now();
        assert_eq!(drives.ask(&["/".into()], true), vec![None]);
        assert!(start.elapsed() < Duration::from_secs(1));
        // ("/" says how full it is on another thread meanwhile)
        ask_until(&drives, &["/"], || {
            drives.ask(&["/".into()], true)[0].is_some()
        });
        assert_eq!((drives.threads(), fake.calls("list", "")), (2, 1));
        assert!(drives
            .partitions(None)
            .is_some_and(|(_, found)| found.is_empty()));
        fake.let_go("", false);
        ask_until(&drives, &["/"], || drives.settled());
        let (_, found) = drives.partitions(None).expect("listed");
        let found: Vec<&str> = found.iter().map(|part| part.mountpoint.as_str()).collect();
        assert_eq!(found, ["/", "/data"]);
    }

    #[test]
    fn however_many_drives_hang_the_threads_stay_few() {
        let names: Vec<String> = (1..=8).map(|n| format!("/net{n}")).collect();
        let fake = Arc::new(Fake::with(
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        ));
        for name in &names {
            fake.hang(name);
        }
        let drives = Drives::new(fake.clone());
        let paths: Vec<&str> = names.iter().map(String::as_str).collect();
        // (the threads grow to their most, each on a drive of its own, and no further)
        ask_until(&drives, &paths, || {
            drives.threads() == MOST_THREADS && fake.waiting() == MOST_THREADS
        });
        for _ in 0..40 {
            drives.ask(
                &paths.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
                true,
            );
            assert!(drives.threads() <= MOST_THREADS);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(drives.threads(), MOST_THREADS);
        assert_eq!(fake.waiting(), MOST_THREADS);
        assert_eq!(fake.most(), MOST_THREADS);
        for name in &names {
            let asked = fake.calls("volume", name) + fake.calls("usage", name);
            assert!(asked <= 1, "{name} asked {asked} times while it hangs");
        }
        // they answer: every drive is told, and says how full it is
        for name in &names {
            fake.let_go(name, false);
        }
        ask_until(&drives, &paths, || {
            let all = paths
                .iter()
                .map(|path| path.to_string())
                .collect::<Vec<_>>();
            drives.ask(&all, false).iter().all(Option::is_some)
                && drives
                    .partitions(None)
                    .is_some_and(|(_, found)| found.len() == 8)
        });
        assert!(drives.threads() <= MOST_THREADS && fake.most() <= MOST_THREADS);
    }

    #[test]
    fn a_drive_is_asked_one_thing_at_a_time() {
        let fake = Arc::new(Fake::with(&["/", "/net"]));
        let drives = Drives::new(fake.clone());
        ask_until(&drives, &["/", "/net"], || {
            drives.settled() && drives.ask(&["/net".into()], false)[0].is_some()
        });
        fake.hang("/net");
        ask_until(&drives, &["/", "/net"], || fake.waiting() == 1);
        // (counted once it waits: a call that came as /net began to hang, or just before it,
        // is counted as it came, and may be the one that waits)
        let asked = fake.calls("usage", "/net");
        // listed again: /net is asked of itself only once it answered how full it is
        drives.list_again();
        let volume = fake.calls("volume", "/net");
        ask_until(&drives, &["/", "/net"], || {
            fake.calls("volume", "/") == volume + 1
        });
        let mut rounds = 0;
        ask_until(&drives, &["/", "/net"], || {
            rounds += 1;
            rounds > 40
        });
        assert_eq!(fake.calls("volume", "/net"), volume);
        assert_eq!(fake.calls("usage", "/net"), asked);
        assert_eq!(fake.calls("volume", "/"), volume + 1); // (the others are listed)
        fake.let_go("/net", false);
        ask_until(&drives, &[], || drives.settled());
        assert_eq!(fake.calls("volume", "/net"), volume + 1);
    }
}
