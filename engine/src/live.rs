//! `libre-panel-engine encode --live`: the encoder of pictures somebody watches from afar, a
//! phone or a tablet as a monitor of this computer. Frames in, H.264 out, no panel; low delay
//! before all.
//!
//! - **The frames** come from programs the engine starts (ffmpeg, which captures the screen;
//!   wire.rs's kind 29) straight into it, or as Libre Panel's own frames (kind 1). Only the
//!   newest is kept: a frame nobody asked a picture of in time is never encoded.
//! - **A picture is made when one is asked for** (kind 30), with the bytes it may have: Libre
//!   Panel asks for the next when the network took the last. So nothing ever queues up here.
//!   Nothing is made while nothing changes, but for what still has to become finer.
//! - **How fine.** Each block of 16 x 16 pixels is known by the quantizer it was made with. What
//!   changed is made as finely as the bytes allow: a few letters at once as finely as the
//!   picture at rest ([`REST`]), a screen full of new things coarser, up to [`WORST`]. What
//!   has not changed for a moment ([`STILL_MS`]) and is coarser than [`REST`] is made anew, as
//!   many blocks a picture as fit in, until all of the picture is fine.
//! - **What is left alone.** x264 is told of the blocks that stayed the same (mb_info), and
//!   makes them anew all the same where the last ones were coarser than this picture. Where
//!   that is not wanted (no bytes for it now) x264 is given the block as the decoder has it
//!   already: there is nothing to add then, and it costs next to nothing.
//! - **A text that scrolls** is found by its rows (seen.rs): x264 then looks as far as it
//!   went, and sends where it went instead of the text again.
//! - **Every phone's decoder takes it**: constrained baseline, one reference, no picture that
//!   waits for a later one (Android has promised a baseline decoder since its first version, a
//!   high profile's never), each keyframe with its headers, the colours BT.709 in limited range
//!   and said so: what a decoder that does not read them takes a picture of this size for.
//!
//! The graphics card's encoder (encoder.rs, on Windows) is given whole frames and a bit rate
//! instead; a frame at rest goes into it a few times more, for it to become fine.

use std::io::{self, BufReader, Read};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::seen::{Frame, Pixels, Seen, Shape};
use crate::{encoder, h264, wire, x264, yuv, Options};

/// The quantizer of a picture at rest: a text as sharp as it was, to the eye.
const REST: i32 = 18;
/// The finest quantizer of what moves, beyond the few blocks that may be as fine as at rest.
const MOVE: i32 = 25;
/// The coarsest of all.
const WORST: i32 = 44;
/// So much of a picture's bytes, and so many at most, may go into making what moves as fine as
/// at rest: enough for a letter, a menu, a small window; not for a video.
const FINE_SHARE: f64 = 0.35;
const FINE_BYTES: f64 = 16_000.0;
/// How long a block must have been the same before it is made finer.
const STILL_MS: u64 = 80;
/// A block this much coarser than a picture is made finer with it.
const COARSER: i32 = 2;
/// A screen that has been the same for so long is looked at less often, every so many
/// milliseconds: X11 and Windows' GDI are asked for the whole screen again and again to find
/// that nothing changed, and that costs as much as when all of it did. (The first change after
/// a rest is seen that much later; a cursor that blinks keeps it awake.)
const RESTS: Duration = Duration::from_secs(2);
const LOOKS: Duration = Duration::from_millis(40);
/// What x264 is to say of the colours.
const COLOURS: &str = "colorprim=bt709:transfer=bt709:colormatrix=bt709";
/// How often a frame at rest goes into the graphics card's encoder.
const CARD_REPEATS: u32 = 8;

/// What a picture's blocks cost, foreseen from what is in them and from what those before cost.
#[derive(Clone, Debug)]
struct Costs {
    /// bytes for a block's worth of texture (seen.rs) at quantizer [`MOVE`]: of what moves, of a
    /// keyframe, and of what is made finer
    moving: f64,
    key: f64,
    finer: f64,
}

/// What a block costs however little there is to see, as texture.
const LEAST: f64 = 40.0;
/// The bytes of a picture besides its blocks': the slices' heads, the blocks left out.
const HEAD: f64 = 40.0;

/// A block's cost for `seen` to see: more of it costs a little less than as much more.
fn weight(seen: u32) -> f64 {
    LEAST + f64::from(seen).powf(0.9)
}

/// How much more a quantizer costs than [`MOVE`]: a sixth of an octave a step.
fn step(qp: i32) -> f64 {
    2f64.powf(f64::from(MOVE - qp) / 6.0)
}

impl Costs {
    fn new() -> Costs {
        Costs {
            moving: 0.12,
            key: 0.12,
            finer: 0.12,
        }
    }

    /// The finest quantizer from `finest` on at which blocks of so much `weight` fit `bytes`.
    fn quantizer(per: f64, weight: f64, bytes: f64, finest: i32) -> i32 {
        (finest..WORST)
            .find(|qp| HEAD + weight * per * step(*qp) <= bytes)
            .unwrap_or(WORST)
    }

    /// What was foreseen of `per` set right by the bytes it took.
    fn learn(per: &mut f64, weight: f64, qp: i32, bytes: f64) {
        if weight < 40.0 * LEAST {
            return; // (a letter or two: the heads are most of it)
        }
        let seen = (bytes - HEAD).max(1.0) / (weight * step(qp));
        *per = (*per + 0.4 * (seen - *per)).clamp(0.005, 1.5);
    }
}

/// A picture as it is to be made.
#[derive(Debug, Default)]
struct Plan {
    qp: i32,
    key: bool,
    /// how many of the blocks were made finer, with nothing new in them
    finer: usize,
    weight: f64,
    finer_weight: f64,
}

/// Where a picture's time goes, for `--stats`: finding what changed, foreseeing and laying out,
/// x264.
#[derive(Debug, Default)]
struct Spent {
    pictures: u32,
    found: Duration,
    laid: Duration,
    made: Duration,
}

impl Spent {
    fn told(&self) -> String {
        let per = |spent: Duration| spent.as_secs_f64() * 1000.0 / f64::from(self.pictures.max(1));
        format!(
            "{{\"pictures\": {}, \"found_ms\": {:.3}, \"laid_ms\": {:.3}, \"x264_ms\": {:.3}}}",
            self.pictures,
            per(self.found),
            per(self.laid),
            per(self.made)
        )
    }
}

/// The picture somebody watches: what is true, what was made of it, and what x264 is given.
struct Live {
    seen: Seen,
    input: Vec<u8>,
    /// the blocks x264 is given as the decoder has them (nothing to add), not as they are
    left: Vec<bool>,
    /// each block's quantizer when it was made last
    made: Vec<i32>,
    /// when each block changed last, in milliseconds, and how much there is to see in it
    changed_at: Vec<u64>,
    texture: Vec<u32>,
    flags: Vec<u8>,
    costs: Costs,
    count: i64,
    spent: Spent,
}

impl Live {
    fn new(shape: Shape) -> Live {
        let blocks = shape.blocks();
        Live {
            seen: Seen::new(shape),
            input: vec![128; shape.bytes()],
            left: vec![false; blocks],
            made: vec![i32::MAX; blocks],
            changed_at: vec![0; blocks],
            texture: vec![0; blocks],
            flags: vec![0; blocks],
            costs: Costs::new(),
            count: 0,
            spent: Spent::default(),
        }
    }

    /// A new frame, `now` in milliseconds: whether anything in it changed.
    fn take(&mut self, frame: Frame, now: u64) -> bool {
        let began = Instant::now();
        let anything = self.seen.take(frame);
        for changed in &self.seen.changed {
            self.changed_at[changed.block] = now;
            self.texture[changed.block] = changed.texture;
        }
        self.spent.found += began.elapsed();
        anything
    }

    /// When what is at rest is to be made finer, in milliseconds: once the last of it rests,
    /// but not for long after the first; None: all of it is fine.
    fn finer_at(&self) -> Option<u64> {
        let coarse = self.made.iter().zip(&self.changed_at);
        let changed = coarse.filter(|(made, _)| **made > REST).map(|(_, at)| *at);
        let (first, last) = changed.fold((u64::MAX, 0), |(first, last), at| {
            (first.min(at), last.max(at))
        });
        (first != u64::MAX).then(|| (last + STILL_MS).min(first + 4 * STILL_MS))
    }

    /// How the next picture is made of what changed since the last, in at most `bytes`, and of
    /// what may become finer with it; the blocks' flags for x264, and its frame.
    fn plan(&mut self, made: Option<&x264::Made>, key: bool, bytes: usize, now: u64) -> Plan {
        let shape = self.seen.shape;
        let bytes = bytes as f64;
        let mut plan = Plan {
            key,
            ..Plan::default()
        };
        let mut anew = vec![key; shape.blocks()];
        if key {
            plan.weight = self.texture.iter().map(|seen| weight(*seen)).sum();
            plan.qp = Costs::quantizer(self.costs.key, plan.weight, bytes, REST);
        } else {
            for changed in &self.seen.changed {
                // (what moved costs the difference, where that is less than all of it)
                plan.weight += weight(changed.texture.min(changed.apart));
                anew[changed.block] = true;
            }
            let per = self.costs.moving;
            let fine = (bytes * FINE_SHARE).min(FINE_BYTES);
            plan.qp = Costs::quantizer(per, plan.weight, fine, REST);
            if plan.qp > MOVE {
                plan.qp = Costs::quantizer(per, plan.weight, bytes, MOVE);
            }
            // what is at rest, finer, from the top down as far as the bytes go
            let room = bytes - HEAD - plan.weight * per * step(plan.qp);
            let most = room / (self.costs.finer * step(plan.qp));
            for (block, anew) in anew.iter_mut().enumerate() {
                let worth = if plan.qp <= REST {
                    self.made[block] > REST
                } else {
                    self.made[block] >= plan.qp + COARSER
                };
                if *anew || !worth || self.changed_at[block] + STILL_MS > now {
                    continue;
                }
                let more = weight(self.texture[block]);
                // (one block at least, however little room there is)
                if plan.finer_weight + more > most && plan.finer_weight + plan.weight > 0.0 {
                    break;
                }
                plan.finer_weight += more;
                plan.finer += 1;
                *anew = true;
            }
        }
        for (block, anew) in anew.iter().enumerate() {
            if *anew {
                shape.copy(block, &self.seen.now, &mut self.input);
                self.left[block] = false;
                self.flags[block] = 0;
                self.made[block] = plan.qp;
            } else if self.made[block] <= plan.qp {
                self.flags[block] = yuv::CONSTANT;
            } else {
                // coarser than this picture, and to stay so: nothing to add to it
                if let (false, Some(made)) = (self.left[block], made) {
                    leave(&shape, &mut self.input, made, block);
                    self.left[block] = true;
                }
                self.flags[block] = 0;
            }
        }
        plan
    }

    /// What the picture took, for what the next are foreseen to.
    fn learn(&mut self, plan: &Plan, bytes: usize) {
        let bytes = bytes as f64;
        if plan.key {
            Costs::learn(&mut self.costs.key, plan.weight, plan.qp, bytes);
        } else if plan.finer_weight == 0.0 {
            Costs::learn(&mut self.costs.moving, plan.weight, plan.qp, bytes);
        } else if plan.weight == 0.0 {
            Costs::learn(&mut self.costs.finer, plan.finer_weight, plan.qp, bytes);
        }
    }

    /// The next picture through x264, and how it was made; `old`: the frame before this one.
    fn picture<'a>(
        &mut self,
        x264: &'a mut x264::Encoder,
        key: bool,
        bytes: usize,
        now: u64,
    ) -> Result<(&'a [u8], bool, Plan), String> {
        let began = Instant::now();
        let shape = self.seen.shape;
        let key = key || self.count == 0;
        let plan = self.plan(x264.made().as_ref(), key, bytes, now);
        x264.search(match self.seen.scroll {
            Some(down) if !key => down.unsigned_abs() as usize,
            _ => 0,
        });
        if key {
            x264.keyframe();
        }
        self.spent.laid += began.elapsed();
        let began = Instant::now();
        let (light, colours) = self.input.split_at_mut(shape.w * shape.h);
        let (blue, red) = colours.split_at_mut(shape.w * shape.h / 4);
        self.count += 1;
        let stride = shape.w;
        let (picture, key) = x264.encode_at(
            light,
            blue,
            red,
            stride,
            &mut self.flags,
            self.count,
            plan.qp,
        )?;
        self.spent.made += began.elapsed();
        self.spent.pictures += 1;
        self.learn(&plan, picture.len());
        self.seen.changed.clear();
        self.seen.scroll = None;
        Ok((picture, key, plan))
    }
}

impl Live {
    /// The frame whole, as the graphics card's encoder takes it, its blocks' flags and the
    /// picture's number. (x264 that goes on where the card's stopped finds all of it still to be
    /// made finer.)
    fn whole(&mut self) -> (&mut [u8], &mut [u8], i64) {
        self.input.copy_from_slice(&self.seen.now);
        self.left.fill(false);
        self.made.fill(i32::MAX);
        self.flags.fill(0);
        self.seen.changed.clear();
        self.count += 1;
        (&mut self.input, &mut self.flags, self.count)
    }
}

/// A block of the frame as the decoder has it already.
fn leave(shape: &Shape, input: &mut [u8], made: &x264::Made, block: usize) {
    let (x, y) = shape.place(block);
    let part = shape.part(block, 0);
    for (r, row) in part.rows().enumerate() {
        let from = (y + r) * made.stride_y + x;
        input[row].copy_from_slice(&made.y[from..from + part.w]);
    }
    for plane in 0..2 {
        let part = shape.part(block, plane + 1);
        for (r, row) in part.rows().enumerate() {
            let from = (y / 2 + r) * made.stride_uv + x;
            let pairs = made.uv[from..from + part.w * 2].chunks_exact(2);
            for (to, pair) in input[row].iter_mut().zip(pairs) {
                *to = pair[plane];
            }
        }
    }
}

// -- the frames ------------------------------------------------------------------------------

/// A frame and when it came (microseconds since 1970, and on this program's clock).
struct Came {
    frame: Frame,
    wall: u64,
    came: Instant,
}

fn wall_now() -> u64 {
    let wall = SystemTime::now().duration_since(UNIX_EPOCH);
    wall.map_or(0, |d| d.as_micros() as u64)
}

/// What came in and is not yet taken.
#[derive(Default)]
struct Inbox {
    newest: Option<Came>,
    /// a picture is asked for, in so many bytes; and one anyway, whether anything is new or not
    asked: Option<u32>,
    anyway: bool,
    key: bool,
    kbit: Option<u32>,
    /// the programs whose frames count (those before them are over)
    run: u64,
    ended: Option<Result<(), String>>,
}

#[derive(Default)]
struct Shared {
    inbox: Mutex<Inbox>,
    news: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// No picture came of it: the one asked for is still to be made.
    fn ask_still(&self, bytes: u32) {
        self.lock().asked.get_or_insert(bytes);
    }

    fn put(&self, frame: Frame, run: Option<u64>) {
        let came = Came {
            frame,
            wall: wall_now(),
            came: Instant::now(),
        };
        let mut inbox = self.lock();
        if run.is_none_or(|run| run == inbox.run) {
            inbox.newest = Some(came);
            drop(inbox);
            self.news.notify_all();
        }
    }
}

/// The programs the frames come from, and the last one's output.
struct Programs {
    children: Vec<Child>,
}

impl Programs {
    fn start(programs: &[Vec<String>]) -> Result<(Programs, ChildStdout), String> {
        let mut started = Programs {
            children: Vec::new(),
        };
        let mut from: Option<ChildStdout> = None;
        for program in programs {
            let (name, arguments) = program.split_first().ok_or("a program without a name")?;
            let mut command = Command::new(name);
            #[cfg(windows)]
            {
                // (no console window of its own, as the engine has none)
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            command
                .args(arguments)
                .stdin(from.take().map_or_else(Stdio::null, Stdio::from))
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            let mut child = command
                .spawn()
                .map_err(|e| format!("the pictures' program did not start ({e})"))?;
            from = child.stdout.take();
            started.children.push(child);
        }
        let out = from.ok_or("no program for the pictures")?;
        #[cfg(target_os = "linux")]
        {
            // (a frame in a few turns, not in fifty: a pipe holds 64 KB else)
            use std::os::fd::AsRawFd;
            // SAFETY: the pipe's own descriptor, open; where it takes no more, it stays as it is
            unsafe { libc::fcntl(out.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
        }
        Ok((started, out))
    }
}

impl Drop for Programs {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// A frame's memory: one nobody has any more, or a new one.
fn spare(frames: &mut Vec<Arc<Vec<u8>>>, length: usize) -> Arc<Vec<u8>> {
    match frames
        .iter()
        .position(|frame| Arc::strong_count(frame) == 1)
    {
        Some(at) => frames.swap_remove(at),
        None => Arc::new(vec![0; length]),
    }
}

/// What frames come from the programs: of what size, how their pixels lie, and whether they
/// show a screen.
#[derive(Clone, Copy)]
struct Source {
    shape: Shape,
    pixels: Pixels,
    screen: bool,
}

/// The frames of `out`, each as it comes, until it ends or other programs take its place.
/// One that is the same as the last wakes nobody.
fn frames_of(mut out: ChildStdout, kind: Source, run: u64, shared: &Shared) {
    let Source { shape, pixels, .. } = kind;
    let length = pixels.bytes(&shape);
    let mut frames: Vec<Arc<Vec<u8>>> = Vec::new();
    let mut last: Option<Arc<Vec<u8>>> = None;
    let mut changed = Instant::now();
    loop {
        let mut frame = spare(&mut frames, length);
        let Some(room) = Arc::get_mut(&mut frame) else {
            continue;
        };
        if out.read_exact(room).is_err() {
            break;
        }
        if shared.lock().run != run {
            return;
        }
        if last.as_ref().is_some_and(|last| **last == *frame) {
            frames.push(frame);
            if kind.screen && changed.elapsed() > RESTS {
                thread::sleep(LOOKS); // (its program waits meanwhile, its pipe full)
            }
            continue;
        }
        changed = Instant::now();
        frames.push(Arc::clone(&frame));
        let data = Arc::clone(&frame);
        shared.put(Frame { data, pixels }, Some(run));
        last = Some(frame);
    }
    if shared.lock().run == run {
        let why = b"the pictures' program ended";
        let _ = wire::write(&mut io::stdout().lock(), wire::FAILED, 3, &[why]);
    }
}

/// What Libre Panel says, until its end.
fn listen(shape: Shape, shared: &Arc<Shared>) -> Result<(), String> {
    let mut input = BufReader::with_capacity(1 << 16, io::stdin().lock());
    let mut programs: Option<Programs> = None;
    let mut drawn: Option<Vec<u8>> = None;
    loop {
        let record = wire::read(&mut input).map_err(|e| format!("the input: {e}"))?;
        match record {
            None => return Ok(()),
            Some(wire::Record::Next { bytes, anyway }) => {
                let mut inbox = shared.lock();
                inbox.asked = Some(bytes);
                inbox.anyway |= anyway;
            }
            Some(wire::Record::Keyframe) => shared.lock().key = true,
            Some(wire::Record::Rate(kbit)) => shared.lock().kbit = Some(kbit),
            Some(wire::Record::Programs {
                whole,
                screen,
                lines,
            }) => {
                let run = {
                    let mut inbox = shared.lock();
                    inbox.run += 1;
                    inbox.run
                };
                programs = None; // (those before end first)
                drawn = None;
                if lines.is_empty() {
                    continue;
                }
                match Programs::start(&lines) {
                    Ok((started, out)) => {
                        programs = Some(started);
                        let shared = Arc::clone(shared);
                        let pixels = if whole { Pixels::Bgrx } else { Pixels::I420 };
                        let kind = Source {
                            shape,
                            pixels,
                            screen,
                        };
                        thread::spawn(move || frames_of(out, kind, run, &shared));
                    }
                    Err(why) => {
                        let mut out = io::stdout().lock();
                        wire::write(&mut out, wire::FAILED, 3, &[why.as_bytes()])
                            .map_err(|e| format!("the output: {e}"))?;
                    }
                }
            }
            Some(wire::Record::Frame { boxes, .. }) => {
                if programs.take().is_some() {
                    shared.lock().run += 1;
                }
                let frame = drawn.get_or_insert_with(|| vec![0; shape.w * shape.h * 4]);
                for (x0, y0, x1, y1, pixels) in &boxes {
                    if *x1 > shape.w || *y1 > shape.h {
                        return Err(format!("no box of the stream's: {x0},{y0},{x1},{y1}"));
                    }
                    let wide = x1 - x0;
                    for (row, line) in pixels.chunks_exact(wide * 3).enumerate() {
                        let at = ((y0 + row) * shape.w + x0) * 4;
                        let to = frame[at..at + wide * 4].chunks_exact_mut(4);
                        for (to, p) in to.zip(line.chunks_exact(3)) {
                            to[..3].copy_from_slice(&[p[2], p[1], p[0]]);
                        }
                    }
                }
                let frame = Frame {
                    data: Arc::new(frame.clone()),
                    pixels: Pixels::Bgrx,
                };
                shared.put(frame, None);
            }
            Some(_) => return Err("a record no watched stream takes".into()),
        }
        shared.news.notify_all();
    }
}

/// One picture for Libre Panel: its number, when its frame came and how long it took, its
/// quantizer (0: the card's) and what it is, then its bytes.
fn say(number: u32, wall: u64, came: Instant, qp: i32, what: u8, picture: &[u8]) -> io::Result<()> {
    let mut head = [0u8; 16];
    head[..8].copy_from_slice(&wall.to_le_bytes());
    head[8..12].copy_from_slice(&(came.elapsed().as_micros() as u32).to_le_bytes());
    head[12] = qp.clamp(0, 255) as u8;
    head[13] = what;
    wire::write(
        &mut io::stdout().lock(),
        wire::MADE,
        number,
        &[&head, picture],
    )
}

/// What a picture is, as Libre Panel is told (wire.rs's kind 69).
const KEY: u8 = 1;
const FINER: u8 = 2;

/// The program: a picture of the newest frame whenever one is asked for, until its input ends.
pub fn run(options: Options) -> Result<(), String> {
    let (w, h) = options.size;
    let shape = Shape::new(w, h)?;
    let mut settings = options.settings;
    settings.keyint = 1 << 30; // (x264's "infinite": a keyframe where one is asked for)
    settings.extra = format!("{COLOURS}:{}", settings.extra);
    let mut encoder = encoder::Encoder::open(&settings, options.encoder)?;
    let shared = Arc::new(Shared::default());
    let ear = Arc::clone(&shared);
    thread::spawn(move || {
        let ended = listen(shape, &ear);
        ear.lock().ended = Some(ended);
        ear.news.notify_all();
    });
    let began = Instant::now();
    let clock = || began.elapsed().as_millis() as u64;
    let mut live = Live::new(shape);
    let mut number = 0u32;
    let mut repeats = 0; // (the card's: how often the frame at rest goes in yet)
    loop {
        let on_card = encoder.exact().is_none();
        let mut inbox = shared.lock();
        let anyway;
        let (frame, bytes, key) = loop {
            if let Some(ended) = inbox.ended.take() {
                if options.stats {
                    eprintln!("{}", live.spent.told());
                }
                return ended;
            }
            let finer = match on_card {
                true => (repeats > 0).then_some(0),
                false => live.finer_at(),
            };
            let mut wait = None;
            if !live.seen.any() && inbox.newest.is_none() {
                // (nothing to show yet, whatever is asked)
            } else if let Some(bytes) = inbox.asked {
                let now = clock();
                let due = inbox.anyway || finer.is_some_and(|at| at <= now);
                if inbox.key || inbox.newest.is_some() || due {
                    let key = std::mem::take(&mut inbox.key);
                    anyway = std::mem::take(&mut inbox.anyway);
                    inbox.asked = None; // (asked again only once this one is there)
                    break (inbox.newest.take(), bytes, key);
                }
                wait = finer.map(|at| Duration::from_millis(at - now));
            }
            inbox = match wait {
                Some(wait) => {
                    let woken = shared.news.wait_timeout(inbox, wait);
                    woken.unwrap_or_else(PoisonError::into_inner).0
                }
                None => {
                    let woken = shared.news.wait(inbox);
                    woken.unwrap_or_else(PoisonError::into_inner)
                }
            };
        };
        let kbit = inbox.kbit.take();
        drop(inbox);
        if let Some(kbit) = kbit {
            encoder.rate(kbit)?;
        }
        let now = clock();
        let (wall, came, anything) = match frame {
            Some(frame) => (frame.wall, frame.came, live.take(frame.frame, now)),
            None => (wall_now(), Instant::now(), false),
        };
        let what;
        if let Some(x264) = encoder.exact() {
            let finer = live.finer_at().is_some_and(|at| at <= now);
            if !(anything || key || anyway || finer) {
                shared.ask_still(bytes); // (the frame it was)
                continue;
            }
            let (picture, key, plan) = live.picture(x264, key, bytes as usize, now)?;
            what = if key {
                KEY
            } else if plan.weight == 0.0 {
                FINER
            } else {
                0
            };
            number = number.wrapping_add(1);
            say(number, wall, came, plan.qp, what, picture)
        } else {
            if anything || key {
                repeats = CARD_REPEATS;
            } else if anyway {
                repeats = repeats.max(1);
            } else if repeats == 0 {
                shared.ask_still(bytes);
                continue;
            }
            repeats -= 1;
            if key {
                encoder.keyframe();
            }
            let (input, flags, count) = live.whole();
            let (light, colours) = input.split_at_mut(w * h);
            let (blue, red) = colours.split_at_mut(w * h / 4);
            let picture = encoder.encode(light, blue, red, w, flags, count)?;
            if picture.is_empty() {
                shared.ask_still(bytes); // (the card keeps a frame in hand: it comes with the next)
                continue;
            }
            let idr = |&(a, b): &(usize, usize)| h264::kind(&picture[a..b]) == h264::IDR;
            what = if h264::units(picture).iter().any(idr) {
                KEY
            } else if anything {
                0
            } else {
                FINER
            };
            number = number.wrapping_add(1);
            say(number, wall, came, 0, what, picture)
        }
        .map_err(|e| format!("the output: {e}"))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seen::tests::{frame, text, Any};

    fn settings(shape: &Shape) -> x264::Settings {
        x264::Settings {
            width: shape.w,
            height: shape.h,
            fps: 60,
            crf: 20.0,
            kbit: 1000,
            keyint: 1 << 30,
            preset: "ultrafast".into(),
            profile: "baseline".into(),
            full: false,
            extra: COLOURS.into(),
            live: true,
        }
    }

    /// A stream of frames, a picture for each, at its own time (milliseconds).
    struct Watched {
        live: Live,
        x264: x264::Encoder,
        now: u64,
    }

    impl Watched {
        fn new(shape: Shape) -> Watched {
            Watched {
                live: Live::new(shape),
                x264: x264::Encoder::open(&settings(&shape)).unwrap(),
                now: 0,
            }
        }

        /// The picture of `frame` (None: the one that is there) in at most `bytes`, 20 ms
        /// after the one before.
        fn picture(&mut self, frame: Option<Frame>, bytes: usize) -> (Vec<u8>, bool, Plan) {
            self.now += 20;
            if let Some(frame) = frame {
                self.live.take(frame, self.now);
            }
            let made = self.live.picture(&mut self.x264, false, bytes, self.now);
            let (picture, key, plan) = made.unwrap();
            (picture.to_vec(), key, plan)
        }

        /// The light as the decoder has it.
        fn shown(&self) -> Vec<u8> {
            let shape = self.live.seen.shape;
            let made = self.x264.made().unwrap();
            let rows = made.y.chunks(made.stride_y).take(shape.h);
            rows.flat_map(|row| row[..shape.w].to_vec()).collect()
        }

        /// How far that is from the frame: the mean of the squares.
        fn off(&self) -> f64 {
            let shown = self.shown();
            let pairs = shown.iter().zip(&self.live.seen.now);
            let sum: f64 = pairs.map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum();
            sum / shown.len() as f64
        }
    }

    #[test]
    fn what_is_at_rest_becomes_fine_and_then_nothing_is_made() {
        let shape = Shape::new(640, 400).unwrap();
        let mut watched = Watched::new(shape);
        let (first, key, plan) = watched.picture(Some(text(&shape, 0)), 12_000);
        assert!(key && plan.qp > MOVE, "{plan:?}");
        assert!(first.len() < 60_000, "{}", first.len());
        let coarse = watched.off();
        // (not at once: it might go on moving)
        assert!(watched.live.finer_at().unwrap() > watched.now);
        let mut pictures = 0;
        watched.now += STILL_MS;
        while watched.live.finer_at().is_some() {
            let (picture, key, plan) = watched.picture(None, 12_000);
            assert!(!key && plan.qp == REST && plan.finer > 0, "{plan:?}");
            assert!(pictures == 0 || picture.len() < 20_000, "{}", picture.len());
            pictures += 1;
            assert!(pictures < 60);
        }
        assert!(pictures > 2, "{pictures}: more than one picture's bytes");
        assert!(watched.off() < coarse / 4.0, "{} {coarse}", watched.off());
        assert!(watched.off() < 4.0, "{}", watched.off());
    }

    #[test]
    fn a_letter_is_fine_at_once_and_leaves_what_is_coarse_alone() {
        let shape = Shape::new(640, 400).unwrap();
        let mut watched = Watched::new(shape);
        watched.picture(Some(text(&shape, 0)), 12_000);
        let was = watched.shown();
        let typed = text(&shape, 0);
        let mut data = typed.data.to_vec();
        for y in 100..112 {
            data[(y * 640 + 203) * 4..(y * 640 + 209) * 4].fill(0);
        }
        let typed = Frame {
            data: Arc::new(data),
            ..typed
        };
        let (picture, _, plan) = watched.picture(Some(typed), 12_000);
        assert_eq!((plan.qp, plan.finer), (REST, 0));
        assert!(picture.len() < 1500, "{}", picture.len());
        // (the blocks it is not in are as they were, but for the edges beside it)
        let shown = watched.shown();
        for y in 0..400 {
            for x in 0..640 {
                let near = (188..228).contains(&x) && (92..116).contains(&y);
                let at = y * 640 + x;
                assert!(near || shown[at] == was[at], "{x}, {y}");
            }
        }
    }

    #[test]
    fn a_text_that_scrolls_costs_what_is_new_of_it() {
        let shape = Shape::new(640, 400).unwrap();
        let cost = |by: usize| {
            let mut watched = Watched::new(shape);
            watched.picture(Some(text(&shape, 0)), 200_000);
            let taken = (1..5).map(|n| {
                let (picture, key, _) = watched.picture(Some(text(&shape, n * by)), 200_000);
                assert!(!key);
                picture.len()
            });
            taken.sum::<usize>()
        };
        // (57 rows: three lines, a wheel's step. 1000: another page each time)
        let (step, page) = (cost(57), cost(1000));
        assert!(step * 2 < page, "{step} {page}");
    }

    #[test]
    fn what_moves_gets_as_fine_as_its_bytes_allow() {
        let shape = Shape::new(640, 400).unwrap();
        let mut any = Any(3);
        let mut noise = |shape: &Shape| {
            let soft: Vec<u8> = (0..80 * 50).map(|_| (any.next() >> 24) as u8).collect();
            frame(shape, |x, y| [soft[y / 8 * 80 + x / 8], 90, (x + y) as u8])
        };
        for bytes in [8_000, 30_000] {
            let mut watched = Watched::new(shape);
            watched.picture(Some(noise(&shape)), 60_000);
            let sizes: Vec<usize> = (0..12)
                .map(|_| watched.picture(Some(noise(&shape)), bytes).0.len())
                .collect();
            // (the first ones teach what such a picture costs)
            for size in &sizes[6..] {
                assert!(*size < bytes * 3 / 2, "{bytes}: {sizes:?}");
                assert!(*size > bytes / 8, "{bytes}: {sizes:?}");
            }
        }
    }

    #[test]
    fn every_keyframe_says_what_every_phone_plays() {
        let shape = Shape::new(1280, 800).unwrap();
        let mut watched = Watched::new(shape);
        let (picture, ..) = watched.picture(Some(text(&shape, 0)), 100_000);
        let units = h264::units(&picture);
        let kinds: Vec<u8> = units
            .iter()
            .map(|&(a, b)| h264::kind(&picture[a..b]))
            .collect();
        assert!(kinds.starts_with(&[h264::SPS, h264::PPS]) && kinds.contains(&h264::IDR));
        let sps = &picture[units[0].0..units[0].1];
        // (baseline, and nothing of it that constrained baseline has not; level 4 at 60)
        assert_eq!((sps[1], sps[2] & 0x40, sps[3]), (66, 0x40, 40));
        let said = h264::stamp_sps(sps, false, h264::BT709).unwrap();
        assert_eq!(said, sps, "BT.709 in limited range, said");
        let (_, key, _) = watched.picture(Some(text(&shape, 3)), 100_000);
        assert!(!key);
        let made = watched.live.picture(&mut watched.x264, true, 100_000, 90);
        assert!(made.unwrap().1, "one asked for");
    }

    #[test]
    #[cfg(unix)]
    fn the_programs_frames_come_as_they_differ() {
        let shape = Shape::new(64, 32).unwrap();
        let shared = Arc::new(Shared::default());
        shared.lock().run = 1;
        // (three frames, the second as the first)
        let line = "for v in 1 1 2; do head -c 8192 /dev/zero | tr '\\0' $v; done";
        let programs = [vec!["sh", "-c", line], vec!["cat"]];
        let programs = programs.map(|line| line.into_iter().map(String::from).collect());
        let (programs, out) = Programs::start(&programs).unwrap();
        let kind = Source {
            shape,
            pixels: Pixels::Bgrx,
            screen: true,
        };
        let mut frames = Vec::new();
        let ear = Arc::clone(&shared);
        let reading = thread::spawn(move || frames_of(out, kind, 1, &ear));
        while !reading.is_finished() || shared.lock().newest.is_some() {
            frames.extend(shared.lock().newest.take().map(|came| came.frame.data[0]));
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(frames.last(), Some(&b'2'));
        assert!(frames.len() <= 2, "{frames:?}");
        drop(programs);
    }
}
