use core::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};

use dali2rust_button_link::image::{self, OTHER_ADDRESS, SLOT_WORDS};
use dali2rust_button_link::io::Io;

use super::cpu::{masked, wait_for_interrupt, CHIP};
use crate::crc::CrcUnit;
use crate::identity::HARDWARE;

const BUSY: u8 = 0;
const INTACT: u8 = 1;
const REFUSED: u8 = 2;

static CHECK: Check = Check { wanted: AtomicU32::new(0), taken: AtomicU32::new(0), result: AtomicU8::new(BUSY) };

struct Check {
    wanted: AtomicU32,
    taken: AtomicU32,
    result: AtomicU8,
}

pub fn slot(address: u32) -> &'static [u32] {
    // SAFETY: both slots are mapped flash, and nobody writes the words of an image that is being checked.
    unsafe { core::slice::from_raw_parts(core::ptr::with_exposed_provenance(address as usize), SLOT_WORDS) }
}

pub fn request_check(pages: Option<u32>) -> Io {
    let wanted = pages.unwrap_or(0);
    if CHECK.wanted.load(Relaxed) != wanted {
        CHECK.wanted.store(wanted, Relaxed);
        CHECK.result.store(BUSY, Relaxed);
    }
    if wanted == 0 {
        return if CHECK.taken.load(Relaxed) != 0 { Io::Busy } else { Io::Failed };
    }
    match CHECK.result.load(Relaxed) {
        BUSY => Io::Busy,
        INTACT => Io::Done,
        _ => Io::Failed,
    }
}

fn take() -> u32 {
    masked(|| {
        let open = CHECK.result.load(Relaxed) == BUSY;
        let pages = if open { CHECK.wanted.load(Relaxed) } else { 0 };
        CHECK.taken.store(pages, Relaxed);
        if pages == 0 {
            wait_for_interrupt();
        }
        pages
    })
}

fn finish(intact: bool) {
    masked(|| {
        if CHECK.wanted.load(Relaxed) == CHECK.taken.load(Relaxed) {
            CHECK.result.store(if intact { INTACT } else { REFUSED }, Relaxed);
        }
        CHECK.taken.store(0, Relaxed);
    });
}

pub fn run() -> ! {
    loop {
        let pages = take();
        if pages != 0 {
            finish(image::check(slot(OTHER_ADDRESS), pages, HARDWARE, &mut CrcUnit(CHIP)).is_ok());
        }
    }
}
