use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_domain::dali::db4b::record::{PortMode, SettingsWriter};
use dali2rust_domain::dali::dev103::{Device103Command, Special103Command};
use dali2rust_domain::dali::ses::DaliPriority;
use dali2rust_gear_model::device_memory::ButtonMemory;
use dali2rust_platform::dali::{
    DaliTransport, Frame24Error, TransferOutcome, WireActivity, WireLease, WirePriority, YieldGranularity,
};

use super::*;
use crate::runtime::clock::StdClock;
use crate::runtime::controller::{DaliController, TRANSACTION_BUDGET_MS};
use crate::runtime::executor::helpers::PREEMPTED_MESSAGE;

const BUTTON: u8 = 5;
const ADDRESS: Device103Address = Device103Address::Short(BUTTON);
const GENERATION: u16 = 7;
const STORE: u8 = Special103Command::WriteMemoryLocation as u8;
const SPECIALS: u8 = 0xC1;
const NOTHING: [u8; 0] = [];
const US_PER_MS: u64 = 1_000;
// IEC 62386-101 Table 16
const FORWARD24_US: u64 = 50 * 417;
// IEC 62386-101 Table 16, Table 17
const LATEST_ANSWER_US: u64 = 10_500 + 18 * 467;

type Disturbance = Box<dyn FnMut(&mut MockDaliTransport, usize, u8) -> Option<TransferOutcome> + Send>;

struct Wire {
    mock: MockDaliTransport,
    asked: Vec<([u8; 3], bool)>,
    at_a_store: Disturbance,
}

impl DaliTransport for Wire {
    type Error = ();

    fn exchange_frame_with_settle(&mut self, _: u16, _: bool, _: u32) -> Result<TransferOutcome, ()> {
        Ok(TransferOutcome::NoAnswer)
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<()>> {
        self.asked.push((frame, expects_backward));
        let stores = stored(&self.asked).len();
        let disturbed = stored_value(frame).and_then(|value| (self.at_a_store)(&mut self.mock, stores, value));
        let heard = self.mock.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)?;
        Ok(disturbed.unwrap_or(heard))
    }

    fn supports_frame24(&self) -> bool {
        true
    }
}

fn stored_value([address, selector, value]: [u8; 3]) -> Option<u8> {
    (address == SPECIALS && selector == STORE).then_some(value)
}

fn stored(asked: &[([u8; 3], bool)]) -> Vec<u8> {
    asked.iter().filter_map(|(frame, _)| stored_value(*frame)).collect()
}

fn undisturbed() -> Disturbance {
    Box::new(|_, _, _| None)
}

fn settings(indicators: bool) -> Settings {
    SettingsWriter::new(PortMode::FourKeys).indicators(indicators).finish().expect("a valid record")
}

fn encoder() -> Settings {
    SettingsWriter::new(PortMode::EncoderAndTwoKeys).finish().expect("a valid record")
}

fn copy(settings: Settings) -> ButtonSettingsCopy {
    ButtonSettingsCopy { generation: GENERATION, read_at_ms: 0, settings }
}

struct Written {
    outcome: Result<SettingsWritten, SemanticDaliError>,
    mock: MockDaliTransport,
    asked: Vec<([u8; 3], bool)>,
}

impl Written {
    fn button(&self) -> ButtonMemory {
        self.mock.button_settings24(BUTTON).expect("the button")
    }

    fn in_force(&self) -> Settings {
        *self.button().settings()
    }

    fn lock(&self) -> Option<u8> {
        self.button().read(LOCK_AT)
    }
}

fn write_with(
    held: ButtonMemory,
    write: &SettingsWrite<'_>,
    at_a_store: Disturbance,
    gate: &Arc<WireActivity>,
) -> Written {
    let mock = MockDaliTransport::new();
    mock.hold_button_settings24(BUTTON, held);
    let wire = Arc::new(Mutex::new(Wire { mock, asked: Vec::new(), at_a_store }));
    let lease = WireLease::new(Arc::clone(gate), WirePriority::Attended, YieldGranularity::Step);
    let mut controller = DaliController::new(Arc::clone(&wire), Box::new(StdClock::new()));
    let outcome = controller.with_wire_lease(lease, |controller| write_button_settings(controller, BUTTON, write));
    drop(controller);
    let Wire { mock, asked, .. } = Arc::into_inner(wire).expect("one owner").into_inner().expect("wire lock");
    Written { outcome, mock, asked }
}

fn write(held: Settings, wanted: &Settings, at_a_store: Disturbance) -> Written {
    let known = copy(held);
    let write = SettingsWrite { base_generation: GENERATION, wanted, known: Some(&known) };
    write_with(ButtonMemory::new(held, GENERATION), &write, at_a_store, &Arc::new(WireActivity::new()))
}

fn assert_in_force(written: &Written, wanted: &Settings) {
    let (state, generation, checksum) = (RecordState::Applied, GENERATION + 1, crc16(wanted.bytes()));
    let header = SettingsHeader { state, generation, checksum };
    assert_eq!(written.outcome, Ok(SettingsWritten { header, locked: true }));
    assert_eq!((written.in_force(), written.lock()), (*wanted, Some(LOCKED)));
}

#[test]
fn only_the_changed_bytes_cross_the_wire_between_the_lock_and_the_commit() {
    let wanted = settings(true);
    let written = write(settings(false), &wanted, undisturbed());
    assert_in_force(&written, &wanted);
    assert_eq!(stored(&written.asked), [UNLOCKED, 1, COMMIT, LOCKED]);
}

#[test]
fn a_record_already_in_force_is_not_written() {
    let held = settings(true);
    let written = write(held, &held, undisturbed());
    assert!(written.outcome.is_ok_and(|written| written.locked && written.header.generation == GENERATION));
    assert_eq!(stored(&written.asked), NOTHING);
}

#[test]
fn a_button_changed_since_the_operator_looked_is_not_touched() {
    let (held, wanted) = (settings(false), settings(true));
    let known = copy(held);
    let write = SettingsWrite { base_generation: GENERATION - 1, wanted: &wanted, known: Some(&known) };
    let written = write_with(ButtonMemory::new(held, GENERATION), &write, undisturbed(), &Arc::default());
    assert_eq!(written.outcome, Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)));
    assert_eq!(stored(&written.asked), NOTHING);
}

// IEC 62386-103 §9.10.5
#[test]
fn a_foreign_command_inside_a_unit_makes_the_unit_repeat_whole() {
    let status = Device103Command::QueryDeviceStatus.frame(ADDRESS).as_bytes();
    let elsewhere = Special103Command::Dtr0.frame(0x40).as_bytes();
    for frame in [status, elsewhere] {
        let disturb = move |mock: &mut MockDaliTransport, stores, _| {
            if stores == 2 {
                mock.exchange_frame24_with_settle(frame, false, 0).expect("a foreign frame");
            }
            None
        };
        let wanted = settings(true);
        let written = write(settings(false), &wanted, Box::new(disturb));
        assert_in_force(&written, &wanted);
        assert!(stored(&written.asked).len() > 4, "{frame:02X?} disturbed nothing");
    }
}

#[test]
fn another_tool_that_commits_first_wins() {
    let theirs = settings(true);
    let disturb = move |mock: &mut MockDaliTransport, _, value: u8| {
        if value == UNLOCKED {
            mock.hold_button_settings24(BUTTON, ButtonMemory::new(theirs, GENERATION + 1));
        }
        None
    };
    let written = write(settings(false), &encoder(), Box::new(disturb));
    assert_eq!(written.outcome, Err(SemanticDaliError::Conflict(SETTINGS_CHANGED)));
    assert_eq!((written.in_force(), written.lock()), (theirs, Some(LOCKED)));
    assert!(!stored(&written.asked).contains(&COMMIT));
}

#[test]
fn a_commit_whose_answer_was_lost_is_judged_by_the_header() {
    let disturb = |_: &mut MockDaliTransport, _, value| (value == COMMIT).then_some(TransferOutcome::NoAnswer);
    let wanted = settings(true);
    let written = write(settings(false), &wanted, Box::new(disturb));
    assert_in_force(&written, &wanted);
    assert_eq!(stored(&written.asked).iter().filter(|value| **value == COMMIT).count(), 1);
}

#[test]
fn a_lock_that_would_not_close_is_told_apart_from_the_settings_in_force() {
    let disturb = |_: &mut MockDaliTransport, _, value| (value == LOCKED).then_some(TransferOutcome::NoAnswer);
    let wanted = settings(true);
    let written = write(settings(false), &wanted, Box::new(disturb));
    assert!(written.outcome.is_ok_and(|written| !written.locked));
    assert_eq!(written.in_force(), wanted);
}

#[test]
fn a_write_an_operator_interrupted_leaves_the_old_settings_and_the_next_one_finishes_it() {
    let gate = Arc::new(WireActivity::new());
    let arrival = Arc::clone(&gate);
    let disturb = move |_: &mut MockDaliTransport, stores, _| {
        if stores == 2 {
            arrival.note_arrival(WirePriority::Interactive);
        }
        None
    };
    let (held, wanted) = (settings(false), settings(true));
    let known = copy(held);
    let write = SettingsWrite { base_generation: GENERATION, wanted: &wanted, known: Some(&known) };
    let broken = write_with(ButtonMemory::new(held, GENERATION), &write, Box::new(disturb), &gate);
    assert_eq!(broken.outcome, Err(SemanticDaliError::OperationFailed(PREEMPTED_MESSAGE)));
    assert_eq!(stored(&broken.asked), [UNLOCKED, 1], "nothing follows the arrival");
    assert_eq!(broken.in_force(), held);
    let finished = write_with(broken.button(), &write, undisturbed(), &Arc::default());
    assert_in_force(&finished, &wanted);
}

#[test]
fn a_record_in_force_under_bytes_another_tool_staged_is_committed_again() {
    let (wanted, theirs) = (settings(true), settings(false));
    let mut held = ButtonMemory::new(wanted, GENERATION);
    held.write(LOCK_AT, UNLOCKED).expect("the lock opens");
    for (at, byte) in (SETTINGS_AT..).zip(theirs.bytes()) {
        held.write(at, *byte).expect("a staged byte");
    }
    let known = copy(wanted);
    let write = SettingsWrite { base_generation: GENERATION, wanted: &wanted, known: Some(&known) };
    let written = write_with(held, &write, undisturbed(), &Arc::default());
    assert_in_force(&written, &wanted);
    let staged: Vec<_> = (SETTINGS_AT..).take(SETTINGS_BYTES).map_while(|at| written.button().read(at)).collect();
    assert_eq!(staged, wanted.bytes());
}

#[test]
fn a_record_the_registry_does_not_hold_is_read_before_it_is_written() {
    let wanted = settings(true);
    let write = SettingsWrite { base_generation: GENERATION, wanted: &wanted, known: None };
    let held = ButtonMemory::new(settings(false), GENERATION);
    let written = write_with(held, &write, undisturbed(), &Arc::default());
    assert_in_force(&written, &wanted);
    assert_eq!(stored(&written.asked), [UNLOCKED, 1, COMMIT, LOCKED]);
}

#[test]
fn a_unit_carries_neighbouring_changes_and_skips_equal_bytes() {
    let held = [0; SETTINGS_BYTES];
    let mut wanted = held;
    for at in [4, 5, 6, 7, 20, 22, SETTINGS_BYTES - 1] {
        wanted[at] = 1;
    }
    let last = SETTINGS_BYTES - 1..SETTINGS_BYTES;
    assert_eq!(changed_units(&held, &wanted), [4..7, 7..8, 20..23, last]);
    assert_eq!(changed_units(&held, &held), Vec::<Range<usize>>::new());
}

// IEC 62386-101 §9.2
#[test]
fn a_full_unit_stays_under_the_transaction_budget() {
    let written = write(settings(false), &settings(true), undisturbed());
    let opens = Special103Command::Dtr1.frame(SETTINGS_BANK).as_bytes();
    let commit = written.asked.iter().position(|(frame, _)| stored_value(*frame) == Some(COMMIT)).expect("a commit");
    let opened = written.asked[..commit].iter().rposition(|(frame, _)| *frame == opens).expect("an opening");
    let unit = &written.asked[opened..=commit];
    let more = DEVICE_UNIT_BYTES as u64 - 1;
    let frames = unit.len() as u64 + more;
    let answers = unit.iter().filter(|(_, answered)| *answered).count() as u64 + more;
    let settles = (frames - 1) * u64::from(DaliPriority::Transaction.max_settle_us());
    let span = frames * FORWARD24_US + answers * LATEST_ANSWER_US + settles;
    assert!(span < TRANSACTION_BUDGET_MS * US_PER_MS, "{frames} frames and {answers} answers take {span} us");
}
