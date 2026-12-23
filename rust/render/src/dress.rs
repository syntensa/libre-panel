//! What lies over a theme's own frame as a panel shows it: the transition from the screen
//! before, the message on show and the alarm's edge, in this order (app.py's _begin, _blend
//! and the end of its loop's frame). The panels' loop dresses its frames with this, and so
//! does a phone that draws for itself (lp-phone).

use std::rc::Rc;

use lp_pixels::Image;
use lp_py::Value;

use crate::alarm::AlarmEdge;
use crate::overlays::ToastLayer;
use crate::renderer::Renderer;
use crate::transitions::Transition;

/// A transition under way: what it is, the frame it leaves (and which one that is), and when
/// it began.
pub struct Blend {
    pub kind: Transition,
    old: Option<Image>,
    key: u64,
    began: f64,
}

impl Blend {
    /// _begin: a transition starts, from the last frame (with its toast, if the transition
    /// asks for that); a toast it must not cover steps aside.
    pub fn begin(
        kind: Option<Transition>,
        last_frame: Option<&Image>,
        shown_frame: Option<&Image>,
        now: f64,
        key: u64,
        toasts: Option<&mut ToastLayer>,
    ) -> Option<Blend> {
        let (kind, last) = (kind?, last_frame?);
        let old = match (kind.from_shown, shown_frame) {
            (true, Some(shown)) => shown,
            _ => last,
        };
        let old = old.clone();
        let mut blend = Blend::elsewhere(kind, now, key, toasts);
        blend.old = Some(old);
        Some(blend)
    }

    /// A transition that plays where the frames are drawn, not here (a phone that draws for
    /// itself): it has its time and its say in switches and messages, and no frames.
    pub fn elsewhere(
        kind: Transition,
        now: f64,
        key: u64,
        toasts: Option<&mut ToastLayer>,
    ) -> Blend {
        if kind.toasts == "restart" {
            if let Some(toasts) = toasts {
                toasts.set_aside();
            }
        }
        Blend {
            kind,
            old: None,
            key,
            began: now,
        }
    }

    /// It begins at `now`: its first frame took long to make, and it is not to be half over
    /// before that shows.
    pub fn begin_at(&mut self, now: f64) {
        self.began = now;
    }

    /// When it began, or begins.
    pub fn began(&self) -> f64 {
        self.began
    }

    /// Which old frame it leaves (Shatter breaks each anew).
    pub fn key(&self) -> u64 {
        self.key
    }

    /// Whether its frames are drawn elsewhere.
    pub fn is_elsewhere(&self) -> bool {
        self.old.is_none()
    }

    /// How far it is at `now`: 1 and more once it is over.
    fn progress(&self, now: f64) -> f64 {
        // (one that begins later shows the old frame until then)
        match self.kind.duration {
            0.0 => 1.0,
            duration => ((now - self.began) / duration).max(0.0),
        }
    }

    pub fn over(&self, now: f64) -> bool {
        self.progress(now) >= 1.0
    }

    /// switch_policy: what a switch to `theme` does while it plays ("wait", "follow" or
    /// "restart"), and a plugin transition's failure to say, to be said once.
    pub fn policy(
        &mut self,
        theme: &str,
        mode: Option<&str>,
        began_in: Option<&str>,
    ) -> (&'static str, Option<String>) {
        self.kind.on_switch(theme, mode, mode != began_in)
    }

    /// _blend: the frame the transition shows now, and whether it goes on; a broken
    /// transition must not blank the panel (its failure is given back to be said).
    pub fn frame(
        &mut self,
        frame: Image,
        now: f64,
        renderer: &Renderer,
    ) -> (Image, bool, Option<String>) {
        let progress = self.progress(now);
        let old = match &self.old {
            Some(old) if progress < 1.0 && old.size() == frame.size() => old,
            _ => return (frame, false, None),
        };
        match self.kind.frame(old, self.key, &frame, progress, renderer) {
            Ok(out) if out.size() == frame.size() => (out, true, None),
            Ok(out) => {
                let (w, h) = out.size();
                let (fw, fh) = frame.size();
                (frame, false, Some(format!("drew {w}x{h}, not {fw}x{fh}")))
            }
            Err(why) => (frame, false, Some(why.0)),
        }
    }
}

/// A frame dressed: as the panel shows it, and what the next transition starts from.
pub struct Dressed {
    pub frame: Rc<Image>,
    /// the frame before the messages
    pub last: Rc<Image>,
    /// with a message, where one shows
    pub shown: Option<Rc<Image>>,
    /// the transition that failed, and why
    pub failed: Option<(&'static str, String)>,
}

/// Whether the messages wait at `now` (no new one starts): a transition plays that does not
/// go on under them.
pub fn holds_messages(blend: Option<&Blend>) -> bool {
    blend.is_some_and(|blend| !matches!(blend.kind.toasts, "over" | "hide"))
}

/// The frame as the panel shows it: the transition under way, the message on show and the
/// alarm's edge over the theme's own (the edge is `still` on a calm panel).
#[allow(clippy::too_many_arguments)]
pub fn dressed(
    frame: Rc<Image>,
    renderer: &Renderer,
    now: f64,
    blend: &mut Option<Blend>,
    toasts: Option<&mut ToastLayer>,
    alarm: &mut AlarmEdge,
    still: bool,
) -> Dressed {
    let mut frame = frame;
    let mut failed = None;
    if let Some(mut plays) = blend.take() {
        let (shown, goes_on, why) = plays.frame(Rc::unwrap_or_clone(frame), now, renderer);
        frame = Rc::new(shown);
        failed = why.map(|why| (plays.kind.name, why));
        if goes_on {
            *blend = Some(plays);
        }
    }
    // decided after the blend: the frame a hiding transition ends shows the toast
    let hidden = blend
        .as_ref()
        .is_some_and(|blend| blend.kind.toasts == "hide");
    // (the frame is shared: what the panel showed last is kept for the transitions and
    // the plugins without a copy)
    let last = Rc::clone(&frame);
    let shown = toasts
        .and_then(|toasts| toasts.draw(&frame, now, hidden, renderer))
        .map(Rc::new);
    if let Some(with) = &shown {
        frame = Rc::clone(with);
    }
    let crit = renderer.theme.palette.get("crit").and_then(Value::as_str);
    if let Ok(Some(edged)) = alarm.draw(&frame, now, crit, still) {
        frame = Rc::new(edged);
    }
    Dressed {
        frame,
        last,
        shown,
        failed,
    }
}
