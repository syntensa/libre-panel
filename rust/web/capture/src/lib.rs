//! The website's reader of USB captures: lp-usbtrace behind five functions the page's worker
//! calls (site/capture/capture.js). The worker writes a piece of the file into the room `room`
//! gives it and says `feed`; after the last piece it asks `again` whether the file is to be
//! read a second time, and then `finish`. What is found lies in the same room: the words as
//! JSON (`finish` says how long they are), then the pictures (`pictures`).

use std::cell::RefCell;

use lp_usbtrace::Trace;

#[derive(Default)]
struct Page {
    trace: Trace,
    room: Vec<u8>,
    pictures: Vec<u8>,
}

thread_local! {
    static PAGE: RefCell<Page> = RefCell::default();
}

fn page<T>(with: impl FnOnce(&mut Page) -> T) -> T {
    PAGE.with(|page| with(&mut page.borrow_mut()))
}

/// Room for `length` bytes: where it is. Good until the next call.
#[no_mangle]
pub extern "C" fn room(length: u32) -> *mut u8 {
    page(|page| {
        page.room.resize(length as usize, 0);
        page.room.as_mut_ptr()
    })
}

/// The next `length` bytes of the file, which are in the room.
#[no_mangle]
pub extern "C" fn feed(length: u32) {
    page(|page| {
        let length = (length as usize).min(page.room.len());
        page.trace.feed(&page.room[..length]);
    });
}

/// The file is read once: how many panels there may be (0: go on to `finish`); less than 0
/// where it is no capture: the length of the word for why, which is in the room.
#[no_mangle]
pub extern "C" fn again() -> i32 {
    page(|page| match page.trace.again() {
        Ok(panels) => panels as i32,
        Err(why) => {
            page.trace = Trace::new();
            page.room = why.code().into();
            -(page.room.len() as i32)
        }
    })
}

/// What was found, as JSON in the room: how long it is.
#[no_mangle]
pub extern "C" fn finish() -> u32 {
    page(|page| {
        let found = std::mem::take(&mut page.trace).finish();
        page.pictures = found.picture_bytes();
        page.room = found.json().into_bytes();
        page.room.len() as u32
    })
}

/// The pictures' bytes in the room, in place of the JSON: how long they are.
#[no_mangle]
pub extern "C" fn pictures() -> u32 {
    page(|page| {
        page.room = std::mem::take(&mut page.pictures);
        page.room.len() as u32
    })
}

/// Where the room is now.
#[no_mangle]
pub extern "C" fn here() -> *const u8 {
    page(|page| page.room.as_ptr())
}
