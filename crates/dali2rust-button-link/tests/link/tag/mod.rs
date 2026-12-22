mod chip;
mod mailbox;
mod protect;
mod settings;
mod supply;
mod text;

use dali2rust_button_link::tag::{Opcode, Outcome, Tag, TagBus};
use dali2rust_button_link::time::{reached, sooner, Micros, SECOND};
use dali2rust_button_record::bank::crc16;
use dali2rust_button_record::settings::SETTINGS_BYTES;

use chip::{Chip, BLOCK, REQUEST, ROW, SETTINGS, STATUS};

const LOOP_US: Micros = 50;
const KEY_POLL_US: Micros = 4_000;
const HEADER: usize = 8;
const SETTINGS_RECORD: usize = HEADER + SETTINGS_BYTES + 2;
const SETTINGS_BLOCKS: usize = SETTINGS_RECORD.div_ceil(BLOCK);
const SETTINGS_ROOM: usize = SETTINGS_BLOCKS * BLOCK;
const REQUEST_ROOM: usize = 12;
const ACCEPTED: u8 = 1;
const REFUSED: u8 = 2;
const UNPROTECTED: u8 = 3;
const GUARDED: u8 = 0x80;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Letter {
    opcode: Opcode,
    number: u32,
    bytes: Vec<u8>,
}

struct Bench {
    tag: Tag<Chip, true>,
    permitted: bool,
    refuse_settings: bool,
    deaf: bool,
    meddling: bool,
    answer: Outcome,
    settings: Vec<[u8; SETTINGS_BYTES]>,
    letters: Vec<Letter>,
}

fn header(kind: u8, length: usize, generation: u16) -> [u8; HEADER] {
    let [high, low] = generation.to_be_bytes();
    [b'D', b'B', b'4', kind, 1, length as u8, high, low]
}

fn seal(record: &mut [u8], length: usize) {
    let crc = crc16(&record[..HEADER + length]);
    record[HEADER + length..HEADER + length + 2].copy_from_slice(&crc.to_be_bytes());
}

fn settings_record(generation: u16, seed: u8) -> [u8; SETTINGS_ROOM] {
    let mut record = [0; SETTINGS_ROOM];
    record[..HEADER].copy_from_slice(&header(b'S', SETTINGS_BYTES, generation));
    for (index, byte) in record[HEADER..HEADER + SETTINGS_BYTES].iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(3).wrapping_add(seed);
    }
    seal(&mut record, SETTINGS_BYTES);
    record
}

fn body(record: &[u8]) -> &[u8] {
    &record[HEADER..HEADER + SETTINGS_BYTES]
}

impl Bench {
    fn open() -> Self {
        Self {
            tag: Tag::new(Chip::new(0)),
            permitted: true,
            refuse_settings: false,
            deaf: false,
            meddling: false,
            answer: Outcome::Accepted,
            settings: Vec::new(),
            letters: Vec::new(),
        }
    }

    fn protected() -> Self {
        let mut bench = Self::open();
        for (register, value) in [(0, 0xA1), (5, 0x0F), (6, 5), (0x0D, 1), (0x0F, 1)] {
            bench.chip().registers[register] = value;
        }
        bench.chip().rf_session = true;
        bench
    }

    fn guarded() -> Self {
        let mut bench = Self::protected();
        bench.rest_quietly(3 * SECOND);
        assert!(bench.tag.is_protected() && bench.chip().counts.status_writes == 0);
        bench
    }

    fn chip(&mut self) -> &mut Chip {
        &mut self.tag.bus
    }

    fn reboot(&mut self) {
        if self.chip().powered {
            self.chip().power(false);
        }
        self.chip().event = false;
        self.settings.clear();
        self.letters.clear();
        self.tag = Tag::new(self.tag.bus.clone());
    }

    fn settle_settings(&mut self) {
        let Some(settings) = self.tag.take_settings().copied() else {
            return;
        };
        assert!(self.tag.take_settings().is_none());
        self.settings.push(settings);
        self.tag.settings_outcome(!self.refuse_settings);
        self.tag.settings_outcome(self.refuse_settings);
        assert!(self.tag.take_settings().is_none());
    }

    fn answer_message(&mut self) {
        let Some(message) = self.tag.take_message() else {
            return;
        };
        let letter = Letter { opcode: message.opcode, number: message.number, bytes: message.bytes.to_vec() };
        self.letters.push(letter);
        assert!(self.tag.take_message().is_none());
        self.tag.message_outcome(self.answer);
        self.tag.message_outcome(Outcome::Refused);
    }

    fn application(&mut self) {
        if self.meddling {
            self.tag.settings_outcome(true);
            self.tag.message_outcome(Outcome::Accepted);
        }
        if !self.deaf {
            self.settle_settings();
            self.answer_message();
        }
    }

    fn pass(&mut self) {
        let now = self.tag.bus.at;
        let mut next = now.wrapping_add(KEY_POLL_US);
        if self.permitted {
            next = sooner(now, next, self.tag.watch(now));
        } else if self.tag.is_pending() {
            self.tag.cancel_low_power(now);
        }
        if self.tag.is_pending() {
            next = sooner(now, next, self.tag.service(now));
        }
        self.application();
        self.tag.bus.at = if next == now { now.wrapping_add(LOOP_US) } else { next };
    }

    fn passes(&mut self, count: usize) {
        for _ in 0..count {
            self.pass();
        }
    }

    fn run(&mut self, duration: Micros) {
        let end = self.tag.bus.at.wrapping_add(duration);
        while !reached(self.tag.bus.at, end) {
            self.pass();
        }
    }

    fn rest_quietly(&mut self, duration: Micros) {
        self.run(duration);
        let transfers = self.chip().counts.transfers;
        self.run(10 * SECOND);
        assert!(!self.tag.is_pending() && !self.chip().powered && transfers == self.chip().counts.transfers);
    }

    fn lose_supply(&mut self, duration: Micros) {
        self.permitted = false;
        self.run(duration);
        assert!(!self.tag.is_pending() && !self.chip().powered);
        self.permitted = true;
    }

    fn write_settings(&mut self, generation: u16, seed: u8) {
        assert!(self.chip().phone_writes(SETTINGS, &settings_record(generation, seed)));
    }

    fn request_mailbox(&mut self, generation: u16) {
        let mut record = [0; REQUEST_ROOM];
        record[..HEADER].copy_from_slice(&header(b'U', 0, generation));
        seal(&mut record, 0);
        assert!(self.chip().phone_writes(REQUEST, &record));
    }

    fn assert_status(&self, settings: Option<(u16, u8)>, update: Option<(u16, u8)>) {
        let (generation, verdict) = settings.unwrap_or_default();
        let (update_generation, update_verdict) = update.unwrap_or_default();
        let memory = &self.tag.bus.memory;
        let mut expected = [0; ROW];
        expected[..HEADER].copy_from_slice(&header(b'R', 6, generation));
        if settings.is_some() {
            expected[8..10].copy_from_slice(&memory[SETTINGS + SETTINGS_RECORD - 2..SETTINGS + SETTINGS_RECORD]);
        }
        expected[10..12].copy_from_slice(&update_generation.to_be_bytes());
        expected[12] = verdict;
        expected[13] = update_verdict | if self.tag.is_protected() { GUARDED } else { 0 };
        seal(&mut expected, 6);
        assert_eq!(memory[STATUS..STATUS + ROW], expected);
    }
}
