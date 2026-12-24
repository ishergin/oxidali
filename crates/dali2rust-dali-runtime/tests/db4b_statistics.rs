use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_contracts::msg::{ButtonCounters, BUTTON_COUNTERS};
use dali2rust_dali_runtime::runtime::controller::DaliController;
use dali2rust_dali_runtime::runtime::executor::dev103_button_statistics::{read_button_statistics, STATISTICS_UNKNOWN};
use dali2rust_dali_runtime::runtime::executor::helpers::SemanticDaliError;
use dali2rust_domain::dali::db4b::record::statistics::{COUNTERS_AT, STATISTICS_FORMAT, STATISTICS_LAST};
use dali2rust_domain::dali::db4b::{SETTINGS_BANK, STATISTICS_BANK};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command};
use dali2rust_platform::dali::{DaliTransport, Frame24Error, TransferOutcome};
use dali2rust_test_support::StoppedClock;

const BUTTON: u8 = 5;
const IDENTITY_BANK: u8 = 0;
const UNLOCKED: u8 = 0xFF;
const HEAD_READS: usize = 2;
const EXCHANGES: usize = 126;
const BEFORE_A_CARRY: u32 = 0x00FF_FFFF;
const AFTER_A_CARRY: u32 = 0x0100_0000;

type Disturbance = Box<dyn FnMut(&MockDaliTransport, usize) -> Option<TransferOutcome> + Send>;

struct Wire {
    mock: MockDaliTransport,
    reads: usize,
    disturb: Disturbance,
}

impl DaliTransport for Wire {
    type Error = ();

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        let answered = self.mock.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)?;
        if frame != Device103Command::ReadMemoryLocation.frame(Device103Address::Short(BUTTON)).as_bytes() {
            return Ok(answered);
        }
        self.reads += 1;
        Ok((self.disturb)(&self.mock, self.reads).unwrap_or(answered))
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.mock.exchange_frame_with_settle(frame, expects_backward, min_idle_us)
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

fn counters() -> ButtonCounters {
    core::array::from_fn(|index| 0x0102_0304 * (index as u32 + 1))
}

fn hold_last_bank(mock: &MockDaliTransport, last: u8) {
    mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, vec![Some(0x1A), None, Some(last)]);
}

fn hold_statistics(mock: &MockDaliTransport, format: u8, counters: &[u32]) {
    let mut bank = vec![Some(STATISTICS_LAST), None, Some(UNLOCKED), Some(format)];
    bank.extend(counters.iter().flat_map(|counter| counter.to_be_bytes()).map(Some));
    mock.hold_memory_bank24(BUTTON, STATISTICS_BANK, bank);
}

fn counting(counters: ButtonCounters) -> MockDaliTransport {
    let mock = MockDaliTransport::new();
    hold_last_bank(&mock, STATISTICS_BANK);
    hold_statistics(&mock, STATISTICS_FORMAT, &counters);
    mock
}

fn read(mock: MockDaliTransport, disturb: Disturbance) -> (Result<Option<ButtonCounters>, SemanticDaliError>, usize) {
    let wire = Arc::new(Mutex::new(Wire { mock, reads: 0, disturb }));
    let mut controller = DaliController::new(Arc::clone(&wire), Box::new(StoppedClock::at(0)));
    let outcome = read_button_statistics(&mut controller, BUTTON);
    let reads = wire.lock().expect("wire lock").reads;
    (outcome, reads)
}

fn undisturbed() -> Disturbance {
    Box::new(|_, _| None)
}

#[test]
fn every_counter_is_read_once_and_in_its_order() {
    let (outcome, reads) = read(counting(counters()), undisturbed());
    assert_eq!(outcome, Ok(Some(counters())));
    assert_eq!(reads, HEAD_READS + BUTTON_COUNTERS * 4);
}

#[test]
fn a_reading_costs_the_exchanges_the_documents_name() {
    let mock = counting(counters());
    let wire = Arc::new(Mutex::new(Wire { mock, reads: 0, disturb: undisturbed() }));
    let mut controller = DaliController::new(Arc::clone(&wire), Box::new(StoppedClock::at(0)));
    read_button_statistics(&mut controller, BUTTON).expect("a reading");
    assert_eq!(wire.lock().expect("wire lock").mock.sent_frames24().len(), EXCHANGES);
}

#[test]
fn a_button_without_the_bank_costs_one_read_and_is_no_failure() {
    let mock = MockDaliTransport::new();
    hold_last_bank(&mock, SETTINGS_BANK);
    assert_eq!(read(mock, undisturbed()), (Ok(None), 1));
}

#[test]
fn a_later_bank_does_not_hide_the_counters() {
    let mock = counting(counters());
    hold_last_bank(&mock, STATISTICS_BANK + 1);
    assert_eq!(read(mock, undisturbed()).0, Ok(Some(counters())));
}

#[test]
fn another_format_is_refused_and_no_counter_is_taken_from_it() {
    let mock = counting(counters());
    hold_statistics(&mock, STATISTICS_FORMAT + 1, &counters());
    assert_eq!(read(mock, undisturbed()), (Err(SemanticDaliError::Conflict(STATISTICS_UNKNOWN)), HEAD_READS));
}

#[test]
fn a_promised_bank_that_keeps_silent_is_a_failure_and_not_an_old_button() {
    let mock = MockDaliTransport::new();
    hold_last_bank(&mock, STATISTICS_BANK);
    let (outcome, _) = read(mock, undisturbed());
    assert!(matches!(outcome, Err(SemanticDaliError::OperationFailed(_))), "{outcome:?}");
}

#[test]
fn a_bank_shorter_than_its_format_is_a_failure() {
    let mock = counting(counters());
    hold_statistics(&mock, STATISTICS_FORMAT, &counters()[1..]);
    let (outcome, _) = read(mock, undisturbed());
    assert!(matches!(outcome, Err(SemanticDaliError::OperationFailed(_))), "{outcome:?}");
}

// IEC 62386-103 §9.10.4
#[test]
fn a_counter_interrupted_inside_its_bytes_is_read_again_from_its_first_one() {
    for byte in 0..4 {
        let mut before = counters();
        before[2] = BEFORE_A_CARRY;
        let mut after = before;
        after[2] = AFTER_A_CARRY;
        let disturbed_read = HEAD_READS + 2 * 4 + byte + 1;
        let disturb: Disturbance = Box::new(move |mock, reads| {
            (reads == disturbed_read).then(|| {
                hold_statistics(mock, STATISTICS_FORMAT, &after);
                TransferOutcome::ForeignInWindow
            })
        });
        let (outcome, _) = read(counting(before), disturb);
        assert_eq!(outcome, Ok(Some(after)), "byte {byte} of the counter at {COUNTERS_AT:#04x} + 8");
    }
}
