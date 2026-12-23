//! Files that lie in memory and not on a disk: what a phone that draws for itself was given
//! over the network (lp-phone). They have paths as files have (`/lp-phone-3/app/fonts/...`),
//! and what reads a theme's pictures, its fonts and the app's own pictures asks here first
//! ([`read`]); any other path is read from the disk as ever.
//!
//! A shelf also knows files it has not got: those it was told of, by the name they can be asked
//! for with. Reading one fails as for a file that is not there, and the shelf notes what was
//! missed, so that who fills it can ask for exactly that.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};

/// What a shelf's folder is called, with its number after it.
const NAME: &str = "lp-phone-";

/// The bytes of a file on a shelf, shared: a font's live as long as a face made of them.
pub type Bytes = Arc<[u8]>;

#[derive(Default)]
struct Inside {
    /// each file by its path below the shelf: what it is asked for with, and its bytes where
    /// they are here
    files: BTreeMap<String, (String, Option<Bytes>)>,
    /// folders whose files come together, as one: the path they begin with, and its name
    packs: BTreeMap<String, String>,
    /// what was missed, by its name: the path it was read by
    missed: BTreeMap<String, String>,
}

/// A shelf: a folder of files in memory.
pub struct Shelf {
    number: u64,
    inside: Mutex<Inside>,
}

/// How many shelves there are: with none (the app, always) nothing is looked up.
static SHELVES: AtomicUsize = AtomicUsize::new(0);

fn shelves() -> &'static RwLock<HashMap<u64, Arc<Shelf>>> {
    static ALL: OnceLock<RwLock<HashMap<u64, Arc<Shelf>>>> = OnceLock::new();
    ALL.get_or_init(Default::default)
}

/// The shelf a path leads to, and the path below it.
fn found(path: &Path) -> Option<(Arc<Shelf>, String)> {
    if SHELVES.load(Ordering::Acquire) == 0 {
        return None;
    }
    let mut parts = path.components();
    let number = parts.find_map(|part| match part {
        Component::Normal(name) => name.to_str()?.strip_prefix(NAME)?.parse::<u64>().ok(),
        _ => None,
    })?;
    let mut below = String::new();
    for part in parts {
        match part {
            Component::Normal(name) => {
                if !below.is_empty() {
                    below.push('/');
                }
                below.push_str(name.to_str()?);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    let all = shelves().read().unwrap_or_else(PoisonError::into_inner);
    all.get(&number).map(|shelf| (Arc::clone(shelf), below))
}

impl Shelf {
    /// A shelf of its own, empty; it is there until [`Shelf::clear_away`].
    pub fn new() -> Arc<Shelf> {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let shelf = Arc::new(Shelf {
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
            inside: Mutex::default(),
        });
        let mut all = shelves().write().unwrap_or_else(PoisonError::into_inner);
        all.insert(shelf.number, Arc::clone(&shelf));
        SHELVES.store(all.len(), Ordering::Release);
        shelf
    }

    /// The shelf gone: its paths lead nowhere from now on.
    pub fn clear_away(&self) {
        let mut all = shelves().write().unwrap_or_else(PoisonError::into_inner);
        all.remove(&self.number);
        SHELVES.store(all.len(), Ordering::Release);
    }

    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The path of `below` on this shelf.
    pub fn path(&self, below: &str) -> PathBuf {
        let mut path = PathBuf::from("/");
        path.push(format!("{NAME}{}", self.number));
        path.extend(below.split('/').filter(|part| !part.is_empty()));
        path
    }

    /// A file told of: its path below the shelf and what it is asked for with; its bytes where
    /// they are here.
    pub fn tell(&self, below: &str, name: &str, bytes: Option<Bytes>) {
        let mut inside = self.lock();
        inside
            .files
            .insert(below.to_string(), (name.to_string(), bytes));
    }

    /// A folder told of whose files come as one: every path that begins with `below` which is
    /// not on the shelf misses `name`. Whether it is news.
    pub fn tell_pack(&self, below: &str, name: &str) -> bool {
        let known = (self.lock().packs).insert(below.to_string(), name.to_string());
        known.as_deref() != Some(name)
    }

    /// The files told of by this name are here.
    pub fn put(&self, name: &str, bytes: &Bytes) {
        let mut inside = self.lock();
        for (known, held) in inside.files.values_mut() {
            if known == name {
                *held = Some(Arc::clone(bytes));
            }
        }
        inside.missed.remove(name);
    }

    /// What begins with `below` taken off the shelf; the names of the packs among it.
    pub fn drop_folder(&self, below: &str) -> Vec<String> {
        let mut inside = self.lock();
        inside.files.retain(|path, _| !path.starts_with(below));
        let packs = std::mem::take(&mut inside.packs);
        let (gone, others) = packs
            .into_iter()
            .partition(|(path, _)| path.starts_with(below));
        inside.packs = others;
        let gone: BTreeMap<String, String> = gone;
        gone.into_values().collect()
    }

    /// The names of what was read and is not here, since this was asked last.
    pub fn missed(&self) -> BTreeSet<String> {
        std::mem::take(&mut self.lock().missed)
            .into_keys()
            .collect()
    }

    /// Those of them that were read below the folder `below`; the others stay to be asked for.
    pub fn missed_below(&self, below: &str) -> BTreeSet<String> {
        let mut inside = self.lock();
        let missed = std::mem::take(&mut inside.missed);
        let (these, others) = missed
            .into_iter()
            .partition(|(_, path)| path.starts_with(below));
        inside.missed = others;
        these.into_keys().collect()
    }

    /// The folders whose files come as the one of this name.
    pub fn packs_of(&self, name: &str) -> Vec<String> {
        let inside = self.lock();
        let packs = inside.packs.iter().filter(|(_, known)| *known == name);
        packs.map(|(below, _)| below.clone()).collect()
    }

    /// The names of all that is told of.
    pub fn names(&self) -> BTreeSet<String> {
        let inside = self.lock();
        let files = inside.files.values().map(|(name, _)| name);
        files.chain(inside.packs.values()).cloned().collect()
    }

    fn read(&self, below: &str) -> Option<Bytes> {
        let mut inside = self.lock();
        let name = match inside.files.get(below) {
            Some((_, Some(bytes))) => return Some(Arc::clone(bytes)),
            Some((name, None)) => name.clone(),
            None => {
                let pack = (inside.packs.iter()).find(|(path, _)| below.starts_with(*path));
                pack?.1.clone()
            }
        };
        inside.missed.insert(name, below.to_string());
        None
    }
}

/// Whether the path is on a shelf, whatever is there.
pub fn holds(path: &Path) -> bool {
    found(path).is_some()
}

/// The bytes of a file on a shelf: None for a path that is on none, Some(None) for one that is
/// not there (not yet: it is noted as missed).
pub fn held(path: &Path) -> Option<Option<Bytes>> {
    found(path).map(|(shelf, below)| shelf.read(&below))
}

/// `std::fs::read`, of a shelf where the path leads to one.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    match held(path) {
        None => std::fs::read(path),
        Some(Some(bytes)) => Ok(bytes.to_vec()),
        Some(None) => Err(io::ErrorKind::NotFound.into()),
    }
}

/// The files right in the folder `path`, of a shelf where it leads to one, as the system lists
/// them (a shelf's in their order).
pub fn list(path: &Path) -> io::Result<Vec<PathBuf>> {
    let Some((shelf, below)) = found(path) else {
        return std::fs::read_dir(path).map(|dir| {
            dir.filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .collect()
        });
    };
    let folder = match below.is_empty() {
        true => below,
        false => format!("{below}/"),
    };
    let inside = shelf.lock();
    let names = inside.files.keys().filter_map(|file| {
        let name = file.strip_prefix(&folder)?;
        (!name.contains('/')).then(|| shelf.path(file))
    });
    Ok(names.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shelf_s_files_are_read_by_their_paths_and_what_is_missed_is_noted() {
        let shelf = Shelf::new();
        let bytes: Bytes = Arc::from(&b"letters"[..]);
        shelf.tell("app/fonts/a.ttf", "aa", None);
        shelf.tell("app/fonts/b.ttf", "bb", Some(Arc::clone(&bytes)));
        shelf.tell("app/fonts/more/c.ttf", "cc", None);
        shelf.tell_pack("app/fan/", "ff");
        let a = shelf.path("app/fonts/a.ttf");
        assert_eq!(read(&a).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(read(shelf.path("app/fonts/b.ttf")).unwrap(), b"letters");
        assert_eq!(
            read(shelf.path("app/fan/one.png")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        // (a file nobody told of is not there, and nothing can be asked for)
        assert!(read(shelf.path("app/none")).is_err());
        let missed: Vec<String> = shelf.missed().into_iter().collect();
        assert_eq!(missed, ["aa", "ff"]);
        assert!(shelf.missed().is_empty());
        shelf.put("aa", &bytes);
        assert_eq!(read(&a).unwrap(), b"letters");
        let listed = list(&shelf.path("app/fonts")).unwrap();
        assert_eq!(
            listed,
            [shelf.path("app/fonts/a.ttf"), shelf.path("app/fonts/b.ttf")]
        );
        shelf.drop_folder("app/fonts/");
        assert!(read(&a).is_err() && shelf.missed().is_empty());
        // (gone: its paths are the disk's again, where nothing is)
        shelf.clear_away();
        assert!(!holds(&a));
        assert!(read(&a).is_err());
    }
}
