use dali2rust_button_core::settings::KEYS;
use dali2rust_button_link::boot::{self, BootRecords, Slot, StateBank, StateMemory, RECORD_WORDS, STATE_WORDS};
use dali2rust_button_link::image::{self, SoftwareCrc, PAGE_WORDS, SLOT_WORDS};
use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::{Bank, Eeprom, BANK_WORDS};
use dali2rust_button_link::service::{Half, ProgramFlash, HALF_WORDS};

use crate::image::Image;
use crate::tag::Tag;

const BANKS: usize = 2;
const WRITE_BANK: usize = 1;
const EEPROM_WRITE_US: u64 = 7_880;
const FLASH_STEP_US: u64 = 3_940;

#[derive(Debug, Clone, Copy)]
enum Writing {
    Eeprom { index: usize, value: u32 },
    Erase { page: usize },
    Half { at: usize, words: [u32; HALF_WORDS] },
}

#[derive(Debug, Clone)]
pub struct Chip {
    pub now: u64,
    pub eeprom: [Vec<u32>; BANKS],
    pub slots: [Vec<u32>; BANKS],
    pub running: usize,
    pub lights: [u8; KEYS],
    pub restart: bool,
    pub tag: Option<Tag>,
    pub write_starts: Vec<u64>,
    pub lost_writes: usize,
    pub stores_the_choice: bool,
    pub stores_records: bool,
    writing: Option<(u64, Writing)>,
}

impl Chip {
    #[must_use]
    pub fn new(image: &Image) -> Self {
        let mut factory = vec![0; SLOT_WORDS];
        for (word, value) in factory.iter_mut().zip(image.words()) {
            *word = value;
        }
        Self {
            now: 0,
            eeprom: [vec![0; BANK_WORDS], vec![0; BANK_WORDS]],
            slots: [factory, vec![0; SLOT_WORDS]],
            running: 0,
            lights: [0; KEYS],
            restart: false,
            tag: None,
            write_starts: Vec::new(),
            lost_writes: 0,
            stores_the_choice: true,
            stores_records: true,
            writing: None,
        }
    }

    pub fn reset(&mut self) {
        self.writing = None;
        self.restart = false;
        self.lights = [0; KEYS];
        self.tag.iter_mut().for_each(|tag| tag.power(false));
    }

    pub fn run_loader(&mut self) {
        self.running = 0;
        let intact = [0, 1].map(|slot| image::is_intact(&self.slots[slot], &mut SoftwareCrc));
        let chosen = boot::choose(self, |slot| intact[usize::from(slot == Slot::Second)]);
        let chosen = chosen.expect("the loader always finds an image").slot;
        self.running = usize::from(chosen == Slot::Second);
    }

    #[must_use]
    pub const fn running_slot(&self) -> Slot {
        if self.running == 0 { Slot::First } else { Slot::Second }
    }

    #[must_use]
    pub fn other_slot(&self) -> &[u32] {
        &self.slots[self.physical(WRITE_BANK)]
    }

    fn physical(&self, bank: usize) -> usize {
        bank ^ self.running
    }

    fn start(&mut self, takes: u64, writing: Writing) -> bool {
        if self.writing.is_some() {
            return false;
        }
        self.writing = Some((self.now + takes, writing));
        self.write_starts.push(self.now);
        true
    }

    fn finished(&mut self) -> Io {
        match self.writing {
            None => Io::Failed,
            Some((ready, _)) if self.now < ready => Io::Busy,
            Some((_, writing)) => {
                self.writing = None;
                self.finish(writing);
                Io::Done
            }
        }
    }

    fn finish(&mut self, writing: Writing) {
        let target = self.physical(WRITE_BANK);
        match writing {
            Writing::Eeprom { index, value } => self.eeprom[target][index] = value,
            Writing::Erase { page } => self.slots[target][page * PAGE_WORDS..][..PAGE_WORDS].fill(0),
            Writing::Half { .. } if self.lost_writes > 0 => self.lost_writes -= 1,
            Writing::Half { at, words } => self.slots[target][at..][..HALF_WORDS].copy_from_slice(&words),
        }
    }
}

impl Eeprom for Chip {
    fn is_ready(&self) -> bool {
        true
    }

    fn read(&self, bank: Bank, index: usize) -> u32 {
        let bank = if bank == Bank::Write { WRITE_BANK } else { 0 };
        self.eeprom[self.physical(bank)][index]
    }

    fn begin(&mut self, index: usize, value: u32) -> bool {
        self.stores_records && self.start(EEPROM_WRITE_US, Writing::Eeprom { index, value })
    }

    fn poll(&mut self) -> Io {
        self.finished()
    }
}

impl ProgramFlash for Chip {
    fn begin_erase(&mut self, page: u32) -> bool {
        self.start(FLASH_STEP_US, Writing::Erase { page: page as usize })
    }

    fn begin_half(&mut self, page: u32, half: Half, words: &[u32; HALF_WORDS]) -> bool {
        let at = page as usize * PAGE_WORDS + if half == Half::Second { HALF_WORDS } else { 0 };
        self.start(FLASH_STEP_US, Writing::Half { at, words: *words })
    }

    fn poll(&mut self) -> Io {
        self.finished()
    }

    fn page_matches(&self, page: u32, words: &[u32; PAGE_WORDS]) -> bool {
        self.other_slot()[page as usize * PAGE_WORDS..][..PAGE_WORDS] == *words
    }
}

impl StateMemory for Chip {
    fn records(&self, bank: StateBank) -> BootRecords {
        let bank = if bank == StateBank::High { WRITE_BANK } else { 0 };
        let words = &self.eeprom[self.physical(bank)][BANK_WORDS - STATE_WORDS..];
        core::array::from_fn(|record| core::array::from_fn(|word| words[record * RECORD_WORDS + word]))
    }

    fn begin(&mut self, word: usize, value: u32) -> bool {
        self.stores_the_choice && self.start(0, Writing::Eeprom { index: BANK_WORDS - STATE_WORDS + word, value })
    }

    fn poll(&mut self) -> Io {
        self.finished()
    }
}
