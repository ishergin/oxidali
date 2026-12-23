use dali2rust_button_link::boot::{BootRecords, Slot, StateBank, StateMemory, RECORD_WORDS, STATE_WORDS};
use dali2rust_button_link::image::{OTHER_ADDRESS, PAGE_WORDS, SLOT_WORDS};
use dali2rust_button_link::io::Io;
use dali2rust_button_link::service::{Half, ProgramFlash, HALF_WORDS};

use crate::registers::flash::{
    BUSY, DATA_KEYS, DATA_LOCK, ERASE, ERRORS, FINISHED, HALF_PAGE, LOCKED, OPTION_LOCK, PECR, PEKEYR, PRGKEYR,
    PROGRAM, PROGRAM_KEYS, PROGRAM_LOCK, SR,
};
use crate::registers::{rcc, syscfg, Registers};

const STATE_LOW: u32 = 0x0808_0B80;
const STATE_HIGH: u32 = 0x0808_1780;
const PAGES: u32 = (SLOT_WORDS / PAGE_WORDS) as u32;
const PAGE_BYTES: u32 = PAGE_WORDS as u32 * 4;

pub trait HalfPages: Registers {
    fn load_half(self, address: u32, words: &[u32; HALF_WORDS]);
}

#[derive(Debug, Clone, Copy)]
pub struct Flash<R>(pub R);

const fn page_address(page: u32) -> u32 {
    OTHER_ADDRESS + page * PAGE_BYTES
}

impl<R: Registers> Flash<R> {
    fn is_idle_and_locked(self) -> bool {
        !self.0.has(SR, BUSY) && self.0.has(PECR, DATA_LOCK)
    }

    fn open_control(self) {
        for key in DATA_KEYS {
            self.0.write(PEKEYR, key);
        }
    }

    fn begin(self, control: u32) -> bool {
        if self.0.has(PECR, LOCKED & !control) {
            self.0.write(PECR, LOCKED);
            return false;
        }
        self.0.write(PECR, control);
        self.0.write(SR, ERRORS | FINISHED);
        true
    }

    fn begin_program(self, operation: u32) -> bool {
        if !self.is_idle_and_locked() {
            return false;
        }
        self.open_control();
        for key in PROGRAM_KEYS {
            self.0.write(PRGKEYR, key);
        }
        self.begin(OPTION_LOCK | PROGRAM | operation)
    }

    fn finish(self) -> Io {
        let status = self.0.read(SR);
        if status & BUSY != 0 {
            return Io::Busy;
        }
        self.0.write(PECR, LOCKED);
        self.0.write(SR, ERRORS | FINISHED);
        if status & (ERRORS | FINISHED) == FINISHED { Io::Done } else { Io::Failed }
    }

    #[must_use]
    pub fn running_slot(self) -> Slot {
        self.0.enable(rcc::APB2ENR, rcc::SYSCFG);
        if self.0.has(syscfg::CFGR1, syscfg::SECOND_BANK) { Slot::Second } else { Slot::First }
    }
}

impl<R: HalfPages> ProgramFlash for Flash<R> {
    fn begin_erase(&mut self, page: u32) -> bool {
        if page >= PAGES || !self.begin_program(ERASE) {
            return false;
        }
        self.0.write(page_address(page), 0);
        true
    }

    fn begin_half(&mut self, page: u32, half: Half, words: &[u32; HALF_WORDS]) -> bool {
        if page >= PAGES || !self.begin_program(HALF_PAGE) {
            return false;
        }
        let offset = if half == Half::Second { PAGE_BYTES / 2 } else { 0 };
        self.0.load_half(page_address(page) + offset, words);
        true
    }

    fn poll(&mut self) -> Io {
        self.finish()
    }

    fn page_matches(&self, page: u32, words: &[u32; PAGE_WORDS]) -> bool {
        let written = page_address(page);
        page < PAGES && words.iter().zip((written..).step_by(4)).all(|(word, at)| self.0.read(at) == *word)
    }
}

impl<R: Registers> StateMemory for Flash<R> {
    fn records(&self, bank: StateBank) -> BootRecords {
        let base = match bank {
            StateBank::Low => STATE_LOW,
            StateBank::High => STATE_HIGH,
        };
        core::array::from_fn(|record| {
            core::array::from_fn(|word| self.0.read(base + (record * RECORD_WORDS + word) as u32 * 4))
        })
    }

    fn begin(&mut self, word: usize, value: u32) -> bool {
        if word >= STATE_WORDS || !self.is_idle_and_locked() {
            return false;
        }
        self.open_control();
        if !Self::begin(*self, PROGRAM_LOCK | OPTION_LOCK) {
            return false;
        }
        self.0.write(STATE_HIGH + word as u32 * 4, value);
        true
    }

    fn poll(&mut self) -> Io {
        self.finish()
    }
}
