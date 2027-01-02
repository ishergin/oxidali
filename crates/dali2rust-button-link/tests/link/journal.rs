use dali2rust_button_core::variables::VARIABLE_WORDS;
use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::{
    power_ready, Bank, Eeprom, Journals, Kind, Saving, ADC_RESTART_US, BANK_WORDS, COALESCE_US, JOURNAL_WORDS, POLL_US,
    RETRY_US, SAMPLE_MAX_US, SETTINGS_RECORD_WORDS, SETTING_SLOTS, START_MV, VARIABLE_SLOTS, VARIABLE_STRIDE,
};
use dali2rust_button_link::store::STORE_TX_OV_START_MV;
use dali2rust_button_link::time::Micros;

const ENVELOPE_WORDS: usize = 2;
const STEPS: u32 = 200;
const STEP_US: Micros = 1_000;
const SAVE_LIMIT_US: Micros = 300_000;
const SAMPLE_US: Micros = 16_000;
const OPERATION_US: Micros = 7_880;
const TORN: u32 = 0x4321_6789;

type Banks = [[u32; BANK_WORDS]; 2];

struct Chip {
    banks: Banks,
    started: Option<(usize, u32)>,
    fail_next: bool,
    writes: usize,
}

impl Eeprom for Chip {
    fn is_ready(&self) -> bool {
        true
    }

    fn read(&self, bank: Bank, index: usize) -> u32 {
        assert!(self.started.is_none(), "a read while the memory is busy");
        self.banks[bank as usize][index]
    }

    fn begin(&mut self, index: usize, value: u32) -> bool {
        assert!(self.started.is_none() && index < JOURNAL_WORDS);
        self.started = Some((index, value));
        self.writes += 1;
        true
    }

    fn poll(&mut self) -> Io {
        if self.started.is_some() {
            Io::Busy
        } else if core::mem::take(&mut self.fail_next) {
            Io::Failed
        } else {
            Io::Done
        }
    }
}

impl Chip {
    const fn blank() -> Self {
        Self { banks: [[0; BANK_WORDS]; 2], started: None, fail_next: false, writes: 0 }
    }

    fn complete(&mut self) {
        if let Some((index, value)) = self.started.take() {
            self.banks[Bank::Write as usize][index] = value;
        }
    }

    fn cut_power(&mut self) {
        if let Some((index, value)) = self.started.take() {
            self.banks[Bank::Write as usize][index] = value ^ TORN;
        }
    }

    fn boot(&self) -> Journals {
        let mut journals = Journals::EMPTY;
        journals.boot(self);
        journals
    }

    fn drain(&mut self, journals: &mut Journals, now: Micros) {
        for step in 0..STEPS {
            if !journals.is_pending() {
                break;
            }
            self.complete();
            journals.service(self, now + step * STEP_US, true);
        }
        self.complete();
        assert!(!journals.is_pending());
    }

    fn spoil_a_write(&mut self, journals: &mut Journals, now: Micros) {
        while self.started.is_none() {
            journals.service(self, now, true);
        }
        self.cut_power();
    }

    fn commit(&mut self, journals: &mut Journals, kind: Kind, seed: u32, now: Micros) {
        request(journals, kind, seed, now, true);
        self.drain(journals, now);
    }

    fn assert_restores(&self, kind: Kind, seed: u32) {
        assert_holds(&self.boot(), kind, seed);
    }
}

const fn words_of(kind: Kind) -> usize {
    match kind {
        Kind::Variables => VARIABLE_WORDS,
        Kind::Settings => SETTINGS_RECORD_WORDS,
    }
}

fn content(kind: Kind, seed: u32) -> Vec<u32> {
    (0..words_of(kind) as u32).map(|word| seed.wrapping_mul(0x0100_0193).wrapping_add(word)).collect()
}

fn request(journals: &mut Journals, kind: Kind, seed: u32, now: Micros, force: bool) {
    journals.request(kind, &content(kind, seed), now, force);
}

fn assert_holds(journals: &Journals, kind: Kind, seed: u32) {
    assert_eq!(journals.stored(kind), Some(&content(kind, seed)[..]), "seed {seed}");
}

#[test]
fn a_blank_chip_has_nothing() {
    let journals = Chip::blank().boot();
    assert_eq!((journals.stored(Kind::Variables), journals.stored(Kind::Settings)), (None, None));
    assert!(!journals.is_pending());
}

fn saved_before_the_cut(chip: &mut Chip, kind: Kind, cut: usize) -> bool {
    let mut journals = chip.boot();
    chip.writes = 0;
    request(&mut journals, kind, 8, 0, true);
    for step in 0..STEPS {
        if !journals.is_pending() || chip.writes > cut {
            break;
        }
        chip.complete();
        journals.service(chip, step * STEP_US, true);
    }
    chip.cut_power();
    !journals.is_pending()
}

fn power_cuts(kind: Kind, slots: usize, recycled: bool) {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    for commit in 0..if recycled { slots as u32 - 1 } else { 0 } {
        chip.commit(&mut journals, kind, commit + 10, commit * 100_000);
    }
    chip.commit(&mut journals, kind, 7, 0);
    chip.assert_restores(kind, 7);
    let initial = chip.banks;
    let mut outcomes = [0; 2];
    for cut in 0..=words_of(kind) + ENVELOPE_WORDS + 1 {
        chip.banks = initial;
        let saved = saved_before_the_cut(&mut chip, kind, cut);
        outcomes[usize::from(saved)] += 1;
        chip.assert_restores(kind, if saved { 8 } else { 7 });
    }
    assert!(outcomes.iter().all(|&count| count > 0), "{outcomes:?}");
}

#[test]
fn a_power_cut_at_any_write_keeps_the_last_record() {
    for recycled in [false, true] {
        power_cuts(Kind::Variables, VARIABLE_SLOTS, recycled);
        power_cuts(Kind::Settings, SETTING_SLOTS, recycled);
    }
}

#[test]
fn an_unchanged_record_is_not_written_and_a_damaged_one_gives_way_to_the_previous() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Variables, 7, 0);
    let writes = chip.writes;
    chip.commit(&mut journals, Kind::Variables, 7, 100_000);
    assert_eq!(chip.writes, writes);
    chip.commit(&mut journals, Kind::Variables, 8, 200_000);
    chip.assert_restores(Kind::Variables, 8);
    chip.banks[Bank::Write as usize][VARIABLE_STRIDE + 2] ^= 1;
    chip.assert_restores(Kind::Variables, 7);
}

#[test]
fn swapped_banks_keep_the_newest() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Variables, 7, 0);
    chip.commit(&mut journals, Kind::Settings, 5, 0);
    for swap in 0..3 {
        chip.banks.swap(0, 1);
        journals = chip.boot();
        assert_holds(&journals, Kind::Settings, 5);
        assert_holds(&journals, Kind::Variables, 7 + swap);
        chip.commit(&mut journals, Kind::Variables, 8 + swap, 0);
        chip.assert_restores(Kind::Variables, 8 + swap);
    }
}

#[test]
fn a_write_waits_for_power_and_a_failed_one_is_repeated() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Variables, 7, 0);
    request(&mut journals, Kind::Variables, 8, 0, true);
    let writes = chip.writes;
    journals.service(&mut chip, 0, false);
    assert_eq!(chip.writes, writes);
    journals.service(&mut chip, 1, true);
    journals.service(&mut chip, 2, true);
    assert!(chip.started.is_some());
    chip.complete();
    chip.fail_next = true;
    journals.service(&mut chip, 3, false);
    assert_eq!((journals.errors, chip.writes, journals.is_awaiting()), (1, writes + 1, false));
    chip.assert_restores(Kind::Variables, 7);
    journals.service(&mut chip, RETRY_US, true);
    assert_eq!(chip.writes, writes + 1);
    chip.drain(&mut journals, RETRY_US + 10);
    assert_eq!(journals.commits, 2);
    chip.assert_restores(Kind::Variables, 8);
}

#[test]
fn a_word_that_reads_back_wrong_is_no_record() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    request(&mut journals, Kind::Variables, 7, 0, true);
    chip.spoil_a_write(&mut journals, 0);
    journals.service(&mut chip, 1, true);
    assert_eq!((journals.errors, journals.is_awaiting()), (1, false));
    chip.drain(&mut journals, RETRY_US + 1);
    chip.assert_restores(Kind::Variables, 7);
}

#[test]
fn failed_attempts_never_reach_the_newest_record() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Settings, 7, 0);
    request(&mut journals, Kind::Settings, 8, 0, true);
    for attempt in 0..SETTING_SLOTS as u32 {
        chip.spoil_a_write(&mut journals, attempt * RETRY_US);
        chip.assert_restores(Kind::Settings, 7);
        journals.service(&mut chip, attempt * RETRY_US, true);
    }
    assert_eq!(journals.errors, SETTING_SLOTS as u32);
}

#[test]
fn a_record_is_given_up_after_its_attempts_until_it_is_asked_for_again() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    request(&mut journals, Kind::Variables, 7, 0, true);
    for step in 0..STEPS {
        chip.complete();
        chip.fail_next = journals.is_awaiting();
        journals.service(&mut chip, step * RETRY_US, true);
    }
    assert_eq!((journals.errors, journals.is_pending()), (3, false));
    chip.fail_next = false;
    chip.commit(&mut journals, Kind::Variables, 7, STEPS * RETRY_US);
    chip.assert_restores(Kind::Variables, 7);
}

#[test]
fn the_same_record_asked_for_again_without_force_is_written_after_it_was_given_up() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    request(&mut journals, Kind::Settings, 7, 0, false);
    assert_eq!(journals.saving(Kind::Settings), Saving::Pending);
    for step in 1..STEPS {
        chip.complete();
        chip.fail_next = journals.is_awaiting();
        journals.service(&mut chip, step * RETRY_US, true);
    }
    chip.fail_next = false;
    assert_eq!(journals.saving(Kind::Settings), Saving::NotStored);
    request(&mut journals, Kind::Settings, 7, STEPS * RETRY_US, false);
    chip.drain(&mut journals, (STEPS + 1) * RETRY_US);
    assert_eq!(journals.saving(Kind::Settings), Saving::Stored);
    chip.assert_restores(Kind::Settings, 7);
}

#[test]
fn the_generation_wraps() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Variables, 7, 0);
    chip.age(u32::MAX);
    journals = chip.boot();
    assert_holds(&journals, Kind::Variables, 7);
    chip.commit(&mut journals, Kind::Variables, 8, 100_000);
    assert_eq!(chip.banks[Bank::Write as usize][VARIABLE_STRIDE], 0);
    chip.assert_restores(Kind::Variables, 8);
}

impl Chip {
    fn age(&mut self, generation: u32) {
        let record = &mut self.banks[Bank::Write as usize][..VARIABLE_WORDS + ENVELOPE_WORDS];
        record[0] = generation;
        let mut sealed = vec![0x4442_3402];
        sealed.extend(&record[..=VARIABLE_WORDS]);
        record[VARIABLE_WORDS + 1] = dali2rust_button_core::crc::crc32(&sealed);
    }
}

#[test]
fn a_change_waits_and_a_forced_save_does_not() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    request(&mut journals, Kind::Variables, 7, 10_000, false);
    assert!(!journals.is_due(10_000 + COALESCE_US - 1) && journals.is_due(10_000 + COALESCE_US));
    journals.service(&mut chip, 10_000 + COALESCE_US - 1, true);
    assert_eq!((journals.storing(), chip.writes), (None, 0));
    request(&mut journals, Kind::Variables, 7, 20_000, true);
    journals.service(&mut chip, 20_000, true);
    assert_eq!(journals.storing(), Some(Kind::Variables));
}

#[test]
fn a_write_starts_only_on_a_fresh_sample_inside_the_supply_window() {
    assert!(power_ready(true, START_MV, SAMPLE_MAX_US - 1));
    assert!(power_ready(true, STORE_TX_OV_START_MV - 1, 0));
    assert!(!power_ready(true, STORE_TX_OV_START_MV, 0));
    assert!(!power_ready(true, START_MV - 1, 0));
    assert!(!power_ready(true, START_MV, SAMPLE_MAX_US));
    assert!(!power_ready(false, START_MV, 0));
    const { assert!(ADC_RESTART_US > SAMPLE_MAX_US) };
}

fn timed_drain(chip: &mut Chip, journals: &mut Journals) -> Micros {
    let (mut sample_used, mut completion) = (0, 0);
    for now in (0..=SAVE_LIMIT_US).step_by(POLL_US as usize) {
        if !journals.is_pending() {
            return now;
        }
        if chip.started.is_some() && now >= completion {
            chip.complete();
        }
        let (sample, writes) = (now / SAMPLE_US, chip.writes);
        let permitted = chip.started.is_none() && sample != sample_used;
        journals.service(chip, now, permitted);
        if chip.writes != writes {
            sample_used = sample;
            completion = now + OPERATION_US;
        }
    }
    panic!("the save took longer than its limit");
}

#[test]
fn a_forced_save_meets_the_limit_even_with_settings_waiting() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    for commit in 0..VARIABLE_SLOTS as u32 {
        chip.commit(&mut journals, Kind::Variables, commit + 10, commit * 100_000);
    }
    let writes = chip.writes;
    request(&mut journals, Kind::Variables, 7, 0, true);
    assert!(timed_drain(&mut chip, &mut journals) <= SAVE_LIMIT_US);
    assert_eq!(chip.writes - writes, VARIABLE_WORDS + ENVELOPE_WORDS + 1);

    request(&mut journals, Kind::Settings, 3, 0, false);
    journals.service(&mut chip, COALESCE_US, true);
    assert_eq!(journals.storing(), Some(Kind::Settings));
    request(&mut journals, Kind::Variables, 9, COALESCE_US, true);
    chip.complete();
    journals.service(&mut chip, COALESCE_US + 1, true);
    assert_eq!(journals.storing(), Some(Kind::Variables));
    chip.drain(&mut journals, COALESCE_US + 2);
    chip.assert_restores(Kind::Variables, 9);
    chip.assert_restores(Kind::Settings, 3);
}

#[test]
fn a_forced_save_supersedes_an_older_snapshot() {
    let mut chip = Chip::blank();
    let mut journals = chip.boot();
    chip.commit(&mut journals, Kind::Variables, 7, 0);
    request(&mut journals, Kind::Variables, 8, 0, true);
    journals.service(&mut chip, 0, true);
    journals.service(&mut chip, 500, true);
    assert!(journals.storing().is_some() && chip.started.is_some());
    request(&mut journals, Kind::Variables, 9, 1_000, true);
    chip.complete();
    chip.drain(&mut journals, 1_000);
    assert_eq!(journals.commits, 2);
    chip.assert_restores(Kind::Variables, 9);
}
