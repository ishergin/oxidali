use core::ffi::c_uint;
use core::ptr::addr_of_mut;

use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::{self, Bank, Eeprom, Journals, Kind, BANK_WORDS, START_MV};
use dali2rust_button_link::store::{is_ready, millivolts};
use dali2rust_button_link::wire::TxState;
use dali2rust_button_core::variables::VARIABLE_WORDS;

const ERASED: u32 = 0xAAAA_AAAA;
const WRITE_US: u32 = 7_880;
const CHANGED: [u32; VARIABLE_WORDS] = [7; VARIABLE_WORDS];

#[no_mangle]
pub extern "C" fn store_mv(sense: c_uint, reference: c_uint, factory: c_uint) -> u16 {
    millivolts(sense, reference, factory)
}

#[no_mangle]
pub extern "C" fn store_ready_to_start(mv: u16, age: u32) -> bool {
    is_ready(TxState::Idle, mv, age)
}

struct Cells {
    banks: [[u32; BANK_WORDS]; 2],
    now: u32,
    busy_until: u32,
    writing: (usize, u32),
    started: bool,
}

impl Eeprom for Cells {
    fn is_ready(&self) -> bool {
        true
    }

    fn read(&self, bank: Bank, index: usize) -> u32 {
        self.banks[usize::from(bank == Bank::Write)][index]
    }

    fn begin(&mut self, index: usize, value: u32) -> bool {
        assert!(self.now >= self.busy_until, "a write begins while another runs");
        self.writing = (index, value);
        self.busy_until = self.now + WRITE_US;
        self.started = true;
        true
    }

    fn poll(&mut self) -> Io {
        if self.now < self.busy_until {
            return Io::Busy;
        }
        let (index, value) = self.writing;
        self.banks[1][index] = value;
        Io::Done
    }
}

struct Save {
    journals: Journals,
    cells: Cells,
    consumed: u32,
}

#[repr(C)]
pub struct Progress {
    writes: c_uint,
    commits: c_uint,
    busy_until: c_uint,
}

static mut SAVE: Option<Save> = None;

fn save() -> &'static mut Option<Save> {
    // SAFETY: the circuit simulation that links this library has one thread.
    unsafe { &mut *addr_of_mut!(SAVE) }
}

#[no_mangle]
pub extern "C" fn save_start_mv() -> c_uint {
    START_MV.into()
}

#[no_mangle]
pub extern "C" fn save_request() {
    let banks = [[ERASED; BANK_WORDS]; 2];
    let cells = Cells { banks, now: 0, busy_until: 0, writing: (0, 0), started: false };
    let mut journals = Journals::EMPTY;
    journals.boot(&cells);
    journals.request(Kind::Variables, &CHANGED, 0, true);
    *save() = Some(Save { journals, cells, consumed: 0 });
}

#[no_mangle]
pub extern "C" fn save_step(now: u32, sampled: u32, mv: u16) -> Progress {
    let Some(Save { journals, cells, consumed }) = save() else {
        return Progress { writes: 0, commits: 0, busy_until: 0 };
    };
    cells.now = now;
    cells.started = false;
    let ready = *consumed != sampled && journal::power_ready(true, mv, now - sampled);
    journals.service(cells, now, ready);
    if cells.started {
        *consumed = sampled;
    }
    Progress { writes: journals.writes, commits: journals.commits, busy_until: cells.busy_until }
}
