use dali2rust_button_core::crc::crc32;
use dali2rust_button_core::settings::SETTINGS_WORDS;
use dali2rust_button_core::variables::VARIABLE_WORDS;

use crate::boot::STATE_WORDS;
use crate::io::Io;
use crate::store::STORE_TX_OV_START_MV;
use crate::time::{newer, reached, Micros};

pub const BANK_WORDS: usize = 768;
pub const SETTINGS_RECORD_WORDS: usize = SETTINGS_WORDS + 1;
pub const VARIABLE_SLOTS: usize = 32;
pub const VARIABLE_STRIDE: usize = 16;
pub const SETTING_SLOTS: usize = 3;
pub const SETTING_STRIDE: usize = 64;
pub const JOURNAL_WORDS: usize = VARIABLE_SLOTS * VARIABLE_STRIDE + SETTING_SLOTS * SETTING_STRIDE;
pub const COALESCE_US: Micros = 30_000;
pub const POLL_US: Micros = 500;
pub const START_MV: u16 = 5_700;
pub const SAMPLE_MAX_US: Micros = 2_000;
pub const ADC_RESTART_US: Micros = 5_500;
pub const RETRY_US: Micros = 100_000;

const KINDS: usize = 2;
const ATTEMPTS: u8 = 3;
const ENVELOPE_WORDS: usize = 2;
const RECORD_MAX: usize = SETTINGS_RECORD_WORDS + ENVELOPE_WORDS;
const FORMAT_MARK: u32 = u32::from_be_bytes(*b"DB4\x02");
const INVALID_MARK: u32 = 0;

const _: () = assert!(VARIABLE_WORDS + ENVELOPE_WORDS <= VARIABLE_STRIDE);
const _: () = assert!(RECORD_MAX <= SETTING_STRIDE);
const _: () = assert!(JOURNAL_WORDS + STATE_WORDS <= BANK_WORDS);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Variables,
    Settings,
}

impl Kind {
    const ALL: [Self; KINDS] = [Self::Variables, Self::Settings];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saving {
    Pending,
    Stored,
    NotStored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    Code,
    Write,
}

pub trait Eeprom {
    fn is_ready(&self) -> bool;
    fn read(&self, bank: Bank, index: usize) -> u32;
    fn begin(&mut self, index: usize, value: u32) -> bool;
    fn poll(&mut self) -> Io;
}

struct Layout {
    base: usize,
    slots: u8,
    stride: usize,
    words: usize,
}

const fn layout(kind: Kind) -> Layout {
    match kind {
        Kind::Variables => {
            Layout { base: 0, slots: VARIABLE_SLOTS as u8, stride: VARIABLE_STRIDE, words: VARIABLE_WORDS }
        }
        Kind::Settings => Layout {
            base: VARIABLE_SLOTS * VARIABLE_STRIDE,
            slots: SETTING_SLOTS as u8,
            stride: SETTING_STRIDE,
            words: SETTINGS_RECORD_WORDS,
        },
    }
}

impl Layout {
    const fn next_slot(&self, slot: u8) -> u8 {
        if slot + 1 == self.slots { 0 } else { slot + 1 }
    }

    const fn word(&self, slot: u8, word: usize) -> usize {
        self.base + slot as usize * self.stride + word
    }

    const fn check_at(&self) -> usize {
        self.words + 1
    }
}

fn copy(to: &mut [u32], from: &[u32]) {
    for (to, from) in to.iter_mut().zip(from) {
        *to = *from;
    }
}

fn check_word(record: &[u32]) -> u32 {
    let check = crc32(core::iter::once(FORMAT_MARK).chain(record.iter().copied()));
    if check == INVALID_MARK { FORMAT_MARK } else { check }
}

#[derive(Debug, Clone, Copy)]
struct Journal {
    wanted: [u32; SETTINGS_RECORD_WORDS],
    saved: [u32; SETTINGS_RECORD_WORDS],
    generation: u32,
    due: Micros,
    latest: Option<u8>,
    target: u8,
    failures: u8,
    stored: bool,
    requested: bool,
    blocked: bool,
}

impl Journal {
    const EMPTY: Self = Self {
        wanted: [0; SETTINGS_RECORD_WORDS],
        saved: [0; SETTINGS_RECORD_WORDS],
        generation: 0,
        due: 0,
        latest: None,
        target: 0,
        failures: 0,
        stored: false,
        requested: false,
        blocked: false,
    };

    fn saving(&self) -> Saving {
        if self.stored && self.saved == self.wanted {
            Saving::Stored
        } else if self.requested && !self.blocked {
            Saving::Pending
        } else {
            Saving::NotStored
        }
    }

    fn is_pending(&self) -> bool {
        self.saving() == Saving::Pending
    }

    fn is_due(&self, now: Micros) -> bool {
        self.is_pending() && reached(now, self.due)
    }

    fn scan(&mut self, cells: &impl Eeprom, at: &Layout, bank: Bank, slot: u8) {
        if cells.read(bank, at.word(slot, at.check_at())) == INVALID_MARK {
            return;
        }
        let mut record = [0; RECORD_MAX];
        for (word, value) in record.iter_mut().take(at.words + ENVELOPE_WORDS).enumerate() {
            *value = cells.read(bank, at.word(slot, word));
        }
        let Some(([generation, words @ ..], [check, ..])) = record.split_at_checked(at.check_at()) else {
            return;
        };
        let intact = record.get(..at.check_at()).is_some_and(|sealed| check_word(sealed) == *check);
        if !intact || self.stored && !newer(*generation, self.generation) {
            return;
        }
        copy(&mut self.saved, words);
        self.generation = *generation;
        self.latest = (bank == Bank::Write).then_some(slot);
        self.target = self.latest.unwrap_or(self.target);
        self.stored = true;
    }

    fn load(&mut self, cells: &impl Eeprom, at: &Layout) {
        self.target = at.slots - 1;
        for bank in [Bank::Write, Bank::Code] {
            for slot in 0..at.slots {
                self.scan(cells, at, bank, slot);
            }
        }
        self.wanted = self.saved;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Journals {
    pub writes: u32,
    pub commits: u32,
    pub errors: u32,
    variables: Journal,
    settings: Journal,
    staged: [u32; RECORD_MAX],
    step: usize,
    kind: Kind,
    available: bool,
    active: bool,
    awaiting: bool,
    supersede: bool,
}

impl Journals {
    pub const EMPTY: Self = Self {
        writes: 0,
        commits: 0,
        errors: 0,
        variables: Journal::EMPTY,
        settings: Journal::EMPTY,
        staged: [0; RECORD_MAX],
        step: 0,
        kind: Kind::Variables,
        available: false,
        active: false,
        awaiting: false,
        supersede: false,
    };

    pub fn boot(&mut self, cells: &impl Eeprom) {
        self.available = cells.is_ready();
        if self.available {
            self.variables.load(cells, &layout(Kind::Variables));
            self.settings.load(cells, &layout(Kind::Settings));
        }
    }

    const fn journal(&self, kind: Kind) -> &Journal {
        match kind {
            Kind::Variables => &self.variables,
            Kind::Settings => &self.settings,
        }
    }

    const fn journal_mut(&mut self, kind: Kind) -> &mut Journal {
        match kind {
            Kind::Variables => &mut self.variables,
            Kind::Settings => &mut self.settings,
        }
    }

    #[must_use]
    pub fn stored(&self, kind: Kind) -> Option<&[u32]> {
        let journal = self.journal(kind);
        journal.saved.get(..layout(kind).words).filter(|_| journal.stored)
    }

    pub fn request(&mut self, kind: Kind, words: &[u32], now: Micros, force: bool) {
        let journal = self.journal(kind);
        if !self.available || !force && journal.requested && !journal.blocked && journal.wanted.starts_with(words) {
            return;
        }
        if force && self.active {
            let staged = self.staged.get(1..).is_some_and(|staged| staged.starts_with(words));
            self.supersede = self.kind != kind || !staged;
        }
        let journal = self.journal_mut(kind);
        copy(&mut journal.wanted, words);
        journal.due = if force { now } else { now.wrapping_add(COALESCE_US) };
        journal.requested = true;
        journal.blocked = false;
        journal.failures = 0;
    }

    #[must_use]
    pub fn saving(&self, kind: Kind) -> Saving {
        self.journal(kind).saving()
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.available && (self.active || self.variables.is_pending() || self.settings.is_pending())
    }

    #[must_use]
    pub fn is_due(&self, now: Micros) -> bool {
        self.available && (self.active || self.variables.is_due(now) || self.settings.is_due(now))
    }

    #[must_use]
    pub const fn is_awaiting(&self) -> bool {
        self.awaiting
    }

    #[must_use]
    pub const fn storing(&self) -> Option<Kind> {
        if self.active { Some(self.kind) } else { None }
    }

    fn start_record(&mut self, kind: Kind) {
        let at = layout(kind);
        let mut staged = [0; RECORD_MAX];
        let journal = self.journal_mut(kind);
        journal.target = at.next_slot(journal.target);
        if Some(journal.target) == journal.latest {
            journal.target = at.next_slot(journal.target);
        }
        copy(&mut staged, &[journal.generation.wrapping_add(1)]);
        if let Some(words) = staged.get_mut(1..at.check_at()) {
            copy(words, &journal.wanted);
        }
        if let Some((sealed, [check, ..])) = staged.split_at_mut_checked(at.check_at()) {
            *check = check_word(sealed);
        }
        self.staged = staged;
        self.kind = kind;
        self.step = 0;
        self.active = true;
        self.supersede = false;
    }

    fn write(&self) -> (usize, u32) {
        let at = layout(self.kind);
        let (word, value) = match self.step.checked_sub(1) {
            Some(word) => (word, self.staged.get(word).copied().unwrap_or(INVALID_MARK)),
            None => (at.check_at(), INVALID_MARK),
        };
        (at.word(self.journal(self.kind).target, word), value)
    }

    fn write_failed(&mut self, now: Micros) {
        self.active = false;
        self.awaiting = false;
        self.errors = self.errors.wrapping_add(1);
        let journal = self.journal_mut(self.kind);
        journal.failures += 1;
        journal.blocked = journal.failures >= ATTEMPTS;
        journal.due = now.wrapping_add(RETRY_US);
    }

    fn advance(&mut self) {
        let words = layout(self.kind).words;
        self.step += 1;
        if self.step <= words + ENVELOPE_WORDS {
            return;
        }
        let staged = self.staged;
        let journal = self.journal_mut(self.kind);
        if let ([generation, record @ ..], Some(saved)) = (&staged, journal.saved.get_mut(..words)) {
            journal.generation = *generation;
            copy(saved, record);
        }
        journal.latest = Some(journal.target);
        journal.stored = true;
        journal.failures = 0;
        self.active = false;
        self.commits = self.commits.wrapping_add(1);
    }

    fn completed(&mut self, cells: &mut impl Eeprom, now: Micros) -> bool {
        if !self.awaiting {
            return true;
        }
        let result = cells.poll();
        if result == Io::Busy {
            return false;
        }
        self.awaiting = false;
        let (index, value) = self.write();
        if result == Io::Failed || cells.read(Bank::Write, index) != value {
            self.write_failed(now);
            return false;
        }
        self.advance();
        true
    }

    fn record_ready(&mut self, now: Micros) -> bool {
        self.active &= !self.supersede;
        self.supersede = false;
        for kind in Kind::ALL {
            if !self.active && self.journal(kind).is_due(now) {
                self.start_record(kind);
            }
        }
        self.active
    }

    pub fn service(&mut self, cells: &mut impl Eeprom, now: Micros, permitted: bool) {
        if !self.available || !self.completed(cells, now) || !permitted || !self.record_ready(now) {
            return;
        }
        let (index, value) = self.write();
        if cells.read(Bank::Write, index) == value {
            self.advance();
        } else if cells.begin(index, value) {
            self.writes = self.writes.wrapping_add(1);
            self.awaiting = true;
        } else {
            self.write_failed(now);
        }
    }
}

#[must_use]
pub const fn power_ready(clock_ok: bool, mv: u16, age: Micros) -> bool {
    clock_ok && mv >= START_MV && mv < STORE_TX_OV_START_MV && age < SAMPLE_MAX_US
}
