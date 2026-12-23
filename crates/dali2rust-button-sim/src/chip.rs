use std::cell::RefCell;

use dali2rust_button_core::settings::KEYS;
use dali2rust_button_core::update::PAGE_BYTES;

use crate::firmware;
use crate::image::{Image, PUBLIC_KEY};
use crate::tag::{self, Tag, TagIo};

const BANKS: usize = 2;
const BANK_WORDS: usize = 768;
const WRITE_BANK: usize = 1;
const EEPROM_WRITE_US: u64 = 7_880;
const FLASH_STEP_US: u64 = 3_940;
const PAGE_WORDS: usize = PAGE_BYTES / 4;
const BOOT_WORDS: usize = 32;
const IMAGE_ADDRESS: u32 = 0x0800_1000;
const OTHER_ADDRESS: u32 = 0x0801_9000;
const STATE_LOW: u32 = 0x0808_0B80;
const STATE_HIGH: u32 = 0x0808_1780;
pub const SLOT_PAGES: usize = 736;

const IMAGE_AUTHENTIC: u32 = 1;
const IMAGE_REFUSED: u32 = 2;

const IO_BUSY: u32 = 0;
const IO_DONE: u32 = 1;
const IO_ERROR: u32 = 2;

#[derive(Debug, Clone, Copy)]
enum Writing {
    Eeprom { index: usize, value: u32 },
    Erase { page: usize },
    Half { page: usize, half: usize, words: [u32; PAGE_WORDS / 2] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartRequest {
    Same,
    New,
}

#[derive(Debug, Clone)]
pub struct Chip {
    pub now: u64,
    pub eeprom: [Vec<u32>; BANKS],
    pub slots: [Vec<u32>; BANKS],
    pub running: usize,
    pub lights: [u8; KEYS],
    pub restart: Option<RestartRequest>,
    pub tag: Option<Tag>,
    pub write_starts: Vec<u64>,
    pub lost_writes: usize,
    writing: Option<(u64, Writing)>,
}

impl Chip {
    #[must_use]
    pub fn new(image: &Image) -> Self {
        let mut factory = vec![0; SLOT_PAGES * PAGE_WORDS];
        for (word, value) in factory.iter_mut().zip(image.words()) {
            *word = value;
        }
        Self {
            now: 0,
            eeprom: [vec![0; BANK_WORDS], vec![0; BANK_WORDS]],
            slots: [factory, vec![0; SLOT_PAGES * PAGE_WORDS]],
            running: 0,
            lights: [0; KEYS],
            restart: None,
            tag: None,
            write_starts: Vec::new(),
            lost_writes: 0,
            writing: None,
        }
    }

    pub fn reset(&mut self) {
        self.writing = None;
        self.restart = None;
        self.lights = [0; KEYS];
        self.tag.iter_mut().for_each(|tag| tag.power(false));
    }

    fn memory(&self, address: u32) -> &[u32] {
        match address {
            IMAGE_ADDRESS => &self.slots[self.physical(0)],
            OTHER_ADDRESS => &self.slots[self.physical(WRITE_BANK)],
            STATE_LOW => &self.eeprom[self.physical(0)][BANK_WORDS - BOOT_WORDS..],
            STATE_HIGH => &self.eeprom[self.physical(WRITE_BANK)][BANK_WORDS - BOOT_WORDS..],
            _ => panic!("nothing is mapped at {address:#x}"),
        }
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

    fn poll(&mut self) -> u32 {
        match self.writing {
            None => IO_ERROR,
            Some((ready, _)) if self.now < ready => IO_BUSY,
            Some((_, writing)) => {
                self.writing = None;
                self.finish(writing);
                IO_DONE
            }
        }
    }

    fn finish(&mut self, writing: Writing) {
        let target = self.physical(WRITE_BANK);
        match writing {
            Writing::Eeprom { index, value } => self.eeprom[target][index] = value,
            Writing::Erase { page } => self.slots[target][page * PAGE_WORDS..][..PAGE_WORDS].fill(0),
            Writing::Half { .. } if self.lost_writes > 0 => self.lost_writes -= 1,
            Writing::Half { page, half, words } => {
                let start = page * PAGE_WORDS + half * words.len();
                self.slots[target][start..][..words.len()].copy_from_slice(&words);
            }
        }
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Box<Chip>>> = const { RefCell::new(None) };
}

pub fn with_chip<R>(chip: &mut Option<Box<Chip>>, call: impl FnOnce() -> R) -> R {
    ACTIVE.with_borrow_mut(|active| std::mem::swap(active, chip));
    let result = call();
    ACTIVE.with_borrow_mut(|active| std::mem::swap(active, chip));
    result
}

fn active<R>(act: impl FnOnce(&mut Chip) -> R) -> R {
    ACTIVE.with_borrow_mut(|chip| act(chip.as_mut().expect("the firmware runs on a chip")))
}

#[no_mangle]
extern "C" fn nv_port_init() -> bool {
    true
}

#[no_mangle]
extern "C" fn nv_port_read(bank: u32, index: u32) -> u32 {
    active(|chip| chip.eeprom[chip.physical(bank as usize)][index as usize])
}

#[no_mangle]
extern "C" fn nv_port_begin(index: u32, value: u32) -> bool {
    active(|chip| chip.start(EEPROM_WRITE_US, Writing::Eeprom { index: index as usize, value }))
}

#[no_mangle]
extern "C" fn nv_port_poll() -> u32 {
    active(Chip::poll)
}

#[no_mangle]
extern "C" fn flash_begin_erase(page: u32) -> bool {
    active(|chip| chip.start(FLASH_STEP_US, Writing::Erase { page: page as usize }))
}

#[no_mangle]
extern "C" fn flash_begin_half(page: u32, half: u32, words: &[u32; PAGE_WORDS / 2]) -> bool {
    let writing = Writing::Half { page: page as usize, half: half as usize, words: *words };
    active(|chip| chip.start(FLASH_STEP_US, writing))
}

#[no_mangle]
extern "C" fn flash_poll() -> u32 {
    active(Chip::poll)
}

#[no_mangle]
extern "C" fn flash_page_matches(page: u32, words: &[u32; PAGE_WORDS]) -> bool {
    active(|chip| {
        let slot = &chip.slots[chip.physical(WRITE_BANK)];
        slot[page as usize * PAGE_WORDS..][..PAGE_WORDS] == *words
    })
}

#[no_mangle]
extern "C" fn app_port_lights(duty: &[u8; KEYS]) {
    active(|chip| chip.lights = *duty);
}

#[no_mangle]
extern "C" fn app_port_check_image(pages: u32) -> u32 {
    if pages == 0 {
        return IMAGE_REFUSED;
    }
    let authentic =
        active(|chip| Image::authentic(&chip.slots[chip.physical(WRITE_BANK)], pages as usize, PUBLIC_KEY));
    if authentic { IMAGE_AUTHENTIC } else { IMAGE_REFUSED }
}

#[no_mangle]
extern "C" fn sim_memory(address: u32) -> *const u32 {
    active(|chip| chip.memory(address).as_ptr())
}

#[no_mangle]
extern "C" fn flash_begin_state(index: u32, value: u32) -> bool {
    active(|chip| chip.start(0, Writing::Eeprom { index: BANK_WORDS - BOOT_WORDS + index as usize, value }))
}

#[no_mangle]
extern "C" fn flash_running_slot() -> u32 {
    active(|chip| chip.running as u32 + 1)
}

fn with_tag<R>(absent: R, act: impl FnOnce(&mut Tag, u64) -> R) -> R {
    active(|chip| {
        let now = chip.now;
        chip.tag.as_mut().map_or(absent, |tag| act(tag, now))
    })
}

#[no_mangle]
extern "C" fn nfc_bus_init() {}

#[no_mangle]
extern "C" fn nfc_bus_power(on: bool) {
    with_tag((), |tag, _| tag.power(on));
}

#[no_mangle]
extern "C" fn nfc_bus_cancel() {
    with_tag((), |tag, _| tag.cancel());
}

#[no_mangle]
extern "C" fn nfc_bus_start(io: &TagIo) -> bool {
    with_tag(true, |tag, now| tag.start(now, *io))
}

#[no_mangle]
extern "C" fn nfc_bus_step() -> u32 {
    with_tag(tag::STEP_FAILED, Tag::step)
}

#[no_mangle]
extern "C" fn nfc_bus_event() -> bool {
    with_tag(false, |tag, _| tag.take_arrival())
}

pub fn run_loader(chip: &mut Option<Box<Chip>>) {
    chip.as_mut().expect("a chip to start").running = 0;
    let slot = with_chip(chip, firmware::choose_slot);
    assert!(slot > 0, "the loader always finds an image");
    chip.as_mut().expect("a chip to start").running = slot - 1;
}

#[no_mangle]
extern "C" fn app_port_restart(new_image: bool) {
    let request = if new_image { RestartRequest::New } else { RestartRequest::Same };
    active(|chip| chip.restart = Some(request));
}
