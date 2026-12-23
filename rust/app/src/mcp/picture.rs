//! A theme drawn for the assistant that makes it: by the same renderer as the panel, in the
//! person's choices, of the demo's readings; as a still picture (the app's own preview, pixel
//! for pixel), a part of it close up, with the widgets' boxes over it, or moving, at some
//! moments one under the other. And what a look at the picture alone may miss, found by
//! measuring it: texts that overlap, leave the panel, are too small or too faint to read.

use std::path::PathBuf;
use std::time::Instant;

use indexmap::IndexMap;
use lp_config::Config;
use lp_devices::models::PanelModel;
use lp_pixels::{Draw, Filter, Image, Mode};
use lp_py::{Dict, Value};
use lp_render::{Piece, Snapshot};
use lp_services::demo_states;
use lp_theme::versions;
use lp_theme::{Env, Theme};

use super::panel::Panel;
use crate::home::Home;
use crate::previews;

/// A picture is at most this long, and of so many pixels: a bar panel's own size, which an
/// assistant sees without its own program making it smaller.
const SIDE_MOST: usize = 1920;
const PIXELS_MOST: usize = 1_150_000;
/// a tiny panel's picture is enlarged to about this
const SIDE_LEAST: usize = 480;
/// The frames a second a moving theme is drawn at for its moments, as in video mode, and what
/// that may take of the time a call has.
const RATE: f64 = 25.0;
const MOVING_S: f64 = 25.0;
/// between two moments, px
const GAP: usize = 8;
/// what the checks say at most
const FINDINGS: usize = 14;

const TEXTS: [&str; 5] = ["text", "metric", "clock", "weather", "countdown"];

/// What is to be drawn: a theme's version, on which panel.
pub struct Target {
    /// the version drawn (`lumen-1920x720` of `lumen`)
    pub id: String,
    pub folder: PathBuf,
    /// the panel's frames; None: the theme's own size
    pub size: Option<(i64, i64)>,
    pub model: Option<&'static PanelModel>,
    /// where it is drawn, in words
    pub on: String,
}

/// Where a theme is to be drawn: on one of the person's panels, on a model, or as it is made.
pub fn target(
    id: &str,
    panel: Option<&Panel>,
    model: Option<&'static PanelModel>,
    own: Option<(i64, i64)>,
    home: &Home,
) -> Result<Target, String> {
    let places = home.places();
    let (size, way, on, model) = match (panel, model) {
        (Some(panel), _) => (
            panel.size,
            panel.way.clone(),
            format!("panel {} ({})", panel.number, panel.label()),
            panel.model,
        ),
        (None, Some(model)) => {
            let size = own.unwrap_or(model.size("landscape"));
            let way = lp_devices::models::orientation_of(size.0, size.1).to_string();
            let on = format!("{}, {}×{}", model.label(), size.0, size.1);
            (Some(size), way, on, Some(model))
        }
        (None, None) => (None, String::new(), String::new(), None),
    };
    let id = match size {
        Some(_) => versions::theme_for(id, &way, size, &places),
        None => id.to_string(),
    };
    let folder = versions::find_theme(&id, &places).map_err(|why| why.msg)?;
    Ok(Target {
        id,
        folder,
        size,
        model,
        on,
    })
}

/// What the picture is of.
pub struct Asked<'a> {
    /// one of demo_states' STATES
    pub state: &'a str,
    /// the moment (seconds since 1970); None: the previews' own
    pub at: Option<f64>,
    /// seconds from then at which a moving theme is shown; none: a still picture
    pub moments: Vec<f64>,
    /// a part of the panel to show close up: x, y, width, height
    pub area: Option<[i64; 4]>,
    pub outlines: bool,
}

impl Default for Asked<'_> {
    fn default() -> Self {
        Asked {
            state: "normal",
            at: None,
            moments: Vec::new(),
            area: None,
            outlines: false,
        }
    }
}

/// A drawing: its PNG, what is said with it and what the checks found.
pub struct Drawn {
    pub png: Vec<u8>,
    pub said: String,
    pub findings: Vec<String>,
}

fn zone() -> &'static lp_py::zones::Zone {
    static UTC: std::sync::OnceLock<lp_py::zones::Zone> = std::sync::OnceLock::new();
    lp_py::zones::local().unwrap_or_else(|| UTC.get_or_init(lp_py::zones::Zone::utc))
}

/// "2026-12-24 18:30" or "18:30" as seconds since 1970, in the PC's time; None for none.
pub fn moment_of(text: &str) -> Option<f64> {
    let text = text.trim().replace('T', " ");
    let (day, time) = match text.split_once(' ') {
        Some((day, time)) => (Some(day), time),
        None if text.contains(':') => (None, text.as_str()),
        None => (Some(text.as_str()), "12:00"),
    };
    let number = |part: &str| (part.len() <= 4).then(|| part.parse::<u32>().ok())?;
    let mut clock = time.split(':').map(number);
    let (hour, minute) = (clock.next()??, clock.next()??);
    let second = clock.next().unwrap_or(Some(0))?;
    let (now, _) = lp_py::zones::fromtimestamp(zone(), previews::MOMENT)?;
    let (year, month, date) = match day {
        None => (now.year, now.month, now.day),
        Some(day) => {
            let mut parts = day.split('-').map(number);
            let found = (parts.next()??, parts.next()??, parts.next()??);
            (i64::from(found.0), found.1, found.2)
        }
    };
    let fits = (1970..=2100).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&date)
        && hour < 24
        && minute < 60
        && second < 60;
    if !fits {
        return None;
    }
    // (the local time as if it were UTC's, less what the zone is off then)
    let days = days_from_civil(year, month, date);
    let wall = days * 86400 + i64::from(hour * 3600 + minute * 60 + second);
    let (local, _) = lp_py::zones::fromtimestamp(&lp_py::zones::Zone::utc(), wall as f64)?;
    if (local.month, local.day) != (month, date) {
        return None; // (a 31st of February)
    }
    let off = lp_py::zones::utcoffset(zone(), &local, false).unwrap_or(0);
    Some((wall - off) as f64)
}

/// The days from 1970-01-01 to a date (Howard Hinnant's days_from_civil).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let month = i64::from(month);
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + day_of_era - 719_468
}

fn snapshot(state: &str, t: f64, env: &Env) -> Result<Snapshot, String> {
    let pictures = lp_render::snapshot::shared(previews::demo_pictures(&env.fonts_dir)?);
    demo_states::snapshot_in(state, t, zone(), pictures)?
        .ok_or_else(|| format!("there is no state {}", lp_py::repr(state)))
}

/// The theme of `target` as its panel draws it.
fn loaded(target: &Target, home: &Home, env: &Env) -> Result<Theme, String> {
    let theme = lp_theme::load_theme(&target.folder, env).map_err(|why| why.msg)?;
    lp_theme::limits::check(&theme, env)?;
    match target.size {
        Some(size) => {
            let builtin = home.places().builtin;
            lp_theme::adapt::laid_out(&theme, Some(size), "custom", &builtin, env)
                .map_err(|why| why.msg)
        }
        None => Ok(theme),
    }
}

/// draw: the picture asked for of `target`.
pub fn draw(
    target: &Target,
    asked: &Asked,
    config: &Config,
    home: &Home,
    env: &Env,
) -> Result<Drawn, String> {
    let theme = loaded(target, home, env)?;
    let how = previews::asked_of(config, &target.id, &target.folder, target.size, SIDE_MOST);
    let t = asked.at.unwrap_or(previews::MOMENT);
    let moving = !asked.moments.is_empty();
    let options = lp_render::Options {
        preview: !moving,
        animate: moving,
        dither: false,
    };
    let mut renderer = previews::renderer_of(&theme, &how, env, options)?;
    if moving {
        // (the light that moves over a panel that moves, as the panel's loop has it)
        let kinds = crate::mainloop::shine_kinds(config, &renderer.theme);
        renderer.shine.borrow_mut().set_kinds(kinds);
    }
    let mut frames = Vec::new();
    let mut boxes = IndexMap::new();
    let mut notes = Vec::new();
    let mut findings = Vec::new();
    let first = snapshot(asked.state, t, env)?;
    if moving {
        let (made, laid, pace) = moments(&mut renderer, asked, t, env)?;
        frames = made;
        boxes = laid;
        notes.push(pace);
    } else {
        let drawn = renderer.render(first.clone(), lp_render::video::monotonic());
        let (frame, laid) = drawn.map_err(|why| format!("not drawn: {}", why.0))?;
        frames.push(frame);
        boxes.extend(laid);
    }
    // (a mistake of the theme's comes once: from the reading of it, or from the drawing)
    let mut warned: Vec<String> = theme.warnings.clone();
    warned.extend(renderer.warnings());
    warned.dedup();
    findings.extend(warned.into_iter().map(|why| format!("warning: {why}")));
    if asked.state == "normal" {
        findings.extend(unknown_readings(&renderer, &first));
    }
    let round = target.model.is_some_and(|model| model.shape == "round");
    let look = Look {
        theme: &renderer.theme,
        boxes: &boxes,
        inks: (renderer.composed_pieces())
            .filter(|(id, _)| !id.contains('\0'))
            .filter_map(|(id, piece)| Some((id.to_string(), Ink::of(piece)?)))
            .collect(),
        frame: frames.last().expect("a frame"),
        model: target.model.or_else(|| made_for(&theme)),
        round: round || made_for(&theme).is_some_and(|m| m.shape == "round"),
    };
    // (of a text where its letters are, not its line)
    let places: IndexMap<String, [i64; 4]> = (theme.widgets.iter())
        .filter(|w| TEXTS.contains(&Look::text(w, "type").as_str()))
        .filter_map(|w| Some((Look::text(w, "id"), look.inks.get(&Look::text(w, "id"))?.at)))
        .collect();
    match asked.state {
        "bare" => {
            let whole = full_boxes(&theme, &how, t, env)?;
            findings.extend(holes(&theme, &whole, &boxes));
        }
        _ => findings.extend(look.findings()),
    }
    renderer.close();
    if let Some(hidden) = away(&theme, &boxes) {
        notes.push(hidden);
    }
    let more = findings.len().saturating_sub(FINDINGS);
    findings.truncate(FINDINGS);
    if more > 0 {
        findings.push(format!("... and {more} more like these"));
    }
    let scale_of = |frame: &Image| match target.size {
        // (the theme scaled into another panel's frame, with bars round it)
        Some((w, h)) if frame.size() != (w as usize, h as usize) => None,
        _ => Some(1.0),
    };
    let laid_out = scale_of(&frames[0]).is_some();
    let mut pictures = Vec::new();
    for frame in frames {
        let mut frame = previews::on_panel(&frame, target.size)?;
        let square = frame.width() == frame.height();
        if (round || made_for(&theme).is_some_and(|m| m.shape == "round")) && square {
            frame = in_circle(frame)?;
        }
        pictures.push(frame);
    }
    if !laid_out {
        notes.push(
            "The theme is made for another shape and scaled into this panel, with bars round it: \
             make a version for the panel (create_theme, version_of)."
                .to_string(),
        );
    }
    let whole = pictures[0].size();
    let count = pictures.len();
    let (mut picture, scale) = composed(pictures, asked.area)?;
    if asked.outlines && laid_out {
        let part = asked.area.unwrap_or([0, 0, whole.0 as i64, whole.1 as i64]);
        let within: Vec<(&String, [i64; 4])> = boxes
            .iter()
            .filter(|(_, at)| shared(**at, part) > 0.0)
            .map(|(id, at)| (id, places.get(id).copied().unwrap_or(*at)))
            .collect();
        for n in 0..count {
            let down = part[1] as f64 - n as f64 * (part[3] as f64 + GAP as f64);
            outline(&mut picture, &within, (part[0] as f64, down), scale, env)?;
        }
        notes.push(in_numbers(&within));
    }
    let png = previews::png(&picture)?;
    let mut said = match target.on.is_empty() {
        true => format!("{}, {}×{} as it is made", target.id, whole.0, whole.1),
        false => format!("{} on {}", target.id, target.on),
    };
    if let Some([x, y, w, h]) = asked.area {
        said += &format!(", the part from x {x}, y {y}, {w}×{h}");
    }
    said += &format!(", state {}", asked.state);
    if (scale - 1.0).abs() > 0.001 {
        said += &format!(
            "; one pixel of the panel is {} in the picture",
            lp_py::format_g((scale * 100.0).round() / 100.0, 3)
        );
    }
    for note in notes {
        said += &format!("\n{note}");
    }
    Ok(Drawn {
        png,
        said,
        findings,
    })
}

/// The model a theme names as its panel.
fn made_for(theme: &Theme) -> Option<&'static PanelModel> {
    lp_devices::models::find_model(&theme.model)
}

/// A moving theme's frames at the moments asked for, drawn one after the other from a second
/// before the first on, as in video mode: a value glides, digits roll, fans turn.
#[allow(clippy::type_complexity)]
fn moments(
    renderer: &mut lp_render::Renderer,
    asked: &Asked,
    t: f64,
    env: &Env,
) -> Result<(Vec<Image>, IndexMap<String, [i64; 4]>, String), String> {
    let mut wanted = asked.moments.clone();
    wanted.sort_by(f64::total_cmp);
    renderer.fps = RATE;
    renderer.continuous = true;
    let begun = Instant::now();
    let from = -(RATE as i64);
    let to = (wanted.last().copied().unwrap_or(0.0) * RATE).round() as i64;
    let mut sampled: Option<(i64, Snapshot)> = None;
    let (mut frames, mut boxes) = (Vec::new(), IndexMap::new());
    let mut took = Vec::new();
    let mut next = wanted.iter().copied().peekable();
    for step in from..=to {
        let second = step.div_euclid(RATE as i64);
        // (the readings come once a second, the time with every frame)
        if sampled.as_ref().is_none_or(|(at, _)| *at != second) {
            sampled = Some((second, snapshot(asked.state, t + second as f64, env)?));
        }
        let (_, readings) = sampled.as_ref().expect("sampled above");
        let mut now = readings.clone();
        let at = step as f64 / RATE;
        if let Some((moment, fold)) = lp_py::zones::fromtimestamp(zone(), t + at) {
            now.now = moment;
            now.fold = fold;
        }
        let one = Instant::now();
        let drawn = renderer.render(now, t + at);
        let (frame, laid) = drawn.map_err(|why| format!("not drawn: {}", why.0))?;
        if step > from + 2 {
            took.push(one.elapsed().as_secs_f64() * 1000.0);
        }
        boxes = laid;
        while next.next_if(|wanted| *wanted <= at + 0.5 / RATE).is_some() {
            frames.push(frame.clone());
        }
        if begun.elapsed().as_secs_f64() > MOVING_S {
            return Err(format!(
                "drawing the theme moving took more than {MOVING_S} seconds for {at:.1} seconds of \
                 it: it asks for too much, or name earlier moments"
            ));
        }
    }
    took.sort_by(f64::total_cmp);
    let median = took.get(took.len() / 2).copied().unwrap_or(0.0);
    let at: Vec<String> = wanted
        .iter()
        .map(|s| format!("{} s", lp_py::format_g(*s, 4)))
        .collect();
    let mut pace = format!(
        "Moving, one under the other: {}. A frame takes about {median:.1} ms to draw on this PC",
        at.join(", ")
    );
    // (half of what a frame has at that rate: the rest is the encoder's and the other programs')
    pace += match median > 500.0 / RATE {
        true => {
            ": more than half the time there is at 25 frames a second; less glow and blur, smaller \
             or fewer rings that change, and \"animation\": {\"shine\": false} make it lighter."
        }
        false => ".",
    };
    Ok((frames, boxes, pace))
}

/// The pictures one under the other (their part `area`), enlarged or made smaller to what an
/// assistant sees well; and how large a pixel of the panel is in it.
fn composed(pictures: Vec<Image>, area: Option<[i64; 4]>) -> Result<(Image, f64), String> {
    let failed = |why: lp_pixels::Error| why.to_string();
    let parts: Vec<Image> = pictures
        .into_iter()
        .map(|picture| match area {
            Some([x, y, w, h]) => picture.crop(x, y, x + w, y + h),
            None => picture,
        })
        .collect();
    let gap = if parts.len() > 1 { GAP } else { 0 };
    let (w, h) = parts[0].size();
    let tall = (h + gap) * parts.len() - gap;
    let sheet = if parts.len() == 1 {
        parts.into_iter().next().expect("one")
    } else {
        let mut sheet = Image::new(Mode::RGB, w, tall, &[90, 90, 90]);
        for (i, part) in parts.iter().enumerate() {
            let y = (i * (h + gap)) as i64;
            sheet.paste(part, 0, y, None).map_err(failed)?;
        }
        sheet
    };
    let side = w.max(tall);
    let least = if area.is_some() { 960 } else { SIDE_LEAST };
    if side < least {
        // (whole pixels, so that a small panel's own stay to be seen)
        let times = (least / side).clamp(1, 6);
        let filter = if area.is_some() {
            Filter::Lanczos
        } else {
            Filter::Nearest
        };
        let sheet = sheet.resize(w * times, tall * times, filter, None, None);
        return Ok((sheet.map_err(failed)?, times as f64));
    }
    let scale = (SIDE_MOST as f64 / side as f64)
        .min((PIXELS_MOST as f64 / (w * tall) as f64).sqrt())
        .min(1.0);
    let width = ((w as f64 * scale) as usize).max(1);
    Ok((previews::at_most(sheet, width)?, width as f64 / w as f64))
}

/// A round panel's frame: grey where the panel has no pixels.
fn in_circle(frame: Image) -> Result<Image, String> {
    let failed = |why: lp_pixels::Error| why.to_string();
    let (w, h) = frame.size();
    let mut mask = Image::new(Mode::L, w, h, &[0]);
    let whole = (0.0, 0.0, w as f64 - 1.0, h as f64 - 1.0);
    Draw::new(&mut mask)
        .ellipse(whole, Some([255, 0, 0, 0]), None, 1)
        .map_err(failed)?;
    let mut out = Image::new(Mode::RGB, w, h, &[96, 96, 96]);
    out.paste(&frame, 0, 0, Some(&mask)).map_err(failed)?;
    Ok(out)
}

/// The widgets' boxes over the picture, each with its id where there is room for it: `from`
/// is the panel's point at the picture's corner, `scale` its pixels there.
fn outline(
    picture: &mut Image,
    boxes: &[(&String, [i64; 4])],
    from: (f64, f64),
    scale: f64,
    env: &Env,
) -> Result<(), String> {
    const INKS: [[u8; 4]; 6] = [
        [255, 90, 90, 255],
        [80, 230, 120, 255],
        [110, 170, 255, 255],
        [255, 210, 70, 255],
        [235, 130, 255, 255],
        [80, 235, 235, 255],
    ];
    const SIZE: f64 = 14.0;
    let failed = |why: lp_pixels::Error| why.to_string();
    let font = env
        .builtin_font_path("builtin:Barlow-SemiBold")
        .and_then(|path| lp_text::truetype(&path, SIZE, 0, "", None).ok());
    let (width, height) = (picture.width() as f64, picture.height() as f64);
    let mut labels: Vec<([f64; 4], String, [u8; 4])> = Vec::new();
    for (n, (id, [x, y, w, h])) in boxes.iter().enumerate() {
        let ink = INKS[n % INKS.len()];
        let (left, top) = ((*x as f64 - from.0) * scale, (*y as f64 - from.1) * scale);
        let (right, low) = (
            left + *w as f64 * scale - 1.0,
            top + *h as f64 * scale - 1.0,
        );
        if right <= left || low <= top || (right - left >= width && low - top >= height) {
            continue; // (nothing, or what covers the whole panel)
        }
        Draw::new(picture)
            .rectangle((left, top, right, low), None, Some(ink), 1)
            .map_err(failed)?;
        let id: String = id.chars().filter(|c| !c.is_control()).take(30).collect();
        let long = match &font {
            Some(font) => font.getlength(&id, "L", None, None, None).unwrap_or(0.0) + 6.0,
            None => continue,
        };
        // (over its corner, in it, or under it; where another's stands, the numbers have it)
        let high = SIZE + 3.0;
        let free = [top - high, top + 1.0, low + 1.0]
            .into_iter()
            .find_map(|y| {
                let x = left.clamp(0.0, (width - long).max(0.0));
                let at = [x, y, x + long, y + high];
                let clear = labels.iter().all(|([l, t, r, b], ..)| {
                    at[0] >= *r || at[2] <= *l || at[1] >= *b || at[3] <= *t
                });
                (y >= 0.0 && y + high <= height && clear).then_some(at)
            });
        labels.extend(free.map(|at| (at, id, ink)));
    }
    let Some(font) = &font else {
        return Ok(());
    };
    for ([l, t, r, b], id, ink) in &labels {
        Draw::new(picture)
            .rectangle((*l, *t, r - 1.0, b - 1.0), Some([0, 0, 0, 255]), None, 1)
            .map_err(failed)?;
        let written = lp_text::text::Text::new(id, font, "RGB");
        lp_text::text::draw(picture, (l + 3.0, *t), &written, *ink, None, None, "left")
            .map_err(|why| why.to_string())?;
    }
    Ok(())
}

/// The widgets' places in numbers.
fn in_numbers(boxes: &[(&String, [i64; 4])]) -> String {
    const NAMED: usize = 120;
    let mut out = String::from("Places (x to x, y to y; of a text its letters, not its line):");
    for (id, [x, y, w, h]) in boxes.iter().take(NAMED) {
        out += &format!("\n  {id}: {x} to {}, {y} to {}", x + w, y + h);
    }
    if boxes.len() > NAMED {
        out += &format!("\n  and {} more: name an \"area\"", boxes.len() - NAMED);
    }
    out
}

/// Where the widgets are when every reading is there.
fn full_boxes(
    theme: &Theme,
    how: &previews::Asked,
    t: f64,
    env: &Env,
) -> Result<IndexMap<String, [i64; 4]>, String> {
    let options = lp_render::Options {
        preview: true,
        animate: false,
        dither: false,
    };
    let mut renderer = previews::renderer_of(theme, how, env, options)?;
    let drawn = renderer.render(snapshot("normal", t, env)?, lp_render::video::monotonic());
    renderer.close();
    let (_, boxes) = drawn.map_err(|why| format!("not drawn: {}", why.0))?;
    Ok(boxes.into_iter().collect())
}

/// The bands across the panel that are empty with the boxes `now` and are not when every
/// reading is there (`full`): what stands there then, and how to put something in its place.
fn holes(
    theme: &Theme,
    full: &IndexMap<String, [i64; 4]>,
    now: &IndexMap<String, [i64; 4]>,
) -> Vec<String> {
    let whole = [theme.width, theme.height];
    // (a panel of about the same sides: across the one it is laid out by, the longer)
    let along = usize::from(theme.height > theme.width);
    let length = whole[along].max(1);
    let taken = |boxes: &IndexMap<String, [i64; 4]>| {
        let mut taken = vec![false; length as usize];
        for [x, y, w, h] in boxes.values() {
            if w * h * 2 > whole[0] * whole[1] {
                continue; // (a ground)
            }
            let (from, long) = if along == 0 { (*x, *w) } else { (*y, *h) };
            let (from, to) = (from.clamp(0, length), (from + long).clamp(0, length));
            taken[from as usize..(to.max(from)) as usize].fill(true);
        }
        taken
    };
    let (before, after) = (taken(full), taken(now));
    let gone: Vec<bool> = before.iter().zip(&after).map(|(b, a)| *b && !*a).collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < gone.len() {
        // (over the gaps between what has gone: a few pixels, or up to where something stands)
        let end = (at..gone.len()).find(|i| after[*i]).unwrap_or(gone.len());
        let first = (at..end).find(|i| gone[*i]);
        let last = (at..end).rev().find(|i| gone[*i]);
        if let (Some(first), Some(last)) = (first, last) {
            if (last - first) as f64 > length as f64 * 0.14 {
                out.push(hole(
                    theme,
                    full,
                    now,
                    along,
                    (first as i64, last as i64 + 1),
                ));
            }
        }
        at = end + 1;
    }
    out
}

/// A hole from `from` to `to` in words.
fn hole(
    theme: &Theme,
    full: &IndexMap<String, [i64; 4]>,
    now: &IndexMap<String, [i64; 4]>,
    along: usize,
    (from, to): (i64, i64),
) -> String {
    let there: Vec<&Dict> = theme
        .widgets
        .iter()
        .filter(|w| {
            let id = w.get("id").map(Value::str).unwrap_or_default();
            let at = full.get(&id).filter(|_| !now.contains_key(&id));
            at.is_some_and(|at| at[along] < to && at[along] + at[along + 2] > from)
        })
        .collect();
    let of = |w: &Dict, key: &str| w.get(key).map(Value::str).unwrap_or_default();
    let names: Vec<String> = there.iter().take(4).map(|w| of(w, "id")).collect();
    let more = if there.len() > names.len() {
        " ..."
    } else {
        ""
    };
    // (what they need, where it is one reading, or what they show)
    let one = |key: &str| {
        there
            .iter()
            .map(|w| of(w, key))
            .find(|named| !named.is_empty() && !named.contains([',', '!', '=', '<', '>', '*']))
    };
    let reading = one("needs")
        .or_else(|| one("sensor"))
        .unwrap_or_else(|| "...".into());
    format!(
        "{} {from} to {to} is empty on a PC without these readings, where {}{more} stand \
         otherwise: something else can stand there with \"needs\": \"!{reading}\"",
        ["x", "y"][along],
        names.join(", "),
    )
}

/// Readings the theme names that nothing is known of, with what may be meant.
fn unknown_readings(renderer: &lp_render::Renderer, demo: &Snapshot) -> Vec<String> {
    // (what other programs name, and what a PC has of its own)
    const OPEN: [&str; 16] = [
        "mqtt.",
        "ha.",
        "json.",
        "lhm:",
        "temp.",
        "fan.",
        "gpu2.",
        "gpu3.",
        "gpu4.",
        "ups.",
        "calendar.",
        "ai.",
        "cpu.pcore.",
        "disk.",
        "gpu.cable.",
        "net.ping.",
    ];
    let known = crate::server::reading_keys();
    let mut keys: Vec<String> = renderer.reads().into_iter().collect();
    keys.sort();
    let answers = |key: &str| {
        demo.readings.contains_key(key)
            || demo.images.contains_key(key)
            || known.contains(&key)
            || demo.readings.values().any(|reading| reading.origin == key)
    };
    keys.into_iter()
        .filter(|key| key != lp_render::snapshot::TIME_SECOND)
        .filter(|key| !key.contains(['*', '?', '[']) && !answers(key))
        .filter(|key| !OPEN.iter().any(|open| key.starts_with(open)))
        .map(|key| {
            let all = demo.readings.keys().map(String::as_str);
            let near = super::themes::near(&key, all.chain(known.iter().copied()));
            let short: String = key.chars().take(80).collect();
            format!(
                "no reading {} is known{}",
                lp_py::repr(&short),
                near.map_or(" (list_readings has them)".into(), |near| {
                    format!(", did you mean {}?", lp_py::repr(near))
                })
            )
        })
        .collect()
}

/// The theme's own widgets that are not drawn in this state, which is as it should be where
/// `needs` or `hide_if_missing` say so.
fn away(theme: &Theme, boxes: &IndexMap<String, [i64; 4]>) -> Option<String> {
    let of = |w: &Dict, key: &str| w.get(key).map(Value::str).unwrap_or_default();
    let gone: Vec<String> = theme
        .widgets
        .iter()
        .filter(|w| w.get("visible") != Some(&Value::Bool(false)))
        .map(|w| of(w, "id"))
        .filter(|id| !boxes.contains_key(id))
        .collect();
    if gone.is_empty() {
        return None;
    }
    let shown: Vec<String> = gone.iter().take(20).cloned().collect();
    let more = match gone.len() > shown.len() {
        true => format!(" and {} more", gone.len() - shown.len()),
        false => String::new(),
    };
    Some(format!(
        "Not on show in this state (needs, hide_if_missing or nothing to show): {}{more}",
        shown.join(", ")
    ))
}

// -- what measuring the picture finds ---------------------------------------------------------------

/// What a widget puts on the panel: the box of its marks (letters, a ring's band), and of each
/// pixel in the box whether it is one, clear, or neither (a soft edge, a glow, a shadow).
struct Ink {
    at: [i64; 4],
    kinds: Vec<u8>,
    marks: usize,
}

const CLEAR: u8 = 0;
const MARK: u8 = 2;

impl Ink {
    fn of(piece: &Piece) -> Option<Ink> {
        if piece.add {
            return None; // (only light)
        }
        let layer = piece.whole();
        let (w, h) = layer.size();
        if layer.mode() != Mode::RGBA || w == 0 || h == 0 {
            return None;
        }
        let solid: Vec<u8> = layer.as_bytes().chunks_exact(4).map(|p| p[3]).collect();
        let most = f64::from(*solid.iter().max()?);
        if most < 20.0 {
            return None;
        }
        let kind = |a: u8| match f64::from(a) / most {
            a if a >= 0.6 => MARK,
            a if a > 0.1 => 1,
            _ => CLEAR,
        };
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for (n, _) in solid.iter().enumerate().filter(|(_, a)| kind(**a) == MARK) {
            let (x, y) = (n % w, n / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        let rows = (y0..y1).flat_map(|y| &solid[y * w + x0..y * w + x1]);
        let kinds: Vec<u8> = rows.map(|a| kind(*a)).collect();
        Some(Ink {
            at: [
                piece.x + x0 as i64,
                piece.y + y0 as i64,
                (x1 - x0) as i64,
                (y1 - y0) as i64,
            ],
            marks: kinds.iter().filter(|kind| **kind == MARK).count(),
            kinds,
        })
    }

    fn kind(&self, x: i64, y: i64) -> u8 {
        let [left, top, w, h] = self.at;
        let (x, y) = (x - left, y - top);
        match (0..w).contains(&x) && (0..h).contains(&y) {
            true => self.kinds[(y * w + x) as usize],
            false => CLEAR,
        }
    }

    /// The marks of both at the same place.
    fn on(&self, other: &Ink) -> usize {
        let ([ax, ay, aw, ah], [bx, by, bw, bh]) = (self.at, other.at);
        let (left, right) = (ax.max(bx), (ax + aw).min(bx + bw));
        (ay.max(by)..(ay + ah).min(by + bh))
            .map(|y| {
                let both = |x: &i64| self.kind(*x, y) == MARK && other.kind(*x, y) == MARK;
                (left..right).filter(both).count()
            })
            .sum()
    }
}

struct Look<'a> {
    theme: &'a Theme,
    boxes: &'a IndexMap<String, [i64; 4]>,
    /// what each widget, and each part of a module ("cpu/value"), draws
    inks: IndexMap<String, Ink>,
    /// the frame as the theme is laid out
    frame: &'a Image,
    model: Option<&'static PanelModel>,
    round: bool,
}

/// A widget on show: what the theme says of it, its id, its type and its box.
type Shown<'a> = (&'a Dict, String, String, [i64; 4]);

/// How much of `a` lies in `b`, of the smaller of the two.
fn shared(a: [i64; 4], b: [i64; 4]) -> f64 {
    let across = |i: usize| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - a[i].max(b[i])).max(0);
    let smaller = (a[2] * a[3]).min(b[2] * b[3]).max(1);
    (across(0) * across(1)) as f64 / smaller as f64
}

/// WCAG's relative luminance of a colour.
fn luminance(colour: &[u8]) -> f64 {
    let linear = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(colour[0]) + 0.7152 * linear(colour[1]) + 0.0722 * linear(colour[2])
}

impl Look<'_> {
    fn text(w: &Dict, key: &str) -> String {
        w.get(key).map(Value::str).unwrap_or_default()
    }

    fn number(w: &Dict, key: &str) -> f64 {
        w.get(key).and_then(Value::to_f64).unwrap_or(0.0)
    }

    /// The millimetres a pixel of the panel measures.
    fn pixel_mm(&self) -> Option<f64> {
        let model = self.model?;
        let (w, h) = model.size("landscape");
        // (of another size than the model's: not that panel)
        let own = (
            self.theme.width.max(self.theme.height),
            self.theme.width.min(self.theme.height),
        );
        if own != (w, h) {
            return None;
        }
        let across = match model.shape {
            "round" => w as f64,
            _ => (w as f64).hypot(h as f64),
        };
        Some(model.size_inch.get() * 25.4 / across)
    }

    fn findings(&self) -> Vec<String> {
        let shown: Vec<Shown> = (self.theme.widgets.iter())
            .filter_map(|w| {
                let id = Self::text(w, "id");
                let at = *self.boxes.get(&id)?;
                Some((w, id, Self::text(w, "type"), at))
            })
            .filter(|(w, _, _, at)| {
                // (a copy that is only light, and what shows nothing)
                at[2] > 0 && at[3] > 0 && Self::number(w, "opacity") > 0.05
            })
            .collect();
        let mut out = Vec::new();
        for (_, id, kind, at) in &shown {
            let written = TEXTS.contains(&kind.as_str());
            // (of a text its letters: its box is its line's, with room above and below)
            let ink = self.inks.get(id).filter(|_| written);
            let at = ink.map_or(*at, |ink| ink.at);
            if let Some(cut) = self.cut_off(kind, at) {
                out.push(format!("{kind} {id} {cut}"));
            } else if self.round && (written || kind == "module") && !self.in_circle(at, written) {
                out.push(format!(
                    "{kind} {id} reaches out of the round screen: nearer to the middle, or narrower"
                ));
            }
            let contrast = ink.and_then(|ink| self.contrast(ink));
            if let Some(contrast) = contrast.filter(|contrast| *contrast < 2.2) {
                out.push(format!(
                    "{kind} {id} hardly stands out from what is behind it (contrast \
                     {contrast:.1}:1; 3:1 and more reads well)"
                ));
            }
        }
        out.extend(self.overlaps(&shown));
        out.extend(self.small(&shown));
        out
    }

    /// Whether a widget leaves the panel, or lies behind its frame.
    fn cut_off(&self, kind: &str, [x, y, w, h]: [i64; 4]) -> Option<String> {
        if ["rect", "image", "earth", "moon"].contains(&kind) {
            return None; // (often laid beyond an edge on purpose)
        }
        let (width, height) = (self.theme.width, self.theme.height);
        let over = [
            (-x, "left"),
            (-y, "top"),
            (x + w - width, "right"),
            (y + h - height, "bottom"),
        ];
        let worst = over.into_iter().max_by_key(|(n, _)| *n)?;
        if worst.0 > 2 {
            return Some(format!(
                "goes {} px beyond the {} edge and is cut off (it reaches from x {x}, y {y} to \
                 x {}, y {})",
                worst.0,
                worst.1,
                x + w,
                y + h
            ));
        }
        let way = lp_devices::models::orientation_of(width, height);
        let model = self
            .model
            .filter(|model| model.size(way) == (width, height))?;
        let [top, right, bottom, left] = model.hidden_edges(way);
        let behind = [
            (left - x, "left", left),
            (top - y, "top", top),
            (x + w - (width - right), "right", right),
            (y + h - (height - bottom), "bottom", bottom),
        ];
        let (over, edge, hidden) = behind
            .into_iter()
            .filter(|(_, _, hidden)| *hidden > 0)
            .max_by_key(|(n, ..)| *n)?;
        (over > 2).then(|| {
            format!(
                "lies {over} px behind the panel's frame, which hides {hidden} px at the {edge}"
            )
        })
    }

    /// Whether a box lies on a round screen; a text's corners are mostly empty.
    fn in_circle(&self, [x, y, w, h]: [i64; 4], written: bool) -> bool {
        let r = self.theme.width.min(self.theme.height) as f64 / 2.0;
        let (cx, cy) = (
            self.theme.width as f64 / 2.0,
            self.theme.height as f64 / 2.0,
        );
        let inset = if written {
            h as f64 * 0.1
        } else {
            h as f64 * 0.2
        };
        [(x, y), (x + w, y), (x, y + h), (x + w, y + h)]
            .iter()
            .all(|(px, py)| {
                let dx = ((*px as f64 - cx).abs() - inset).max(0.0);
                let dy = ((*py as f64 - cy).abs() - inset).max(0.0);
                dx.hypot(dy) <= r + 2.0
            })
    }

    /// The texts too small for a panel on a desk, in a line.
    fn small(&self, shown: &[Shown]) -> Option<String> {
        const NAMED: usize = 8;
        let mm = self.pixel_mm();
        // (capitals are about 0.7 of the size; 1.4 mm is a newspaper's, held in the hand)
        let high = |w: &Dict| Self::number(w, "font_size") * mm.map_or(1.0, |mm| 0.7 * mm);
        let least = mm.map_or(10.0, |_| 1.4);
        let small: Vec<_> = (shown.iter())
            .filter(|(w, _, kind, _)| TEXTS.contains(&kind.as_str()) && high(w) < least)
            .collect();
        let smallest = small.iter().map(|(w, ..)| high(w)).min_by(f64::total_cmp)?;
        let names: Vec<&str> = small
            .iter()
            .take(NAMED)
            .map(|(_, id, ..)| id.as_str())
            .collect();
        let more = match small.len() - names.len() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let size = match mm {
            Some(_) => format!("capitals of {smallest:.1} mm and more on the panel"),
            None => format!("font_size {smallest:.0} and more"),
        };
        Some(format!(
            "very small letters ({size}, not to be read from a chair): {}{more}",
            names.join(", ")
        ))
    }

    /// The contrast between a text's letters and what is seen between and around them.
    fn contrast(&self, ink: &Ink) -> Option<f64> {
        let (fw, fh) = (self.frame.width() as i64, self.frame.height() as i64);
        if (fw, fh) != (self.theme.width, self.theme.height) || self.frame.bands() < 3 {
            return None;
        }
        let [x, y, w, h] = ink.at;
        let (mut letters, mut ground) = (Vec::new(), Vec::new());
        for row in (y - 2).max(0)..(y + h + 2).min(fh) {
            for column in (x - 2).max(0)..(x + w + 2).min(fw) {
                let of = match ink.kind(column, row) {
                    MARK => &mut letters,
                    CLEAR => &mut ground,
                    _ => continue,
                };
                of.push(luminance(self.frame.pixel(column as usize, row as usize)));
            }
        }
        if letters.len() < 10 || ground.len() < 10 {
            return None;
        }
        letters.sort_by(f64::total_cmp);
        ground.sort_by(f64::total_cmp);
        let part = |all: &[f64], share: f64| all[((all.len() - 1) as f64 * share) as usize];
        let ground = part(&ground, 0.5);
        let ratio = |a: f64| (a.max(ground) + 0.05) / (a.min(ground) + 0.05);
        // (the quarter of the letters that stands out: soft edges and a gradient's end do less)
        Some(ratio(part(&letters, 0.25)).max(ratio(part(&letters, 0.75))))
    }

    /// What a widget draws: its own marks, or a module's parts without the card they lie on.
    fn drawn(&self, (_, id, kind, at): &Shown) -> Vec<&Ink> {
        if kind != "module" {
            return self.inks.get(id).into_iter().collect();
        }
        let part = format!("{id}/");
        let small = |ink: &&Ink| ink.at[2] * ink.at[3] * 10 < at[2] * at[3] * 7;
        (self.inks.iter())
            .filter(|(id, _)| id.starts_with(&part))
            .map(|(_, ink)| ink)
            .filter(small)
            .collect()
    }

    /// Texts and modules that lie on each other, and texts on a ring's band.
    fn overlaps(&self, shown: &[Shown]) -> Vec<String> {
        /// of the smaller one's marks
        const MOST: f64 = 0.03;
        let mut out = Vec::new();
        let counts = |kind: &str| {
            TEXTS.contains(&kind) || ["module", "list", "calendar", "gauge"].contains(&kind)
        };
        let laid: Vec<_> = shown
            .iter()
            .filter(|(_, _, kind, _)| counts(kind))
            .collect();
        for (i, one) in laid.iter().enumerate() {
            for two in &laid[i + 1..] {
                let ((a, a_id, a_kind, a_at), (b, b_id, b_kind, b_at)) = (one, two);
                let share = shared(*a_at, *b_at);
                // (the same words twice: a glow or a shadow laid under them)
                let twin = a_kind == b_kind
                    && ["text", "format", "sensor"]
                        .iter()
                        .all(|key| Self::text(a, key) == Self::text(b, key));
                let rings = [a_kind, b_kind]
                    .iter()
                    .filter(|kind| **kind == "gauge")
                    .count();
                if share <= 0.0 || twin || rings == 2 {
                    continue;
                }
                if a_kind == "module" && b_kind == "module" {
                    if share > 0.05 {
                        out.push(format!(
                            "module {a_id} and module {b_id} lie on each other ({:.0} % of the \
                             smaller)",
                            share * 100.0
                        ));
                    }
                    continue;
                }
                let (a_inks, b_inks) = (self.drawn(one), self.drawn(two));
                let marks = |inks: &[&Ink]| inks.iter().map(|ink| ink.marks).sum::<usize>();
                let both: usize = a_inks
                    .iter()
                    .flat_map(|a| b_inks.iter().map(|b| a.on(b)))
                    .sum();
                if (both as f64) <= marks(&a_inks).min(marks(&b_inks)) as f64 * MOST {
                    continue;
                }
                out.push(match (a_kind.as_str(), b_kind.as_str()) {
                    ("gauge", _) => format!("{b_kind} {b_id} lies on the band of the ring {a_id}"),
                    (_, "gauge") => format!("{a_kind} {a_id} lies on the band of the ring {b_id}"),
                    _ => {
                        let reach = |inks: &[&Ink], at: &[i64; 4]| {
                            let [x, y, w, h] = inks
                                .first()
                                .filter(|_| inks.len() == 1)
                                .map_or(*at, |i| i.at);
                            format!("x {x} to {}, y {y} to {}", x + w, y + h)
                        };
                        format!(
                            "{a_kind} {a_id} and {b_kind} {b_id} lie on each other ({a_id}: {}; \
                             {b_id}: {})",
                            reach(&a_inks, a_at),
                            reach(&b_inks, b_at),
                        )
                    }
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_read_in_the_pc_s_own_time() {
        for text in [
            "2026-12-24 18:30",
            "2024-02-29T00:00",
            "1999-07-01 23:59:58",
        ] {
            let t = moment_of(text).unwrap_or_else(|| panic!("{text}"));
            let (at, _) = lp_py::zones::fromtimestamp(zone(), t).expect("a time");
            let said = format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                at.year, at.month, at.day, at.hour, at.minute
            );
            assert_eq!(said, text.replace('T', " ")[..16], "{text}");
        }
        // a time alone is of the previews' day
        let t = moment_of("07:05").expect("a time of day");
        assert!((t - previews::MOMENT).abs() < 86_400.0);
        for text in [
            "",
            "soon",
            "25:00",
            "2026-13-01",
            "12:99",
            "99999-01-01",
            "2026-02-31",
        ] {
            assert_eq!(moment_of(text), None, "{text}");
        }
    }

    #[test]
    fn how_much_two_boxes_share() {
        assert_eq!(shared([0, 0, 10, 10], [10, 0, 10, 10]), 0.0);
        assert_eq!(shared([0, 0, 10, 10], [5, 0, 10, 10]), 0.5);
        assert_eq!(shared([0, 0, 100, 100], [10, 10, 5, 5]), 1.0);
    }
}
