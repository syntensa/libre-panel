//! lp-phone: a phone or tablet that is a panel draws its frames itself. This crate is what it
//! is told and how it draws of that: the messages, written on the computer and read on the
//! phone, and [`Stage`], which makes the frames from messages alone. The same crate runs on
//! both sides: in the app, and as WebAssembly in the phone's browser (rust/web). It has no
//! threads and no sockets; the line between the two is rust/app/src/phone_line.rs, the phone's
//! page data/phone.
//!
//! # The messages (version 1)
//!
//! One JSON object a line, `"t"` its kind. Numbers are written so that they are read back to
//! the bit. Times are seconds of the panel loop's clock on the computer; the phone works out
//! from their coming what its own clock says then, so that its picture is not late by what
//! the network takes. Files are named by a text of 64 hexadecimal digits that is another one
//! whenever the file is another: asked for by it, a file may be kept for good.
//!
//! ## `look`: the theme on show
//! It holds from when all it needs is there ([`Stage::message`] says what is not); until then
//! the phone goes on with what it shows.
//!
//! | Field | What it is |
//! |---|---|
//! | `v` | 1 |
//! | `n` | the look's number: the readings say which look they are for |
//! | `at` | when it was told |
//! | `size` | the frame's `[width, height]`; a theme of another size is fitted into it |
//! | `theme` | the theme with every field as the loop has it, laid out for this screen and dressed (look, accent, card opacity, cards) |
//! | `app` | the app's own files: `at`, a word that is another where one of them is; `files`, each `[path, name, bytes]`; `packs`, folders that come as one file, each `[path, name, bytes]` |
//! | `own` | the theme folder's files, as `app` |
//! | `first` | the names of the files it surely needs, to ask for them at once |
//! | `slides` | each slideshow's pictures by its widget's id |
//! | `backdrop` | the name of the picture under the theme (this panel's part of one across the panels), or null |
//! | `language`, `mb` | the app's language, and whether amounts of data are said in MB alone |
//! | `letters` | the name of the list of the computer's fonts that stand in for letters the theme's have not ([`files::Letters`]) |
//! | `zones` | the time zones its clocks show, each `[key, name]` of its file |
//! | `switches`, `symbols`, `fans`, `place` | the person's choices for it: its switches, the weather symbols' look, the fans (`look`, `paint`, `looks`, `paints`), and your place `[latitude, longitude]` where it draws a globe |
//! | `ways` | how it is drawn now, as the message `ways` |
//! | `change` | null, or the transition it comes with: `name`, `params`, `seconds`, `key` (which of the switches it is) and `begins` |
//!
//! ## `ways`: how it is drawn, changed without another look
//! `fps`, `animate` (what moves moves), `still` (a calm panel's alarm edge), `continuous`
//! (graphs scroll and light drifts as on a panel that shows video), `steps` (graphs step a
//! reading at a time), `shine` (the kinds of moving light), `canvas` (null, or where the panel
//! stands and all of them do, for a light across them).
//!
//! ## `readings`
//! | Field | What it is |
//! |---|---|
//! | `look` | the look they are for |
//! | `at` | when they were told |
//! | `local`, `east`, `fold` | the computer's local time then, in microseconds since 1970 began there; its offset from UTC in seconds; whether it is the later of two such times |
//! | `sample` | `[when, seconds to the next]` of the last whole round of readings (graphs scroll by it) |
//! | `all` | true: nothing told before holds |
//! | `r` | by key: `[value]`, or `[value, unit, label, origin, stamp, device]` where more than the value is new |
//! | `h` | histories by key: `[n, [numbers]]`, the first `n` of them gone and these added; `n` null: these alone |
//! | `p` | the pictures by key, all of them, each by its file's name; only where they changed |
//!
//! ## The others
//! `notice`: `toast` (its fields as they are) and `p` (the pictures it shows). `light`:
//! `brightness`, 0 to 100. `frame`: `file`, the name of a picture the computer drew, shown as it
//! is until a frame of null or another look. `video`: `on`: true, the computer's own pictures
//! (it is a monitor, or the Player plays) come as a stream of their own; what the phone draws
//! from then on lies over it: a message, the alarm's edge ([`Stage::over`]). The look and its
//! readings go on to be told meanwhile, so that the theme is there when it ends. `alive`: nothing (the page's own). `bye`: `why`
//! ("quit", "sleep" or "removed").

pub mod files;
pub mod messages;
pub mod stage;
mod theme;

pub use messages::{Teller, Told};
pub use stage::Stage;
