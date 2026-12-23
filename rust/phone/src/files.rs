//! The files a look names: the app's own (fonts, the fans' and the earth's pictures, the
//! language), the theme folder's, and the computer's fonts that stand in for letters the
//! theme's have not. The computer names them and has them ready where they are; the phone asks
//! for what it finds missing as it draws.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use lp_py::{Dict, Value};
use sha2::{Digest, Sha256};

/// A file larger than this is named by its place, size and time of its last change instead of
/// by its content: a folder of photos is not read whole for a look.
const NAMED_BY_CONTENT: u64 = 1 << 20;
/// A theme folder's files named at most, and the largest of them.
const MOST_FILES: usize = 4000;
const MOST_BYTES: u64 = 64 << 20;
/// A computer's font larger than this is not sent to a phone (its letters stay boxes there).
const MOST_FONT: u64 = 40 << 20;
/// What the renderer reads of a theme's folder: its pictures and fonts.
const READ: [(&str, &str); 9] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("ttf", "font/ttf"),
    ("otf", "font/otf"),
    ("ttc", "font/collection"),
];
/// What a file of no kind of its own is served as.
pub const PLAIN: &str = "application/octet-stream";
/// Several files as one: this, how many (u32), each one's path (its length, u16) and size
/// (u32), then their bytes, all numbers little-endian (as the website's data has it).
const PACK: &[u8; 4] = b"LPK1";

/// Where a named file's bytes come from when they are asked for.
#[derive(Clone)]
pub enum Place {
    Here(Arc<Vec<u8>>),
    Path(PathBuf),
    /// several files as one: each one's path in it and where it is
    Pack(Arc<Vec<(String, PathBuf)>>),
    /// the list of the computer's fonts ([`Letters`])
    Letters,
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Place::Here(_) => "Here",
            Place::Path(_) => "Path",
            Place::Pack(_) => "Pack",
            Place::Letters => "Letters",
        })
    }
}

impl Place {
    pub fn bytes(&self) -> Option<Arc<Vec<u8>>> {
        match self {
            Place::Here(bytes) => Some(Arc::clone(bytes)),
            Place::Path(path) => std::fs::read(path).ok().map(Arc::new),
            Place::Pack(files) => packed(files).map(Arc::new),
            Place::Letters => Some(Arc::new(letters().table.clone())),
        }
    }
}

/// A file named: its path below its folder, its name, how large it is and what it is.
#[derive(Clone, Debug)]
pub struct Named {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub kind: &'static str,
    pub place: Place,
}

impl Named {
    fn value(&self) -> Value {
        let size = i64::try_from(self.size).unwrap_or(i64::MAX);
        Value::List(vec![
            self.path.clone().into(),
            self.name.clone().into(),
            size.into(),
        ])
    }
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of these bytes in hexadecimal: a file's name.
pub fn name_of(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes))
}

/// What tells a file from the one that was there before it: its place, size and last change.
fn stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let changed = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), changed.as_nanos()))
}

fn named_by_place(paths: &[(&Path, (u64, u128))]) -> String {
    let mut hash = Sha256::new();
    hash.update(lp_py::VERSION);
    for (path, (size, changed)) in paths {
        hash.update(path.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update(size.to_le_bytes());
        hash.update(changed.to_le_bytes());
    }
    hex(hash.finalize())
}

/// The name and the size of the file at `path`; each file is read for it once.
fn name_at(path: &Path) -> Option<(String, u64)> {
    type Known = HashMap<PathBuf, ((u64, u128), String)>;
    static KNOWN: OnceLock<Mutex<Known>> = OnceLock::new();
    let now = stamp(path)?;
    let known = KNOWN.get_or_init(Default::default);
    let mut known = known.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((then, name)) = known.get(path) {
        if *then == now {
            return Some((name.clone(), now.0));
        }
    }
    let name = match now.0 <= NAMED_BY_CONTENT {
        true => name_of(&std::fs::read(path).ok()?),
        false => named_by_place(&[(path, now)]),
    };
    known.insert(path.to_path_buf(), (now, name.clone()));
    Some((name, now.0))
}

/// The file at `path`, to be known as `below`.
pub fn named(below: String, path: &Path, kind: &'static str) -> Option<Named> {
    let (name, size) = name_at(path)?;
    Some(Named {
        path: below,
        name,
        size,
        kind,
        place: Place::Path(path.to_path_buf()),
    })
}

/// These bytes as a named file.
pub fn here(bytes: Vec<u8>, kind: &'static str) -> Named {
    Named {
        path: String::new(),
        name: name_of(&bytes),
        size: bytes.len() as u64,
        kind,
        place: Place::Here(Arc::new(bytes)),
    }
}

fn kind_of(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_lowercase();
    READ.iter()
        .find(|(e, _)| *e == ending)
        .map(|(_, kind)| *kind)
}

/// The files right in the folder `path`, by name.
fn listed(path: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = entries.map(|entry| entry.path()).collect();
    found.sort();
    found
}

/// Files of a look that belong together, below one folder: `at` is another word where one of
/// them is another.
#[derive(Clone, Debug, Default)]
pub struct Folder {
    pub at: String,
    pub files: Vec<Named>,
    pub packs: Vec<Named>,
}

impl Folder {
    fn of(files: Vec<Named>, packs: Vec<Named>) -> Folder {
        let mut hash = Sha256::new();
        for file in files.iter().chain(&packs) {
            hash.update(file.path.as_bytes());
            hash.update([0]);
            hash.update(file.name.as_bytes());
        }
        let at = hex(hash.finalize())[..12].to_string();
        Folder { at, files, packs }
    }

    pub fn value(&self) -> Value {
        let list = |files: &[Named]| Value::List(files.iter().map(Named::value).collect());
        let mut told = Dict::default();
        told.insert("at".into(), self.at.clone().into());
        told.insert("files".into(), list(&self.files));
        if !self.packs.is_empty() {
            told.insert("packs".into(), list(&self.packs));
        }
        Value::Dict(told)
    }

    pub fn name_of(&self, below: &str) -> Option<&str> {
        let file = self.files.iter().find(|file| file.path == below)?;
        Some(&file.name)
    }
}

/// The app's own files a theme's frames can be drawn of, beside its fonts at `fonts`: the
/// fonts, the fans' pictures as one, the earth's, and the words of `language`.
pub fn of_the_app(fonts: &Path, locale: &Path, language: &str) -> Folder {
    let mut files = Vec::new();
    let mut packs = Vec::new();
    let below = |folder: &str, path: &Path| {
        let name = path.file_name()?.to_str()?;
        Some(format!("{folder}/{name}"))
    };
    for path in listed(fonts) {
        let Some(kind) = kind_of(&path).filter(|kind| kind.starts_with("font/")) else {
            continue;
        };
        files.extend(below("fonts", &path).and_then(|below| named(below, &path, kind)));
    }
    for path in listed(&lp_render::earth::maps_dir(fonts)) {
        let Some(kind) = kind_of(&path) else { continue };
        files.extend(below("assets/earth", &path).and_then(|below| named(below, &path, kind)));
    }
    if language != "en" {
        let path = locale.join(format!("{language}.json"));
        let below = format!("locale/{language}.json");
        files.extend(named(below, &path, "application/json"));
    }
    packs.extend(pack(
        "assets/light3d/fan/",
        &lp_render::fan::pictures_dir(fonts),
    ));
    Folder::of(files, packs)
}

/// The pictures of a folder as one file (the fans turn through all of theirs at once).
fn pack(below: &str, folder: &Path) -> Option<Named> {
    let files: Vec<PathBuf> = (listed(folder).into_iter())
        .filter(|path| kind_of(path).is_some())
        .collect();
    let stamps: Vec<(&Path, (u64, u128))> = (files.iter())
        .filter_map(|path| Some((path.as_path(), stamp(path)?)))
        .collect();
    if stamps.is_empty() {
        return None;
    }
    let size = stamps.iter().map(|(_, (size, _))| size).sum();
    let name = named_by_place(&stamps);
    let members = files.iter().filter_map(|path| {
        let name = path.file_name()?.to_str()?;
        Some((name.to_string(), path.clone()))
    });
    Some(Named {
        path: below.to_string(),
        name,
        size,
        kind: PLAIN,
        place: Place::Pack(Arc::new(members.collect())),
    })
}

fn packed(files: &[(String, PathBuf)]) -> Option<Vec<u8>> {
    let read: Vec<(&str, Vec<u8>)> = (files.iter())
        .map(|(name, path)| Some((name.as_str(), std::fs::read(path).ok()?)))
        .collect::<Option<_>>()?;
    let mut out = PACK.to_vec();
    out.extend((read.len() as u32).to_le_bytes());
    for (name, data) in &read {
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend((data.len() as u32).to_le_bytes());
    }
    for (_, data) in &read {
        out.extend(data);
    }
    Some(out)
}

/// A pack's files, each one's path in it and where it lies in `data`.
pub fn unpacked(data: &[u8]) -> Option<Vec<(String, std::ops::Range<usize>)>> {
    let take = |at: usize, n: usize| data.get(at..at.checked_add(n)?);
    let short = |at: usize| {
        Some(usize::from(u16::from_le_bytes(
            take(at, 2)?.try_into().ok()?,
        )))
    };
    let long = |at: usize| {
        let n = u32::from_le_bytes(take(at, 4)?.try_into().ok()?);
        usize::try_from(n).ok()
    };
    if take(0, 4)? != PACK {
        return None;
    }
    let (count, mut at) = (long(4)?, 8);
    let mut found = Vec::new();
    for _ in 0..count {
        let length = short(at)?;
        let name = String::from_utf8(take(at + 2, length)?.to_vec()).ok()?;
        found.push((name, long(at + 2 + length)?));
        at += 6 + length;
    }
    let mut placed = Vec::with_capacity(found.len());
    for (name, size) in found {
        take(at, size)?;
        placed.push((name, at..at + size));
        at += size;
    }
    Some(placed)
}

/// The pictures and fonts in a theme's folder and the folders in it.
pub fn of_the_theme(root: Option<&Path>) -> Folder {
    let mut files = Vec::new();
    let mut folders: Vec<(String, PathBuf)> = root
        .map(|root| (String::new(), root.to_path_buf()))
        .into_iter()
        .collect();
    while let Some((below, folder)) = folders.pop() {
        for path in listed(&folder) {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let below = format!("{below}{name}");
            if path.is_dir() {
                // (a link may lead round in a circle: not followed)
                if !path.is_symlink() {
                    folders.push((format!("{below}/"), path));
                }
                continue;
            }
            let Some(kind) = kind_of(&path) else { continue };
            files.extend(named(below, &path, kind).filter(|file| file.size <= MOST_BYTES));
            if files.len() >= MOST_FILES {
                return Folder::of(files, Vec::new());
            }
        }
    }
    Folder::of(files, Vec::new())
}

/// A picture of a snapshot as a file: its pixels as they are.
pub fn picture_file(picture: &lp_pixels::Image) -> Option<Named> {
    let data = lp_devices::png::encode(picture).ok()?;
    Some(here(data, "image/png"))
}

/// The picture of such a file.
pub fn picture_of(data: &[u8]) -> Option<lp_pixels::Image> {
    let picture = lp_decode::decode(data).ok()?;
    // (as it was written: with or without its alpha, or grey)
    let mode = match picture.kind {
        lp_decode::Kind::L => lp_pixels::Mode::L,
        lp_decode::Kind::RGB => lp_pixels::Mode::RGB,
        _ => lp_pixels::Mode::RGBA,
    };
    lp_decode::opened(&picture, mode).ok()
}

// -- letters the theme's fonts have not ---------------------------------------------------------

/// The computer's fonts that stand in for letters the theme's have not
/// (lp_text::fallback's), as a phone is told of them: which letters each has, so that the
/// phone finds the same one, and the font itself asked for only where a letter of it is shown.
pub struct Letters {
    /// the list as a file: `{"fonts": [[regular, bold, index], ...], "scripts": {language:
    /// [...]}, "files": {path: [name, {index: ranges}]}}`, the paths the fonts' own on the
    /// phone, a font's ranges its first and last letters in turn
    pub table: Vec<u8>,
    /// the list's name, and the fonts in it
    pub name: String,
    pub fonts: Vec<Named>,
}

/// The computer's: worked out once, the first time a phone needs it.
pub fn letters() -> &'static Letters {
    static FOUND: OnceLock<Letters> = OnceLock::new();
    FOUND.get_or_init(|| {
        let chain = lp_text::fallback::system_fallbacks();
        letters_of(&chain.fonts, &chain.scripts)
    })
}

type Entry = lp_text::fallback::Entry;

fn letters_of(fonts: &[Entry], scripts: &HashMap<String, Vec<Entry>>) -> Letters {
    let mut found: Vec<Named> = Vec::new();
    let mut files = Dict::default();
    // (a font's path on the phone: its number and what it is called here)
    let mut place = |path: &str, index: i64| -> Option<String> {
        let here = Path::new(path);
        let (name, size) = name_at(here).filter(|(_, size)| *size <= MOST_FONT)?;
        let ranges = lp_text::fallback::told(here, index)?;
        let known = found
            .iter()
            .find(|font| matches!(&font.place, Place::Path(p) if p == here));
        let below = match known {
            Some(font) => font.path.clone(),
            None => {
                let called = here.file_name()?.to_str()?;
                let below = format!("{}/{called}", found.len());
                found.push(Named {
                    path: below.clone(),
                    name: name.clone(),
                    size,
                    kind: kind_of(here).unwrap_or(PLAIN),
                    place: Place::Path(here.to_path_buf()),
                });
                below
            }
        };
        let entry = files
            .entry(below.clone())
            .or_insert_with(|| Value::List(vec![name.into(), Value::Dict(Dict::default())]));
        if let Value::List(entry) = entry {
            if let Some(Value::Dict(by_index)) = entry.get_mut(1) {
                let ranges = ranges.into_iter().map(Value::int).collect();
                by_index.insert(index.to_string(), Value::List(ranges));
            }
        }
        Some(below)
    };
    let mut list = |entries: &[Entry]| {
        let told = entries.iter().filter_map(|(regular, bold, index)| {
            let regular = place(regular, *index)?;
            let bold = bold.as_ref().and_then(|bold| place(bold, *index));
            Some(Value::List(vec![
                regular.into(),
                bold.map_or(Value::None, Value::Str),
                Value::int(*index),
            ]))
        });
        Value::List(told.collect())
    };
    let mut told = Dict::default();
    told.insert("fonts".into(), list(fonts));
    let mut names: Vec<&String> = scripts.keys().collect();
    names.sort();
    let scripts = names
        .iter()
        .map(|name| ((*name).clone(), list(&scripts[*name])));
    let scripts: Dict = scripts.collect();
    told.insert("scripts".into(), Value::Dict(scripts));
    told.insert("files".into(), Value::Dict(files));
    let table = crate::messages::line(&Value::Dict(told)).into_bytes();
    Letters {
        name: name_of(&table),
        table,
        fonts: found,
    }
}
