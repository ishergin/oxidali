use std::cell::{Cell, RefCell};

use dali2rust_button_link::boot::{self, BootState, Slot, RECORDS, RECORD_WORDS, STATE_WORDS};
use dali2rust_button_link::image::{OTHER_ADDRESS, PAGE_WORDS, SLOT_WORDS};
use dali2rust_button_link::io::Io;
use dali2rust_button_link::service::{Half, ProgramFlash, HALF_WORDS};
use db4b_firmware::flash::{Flash, HalfPages};
use db4b_firmware::registers::Registers;

const APB2ENR: u32 = 0x4002_1034;
const PECR: u32 = 0x4002_2004;
const PEKEYR: u32 = 0x4002_200C;
const PRGKEYR: u32 = 0x4002_2010;
const SR: u32 = 0x4002_2018;
const CFGR1: u32 = 0x4001_0000;
const STATE_LOW: u32 = 0x0808_0B80;
const STATE_HIGH: u32 = 0x0808_1780;

const DATA_LOCK: u32 = 1;
const PROGRAM_LOCK: u32 = 1 << 1;
const OPTION_LOCK: u32 = 1 << 2;
const LOCKED: u32 = DATA_LOCK | PROGRAM_LOCK | OPTION_LOCK;
const PROGRAM: u32 = 1 << 3;
const ERASING: u32 = OPTION_LOCK | PROGRAM | 1 << 9;
const HALF_PAGE: u32 = OPTION_LOCK | PROGRAM | 1 << 10;
const STATE_WORD: u32 = PROGRAM_LOCK | OPTION_LOCK;
const BUSY: u32 = 1;
const FINISHED: u32 = 1 << 1;
const WRITE_PROTECTED: u32 = 1 << 8;
const NOT_ZERO: u32 = 1 << 16;
const FLAGS: u32 = FINISHED | WRITE_PROTECTED | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13 | NOT_ZERO | 1 << 17;
const SECOND_BANK: u32 = 1 << 3;
const BUSY_POLLS: u32 = 3;
const PAGES: u32 = (SLOT_WORDS / PAGE_WORDS) as u32;

struct KeyRegister {
    keys: [u32; 2],
    lock: u32,
    needs: u32,
    halfway: Cell<bool>,
}

struct Chip {
    slot: RefCell<Vec<u32>>,
    state: RefCell<[u32; STATE_WORDS]>,
    control: Cell<u32>,
    status: Cell<u32>,
    clocks: Cell<u32>,
    config: Cell<u32>,
    data_keys: KeyRegister,
    program_keys: KeyRegister,
    busy: Cell<u32>,
    raise: Cell<u32>,
    worn: Cell<u32>,
    jammed: Cell<bool>,
    erases: Cell<usize>,
    halves: Cell<usize>,
    state_writes: Cell<usize>,
}

fn add(count: &Cell<usize>) {
    count.set(count.get() + 1);
}

impl Chip {
    fn new() -> Self {
        let register = |keys, lock, needs| KeyRegister { keys, lock, needs, halfway: Cell::new(false) };
        Self {
            slot: RefCell::new((1..=SLOT_WORDS as u32).collect()),
            state: RefCell::new([0; STATE_WORDS]),
            control: Cell::new(LOCKED),
            status: Cell::default(),
            clocks: Cell::default(),
            config: Cell::default(),
            data_keys: register([0x89AB_CDEF, 0x0203_0405], DATA_LOCK, 0),
            program_keys: register([0x8C9D_AEBF, 0x1314_1516], PROGRAM_LOCK, DATA_LOCK),
            busy: Cell::default(),
            raise: Cell::default(),
            worn: Cell::default(),
            jammed: Cell::default(),
            erases: Cell::default(),
            halves: Cell::default(),
            state_writes: Cell::default(),
        }
    }

    fn start_operation(&self) {
        assert_eq!(self.busy.replace(BUSY_POLLS), 0);
        self.status.set(self.status.get() | BUSY);
    }

    fn poll_status(&self) -> u32 {
        if self.busy.get() > 0 {
            self.busy.set(self.busy.get() - 1);
            if self.busy.get() == 0 {
                let raised = self.raise.take();
                self.status.set(self.status.get() & !BUSY | if raised == 0 { FINISHED } else { raised });
            }
        }
        self.status.get()
    }

    fn take_key(&self, register: &KeyRegister, value: u32) {
        assert!(self.control.get() & register.lock != 0);
        let halfway = register.halfway.get();
        assert_eq!(value, register.keys[usize::from(halfway)]);
        register.halfway.set(!halfway);
        if halfway && !self.jammed.get() && self.control.get() & register.needs == 0 {
            self.control.set(self.control.get() & !register.lock);
        }
    }

    fn take_control(&self, value: u32) {
        if value == self.control.get() {
            return;
        }
        let halfway = self.data_keys.halfway.get() || self.program_keys.halfway.get();
        assert!(self.control.get() & DATA_LOCK == 0 && self.busy.get() == 0 && !halfway);
        let locks = value | self.control.get() & LOCKED;
        self.control.set(if locks & DATA_LOCK != 0 { LOCKED } else { locks });
    }

    fn erase(&self, at: usize, value: u32) {
        assert_eq!((self.control.get(), at % PAGE_WORDS, value), (ERASING, 0, 0));
        if self.raise.get() == 0 {
            self.slot.borrow_mut()[at..at + PAGE_WORDS].fill(0);
        }
        add(&self.erases);
        self.start_operation();
    }

    fn write_state(&self, at: usize, value: u32) {
        assert_eq!(self.control.get(), STATE_WORD);
        self.state.borrow_mut()[at] = value ^ (self.worn.get() >> at & 1);
        add(&self.state_writes);
        self.start_operation();
    }

    fn word(&self, address: u32) -> u32 {
        assert_eq!(self.busy.get(), 0);
        let at = |base: u32| (address - base) as usize / 4;
        match address {
            STATE_LOW..0x0808_0C00 => 0,
            STATE_HIGH..0x0808_1800 => self.state.borrow()[at(STATE_HIGH)],
            _ => self.slot.borrow()[at(OTHER_ADDRESS)],
        }
    }

    fn finish(&self) -> Io {
        for _ in 0..2 * BUSY_POLLS {
            let io = ProgramFlash::poll(&mut Flash(self));
            if io != Io::Busy {
                assert_eq!((self.control.get(), self.status.get() & FLAGS), (LOCKED, 0));
                return io;
            }
        }
        panic!("the operation never ends")
    }

    fn begin_state(&self, word: usize) -> bool {
        boot::StateMemory::begin(&mut Flash(self), word, 1)
    }

    fn counts(&self) -> [usize; 3] {
        [self.erases.get(), self.halves.get(), self.state_writes.get()]
    }
}

impl Registers for &Chip {
    fn read(self, address: u32) -> u32 {
        match address {
            SR => self.poll_status(),
            PECR => self.control.get(),
            APB2ENR => self.clocks.get(),
            CFGR1 if self.clocks.get() & 1 != 0 => self.config.get(),
            CFGR1 => panic!("the clock of the register is off"),
            _ => self.word(address),
        }
    }

    fn write(self, address: u32, value: u32) {
        match address {
            SR => self.status.set(self.status.get() & !(value & FLAGS)),
            PECR => self.take_control(value),
            PEKEYR => self.take_key(&self.data_keys, value),
            PRGKEYR => self.take_key(&self.program_keys, value),
            APB2ENR => self.clocks.set(value),
            STATE_HIGH..0x0808_1800 => self.write_state((address - STATE_HIGH) as usize / 4, value),
            _ => self.erase((address - OTHER_ADDRESS) as usize / 4, value),
        }
    }

    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        work()
    }
}

impl HalfPages for &Chip {
    fn load_half(self, address: u32, words: &[u32; HALF_WORDS]) {
        let at = (address - OTHER_ADDRESS) as usize / 4;
        assert_eq!((self.control.get(), at % HALF_WORDS, self.status.get() & FLAGS), (HALF_PAGE, 0, 0));
        let cells = &mut self.slot.borrow_mut()[at..at + HALF_WORDS];
        if cells.iter().any(|&cell| cell != 0) {
            self.raise.set(NOT_ZERO);
        } else {
            cells.copy_from_slice(words);
        }
        add(&self.halves);
        self.start_operation();
    }
}

#[test]
fn a_page_is_erased_and_programmed() {
    let chip = Chip::new();
    let mut flash = Flash(&chip);
    let mut words: [u32; PAGE_WORDS] = core::array::from_fn(|at| 0xA500_0000 + at as u32);
    let halves: [[u32; HALF_WORDS]; 2] = core::array::from_fn(|half| core::array::from_fn(|at| words[half * HALF_WORDS + at]));
    let page = PAGES - 1;
    let first = page as usize * PAGE_WORDS;
    assert!(flash.begin_erase(page) && ProgramFlash::poll(&mut flash) == Io::Busy);
    assert_eq!(chip.finish(), Io::Done);
    assert!(chip.slot.borrow()[first..].iter().all(|&word| word == 0));
    assert_eq!(chip.slot.borrow()[first - 1], first as u32);
    assert!(!flash.page_matches(page, &words));
    assert!(flash.begin_half(page, Half::First, &halves[0]) && chip.finish() == Io::Done);
    assert!(!flash.page_matches(page, &words));
    assert!(flash.begin_half(page, Half::Second, &halves[1]) && chip.finish() == Io::Done);
    assert!(flash.page_matches(page, &words));
    assert_eq!(chip.counts(), [1, 2, 0]);
    words[PAGE_WORDS - 1] ^= 1;
    assert!(!flash.page_matches(page, &words));
}

#[test]
fn errors_are_reported_and_leave_the_flash_locked() {
    let chip = Chip::new();
    let mut flash = Flash(&chip);
    assert!(flash.begin_half(3, Half::First, &[1; HALF_WORDS]) && chip.finish() == Io::Failed);
    assert_eq!(chip.slot.borrow()[3 * PAGE_WORDS], 3 * PAGE_WORDS as u32 + 1);
    chip.raise.set(WRITE_PROTECTED);
    assert!(flash.begin_erase(3) && chip.finish() == Io::Failed);
    chip.raise.set(WRITE_PROTECTED | FINISHED);
    assert!(flash.begin_erase(3) && chip.finish() == Io::Failed);
    assert!(flash.begin_erase(3) && chip.finish() == Io::Done);
    chip.jammed.set(true);
    assert!(!flash.begin_erase(4) && !chip.begin_state(0));
    assert_eq!(chip.counts(), [3, 1, 0]);
}

#[test]
fn nothing_starts_out_of_range_or_over_another_operation() {
    let chip = Chip::new();
    let mut flash = Flash(&chip);
    let words = [1; HALF_WORDS];
    assert!(!flash.begin_erase(PAGES) && !flash.begin_half(PAGES, Half::First, &words));
    assert!(!chip.begin_state(STATE_WORDS) && !flash.page_matches(PAGES, &[1; PAGE_WORDS]));
    assert_eq!(chip.control.get(), LOCKED);
    assert!(flash.begin_erase(0));
    assert!(!flash.begin_erase(1) && !flash.begin_half(1, Half::First, &words) && !chip.begin_state(0));
    assert_eq!((chip.finish(), chip.counts()), (Io::Done, [1, 0, 0]));
    chip.start_operation();
    assert!(!flash.begin_erase(1) && !chip.begin_state(0) && chip.control.get() == LOCKED);
    assert_eq!(chip.finish(), Io::Done);
    chip.control.set(STATE_WORD);
    assert!(!flash.begin_erase(1) && !chip.begin_state(0));
}

#[test]
fn the_boot_state_is_stored_beside_the_newest() {
    let chip = Chip::new();
    let mut flash = Flash(&chip);
    let mut now = boot::stored(&flash);
    assert_eq!(now, BootState::FRESH);
    for round in 0..2 * RECORDS {
        now = if round % 2 == 1 { now.confirmed(Slot::Second) } else { now.trial(Slot::Second) };
        assert!(boot::store(&mut flash, now) && boot::stored(&flash) == now, "round {round}");
    }
    assert_eq!(chip.counts(), [0, 0, 2 * RECORDS * RECORD_WORDS]);
}

#[test]
fn a_worn_record_is_stepped_over() {
    let chip = Chip::new();
    let mut flash = Flash(&chip);
    let first = boot::stored(&flash).trial(Slot::Second);
    chip.worn.set(1 << 1 | 1 << 5);
    assert!(boot::store(&mut flash, first));
    assert_eq!(chip.counts(), [0, 0, 3 * RECORD_WORDS]);
    chip.worn.set(u32::MAX);
    assert!(!boot::store(&mut flash, first.confirmed(Slot::Second)));
    assert_eq!(boot::stored(&flash), first);
}

#[test]
fn the_running_slot_is_read_with_its_clock_on() {
    let chip = Chip::new();
    assert_eq!(Flash(&chip).running_slot(), Slot::First);
    chip.config.set(SECOND_BANK);
    assert_eq!(Flash(&chip).running_slot(), Slot::Second);
}
