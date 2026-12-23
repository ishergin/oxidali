use dali2rust_button_core::crc::crc32;

use crate::io::Io;
use crate::time::newer;

pub const RECORD_WORDS: usize = 3;
pub const STATE_WORDS: usize = 32;
pub const RECORDS: usize = STATE_WORDS / RECORD_WORDS;
pub const ATTEMPTS: u8 = 3;

const TRIAL: u32 = 1;
const STORE_PLACES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Slot {
    First = 1,
    Second = 2,
}

impl Slot {
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootState {
    pub sequence: u32,
    pub slot: Slot,
    pub attempts_left: Option<u8>,
}

pub type BootRecord = [u32; RECORD_WORDS];
pub type BootRecords = [BootRecord; RECORDS];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootPlan {
    pub state: BootState,
    pub store: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateBank {
    Low,
    High,
}

pub trait StateMemory {
    fn records(&self, bank: StateBank) -> BootRecords;
    fn begin(&mut self, word: usize, value: u32) -> bool;
    fn poll(&mut self) -> Io;
}

impl BootState {
    pub const FRESH: Self = Self { sequence: 0, slot: Slot::First, attempts_left: None };

    #[must_use]
    pub fn record(&self) -> BootRecord {
        let trial = self.attempts_left.map_or(0, |left| TRIAL | u32::from(left) << 8);
        let choice = self.slot as u32 | trial << 8;
        [self.sequence, choice, crc32(&[self.sequence, choice])]
    }

    #[must_use]
    pub fn read(record: &BootRecord) -> Option<Self> {
        let [sequence, choice, check] = *record;
        let [slot, trial, attempts, _] = choice.to_le_bytes();
        let slot = match slot {
            1 => Slot::First,
            2 => Slot::Second,
            _ => return None,
        };
        let state = Self { sequence, slot, attempts_left: (trial != 0).then_some(attempts) };
        let possible = attempts <= ATTEMPTS && check == crc32(&[sequence, choice]);
        (possible && state.record() == *record).then_some(state)
    }

    const fn next(self, slot: Slot, attempts_left: Option<u8>) -> Self {
        Self { sequence: self.sequence.wrapping_add(1), slot, attempts_left }
    }

    #[must_use]
    pub const fn trial(self, slot: Slot) -> Self {
        self.next(slot, Some(ATTEMPTS))
    }

    #[must_use]
    pub const fn confirmed(self, running: Slot) -> Self {
        self.next(running, None)
    }
}

fn newest_in(bank: &BootRecords) -> Option<(usize, BootState)> {
    bank.iter()
        .enumerate()
        .filter_map(|(place, record)| Some((place, BootState::read(record)?)))
        .reduce(|newest, next| if newer(next.1.sequence, newest.1.sequence) { next } else { newest })
}

#[must_use]
pub fn newest(low: &BootRecords, high: &BootRecords) -> BootState {
    match (newest_in(low), newest_in(high)) {
        (Some((_, low)), Some((_, high))) if !newer(low.sequence, high.sequence) => high,
        (Some((_, state)), _) | (None, Some((_, state))) => state,
        (None, None) => BootState::FRESH,
    }
}

#[must_use]
pub fn place_for(written: &BootRecords, retry: usize) -> usize {
    let next = newest_in(written).map_or(0, |(place, _)| place + 1) + retry;
    if next < RECORDS { next } else { next - RECORDS }
}

pub fn decide(now: BootState, mut valid: impl FnMut(Slot) -> bool) -> Option<BootPlan> {
    let stored = |state| Some(BootPlan { state, store: true });
    let exhausted = now.attempts_left == Some(0);
    if !exhausted && valid(now.slot) {
        return match now.attempts_left {
            Some(left) => stored(now.next(now.slot, Some(left - 1))),
            None => Some(BootPlan { state: now, store: false }),
        };
    }
    if valid(now.slot.other()) {
        return stored(now.confirmed(now.slot.other()));
    }
    if exhausted && valid(now.slot) {
        return stored(now.confirmed(now.slot));
    }
    None
}

pub fn decide_unstored(plan: BootPlan, mut valid: impl FnMut(Slot) -> bool) -> BootPlan {
    let other = plan.state.slot.other();
    let returns = plan.state.attempts_left.is_some() && valid(other);
    BootPlan { state: if returns { plan.state.confirmed(other) } else { plan.state }, store: false }
}

pub fn stored(memory: &impl StateMemory) -> BootState {
    newest(&memory.records(StateBank::Low), &memory.records(StateBank::High))
}

fn write_word(memory: &mut impl StateMemory, word: usize, value: u32) -> bool {
    if !memory.begin(word, value) {
        return false;
    }
    loop {
        match memory.poll() {
            Io::Busy => {}
            Io::Done => return true,
            Io::Failed => return false,
        }
    }
}

pub fn store(memory: &mut impl StateMemory, next: BootState) -> bool {
    let record = next.record();
    (0..STORE_PLACES).any(|retry| {
        let first = place_for(&memory.records(StateBank::High), retry) * RECORD_WORDS;
        let written = record.iter().zip(first..).all(|(&value, word)| write_word(memory, word, value));
        written && stored(memory) == next
    })
}

pub fn choose(memory: &mut impl StateMemory, mut valid: impl FnMut(Slot) -> bool) -> Option<BootState> {
    let plan = decide(stored(memory), &mut valid)?;
    if !plan.store || store(memory, plan.state) {
        return Some(plan.state);
    }
    Some(decide_unstored(plan, valid).state)
}

#[must_use]
pub fn is_on_trial(memory: &impl StateMemory) -> bool {
    stored(memory).attempts_left.is_some()
}

pub fn confirm(memory: &mut impl StateMemory, running: Slot) -> bool {
    let next = stored(memory).confirmed(running);
    store(memory, next)
}

pub fn try_other(memory: &mut impl StateMemory, running: Slot) -> bool {
    let next = stored(memory).trial(running.other());
    store(memory, next)
}
