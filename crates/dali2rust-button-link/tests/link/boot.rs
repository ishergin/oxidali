use std::ops::Range;

use dali2rust_button_core::crc::crc32;
use dali2rust_button_link::boot::{
    decide, decide_unstored, newest, place_for, stored as kept, try_other, BootPlan, BootRecord, BootRecords, BootState,
    Slot, StateBank, StateMemory, ATTEMPTS, RECORDS, RECORD_WORDS,
};
use dali2rust_button_link::io::Io;
use Slot::{First, Second};

const EMPTY: BootRecords = [[0; RECORD_WORDS]; RECORDS];

const fn active(sequence: u32, slot: Slot) -> BootState {
    BootState { sequence, slot, attempts_left: None }
}

const fn trial(sequence: u32, slot: Slot, attempts: u8) -> BootState {
    BootState { sequence, slot, attempts_left: Some(attempts) }
}

fn valid(first: bool, second: bool) -> impl Fn(Slot) -> bool {
    move |slot| if slot == First { first } else { second }
}

const fn stored(state: BootState) -> Option<BootPlan> {
    Some(BootPlan { state, store: true })
}

const fn unchanged(state: BootState) -> Option<BootPlan> {
    Some(BootPlan { state, store: false })
}

#[test]
fn a_fresh_chip_starts_the_first_slot_after_one_check() {
    let mut checks = 0;
    let plan = decide(newest(&EMPTY, &EMPTY), |_| {
        checks += 1;
        true
    });
    assert_eq!((plan, checks), (unchanged(active(0, First)), 1));
}

#[test]
fn a_trial_counts_down_and_returns() {
    let mut now = active(7, First).trial(Second);
    assert_eq!(now, trial(8, Second, ATTEMPTS));
    for left in (0..ATTEMPTS).rev() {
        let next = trial(now.sequence + 1, Second, left);
        assert_eq!(decide(now, valid(true, true)), stored(next));
        now = next;
    }
    let returned = active(now.sequence + 1, First);
    assert_eq!(decide(now, valid(true, true)), stored(returned));
    assert_eq!(decide(returned, valid(true, true)), unchanged(returned));
}

#[test]
fn a_confirmed_trial_stays() {
    let now = trial(9, Second, 1).confirmed(Second);
    assert_eq!(now, active(10, Second));
    assert_eq!(decide(now, valid(true, true)), unchanged(now));
}

#[test]
fn an_invalid_slot_gives_way_to_the_other() {
    assert_eq!(decide(active(3, Second), valid(true, false)), stored(active(4, First)));
    assert_eq!(decide(trial(3, First, 2), valid(false, true)), stored(active(4, Second)));
}

#[test]
fn an_exhausted_trial_without_another_image_runs_on() {
    assert_eq!(decide(trial(5, Second, 0), valid(false, true)), stored(active(6, Second)));
}

#[test]
fn no_valid_image_starts_nothing() {
    for state in [active(1, First), active(1, Second), trial(1, First, 3), trial(1, Second, 0)] {
        assert_eq!(decide(state, valid(false, false)), None);
    }
}

#[test]
fn an_unrecorded_trial_falls_back_to_the_other_image() {
    let unstored = |now: BootState, first: bool, second: bool| {
        let plan = decide(now, valid(first, second)).expect("a valid image");
        let without = decide_unstored(plan, valid(first, second));
        assert!(!without.store);
        (without.state.slot, without.state.attempts_left.is_some())
    };
    assert_eq!(unstored(trial(5, Second, 2), true, true), (First, false));
    assert_eq!(unstored(trial(5, Second, 2), false, true), (Second, true));
    assert_eq!(unstored(active(5, Second), true, false), (First, false));
    assert_eq!(unstored(trial(5, Second, 0), true, true), (First, false));
}

#[test]
fn the_newest_record_of_both_banks_wins() {
    let (mut low, mut high) = (EMPTY, EMPTY);
    low[0] = active(4, Second).record();
    high[3] = trial(5, First, 3).record();
    assert_eq!(newest(&low, &high), trial(5, First, 3));
    low[1] = trial(6, First, 2).record();
    assert_eq!(newest(&low, &high), trial(6, First, 2));
}

#[test]
fn the_sequence_wraps() {
    let (mut low, mut high) = (EMPTY, EMPTY);
    low[2] = active(u32::MAX, First).record();
    let next = newest(&low, &high).trial(Second);
    assert_eq!(next.sequence, 0);
    high[0] = next.record();
    assert_eq!(newest(&low, &high), next);
}

#[test]
fn a_damaged_record_is_no_record() {
    let mut low = EMPTY;
    low[0] = active(5, First).record();
    for bit in 0..RECORD_WORDS * 32 {
        let mut high = EMPTY;
        high[0] = trial(6, Second, 3).record();
        high[0][bit / 32] ^= 1 << (bit % 32);
        assert_eq!(newest(&low, &high), active(5, First), "bit {bit}");
    }
}

#[test]
fn a_sealed_but_impossible_record_is_refused() {
    for choice in [0, 3, 1 | 2 << 8, 1 | 1 << 8 | 4 << 16, 1 | 1 << 16, 1 | 1 << 24] {
        let mut high = EMPTY;
        high[0] = [9, choice, crc32(&[9, choice])];
        assert_eq!(newest(&EMPTY, &high), BootState::FRESH, "{choice:x}");
    }
}

fn write_torn(banks: &mut [BootRecords; 2], bank: usize, place: usize, next: BootState) {
    let kept = newest(&banks[0], &banks[1]);
    let whole: BootRecord = next.record();
    for (word, value) in whole.into_iter().enumerate() {
        let old = banks[bank][place][word];
        for torn in [0, old] {
            banks[bank][place][word] = torn;
            assert_eq!(newest(&banks[0], &banks[1]), kept);
        }
        banks[bank][place][word] = value;
    }
    assert_eq!(newest(&banks[0], &banks[1]), next);
}

#[test]
fn a_torn_write_never_loses_the_newest_state() {
    let mut banks = [EMPTY; 2];
    let mut now = BootState::FRESH;
    for round in 0..5 * RECORDS {
        let bank = usize::from(round / 7 % 2 == 0);
        let slot = if round % 2 == 0 { First } else { Second };
        let next = if round % 3 == 0 { now.confirmed(now.slot) } else { now.trial(slot) };
        let place = place_for(&banks[bank], 0);
        write_torn(&mut banks, bank, place, next);
        now = next;
    }
}

#[test]
fn retries_visit_other_places() {
    let mut bank = EMPTY;
    bank[RECORDS - 1] = active(2, First).record();
    for retry in 0..RECORDS - 1 {
        assert_eq!(place_for(&bank, retry), retry);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    Refuses,
    Fails,
    Loses,
    Hangs,
}

const FAULTS: [Fault; 4] = [Fault::Refuses, Fault::Fails, Fault::Loses, Fault::Hangs];

struct Memory {
    high: BootRecords,
    fault: Fault,
    spoilt: Range<usize>,
    writes: usize,
    begun: (usize, u32),
}

impl Memory {
    fn new(fault: Fault, spoilt: Range<usize>) -> Self {
        Self { high: EMPTY, fault, spoilt, writes: 0, begun: (0, 0) }
    }

    fn fault(&self) -> Option<Fault> {
        self.spoilt.contains(&(self.writes - 1)).then_some(self.fault)
    }
}

impl StateMemory for Memory {
    fn records(&self, bank: StateBank) -> BootRecords {
        if bank == StateBank::High { self.high } else { EMPTY }
    }

    fn begin(&mut self, word: usize, value: u32) -> bool {
        self.writes += 1;
        self.begun = (word, value);
        self.fault() != Some(Fault::Refuses)
    }

    fn poll(&mut self) -> Io {
        match self.fault() {
            Some(Fault::Hangs) => Io::Busy,
            Some(Fault::Loses) => Io::Done,
            Some(_) => Io::Failed,
            None => {
                let (word, value) = self.begun;
                self.high[word / RECORD_WORDS][word % RECORD_WORDS] = value;
                Io::Done
            }
        }
    }
}

#[test]
fn a_choice_the_memory_never_takes_is_reported_and_changes_nothing() {
    for fault in FAULTS {
        let mut memory = Memory::new(fault, 0..usize::MAX);
        assert!(!try_other(&mut memory, First));
        assert_eq!(kept(&memory), BootState::FRESH);
    }
}

#[test]
fn a_choice_with_one_spoilt_word_goes_to_the_next_place() {
    for (fault, word) in FAULTS.into_iter().flat_map(|fault| (0..RECORD_WORDS).map(move |word| (fault, word))) {
        let mut memory = Memory::new(fault, word..word + 1);
        assert!(try_other(&mut memory, First));
        assert_eq!(kept(&memory), trial(1, Second, ATTEMPTS));
    }
}
