//! A protocol nobody knows yet, taken apart as far as its bytes tell: what repeats, where a
//! picture begins, what of the bytes before it always is the same, counts up or says a length.
//! What a developer writes a driver from.

use crate::log::{ends, HEAD};
use crate::picture::{self, Form, Picture, Pixels, JPEG_START, PNG_START};
use crate::shown::{find, hex_of};
use crate::usb::Kind;

/// How much of what went to the device is kept for this, and how many transfers.
const KEPT: usize = 24 * 1024 * 1024;
const PIECES: usize = 60_000;
/// How far into a transfer a picture's beginning is looked for.
const DEEP: usize = 512;
/// A chunk's header is at most this long.
const HEADER: usize = 128;

#[derive(Clone, Copy)]
struct Piece {
    at: f64,
    endpoint: u8,
    /// where its bytes are in `Unknown.data`, and how many there are of them
    from: usize,
    held: usize,
    length: usize,
}

/// One kind of transfer: by its endpoint, its length and its first two bytes.
#[derive(Clone, Debug)]
pub struct Repeat {
    pub endpoint: u8,
    pub kind: Kind,
    pub length: usize,
    pub head: Vec<u8>,
    /// nothing but zeros comes after them
    pub ends: bool,
    pub count: u64,
    pub first: f64,
    pub last: f64,
    squares: f64,
}

impl Repeat {
    /// The time from one to the next, where they come at a steady beat.
    pub fn beat(&self) -> Option<f64> {
        crate::log::beat(self.count, self.last - self.first, self.squares)
    }
}

/// What a frame's bytes were found to be.
#[derive(Debug, Default)]
pub struct Anatomy {
    /// lines for the report
    pub lines: Vec<String>,
    pub form: Option<Form>,
    pub detail: String,
    pub size: Option<(u32, u32)>,
    pub rate: Option<f64>,
    pub pictures: Vec<Picture>,
    pub frames: usize,
    /// when the first of them began
    pub begins: f64,
    /// the bytes before a picture in its first transfer, and before what goes on in the others
    pub first_header: usize,
    pub next_header: usize,
}

#[derive(Default)]
pub struct Unknown {
    data: Vec<u8>,
    pieces: Vec<Piece>,
    pub repeats: Vec<Repeat>,
    /// kinds of transfers past the most that are told apart
    pub more: u64,
}

/// The most kinds of transfers told apart.
const REPEATS: usize = 64;

impl Unknown {
    pub fn take(&mut self, at: f64, endpoint: u8, kind: Kind, data: &[u8], length: usize) {
        let head = &data[..data.len().min(2)];
        let same = |r: &&mut Repeat| {
            r.endpoint == endpoint && r.length == length && r.head.starts_with(head)
        };
        if let Some(known) = self.repeats.iter_mut().find(same) {
            known.count += 1;
            known.squares += (at - known.last).powi(2);
            known.last = at;
        } else if self.repeats.len() < REPEATS {
            self.repeats.push(Repeat {
                endpoint,
                kind,
                length,
                head: data[..data.len().min(HEAD)].to_vec(),
                ends: ends(data, HEAD),
                count: 1,
                first: at,
                last: at,
                squares: 0.0,
            });
        } else {
            self.more += 1;
        }
        let there = self.pieces.len() < PIECES && self.data.len() + data.len() <= KEPT;
        if there && !data.is_empty() {
            self.pieces.push(Piece {
                at,
                endpoint,
                from: self.data.len(),
                held: data.len(),
                length,
            });
            self.data.extend_from_slice(data);
        }
    }

    fn bytes(&self, piece: &Piece) -> &[u8] {
        &self.data[piece.from..piece.from + piece.held]
    }

    /// Where a picture begins in a transfer.
    fn begins(&self, piece: &Piece) -> Option<(usize, Form)> {
        let data = self.bytes(piece);
        let near = &data[..data.len().min(DEEP)];
        let jpeg = find(near, &JPEG_START).filter(|&at| {
            // (a marker after it that can follow a JPEG's beginning)
            matches!(
                data.get(at + 3),
                Some(0xDB | 0xC0 | 0xC4 | 0xE0..=0xEF | 0xFE)
            )
        });
        if let Some(at) = jpeg {
            return Some((at, Form::Jpeg));
        }
        if let Some(at) = find(near, &PNG_START) {
            return Some((at, Form::Png));
        }
        let short = &near[..near.len().min(HEADER)];
        let video = (0..short.len()).find(|&at| {
            picture::is_h264(&data[at..])
                && data[at..].starts_with(&[0, 0, 0, 1])
                && matches!(data.get(at + 4).map(|b| b & 0x1F), Some(7 | 9))
        });
        video.map(|at| (at, Form::H264))
    }

    /// What the frames are made of.
    pub fn anatomy(&self) -> Anatomy {
        let mut starts: Vec<(usize, usize, Form)> = Vec::new();
        for (n, piece) in self.pieces.iter().enumerate() {
            if let Some((at, form)) = self.begins(piece) {
                starts.push((n, at, form));
            }
        }
        if let Some(&(first, _, form)) = starts.first() {
            // (the pictures of one kind, over one endpoint)
            let endpoint = self.pieces[first].endpoint;
            starts.retain(|s| s.2 == form && self.pieces[s.0].endpoint == endpoint);
            return self.pictures(&starts, form);
        }
        self.pixels()
    }

    // -- pictures that say what they are ---------------------------------------------------------

    fn pictures(&self, starts: &[(usize, usize, Form)], form: Form) -> Anatomy {
        let mut found = Anatomy {
            form: Some(form),
            ..Anatomy::default()
        };
        let endpoint = self.pieces[starts[0].0].endpoint;
        // each frame: its pieces, up to the next frame's first
        let mut frames: Vec<Vec<Piece>> = Vec::new();
        for (n, start) in starts.iter().enumerate() {
            let end = starts.get(n + 1).map_or(self.pieces.len(), |next| next.0);
            let pieces = self.pieces[start.0..end].iter();
            frames.push(pieces.filter(|p| p.endpoint == endpoint).copied().collect());
        }
        let first_header = usual(starts.iter().map(|s| s.1));
        found.first_header = first_header;
        found.frames = frames.len();
        found.begins = self.pieces[starts[0].0].at;
        found.rate = rate(starts.iter().map(|s| self.pieces[s.0].at));
        if form == Form::H264 {
            let mut video = picture::Video::default();
            for frame in &frames {
                if let Some(first) = frame.first() {
                    video.take(&self.bytes(first)[first_header.min(first.held)..]);
                }
            }
            found.size = Some((video.width, video.height)).filter(|size| size.0 > 0);
            found.detail = video.profile_name();
        }
        // how much stands before what goes on in the transfers after a frame's first
        let whole: Vec<&Vec<Piece>> = frames
            .iter()
            .filter(|f| f.iter().all(|p| p.held == p.length))
            .collect();
        let next = whole
            .iter()
            .take(3)
            .find_map(|frame| self.next_header(frame, first_header, form));
        found.next_header = next.unwrap_or(0);
        let mut lengths = Vec::new();
        for frame in frames.iter().take(64) {
            let put_together = self.together(frame, first_header, found.next_header);
            let end = match form {
                Form::Jpeg => picture::jpeg(&put_together).and_then(|said| {
                    found.size = Some((said.width, said.height));
                    found.detail = said.sampling.to_string();
                    picture::jpeg_end(&put_together, said.begins)
                }),
                Form::Png => {
                    if let Some((w, h, _)) = picture::png(&put_together) {
                        found.size = Some((w, h));
                    }
                    find(&put_together, b"IEND").map(|at| at + 8)
                }
                _ => None,
            };
            lengths.push(end.unwrap_or(0));
            let shown = found.pictures.len();
            if let (Some(end), Some((width, height)), true) = (end, found.size, shown < 4) {
                found.pictures.push(Picture {
                    form,
                    width,
                    height,
                    data: put_together[..end.min(put_together.len())].to_vec(),
                });
            }
        }
        let lines = &mut found.lines;
        lines.push(format!(
            "A picture ({}) begins at byte {first_header} of the first transfer of a frame.",
            form.name()
        ));
        let several = frames.iter().filter(|f| f.len() > 1).count() > 0;
        if several {
            let pieces = usual(frames.iter().map(Vec::len));
            let length = usual(frames.iter().flat_map(|f| f.iter().map(|p| p.length)));
            lines.push(format!(
                "A frame is in about {pieces} transfers of {length} bytes; {}.",
                match next {
                    Some(0) => "what goes on after the first has no header".to_string(),
                    Some(n) => format!("each after the first has a header of {n} bytes"),
                    None => "whether the later ones have a header could not be told".to_string(),
                }
            ));
        } else {
            let (least, most) = span(frames.iter().filter_map(|f| f.first()).map(|p| p.length));
            lines.push(format!(
                "A frame is one transfer, of {least} to {most} bytes."
            ));
        }
        // (how much of the picture a transfer holds: the last is filled up)
        let part = |n: usize, frame: &[Piece], k: usize| {
            let header = |k: usize| {
                if k == 0 {
                    first_header
                } else {
                    found.next_header
                }
            };
            let holds = |k: usize| frame[k].length.saturating_sub(header(k));
            let before: usize = (0..k).map(holds).sum();
            let whole = lengths.get(n).copied().unwrap_or(0);
            holds(k).min(whole.saturating_sub(before))
        };
        // the header of the first, over the frames
        let heads: Vec<&[u8]> = frames
            .iter()
            .filter_map(|f| self.bytes(f.first()?).get(..first_header))
            .collect();
        let facts: Vec<Facts> = frames
            .iter()
            .enumerate()
            .take(heads.len())
            .map(|(n, frame)| Facts {
                size: found.size,
                numbers: vec![
                    ("the picture's length", lengths.get(n).copied().unwrap_or(0)),
                    ("the count of transfers", frame.len()),
                    ("how much of the picture is in it", part(n, frame, 0)),
                    (
                        "this transfer's length",
                        frame.first().map_or(0, |p| p.length),
                    ),
                    (
                        "the length of what follows the header",
                        frame
                            .first()
                            .map_or(0, |p| p.length.saturating_sub(first_header)),
                    ),
                ],
                count: n,
            })
            .collect();
        if first_header > 0 {
            lines.push("The header of a frame's first transfer:".into());
            lines.extend(anatomy_of(&heads, &facts, "frame"));
        }
        if several && found.next_header > 0 {
            let (mut heads, mut facts) = (Vec::new(), Vec::new());
            for (f, frame) in frames.iter().enumerate().take(24) {
                for (n, piece) in frame.iter().enumerate().skip(1).take(200) {
                    if let Some(head) = self.bytes(piece).get(..found.next_header) {
                        heads.push(head);
                        facts.push(Facts {
                            size: found.size,
                            numbers: vec![
                                ("the picture's length", lengths.get(f).copied().unwrap_or(0)),
                                ("the count of transfers", frame.len()),
                                ("how much of the picture is in it", part(f, frame, n)),
                                (
                                    "the length of what follows the header",
                                    piece.length - found.next_header,
                                ),
                            ],
                            count: n,
                        });
                    }
                }
            }
            lines.push("The header of the transfers after it:".into());
            lines.extend(anatomy_of(&heads, &facts, "transfer of the frame"));
        }
        found
    }

    /// The picture of a frame's pieces, their headers taken off.
    fn together(&self, frame: &[Piece], first: usize, next: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for (n, piece) in frame.iter().enumerate() {
            let header = if n == 0 { first } else { next };
            out.extend_from_slice(self.bytes(piece).get(header..).unwrap_or(&[]));
        }
        out
    }

    /// How long the header of a frame's later transfers is: the length with which the picture
    /// is a sound one when they are put together.
    fn next_header(&self, frame: &[Piece], first: usize, form: Form) -> Option<usize> {
        if frame.len() < 2 {
            return None;
        }
        let most = frame[1..].iter().map(|p| p.held).min()?.min(HEADER);
        let mut best: Option<(usize, usize)> = None;
        // (a header as long as the first's is the likeliest, and is looked at first)
        let order = std::iter::once(first)
            .chain(0..=most)
            .filter(|h| *h <= most);
        for header in order {
            let data = self.together(frame, first, header);
            let wrong = match form {
                Form::Jpeg => jpeg_faults(&data),
                Form::Png => png_faults(&data),
                _ => None,
            };
            if let Some(wrong) = wrong {
                if best.is_none_or(|(_, least)| wrong < least) {
                    best = Some((header, wrong));
                }
            }
        }
        best.filter(|(_, wrong)| *wrong == 0)
            .map(|(header, _)| header)
    }

    // -- pixels as they are ----------------------------------------------------------------------

    fn pixels(&self) -> Anatomy {
        let mut found = Anatomy::default();
        let Some((total, starts)) = self.cycle() else {
            found.lines.push(
                "No picture of a known kind and no frame that repeats was found in it.".into(),
            );
            return found;
        };
        found.frames = starts.len();
        found.begins = self.pieces[starts[0]].at;
        found.rate = rate(starts.iter().map(|&n| self.pieces[n].at));
        let frames: Vec<&[Piece]> = starts
            .windows(2)
            .map(|two| &self.pieces[two[0]..two[1]])
            .collect();
        let first = frames[0];
        let lengths: Vec<usize> = first.iter().map(|p| p.length).collect();
        let shown: Vec<String> = lengths.iter().take(8).map(ToString::to_string).collect();
        let more = if lengths.len() > 8 {
            format!(" ... ({} transfers)", lengths.len())
        } else {
            String::new()
        };
        found.lines.push(format!(
            "A frame repeats: {total} bytes each time, as transfers of {}{more} bytes.",
            shown.join(", ")
        ));
        // the small transfers before the large ones are the frame's header
        let large = lengths.iter().max().copied().unwrap_or(0);
        let small = lengths.iter().take_while(|&&l| l * 4 < large).count();
        let mut heads: Vec<&[u8]> = Vec::new();
        for frame in &frames {
            let piece = &frame[0];
            let most = if small > 0 {
                piece.held
            } else {
                64.min(piece.held)
            };
            heads.push(&self.bytes(piece)[..most.min(64)]);
        }
        let headers: usize = lengths[..small].iter().sum();
        let body: Vec<Piece> = first[small..].to_vec();
        let pixels = total - headers;
        // a chunk's own header, or a frame's in its first transfer: what makes the rest a
        // picture's size
        let mut fits = None;
        'found: for inner in 0..=64usize {
            for each in [false, true] {
                let off = if each { inner * body.len() } else { inner };
                let Some(n) = pixels.checked_sub(off).filter(|n| *n > 4096) else {
                    continue;
                };
                if inner > 0 && !sizes().any(|(w, h)| [2, 3, 4].iter().any(|b| w * h * b == n)) {
                    continue;
                }
                let (first, next) = if each { (inner, inner) } else { (inner, 0) };
                let mut data = self.together(&body, first, next);
                data.truncate(n);
                let shape = shape(&data);
                if inner == 0 && shape.is_none() && !sizes().any(|(w, h)| w * h * 2 == n) {
                    continue;
                }
                fits = Some((first, next, n, data, shape));
                break 'found;
            }
        }
        if small > 0 || fits.as_ref().is_some_and(|f| f.0 > 0) {
            let length = match (small, &fits) {
                (0, Some(fits)) => fits.0,
                _ => heads.iter().map(|h| h.len()).min().unwrap_or(0),
            };
            found.first_header = length;
            let heads: Vec<&[u8]> = heads.iter().map(|h| &h[..length.min(h.len())]).collect();
            let size = fits.as_ref().and_then(|f| f.4).map(|s| (s.0, s.1));
            let facts: Vec<Facts> = (0..heads.len())
                .map(|n| Facts {
                    size,
                    numbers: vec![
                        ("the pixels' length", fits.as_ref().map_or(pixels, |f| f.2)),
                        ("the frame's length", total),
                    ],
                    count: n,
                })
                .collect();
            found.lines.push("What stands before the pixels:".into());
            found.lines.extend(anatomy_of(&heads, &facts, "frame"));
        }
        let Some((first, next, n, data, shape)) = fits else {
            found.lines.push(format!(
                "Its {pixels} bytes after that are no picture of a size a panel is known to have."
            ));
            return found;
        };
        found.next_header = next;
        if next > 0 {
            found
                .lines
                .push(format!("Each transfer of it has a header of {next} bytes."));
        }
        let _ = first;
        let possible: Vec<String> = [2usize, 3, 4]
            .iter()
            .flat_map(|b| {
                sizes()
                    .filter(move |(w, h)| w * h * b == n)
                    .map(move |(w, h)| format!("{w} x {h} at {b} bytes a pixel"))
            })
            .fold(Vec::new(), |mut all, one| {
                if !all.contains(&one) {
                    all.push(one);
                }
                all
            });
        if !possible.is_empty() {
            let shown: Vec<String> = possible.into_iter().take(8).collect();
            found.lines.push(format!(
                "Its {n} bytes of pixels could be {}.",
                shown.join(", or ")
            ));
        }
        if let Some((width, height, bytes)) = shape {
            let pixels = match bytes {
                2 if picture::is_big_endian(&data) => Pixels::Rgb565Be,
                2 => Pixels::Rgb565Le,
                3 => Pixels::Bgr888,
                _ => Pixels::Bgra8888,
            };
            found.lines.push(format!(
                "Its rows repeat every {} bytes: {width} x {height} at {bytes} bytes a pixel ({}; \
                 whether red or blue comes first cannot be told from the bytes).",
                width as usize * bytes,
                match bytes {
                    2 => pixels.name(),
                    3 => "8 bits a colour",
                    _ => "8 bits a colour and a fourth byte",
                }
            ));
            found.form = Some(Form::Raw(pixels));
            found.size = Some((width, height));
            found.pictures.push(Picture {
                form: Form::Raw(pixels),
                width,
                height,
                data: pixels.rgba(&data, width as usize, height as usize),
            });
        }
        found
    }

    /// The frames of traffic without a picture's mark in it: how many bytes from one's first
    /// transfer to the next's, and where they begin. A frame begins with the transfer that
    /// comes back with the same number of bytes in between each time.
    fn cycle(&self) -> Option<(usize, Vec<usize>)> {
        let pieces = &self.pieces;
        let mut before = Vec::with_capacity(pieces.len() + 1);
        before.push(0usize);
        for piece in pieces {
            before.push(before[before.len() - 1] + piece.length);
        }
        let mut best: Option<(usize, usize, Vec<usize>)> = None;
        // (by a transfer's length and first four bytes, or by its length alone)
        for exact in [true, false] {
            let mut tried: Vec<(u8, usize, &[u8])> = Vec::new();
            for piece in pieces {
                let head = &self.bytes(piece)[..if exact { piece.held.min(4) } else { 0 }];
                let key = (piece.endpoint, piece.length, head);
                if tried.len() >= 200 {
                    break;
                }
                if tried.contains(&key) {
                    continue;
                }
                tried.push(key);
                let places: Vec<usize> = (0..pieces.len())
                    .filter(|&n| {
                        let p = &pieces[n];
                        (p.endpoint, p.length) == (key.0, key.1) && self.bytes(p).starts_with(head)
                    })
                    .collect();
                if places.len() < 3 {
                    continue;
                }
                let gaps: Vec<usize> = places
                    .windows(2)
                    .map(|w| before[w[1]] - before[w[0]])
                    .collect();
                let total = usual(gaps.iter().copied());
                let same = gaps.iter().filter(|g| **g == total).count();
                if total < 4096 || same * 3 < gaps.len() * 2 {
                    continue;
                }
                // (the frames that are so long; the one that covers the most, begun by the
                // shortest transfer)
                let good: Vec<usize> = places
                    .windows(2)
                    .filter(|w| before[w[1]] - before[w[0]] == total)
                    .flat_map(|w| [w[0], w[1]])
                    .collect();
                let mut good = good;
                good.dedup();
                let covers = same * total;
                let better = best.as_ref().is_none_or(|(most, length, _)| {
                    covers > *most + *most / 8 || (covers * 8 >= *most * 7 && key.1 < *length)
                });
                if better {
                    best = Some((covers, key.1, good));
                }
            }
            if best.is_some() {
                break;
            }
        }
        let (_, _, places) = best?;
        // (a run of frames that follow one another)
        let gap = |w: &[usize]| before[w[1]] - before[w[0]];
        let total = usual(places.windows(2).map(gap));
        let from = places.windows(2).position(|w| gap(w) == total)?;
        let run = places[from..]
            .windows(2)
            .take_while(|w| gap(w) == total)
            .count();
        (run >= 2).then(|| (total, places[from..=from + run].to_vec()))
    }
}

/// The sizes panels have: the catalog's, both ways round, and a few more that are common.
fn sizes() -> impl Iterator<Item = (usize, usize)> {
    const MORE: [(usize, usize); 16] = [
        (240, 240),
        (240, 320),
        (320, 320),
        (360, 360),
        (412, 412),
        (466, 466),
        (170, 320),
        (135, 240),
        (128, 160),
        (128, 128),
        (640, 480),
        (720, 720),
        (800, 800),
        (1024, 600),
        (1280, 720),
        (480, 320),
    ];
    let catalog = crate::models::MODELS
        .iter()
        .map(|m| (m.native_width as usize, m.native_height as usize));
    catalog.chain(MORE).flat_map(|(w, h)| [(w, h), (h, w)])
}

/// A picture's width, height and bytes a pixel, by how alike its rows are: pixels one row
/// apart are more alike than any others.
fn shape(data: &[u8]) -> Option<(u32, u32, usize)> {
    let sample = data.len().min(1 << 20);
    if sample < 8192 {
        return None;
    }
    let rough = |apart: usize| -> f64 {
        let (step, mut sum, mut n) = ((sample / 9973).max(1) | 1, 0u64, 0u64);
        let mut at = 0;
        while at + apart < sample {
            sum += u64::from(data[at].abs_diff(data[at + apart]));
            n += 1;
            at += step;
        }
        if n < 256 {
            return f64::MAX;
        }
        sum as f64 / n as f64
    };
    // (what a pixel takes: its neighbour's bytes are the most alike)
    let bytes = [2usize, 3, 4]
        .into_iter()
        .min_by(|a, b| rough(*a).total_cmp(&rough(*b)))?;
    let widths: Vec<(usize, f64)> = (120..=2560usize)
        .filter(|w| data.len().is_multiple_of(w * bytes))
        .map(|w| (w, rough(w * bytes)))
        .collect();
    let least = widths.iter().map(|w| w.1).fold(f64::MAX, f64::min);
    let typical = widths.iter().map(|w| w.1).sum::<f64>() / widths.len().max(1) as f64;
    // (flat pictures have no rows to tell)
    if widths.len() > 1 && least >= typical * 0.95 {
        return None;
    }
    let width = widths.iter().find(|(_, r)| *r <= least * 1.1 + 0.05)?.0;
    let height = data.len() / (width * bytes);
    (120..=4096)
        .contains(&height)
        .then_some((width as u32, height as u32, bytes))
}

/// How many marks in a JPEG's picture are none that may stand there; None where it is no
/// JPEG up to its end.
fn jpeg_faults(data: &[u8]) -> Option<usize> {
    let said = picture::jpeg(data)?;
    let mut at = said.begins;
    let mut faults = 0;
    while let Some(next) = data.get(at..)?.iter().position(|b| *b == 0xFF) {
        at += next;
        match data.get(at + 1)? {
            0x00 | 0xD0..=0xD7 => {}
            // (its end; more than what fills up the last transfer behind it: not its end)
            0xD9 => {
                let rest = &data[at + 2..];
                return Some(faults + rest.iter().filter(|b| **b != 0).count().min(1000));
            }
            _ if said.progressive => {}
            _ => faults += 1,
        }
        at += 1;
        if faults > 50 {
            break;
        }
    }
    None
}

/// The same for a PNG: whether its chunks follow one another to its end.
fn png_faults(data: &[u8]) -> Option<usize> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize;
        let name = data.get(at + 4..at + 8)?;
        if !name.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        if name == b"IEND" {
            return Some(0);
        }
        at = at.checked_add(12)?.checked_add(length)?;
    }
}

fn usual(values: impl Iterator<Item = usize>) -> usize {
    let mut counted: Vec<(usize, usize)> = Vec::new();
    for value in values.take(20_000) {
        if let Some(known) = counted.iter_mut().find(|(v, _)| *v == value) {
            known.1 += 1;
        } else if counted.len() < 512 {
            counted.push((value, 1));
        }
    }
    // (the first of those that come as often)
    let most = counted.iter().map(|(_, n)| *n).max().unwrap_or(0);
    counted
        .iter()
        .find(|(_, n)| *n == most)
        .map_or(0, |(v, _)| *v)
}

fn span(values: impl Iterator<Item = usize>) -> (usize, usize) {
    values.fold((usize::MAX, 0), |(least, most), v| {
        (least.min(v), most.max(v))
    })
}

/// How many a second, by the usual time from one to the next.
fn rate(times: impl Iterator<Item = f64>) -> Option<f64> {
    let times: Vec<f64> = times.collect();
    let mut gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    gaps.sort_by(f64::total_cmp);
    let usual = *gaps.get(gaps.len() / 2)?;
    (usual > 0.0).then(|| 1.0 / usual)
}

/// What is known of a transfer beside its header: numbers its header may say.
struct Facts {
    size: Option<(u32, u32)>,
    numbers: Vec<(&'static str, usize)>,
    /// which of them it is, from 0
    count: usize,
}

/// The number at `at` of `head`, `width` bytes long.
fn number(head: &[u8], at: usize, width: usize, big: bool) -> Option<usize> {
    let bytes = head.get(at..at + width)?;
    let step = |n: usize, b: &u8| n << 8 | usize::from(*b);
    Some(if big {
        bytes.iter().fold(0, step)
    } else {
        bytes.iter().rev().fold(0, step)
    })
}

/// What each byte of a header is, by comparing many of them: always the same, a number that
/// says a length or a size, one that counts, or one that changes.
fn anatomy_of(heads: &[&[u8]], facts: &[Facts], what: &str) -> Vec<String> {
    let length = heads.iter().map(|h| h.len()).min().unwrap_or(0);
    let count = heads.len().min(facts.len());
    if length == 0 || count == 0 {
        return Vec::new();
    }
    let (heads, facts) = (&heads[..count], &facts[..count]);
    let mut lines = Vec::new();
    let mut at = 0;
    let place = |at: usize, width: usize| match width {
        1 => format!("- byte {at}"),
        _ => format!("- bytes {at} to {}", at + width - 1),
    };
    while at < length {
        if let Some((width, said)) = told(heads, facts, at, what) {
            lines.push(format!("{}: {said}", place(at, width)));
            at += width;
            continue;
        }
        // the same in all of them, or not: as far as that goes on, and no number begins
        let same = |at: usize| heads.iter().all(|h| h[at] == heads[0][at]);
        let kind = same(at);
        let mut end = at + 1;
        while end < length
            && end - at < 32
            && same(end) == kind
            && told(heads, facts, end, what).is_none()
        {
            end += 1;
        }
        let place = place(at, end - at);
        lines.push(if !kind {
            let seen: Vec<String> = heads.iter().take(4).map(|h| hex_of(&h[at..end])).collect();
            format!("{place}: changes ({} ...)", seen.join("; "))
        } else if heads[0][at..end].iter().all(|b| *b == 0) {
            format!("{place}: always 0")
        } else {
            format!("{place}: always {}", hex_of(&heads[0][at..end]))
        });
        at = end;
    }
    lines
}

/// The number that begins at `at` in every header, where it says something: how many bytes it
/// has, and what it is.
fn told(heads: &[&[u8]], facts: &[Facts], at: usize, what: &str) -> Option<(usize, String)> {
    for width in [4usize, 3, 2, 1] {
        for big in [true, false] {
            if width == 1 && big {
                continue;
            }
            let values = heads.iter().map(|h| number(h, at, width, big));
            let Some(values) = values.collect::<Option<Vec<usize>>>() else {
                continue;
            };
            // (three bytes with a 0 before or behind are two)
            let lead = heads
                .iter()
                .all(|h| h[if big { at } else { at + width - 1 }] == 0);
            // (and where a number may begin at one place or the next, it begins at the even one)
            if lead && (width == 3 || (width == 2 && at % 2 == 1)) {
                continue;
            }
            if let Some(said) = meaning(&values, facts, width, what) {
                let order = match (width, big) {
                    (1, _) => "",
                    (_, true) => ", big endian",
                    (_, false) => ", little endian",
                };
                return Some((width, format!("{said}{order}")));
            }
        }
    }
    None
}

/// What `values`, one of each header, are: a length or a count that is known, the picture's
/// width or height, or a counter.
fn meaning(values: &[usize], facts: &[Facts], width: usize, what: &str) -> Option<String> {
    let varies = values.iter().any(|v| *v != values[0]);
    for (n, (name, first)) in facts[0].numbers.iter().enumerate() {
        let of = |f: &Facts| f.numbers.get(n).map_or(0, |v| v.1);
        // (a small number that never changes may be anything)
        if *first == 0 || (!varies && *first < 256) {
            continue;
        }
        // (four bytes only for what may take more than two)
        if width > 2 && !name.starts_with("the p") && *first < 65_536 {
            continue;
        }
        let more = values[0] as i64 - *first as i64;
        let fits = (values.iter().zip(facts)).all(|(v, f)| *v as i64 - of(f) as i64 == more);
        if fits && more.abs() <= 64 && (varies || more == 0) {
            return Some(match more {
                0 => (*name).to_string(),
                more => format!("{name}, {more:+}"),
            });
        }
    }
    if let (2, false, Some((w, h))) = (width, varies, facts[0].size) {
        if values[0] == w as usize {
            return Some(format!("the width, {w}, as it seems"));
        }
        if values[0] == h as usize {
            return Some(format!("the height, {h}, as it seems"));
        }
    }
    // (a counter of one byte or two whose first is 0: more of them cannot be told from a
    // constant before it)
    if width > 2 || (width == 2 && values.iter().any(|v| *v > 255) && values[0] > 255) {
        return None;
    }
    let start = values[0] as i64 - facts[0].count as i64;
    let counts = (values.iter().zip(facts)).all(|(v, f)| *v as i64 - f.count as i64 == start);
    (varies && values.len() >= 3 && counts)
        .then(|| format!("counts up with each {what}, from {}", values[0]))
}
