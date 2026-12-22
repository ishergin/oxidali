use super::*;
use crate::runtime::controller::DaliController;
use crate::runtime::executor::test_helpers::shared::{
    assert_script_consumed, priorities_of, setup_controller, short_address, short_raw_query_frame,
    wire_counters,
};
use dali2rust_domain::dali::ses::DaliPriority;
use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_domain::dali::commands::DaliCommand;
use dali2rust_domain::dali::pres::special::SpecialCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use crate::runtime::executor::helpers::READ_MEMORY_LOCATION_OPCODE;
use dali2rust_test_support::{AdvancingClock, StoppedClock};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use ProofAnswer::{Garbled, Quiet, Says};
use ReadAttempt::{
    BusBusy, ContendedAnswer, ContendedSilence, Silent, TransportFailed, Violated,
};
use dali2rust_domain::dali::banks::part251;

fn special_frame(cmd: SpecialCommand) -> u16 {
    DaliCommand::Special(cmd).to_forward_frame().raw()
}

fn standard_frame(short: u8, command: StandardCommand) -> u16 {
    DaliCommand::Standard {
        address: short_address(short),
        command,
    }
    .to_forward_frame()
    .raw()
}

fn expect_arm(
    mock: &MockDaliTransport,
    short: u8,
    bank: u8,
    offset: u8,
    answers: (Option<u8>, Option<u8>),
) {
    mock.expect_forward_frame(special_frame(SpecialCommand::Dtr1(bank)));
    mock.expect_forward_frame(special_frame(SpecialCommand::Dtr0(offset)));
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr1),
        answers.0,
    );
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr0),
        answers.1,
    );
}

fn expect_prepare(mock: &MockDaliTransport, short: u8, bank: u8, offset: u8) {
    expect_arm(mock, short, bank, offset, (Some(bank), Some(offset)));
}

fn expect_pointer_check(mock: &MockDaliTransport, short: u8, bank: u8, offset: Option<u8>) {
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr1),
        Some(bank),
    );
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr0),
        offset,
    );
}

fn chunk_starts(bank: u8, length: u16, placeholder: bool) -> Vec<u16> {
    let mut offsets = Vec::new();
    let mut done = 0u16;
    while done < length {
        offsets.push(done);
        let take = chunk_len(bank, done, length - done, MEMORY_READ_CHUNK).max(1);
        let holds_placeholder = placeholder && (done..done + take).contains(&MEMORY_RESERVED_OFFSET);
        done = if holds_placeholder { MEMORY_RESERVED_OFFSET + 1 } else { done + take };
    }
    offsets
}

fn expect_chunk_start(
    mock: &MockDaliTransport,
    (short, bank): (u8, u8),
    offset: u16,
    (length, placeholder): (u16, bool),
) {
    if !chunk_starts(bank, length, placeholder).contains(&offset) {
        return;
    }
    expect_pointer_check(mock, short, bank, Some(offset.min(255) as u8));
}

fn expect_bank_read(mock: &MockDaliTransport, short: u8, bank: u8, values: &[Option<u8>]) {
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(mock, short, bank, 0);
    let length = values.len() as u16;
    let placeholder = values.get(usize::from(MEMORY_RESERVED_OFFSET)) == Some(&None);
    for (offset, value) in values.iter().enumerate() {
        expect_chunk_start(mock, (short, bank), offset as u16, (length, placeholder));
        mock.expect_forward_frame_with_backward(read, *value);
    }
    expect_pointer_check(mock, short, bank, Some(values.len() as u8));
}

fn expect_rearmed_chunk(mock: &MockDaliTransport, short: u8, bank: u8, offset: u8) {
    expect_prepare(mock, short, bank, offset);
    expect_pointer_check(mock, short, bank, Some(offset));
}

fn expect_short_bank_read(
    mock: &MockDaliTransport,
    short: u8,
    bank: u8,
    values: &[u8],
    closing: Option<u8>,
) {
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(mock, short, bank, 0);
    let length = values.len() as u16 + 1;
    for (offset, value) in values.iter().enumerate() {
        expect_chunk_start(mock, (short, bank), offset as u16, (length, false));
        mock.expect_forward_frame_with_backward(read, Some(*value));
    }
    let declined = values.len() as u8;
    expect_chunk_start(mock, (short, bank), u16::from(declined), (length, false));
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(mock, short, bank, declined);
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(mock, short, bank, closing);
}

#[test]
fn read_memory_bank_success_reads_full_range() {
    let mock = MockDaliTransport::new();
    let short = 17;
    expect_prepare(&mock, short, 1, 2);
    expect_pointer_check(&mock, short, 1, Some(2));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    mock.expect_forward_frame_with_backward(read, Some(0x22));
    expect_pointer_check(&mock, short, 1, Some(4));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 2, 2);

    assert_eq!(execution.bytes, vec![0x11, 0x22]);
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn read_memory_bank_rejects_range_start_beyond_u8() {
    let mock = MockDaliTransport::new();
    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, 300, 1);
    assert_eq!(
        execution.error,
        Some(SemanticDaliError::Conflict("memory_range_out_of_bounds"))
    );
    assert_script_consumed(&transport);
}

#[test]
fn read_memory_bank_rejects_invalid_short_address() {
    let mock = MockDaliTransport::new();
    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 200, 0, 0, 1);
    assert_eq!(
        execution.error,
        Some(SemanticDaliError::Conflict("invalid_short_address"))
    );
    assert_script_consumed(&transport);
}

#[test]
fn read_memory_bank_stops_on_dtr1_failure() {
    let mock = MockDaliTransport::new();
    mock.expect_forward_frame_send_error(special_frame(SpecialCommand::Dtr1(0)));
    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, 0, 1);
    assert!(execution.error.is_some());
    assert!(execution.bytes.is_empty());
    assert_script_consumed(&transport);
}

#[test]
fn read_memory_bank_stops_on_dtr0_failure() {
    let mock = MockDaliTransport::new();
    mock.expect_forward_frame(special_frame(SpecialCommand::Dtr1(0)));
    mock.expect_forward_frame_send_error(special_frame(SpecialCommand::Dtr0(0)));
    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, 0, 1);
    assert!(execution.error.is_some());
    assert!(execution.bytes.is_empty());
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.4, Table 9
#[test]
fn the_reserved_location_reads_as_a_placeholder_without_a_rearm() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_prepare(&mock, short, 0, 0);
    expect_pointer_check(&mock, short, 0, Some(0));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(2));
    mock.expect_forward_frame_with_backward(read, Some(0x01));
    expect_pointer_check(&mock, short, 0, Some(3));

    let transport = Arc::new(Mutex::new(mock));
    let mut controller =
        DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    let execution = read_memory_bank(&mut controller, short, 0, 0, 3);

    assert_eq!(execution.bytes, vec![0x1C, 0xFF, 0x01]);
    assert_eq!(execution.error, None);
    let priorities = priorities_of(&transport.lock().expect("mock lock").sent_frame_settle_us());
    assert_eq!(
        priorities[7..9],
        [DaliPriority::Transaction, DaliPriority::Configuration],
        "the placeholder closes its chunk, and the proof after it opens a transaction of its own"
    );
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.2, §9.10.4, Table 8, Table 10
#[test]
fn a_no_at_the_indicator_byte_outside_bank_0_is_left_unread_and_bank_0s_is_a_placeholder() {
    for (bank, unread) in [(1, true), (0, false)] {
        let mock = MockDaliTransport::new();
        let short = 5;
        expect_prepare(&mock, short, bank, 0);
        expect_pointer_check(&mock, short, bank, Some(0));
        let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
        mock.expect_forward_frame_with_backward(read, Some(0x10));
        mock.expect_forward_frame_with_backward(read, None);
        expect_pointer_check(&mock, short, bank, Some(2));
        mock.expect_forward_frame_with_backward(read, Some(0x55));
        expect_pointer_check(&mock, short, bank, Some(3));

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, short, bank, 0, 3);

        assert_eq!(execution.error, None);
        assert_eq!(
            execution.indicator_unread, unread,
            "bank {bank}: a NO the pointer passed is a value only where 0x01 is reserved"
        );
        assert_script_consumed(&transport);
    }
}

#[test]
fn read_memory_bank_retries_transient_no_answer_for_data_offset() {
    let mock = MockDaliTransport::new();
    let short = 17;
    expect_prepare(&mock, short, 1, 2);
    expect_pointer_check(&mock, short, 1, Some(2));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 1, 2);
    mock.expect_forward_frame_with_backward(read, Some(0x33));
    expect_pointer_check(&mock, short, 1, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 2, 1);

    assert_eq!(execution.bytes, vec![0x33]);
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_location_the_gear_proves_it_declines_ends_the_bank() {
    let mock = MockDaliTransport::new();
    let short = 17;
    expect_prepare(&mock, short, 0, 4);
    expect_pointer_check(&mock, short, 0, Some(4));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 0, 4);
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(4));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 4, 1);

    assert!(execution.bytes.is_empty(), "the bank ended before this offset");
    assert_eq!(execution.error, None, "a declined location is an answer");
    assert_script_consumed(&transport);
}

#[test]
fn a_gear_that_stops_answering_mid_bank_is_not_read_as_an_end_of_bank() {
    let mock = MockDaliTransport::new();
    let short = 17;
    expect_prepare(&mock, short, 1, 4);
    expect_pointer_check(&mock, short, 1, Some(4));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    mock.expect_forward_frame_with_backward(read, None);
    for _ in 0..=BANK_ARM_RETRIES {
        expect_arm(&mock, short, 1, 5, (None, None));
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 4, 4);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(
            MEMORY_POINTER_UNCONFIRMED
        ))
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_short_read_accepts_either_pointer_reading_of_the_declined_frame() {
    for (answer, accepted) in [(Some(3), true), (Some(4), true), (Some(5), false)] {
        let mock = MockDaliTransport::new();
        let short = 5;
        expect_short_bank_read(&mock, short, 1, &[0xAA, 0xBB, 0xCC], answer);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, short, 1, 0, 8);

        if accepted {
            assert_eq!(execution.error, None, "answer {answer:?} must be accepted");
            assert_eq!(execution.bytes, vec![0xAA, 0xBB, 0xCC]);
        } else {
            assert_eq!(
                execution.error,
                Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
                "answer {answer:?} is outside the accepted set"
            );
            assert!(execution.bytes.is_empty());
        }
        assert_script_consumed(&transport);
    }
}

#[test]
fn a_mangled_answer_mid_bank_realigns_instead_of_shifting() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_prepare(&mock, short, 0, 3);
    expect_pointer_check(&mock, short, 0, Some(3));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_corrupted_in_window(read);
    expect_rearmed_chunk(&mock, short, 0, 3);
    mock.expect_forward_frame_with_backward(read, Some(0x06));
    mock.expect_forward_frame_with_backward(read, Some(0x58));
    expect_pointer_check(&mock, short, 0, Some(5));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 2);

    assert_eq!(
        execution.bytes,
        vec![0x06, 0x58],
        "the retried offset must return its own value, not its neighbour's"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.4, §9.10.6, Table 9
#[test]
fn a_lag_after_bank_0s_reserved_location_arms_the_pointer_at_0x02_without_a_reread() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0);
    expect_pointer_check(&mock, short, 0, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(1));
    expect_rearmed_chunk(&mock, short, 0, 2);
    mock.expect_forward_frame_with_backward(read, Some(0x01));
    mock.expect_forward_frame_with_backward(read, Some(0x00));
    expect_pointer_check(&mock, short, 0, Some(4));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0, 4);

    assert_eq!(
        execution.bytes,
        vec![0x1C, MEMORY_NO_ANSWER_PLACEHOLDER, 0x01, 0x00],
        "bank 0's 0x01 is reserved: a lost READ and a gear that holds DTR0 there both leave 0xFF"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn bank_0s_reserved_location_spends_none_of_the_reads_rearms() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0);
    for _ in 0..BANK_ARM_RETRIES {
        expect_pointer_check(&mock, short, 0, Some(FOREIGN_OFFSET));
        expect_prepare(&mock, short, 0, 0);
    }
    expect_pointer_check(&mock, short, 0, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(1));
    expect_rearmed_chunk(&mock, short, 0, 2);
    mock.expect_forward_frame_with_backward(read, Some(0x01));
    expect_pointer_check(&mock, short, 0, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0, 3);

    assert_eq!(
        execution.bytes,
        vec![0x1C, MEMORY_NO_ANSWER_PLACEHOLDER, 0x01],
        "both re-arms went on foreign pointers, and the reserved location needs none of them"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_pointer_after_the_placeholder_that_is_not_one_read_behind_is_misaligned() {
    let proofs = [
        (Says(FOREIGN_BANK), Says(2)),
        (Says(FOREIGN_BANK), Says(1)),
        (Says(0), Says(0)),
        (Quiet, Says(1)),
    ];
    for proof in proofs {
        let mock = MockDaliTransport::new();
        let short = 5;
        let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
        expect_prepare(&mock, short, 0, 0);
        expect_pointer_check(&mock, short, 0, Some(0));
        mock.expect_forward_frame_with_backward(read, Some(0x1C));
        mock.expect_forward_frame_with_backward(read, None);
        expect_proof(&mock, short, proof);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, short, 0, 0, 4);

        assert_eq!(
            execution.error,
            Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
            "only the bank held with DTR0 still at 0x01 is a lost READ; another pointer may have fed byte 0"
        );
        assert!(execution.bytes.is_empty());
        assert_script_consumed(&transport);
    }
}

#[test]
fn a_bank_ending_at_the_last_location_accepts_no_wrapped_pointer() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0xFF);
    expect_pointer_check(&mock, short, 0, Some(0xFF));
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 0, 0xFF);
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(0x00));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0xFF, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
        "DTR0 never moves past 0xFF (IEC 62386-102 §9.10.4), so 0x00 there is a foreign pointer"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_pointer_one_behind_later_in_the_bank_is_misaligned() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0);
    expect_pointer_check(&mock, short, 0, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(2));
    for value in [0x01, 0x00, 0x9D, 0xAD] {
        mock.expect_forward_frame_with_backward(read, Some(value));
    }
    expect_pointer_check(&mock, short, 0, Some(5));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0, 7);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
        "the placeholder was proved by the chunk after it; a later lag is a lost READ there"
    );
    assert_script_consumed(&transport);
}

#[test]
fn an_indicator_byte_whose_read_was_lost_is_read_again_not_shifted() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 0);
    expect_pointer_check(&mock, short, 1, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x10));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 1, Some(1));
    expect_rearmed_chunk(&mock, short, 1, 1);
    mock.expect_forward_frame_with_backward(read, Some(0x00));
    mock.expect_forward_frame_with_backward(read, Some(0x55));
    expect_pointer_check(&mock, short, 1, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 0, 3);

    assert_eq!(
        execution.bytes,
        vec![0x10, 0x00, 0x55],
        "the indicator byte answers once its READ reaches the gear; the lock byte stays at 0x02"
    );
    assert!(!execution.indicator_unread);
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.2, Table 8, Table 10
#[test]
fn an_indicator_byte_the_pointer_lags_on_twice_is_left_unread_and_the_bank_read_on() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 0);
    expect_pointer_check(&mock, short, 1, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x10));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 1, Some(1));
    expect_rearmed_chunk(&mock, short, 1, 1);
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 1, Some(1));
    expect_rearmed_chunk(&mock, short, 1, 2);
    mock.expect_forward_frame_with_backward(read, Some(0x55));
    expect_pointer_check(&mock, short, 1, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 0, 3);

    assert_eq!(execution.error, None, "a gear that holds DTR0 there still yields its bank");
    assert!(
        execution.indicator_unread,
        "outside bank 0 the byte at 0x01 may be implemented, so a READ it never answered is no value"
    );
    assert_eq!(execution.bytes.len(), 3, "the bytes stay aligned to their offsets");
    assert_eq!((execution.bytes[0], execution.bytes[2]), (0x10, 0x55));
    assert_script_consumed(&transport);
}

#[test]
fn silences_at_different_offsets_each_get_their_own_retries() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 2);
    expect_pointer_check(&mock, short, 0, Some(2));
    for (offset, value) in [(2, 0x11), (3, 0x22), (4, 0x33)] {
        mock.expect_forward_frame_with_backward(read, None);
        expect_rearmed_chunk(&mock, short, 0, offset);
        mock.expect_forward_frame_with_backward(read, Some(value));
    }
    expect_pointer_check(&mock, short, 0, Some(5));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 2, 3);

    assert_eq!(execution.bytes, vec![0x11, 0x22, 0x33], "three lost frames are not an end of bank");
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_foreign_pointer_after_a_rearm_mid_read_is_armed_again() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 2);
    expect_pointer_check(&mock, short, 0, Some(2));
    for value in [0x11, 0x22, 0x33, 0x44] {
        mock.expect_forward_frame_with_backward(read, Some(value));
    }
    expect_pointer_check(&mock, short, 0, Some(6));
    mock.expect_forward_frame_with_backward(read, None);
    expect_prepare(&mock, short, 0, 6);
    expect_foreign_bank(&mock, short, 6);
    expect_rearmed_chunk(&mock, short, 0, 6);
    mock.expect_forward_frame_with_backward(read, Some(0x55));
    mock.expect_forward_frame_with_backward(read, Some(0x66));
    expect_pointer_check(&mock, short, 0, Some(8));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 2, 6);

    assert_eq!(
        execution.bytes,
        vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66],
        "nothing was read between our proved re-arm and the foreign pointer"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

const SOURCE_DIAGNOSTICS: u8 = 206;

// DiiA 252 §9.2.2
#[test]
fn a_silence_at_a_latched_values_first_byte_after_it_answered_is_no_end_of_bank() {
    let mock = MockDaliTransport::new();
    let short = 3;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, SOURCE_DIAGNOSTICS, 0x04);
    expect_pointer_check(&mock, short, SOURCE_DIAGNOSTICS, Some(0x04));
    for _ in 0..2 {
        mock.expect_forward_frame_with_backward(read, Some(0xA1));
        mock.expect_forward_frame_with_backward(read, None);
        expect_rearmed_chunk(&mock, short, SOURCE_DIAGNOSTICS, 0x04);
    }
    mock.expect_forward_frame_with_backward(read, None);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, SOURCE_DIAGNOSTICS, 0x04, 3);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_LATCH_LOST)),
        "the first byte answered twice, so its silence cannot end the bank"
    );
    assert!(execution.bytes.is_empty());
    assert_script_consumed(&transport);
}

const TRANSPORT_FAILED: &str = "dali_transport_error";

const LATCH_ATTEMPTS: usize = MEMORY_READ_LOCATION_RETRIES as usize + 1;

fn expect_latch_broken_by(mock: &MockDaliTransport, short: u8, failure: ReadAttempt) {
    expect_latch_broken_by_each(mock, short, &[failure; LATCH_ATTEMPTS]);
}

fn expect_latch_broken_by_each(mock: &MockDaliTransport, short: u8, failures: &[ReadAttempt]) {
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(mock, short, SOURCE_DIAGNOSTICS, 0x04);
    expect_pointer_check(mock, short, SOURCE_DIAGNOSTICS, Some(0x04));
    for (index, failure) in failures.iter().copied().enumerate() {
        if index > 0 {
            expect_rearmed_chunk(mock, short, SOURCE_DIAGNOSTICS, 0x04);
        }
        mock.expect_forward_frame_with_backward(read, Some(0xA1));
        expect_attempt(mock, read, failure);
    }
}

// DiiA 252 §9.2.2
#[test]
fn a_latched_value_broken_by_a_transport_error_then_silence_is_the_transport_error() {
    let mock = MockDaliTransport::new();
    expect_latch_broken_by_each(&mock, 3, &[TransportFailed, Silent, Silent]);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 3, SOURCE_DIAGNOSTICS, 0x04, 3);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(TRANSPORT_FAILED)),
        "no frame of another master was seen, and the transport failed"
    );
    assert!(execution.bytes.is_empty());
    assert_script_consumed(&transport);
}

// DiiA 252 §9.2.2
// IEC 62386-101 §8.2.5
#[test]
fn a_latched_value_whose_later_byte_was_not_silent_is_not_a_lost_latch() {
    for (failure, error) in [(Violated, BUS_CONTENDED_MESSAGE), (BusBusy, BUS_CONTENDED_MESSAGE), (TransportFailed, TRANSPORT_FAILED)] {
        let mock = MockDaliTransport::new();
        expect_latch_broken_by(&mock, 3, failure);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, 3, SOURCE_DIAGNOSTICS, 0x04, 3);

        assert_eq!(execution.error, Some(SemanticDaliError::OperationFailed(error)), "the gear was not silent");
        assert!(execution.bytes.is_empty());
        assert_script_consumed(&transport);
    }
}

#[test]
fn a_latched_value_inside_a_chunk_restarts_from_its_own_first_byte() {
    let mock = MockDaliTransport::new();
    let short = 3;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, SOURCE_DIAGNOSTICS, 0x03);
    expect_pointer_check(&mock, short, SOURCE_DIAGNOSTICS, Some(0x03));
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    mock.expect_forward_frame_with_backward(read, Some(0xA1));
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, SOURCE_DIAGNOSTICS, 0x04);
    for value in [0xB1, 0xB2, 0xB3] {
        mock.expect_forward_frame_with_backward(read, Some(value));
    }
    expect_pointer_check(&mock, short, SOURCE_DIAGNOSTICS, Some(0x07));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, SOURCE_DIAGNOSTICS, 0x03, 4);

    assert_eq!(
        execution.bytes,
        vec![0x11, 0xB1, 0xB2, 0xB3],
        "the byte before the value is kept, and the value comes from one latch"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

// IEC 62386-101 §8.2.5
#[test]
fn violations_at_one_location_are_contended_not_an_end_of_bank() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 3);
    expect_pointer_check(&mock, short, 0, Some(3));
    for attempt in 0..=MEMORY_READ_LOCATION_RETRIES {
        mock.expect_forward_frame_corrupted_in_window(read);
        if attempt < MEMORY_READ_LOCATION_RETRIES {
            expect_rearmed_chunk(&mock, short, 0, 3);
        }
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(BUS_CONTENDED_MESSAGE)),
        "a violating frame is an answer, never the silence that ends a bank"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_violation_at_the_reserved_location_is_read_again_not_taken_as_its_silence() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0);
    expect_pointer_check(&mock, short, 0, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_corrupted_in_window(read);
    expect_rearmed_chunk(&mock, short, 0, 1);
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(2));
    mock.expect_forward_frame_with_backward(read, Some(0x01));
    expect_pointer_check(&mock, short, 0, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0, 3);

    assert_eq!(execution.bytes, vec![0x1C, 0xFF, 0x01]);
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[derive(Debug, Clone, Copy)]
enum ReadAttempt {
    Silent,
    ContendedAnswer,
    ContendedSilence,
    Violated,
    BusBusy,
    TransportFailed,
}

fn expect_attempt(mock: &MockDaliTransport, read: u16, attempt: ReadAttempt) {
    match attempt {
        ReadAttempt::Silent => mock.expect_forward_frame_with_backward(read, None),
        ReadAttempt::ContendedAnswer => {
            mock.expect_forward_frame_with_backward_contended(read, Some(0x55));
        }
        ReadAttempt::ContendedSilence => {
            mock.expect_forward_frame_with_backward_contended(read, None);
        }
        ReadAttempt::Violated => mock.expect_forward_frame_corrupted_in_window(read),
        ReadAttempt::BusBusy => mock.expect_forward_frame_bus_busy(read),
        ReadAttempt::TransportFailed => mock.expect_forward_frame_send_error(read),
    }
}

fn expect_attempts_at(mock: &MockDaliTransport, (short, offset): (u8, u8), attempts: &[ReadAttempt]) {
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(mock, short, 0, offset);
    expect_pointer_check(mock, short, 0, Some(offset));
    for (index, attempt) in attempts.iter().copied().enumerate() {
        if index > 0 {
            expect_rearmed_chunk(mock, short, 0, offset);
        }
        expect_attempt(mock, read, attempt);
    }
}

fn expect_attempts_at_3(mock: &MockDaliTransport, short: u8, attempts: &[ReadAttempt]) {
    expect_attempts_at(mock, (short, 3), attempts);
}

// IEC 62386-101 §8.2.5
#[test]
fn an_offset_that_answered_under_contention_is_no_end_of_bank() {
    for attempts in [[ContendedAnswer, Silent, Silent], [Violated, Silent, Silent]] {
        let mock = MockDaliTransport::new();
        expect_attempts_at_3(&mock, 5, &attempts);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, 5, 0, 3, 1);

        assert_eq!(
            execution.error,
            Some(SemanticDaliError::OperationFailed(BUS_CONTENDED_MESSAGE)),
            "something answered at the offset, so its last silence does not end the bank"
        );
        assert_script_consumed(&transport);
    }
}

#[test]
fn clean_silences_end_the_bank_though_reads_between_them_crossed_traffic() {
    let mock = MockDaliTransport::new();
    expect_attempts_at_3(&mock, 5, &[Silent, BusBusy, ContendedSilence, Silent]);
    expect_pointer_check(&mock, 5, 0, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, 3, 1);

    assert_eq!(execution.error, None, "nothing ever answered there");
    assert!(execution.bytes.is_empty());
    assert_script_consumed(&transport);
}

#[test]
fn one_clean_silence_among_contended_reads_is_no_end_of_bank() {
    for attempts in [
        [Silent, BusBusy, BusBusy, BusBusy],
        [ContendedSilence, Silent, BusBusy, BusBusy],
    ] {
        let mock = MockDaliTransport::new();
        expect_attempts_at_3(&mock, 5, &attempts);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, 5, 0, 3, 1);

        assert_eq!(
            execution.error,
            Some(SemanticDaliError::OperationFailed(BUS_CONTENDED_MESSAGE)),
            "one silence may be a lost READ; the bus never let the others through"
        );
        assert_script_consumed(&transport);
    }
}

// IEC 62386-101 §8.2.5
#[test]
fn contention_seen_at_a_location_outranks_a_transport_error_there() {
    let attempts: [&[ReadAttempt]; 2] =
        [&[Violated, TransportFailed, TransportFailed, TransportFailed], &[BusBusy, TransportFailed, TransportFailed]];
    for attempts in attempts {
        let mock = MockDaliTransport::new();
        expect_attempts_at_3(&mock, 5, attempts);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, 5, 0, 3, 1);

        assert_eq!(
            execution.error,
            Some(SemanticDaliError::OperationFailed(BUS_CONTENDED_MESSAGE)),
            "another master showed itself there: {attempts:?}"
        );
        assert_script_consumed(&transport);
    }
}

// IEC 62386-102 §9.10.2, Table 8
#[test]
fn a_transport_error_among_silences_at_0x02_is_the_transport_error_not_contention() {
    let mock = MockDaliTransport::new();
    expect_attempts_at(&mock, (5, ALWAYS_ANSWERED_OFFSET as u8), &[TransportFailed, Silent, Silent, Silent]);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, ALWAYS_ANSWERED_OFFSET, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(TRANSPORT_FAILED)),
        "no frame of another master was seen, and the transport failed"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_failing_transport_is_named_over_an_earlier_silence() {
    let mock = MockDaliTransport::new();
    expect_attempts_at_3(&mock, 5, &[Silent, TransportFailed, TransportFailed, TransportFailed]);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, 5, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed("dali_transport_error"))
    );
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.2, Table 8
#[test]
fn a_silence_at_offset_2_is_a_lost_read_not_the_end_of_a_bank() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 0);
    expect_pointer_check(&mock, short, 0, Some(0));
    mock.expect_forward_frame_with_backward(read, Some(0x1C));
    mock.expect_forward_frame_with_backward(read, None);
    expect_pointer_check(&mock, short, 0, Some(2));
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 0, 2);
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 0, 2);
    mock.expect_forward_frame_with_backward(read, Some(0x01));
    expect_pointer_check(&mock, short, 0, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 0, 3);

    assert_eq!(
        execution.bytes,
        vec![0x1C, 0xFF, 0x01],
        "every implemented bank answers at 0x02, so its silences are lost READs, never the end"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

// IEC 62386-102 §9.10.2, Table 8
#[test]
fn a_silence_at_offset_2_through_the_whole_budget_is_an_unanswered_location_not_contention() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 2);
    expect_pointer_check(&mock, short, 0, Some(2));
    for attempt in 0..=MEMORY_READ_LOCATION_RETRIES {
        mock.expect_forward_frame_with_backward(read, None);
        if attempt < MEMORY_READ_LOCATION_RETRIES {
            expect_rearmed_chunk(&mock, short, 0, 2);
        }
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 2, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_LOCATION_UNANSWERED)),
        "every attempt was a clean silence, and no latched value began there"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_read_answered_during_foreign_traffic_is_read_again() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 3);
    expect_pointer_check(&mock, short, 0, Some(3));
    mock.expect_forward_frame_with_backward_contended(read, Some(0x55));
    expect_rearmed_chunk(&mock, short, 0, 3);
    mock.expect_forward_frame_with_backward(read, Some(0x06));
    expect_pointer_check(&mock, short, 0, Some(4));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.bytes,
        vec![0x06],
        "a foreign frame in the exchange may have moved the pointer the answer was read under"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_read_error_that_persists_at_one_location_is_returned() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 0, 3);
    expect_pointer_check(&mock, short, 0, Some(3));
    for attempt in 0..=MEMORY_READ_LOCATION_RETRIES {
        mock.expect_forward_frame_send_error(read);
        if attempt < MEMORY_READ_LOCATION_RETRIES {
            expect_rearmed_chunk(&mock, short, 0, 3);
        }
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed("dali_transport_error")),
        "a failing transport is named, not read as an end of bank"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_stale_bank_is_caught_by_the_pointer_readback_and_repaired() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_arm(&mock, short, 0, 0, (Some(1), Some(0)));
    expect_bank_read(&mock, short, 0, &[Some(0x03), None, Some(0x00)]);
    expect_bank_read(&mock, short, 0, &[Some(0x03), None, Some(0x00), Some(0x58)]);

    let (transport, mut controller) = setup_controller(mock);
    let mut published = Vec::new();
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::Identity,
        |plan, execution| published.push((plan.length, execution.bytes.clone())),
    );

    assert_eq!(result, Ok(()));
    assert_eq!(
        published,
        vec![(4, vec![0x03, 0xFF, 0x00, 0x58])],
        "the plan must be sized from the bank the gear confirmed"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_pointer_that_never_confirms_publishes_nothing() {
    let mock = MockDaliTransport::new();
    let short = 5;
    for answers in [(Some(1), Some(0)), (Some(0), Some(3)), (None, None)] {
        expect_arm(&mock, short, 0, 0, answers);
    }

    let (transport, mut controller) = setup_controller(mock);
    let mut published = 0;
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::Identity,
        |_, _| published += 1,
    );

    assert_eq!(
        result,
        Err(SemanticDaliError::OperationFailed(
            MEMORY_POINTER_UNCONFIRMED
        ))
    );
    assert_eq!(published, 0, "nothing may be published from an unproved pointer");
    assert_script_consumed(&transport);
}

#[test]
fn a_pointer_that_overran_the_read_returns_nothing() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_prepare(&mock, short, 1, 0);
    expect_pointer_check(&mock, short, 1, Some(0));
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    mock.expect_forward_frame_with_backward(read, Some(0x10));
    expect_pointer_check(&mock, short, 1, Some(2));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 0, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED))
    );
    assert!(
        execution.bytes.is_empty(),
        "misaligned bytes must not reach a caller"
    );
    assert_script_consumed(&transport);
}

#[test]
fn the_pointer_proof_shares_its_chunks_transaction() {
    let mock = MockDaliTransport::new();
    let short = 17;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 2);
    expect_pointer_check(&mock, short, 1, Some(2));
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    mock.expect_forward_frame_with_backward(read, Some(0x22));
    expect_pointer_check(&mock, short, 1, Some(4));

    let transport = Arc::new(Mutex::new(mock));
    let mut controller =
        DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    let execution = read_memory_bank(&mut controller, short, 1, 2, 2);

    assert_eq!(execution.error, None);
    let priorities = priorities_of(&transport.lock().expect("mock lock").sent_frame_settle_us());
    assert_eq!(
        priorities[4..8],
        [
            DaliPriority::Configuration,
            DaliPriority::Transaction,
            DaliPriority::Transaction,
            DaliPriority::Transaction,
        ],
        "the proof opens the chunk's transaction and the reads follow it at priority 1"
    );
    assert_script_consumed(&transport);
}

#[derive(Clone, Copy)]
enum ProofAnswer {
    Says(u8),
    Quiet,
    Garbled,
}

fn expect_proof_answer(mock: &MockDaliTransport, frame: u16, answer: ProofAnswer) {
    match answer {
        ProofAnswer::Says(value) => mock.expect_forward_frame_with_backward(frame, Some(value)),
        ProofAnswer::Quiet => mock.expect_forward_frame_with_backward(frame, None),
        ProofAnswer::Garbled => mock.expect_forward_frame_corrupted_in_window(frame),
    }
}

fn expect_proof(mock: &MockDaliTransport, short: u8, (bank, offset): (ProofAnswer, ProofAnswer)) {
    expect_proof_answer(mock, standard_frame(short, StandardCommand::QueryContentDtr1), bank);
    expect_proof_answer(mock, standard_frame(short, StandardCommand::QueryContentDtr0), offset);
}

// IEC 62386-101 §8.2.5
#[test]
fn a_later_proof_names_silence_and_a_violation_apart_from_a_moved_pointer() {
    let expectations = [
        ((Quiet, Says(7)), MEMORY_POINTER_UNCONFIRMED),
        ((Garbled, Says(7)), BUS_CONTENDED_MESSAGE),
        ((Garbled, Says(9)), MEMORY_MISALIGNED),
        ((Quiet, Garbled), BUS_CONTENDED_MESSAGE),
    ];
    for (proof, error) in expectations {
        let mock = MockDaliTransport::new();
        let short = 5;
        let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
        expect_prepare(&mock, short, 0, 3);
        expect_pointer_check(&mock, short, 0, Some(3));
        for value in [0x11, 0x22, 0x33, 0x44] {
            mock.expect_forward_frame_with_backward(read, Some(value));
        }
        expect_proof(&mock, short, proof);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, short, 0, 3, 6);

        assert_eq!(
            execution.error,
            Some(SemanticDaliError::OperationFailed(error)),
            "a wrong value outranks a violation, and a violation outranks silence"
        );
        assert!(execution.bytes.is_empty());
        assert_script_consumed(&transport);
    }
}

#[test]
fn a_closing_check_names_silence_and_a_violation() {
    let expectations = [
        ((Says(0), Garbled), BUS_CONTENDED_MESSAGE),
        ((Quiet, Says(4)), MEMORY_POINTER_UNCONFIRMED),
    ];
    for (proof, error) in expectations {
        let mock = MockDaliTransport::new();
        let short = 5;
        let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
        expect_prepare(&mock, short, 0, 3);
        expect_pointer_check(&mock, short, 0, Some(3));
        mock.expect_forward_frame_with_backward(read, Some(0x11));
        expect_proof(&mock, short, proof);

        let (transport, mut controller) = setup_controller(mock);
        let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

        assert_eq!(execution.error, Some(SemanticDaliError::OperationFailed(error)));
        assert_script_consumed(&transport);
    }
}

#[test]
fn an_arm_whose_proof_stays_violated_is_contended() {
    let mock = MockDaliTransport::new();
    let short = 5;
    for _ in 0..=BANK_ARM_RETRIES {
        mock.expect_forward_frame(special_frame(SpecialCommand::Dtr1(0)));
        mock.expect_forward_frame(special_frame(SpecialCommand::Dtr0(3)));
        expect_proof(&mock, short, (Garbled, Says(3)));
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(BUS_CONTENDED_MESSAGE))
    );
    assert_script_consumed(&transport);
}

// IEC 62386-101 §8.2.5
#[test]
fn an_arm_whose_proof_keeps_finding_a_moved_pointer_is_misaligned() {
    let mock = MockDaliTransport::new();
    let short = 5;
    for _ in 0..=BANK_ARM_RETRIES {
        mock.expect_forward_frame(special_frame(SpecialCommand::Dtr1(0)));
        mock.expect_forward_frame(special_frame(SpecialCommand::Dtr0(3)));
        expect_proof(&mock, short, (Says(0), Says(9)));
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
        "the gear answered every proof, with a pointer it was not given"
    );
    assert_script_consumed(&transport);
}

// IEC 62386-101 §8.2.5
// IEC 62386-102 §9.10.4
#[test]
fn a_chunk_whose_proof_finds_a_moved_pointer_after_every_re_arm_is_misaligned() {
    let mock = MockDaliTransport::new();
    let short = 5;
    for _ in 0..=BANK_ARM_RETRIES {
        expect_prepare(&mock, short, 0, 3);
        expect_pointer_check(&mock, short, 0, Some(9));
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 0, 3, 1);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
        "the last proof moved, so the read ends on a moved pointer, not on silence"
    );
    assert_script_consumed(&transport);
}

const FOREIGN_BANK: u8 = 7;
const FOREIGN_OFFSET: u8 = 0x30;

fn expect_foreign_bank(mock: &MockDaliTransport, short: u8, offset: u8) {
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr1),
        Some(FOREIGN_BANK),
    );
    mock.expect_forward_frame_with_backward(
        standard_frame(short, StandardCommand::QueryContentDtr0),
        Some(offset),
    );
}

#[test]
fn a_foreign_bank_before_the_first_chunk_rearms_the_pointer() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 2);
    expect_foreign_bank(&mock, short, 2);
    expect_prepare(&mock, short, 1, 2);
    expect_pointer_check(&mock, short, 1, Some(2));
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    expect_pointer_check(&mock, short, 1, Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 2, 1);

    assert_eq!(execution.bytes, vec![0x11], "the byte comes from the bank that was asked for");
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_foreign_bank_before_a_later_chunk_refuses_the_read() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 3);
    expect_pointer_check(&mock, short, 1, Some(3));
    for value in [0x11, 0x22, 0x33, 0x44] {
        mock.expect_forward_frame_with_backward(read, Some(value));
    }
    expect_foreign_bank(&mock, short, 7);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 3, 6);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED)),
        "a chunk read from an unproved bank is not a result"
    );
    assert!(execution.bytes.is_empty(), "the chunk before the refusal may be another bank's");
    assert_script_consumed(&transport);
}

#[test]
fn a_foreign_bank_inside_the_last_chunk_is_caught_by_the_closing_check() {
    let mock = MockDaliTransport::new();
    let short = 5;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 1, 2);
    expect_pointer_check(&mock, short, 1, Some(2));
    mock.expect_forward_frame_with_backward(read, Some(0x11));
    mock.expect_forward_frame_with_backward(read, Some(0x22));
    expect_foreign_bank(&mock, short, 4);

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 1, 2, 2);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_MISALIGNED))
    );
    assert!(execution.bytes.is_empty(), "bytes of another bank must not reach a caller");
    assert_script_consumed(&transport);
}

#[test]
fn a_chunk_holding_one_value_wider_than_the_budget_is_an_exempt_unit() {
    let mock = MockDaliTransport::new();
    let short = 3;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 202, 0x05);
    expect_pointer_check(&mock, short, 202, Some(0x05));
    for _ in 0..6 {
        mock.expect_forward_frame_with_backward(read, Some(0x01));
    }
    expect_pointer_check(&mock, short, 202, Some(0x0B));

    let transport = Arc::new(Mutex::new(mock));
    let every_call_a_breach = Box::new(AdvancingClock::new(TRANSACTION_BUDGET_BREACH_MS));
    let mut controller = DaliController::new(Arc::clone(&transport), every_call_a_breach);
    let counters = wire_counters(&mut controller);
    let execution = read_memory_bank(&mut controller, short, 202, 0x05, 6);

    assert_eq!(execution.error, None);
    assert_eq!(
        counters.transaction_should_exceedances.load(Ordering::Relaxed),
        1,
        "the proof and a six-byte latch outgrow 400 ms as one unit the latch makes indivisible"
    );
    assert_script_consumed(&transport);
}

const TRANSACTION_BUDGET_BREACH_MS: u64 = 401;

#[test]
fn a_complete_bank0_read_is_published_and_last_bank_zero_ends_the_preset() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_bank_read(&mock, short, 0, &[Some(0x03), None, Some(0x00)]);
    expect_bank_read(&mock, short, 0, &[Some(0x03), None, Some(0x00), Some(0x58)]);

    let (transport, mut controller) = setup_controller(mock);
    let mut published = 0;
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::Identity,
        |_, _| published += 1,
    );

    assert_eq!(result, Ok(()));
    assert_eq!(published, 1, "bank 0 published; last_bank 0 means no bank 1");
    assert_script_consumed(&transport);
}

#[test]
fn a_bank_that_ends_early_publishes_the_short_read() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_bank_read(&mock, short, 0, &[Some(0x03), None, Some(0x00)]);
    expect_short_bank_read(&mock, short, 0, &[0x03, 0xFF, 0x00], Some(3));

    let (transport, mut controller) = setup_controller(mock);
    let mut published = Vec::new();
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::Identity,
        |plan, execution| published.push((plan.length, execution.bytes.clone())),
    );

    assert_eq!(result, Ok(()));
    assert_eq!(
        published,
        vec![(4, vec![0x03, 0xFF, 0x00])],
        "the gear's own end of bank is a result, not a failure"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_header_that_over_reports_the_bank_length_no_longer_fails_the_sweep() {
    let mock = MockDaliTransport::new();
    let short = 1;
    let real: Vec<u8> = (0..29).map(|i| 0xA0 + i as u8).collect();
    expect_bank_read(&mock, short, 0, &[Some(31), None, Some(1)]);
    expect_short_bank_read(&mock, short, 0, &real, Some(29));
    expect_bank_read(&mock, short, 1, &[Some(0x02)]);
    expect_bank_read(&mock, short, 1, &[Some(0x02), None, Some(0x77)]);

    let (transport, mut controller) = setup_controller(mock);
    let mut published = Vec::new();
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::All,
        |plan, execution| published.push((plan.bank, plan.length, execution.bytes.len())),
    );

    assert_eq!(result, Ok(()));
    assert_eq!(
        published,
        vec![(0, 32, 29), (1, 3, 3)],
        "the 29 bytes the gear answered are kept, and bank 1 is reached"
    );
    assert_script_consumed(&transport);
}

#[test]
fn a_last_bank_byte_that_over_reports_ends_at_the_first_absent_bank() {
    let mock = MockDaliTransport::new();
    let short = 1;
    expect_bank_read(&mock, short, 0, &[Some(0x02), None, Some(255)]);
    expect_bank_read(&mock, short, 0, &[Some(0x02), None, Some(255)]);
    expect_bank_read(&mock, short, 1, &[Some(0x01)]);
    expect_bank_read(&mock, short, 1, &[Some(0x01), None]);
    expect_short_bank_read(&mock, short, 2, &[], Some(0));

    let (transport, mut controller) = setup_controller(mock);
    let mut banks = Vec::new();
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::All,
        |plan, _| banks.push(plan.bank),
    );

    assert_eq!(result, Ok(()));
    assert_eq!(banks, vec![0, 1], "255 banks are not walked; the gear ends it");
    assert_script_consumed(&transport);
}

#[test]
fn a_gear_that_declines_bank_zero_entirely_is_an_error() {
    let mock = MockDaliTransport::new();
    let short = 5;
    expect_short_bank_read(&mock, short, 0, &[], Some(0));

    let (transport, mut controller) = setup_controller(mock);
    let mut published = 0;
    let result = execute_memory_bank_preset(
        &mut controller,
        short,
        MemoryBankReadPreset::Identity,
        |_, _| published += 1,
    );

    assert_eq!(
        result,
        Err(SemanticDaliError::OperationFailed(
            "memory_bank_last_address_missing"
        ))
    );
    assert_eq!(published, 0);
    assert_script_consumed(&transport);
}

#[test]
fn a_reread_inside_a_latched_value_restarts_it_from_its_first_byte() {
    let mock = MockDaliTransport::new();
    let short = 3;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 202, 0x05);
    expect_pointer_check(&mock, short, 202, Some(0x05));
    mock.expect_forward_frame_with_backward(read, Some(0xAA));
    mock.expect_forward_frame_with_backward(read, Some(0xAA));
    mock.expect_forward_frame_with_backward(read, None);
    expect_rearmed_chunk(&mock, short, 202, 0x05);
    for _ in 0..6 {
        mock.expect_forward_frame_with_backward(read, Some(0x01));
    }
    expect_pointer_check(&mock, short, 202, Some(0x0B));

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 202, 0x05, 6);

    assert_eq!(
        execution.bytes,
        vec![0x01; 6],
        "every byte must come from ONE latch: the 0xAA pair is the discarded snapshot"
    );
    assert_eq!(execution.error, None);
    assert_script_consumed(&transport);
}

#[test]
fn a_latched_value_that_never_completes_fails_rather_than_stitching() {
    let mock = MockDaliTransport::new();
    let short = 3;
    let read = short_raw_query_frame(short_address(short), READ_MEMORY_LOCATION_OPCODE);
    expect_prepare(&mock, short, 202, 0x05);
    expect_pointer_check(&mock, short, 202, Some(0x05));
    for attempt in 0..=MEMORY_READ_LOCATION_RETRIES {
        mock.expect_forward_frame_with_backward(read, Some(0xAA));
        mock.expect_forward_frame_with_backward(read, Some(0xAA));
        mock.expect_forward_frame_with_backward(read, None);
        if attempt < MEMORY_READ_LOCATION_RETRIES {
            expect_rearmed_chunk(&mock, short, 202, 0x05);
        }
    }

    let (transport, mut controller) = setup_controller(mock);
    let execution = read_memory_bank(&mut controller, short, 202, 0x05, 6);

    assert_eq!(
        execution.error,
        Some(SemanticDaliError::OperationFailed(MEMORY_LATCH_LOST))
    );
    assert_script_consumed(&transport);
}

#[test]
fn rom_banks_keep_the_flat_chunk_budget() {
    assert_eq!(chunk_len(0, 3, 24, MEMORY_READ_CHUNK), MEMORY_READ_CHUNK);
    assert_eq!(chunk_len(1, 3, 24, MEMORY_READ_CHUNK), MEMORY_READ_CHUNK);
    assert_eq!(
        chunk_len(202, 0x05, 11, MEMORY_READ_CHUNK),
        6,
        "a latched value wider than the budget goes in one chunk"
    );
}

#[test]
fn part251_numeric_values_are_never_split_across_chunks() {
    let last = 0xC9u16;
    let mut boundaries = vec![];
    let mut offset = 0u16;
    while offset <= last {
        boundaries.push(offset);
        let taken = chunk_len(1, offset, last + 1 - offset, MEMORY_READ_CHUNK);
        assert!(taken > 0, "no progress at {offset:#04x}");
        offset += taken;
    }
    for field in part251::BANK_LUMINAIRE_INFO_MAP {
        let start = u16::from(field.offset);
        let width = field.width.bytes() as u16;
        if width == 1 {
            continue;
        }
        let crossed = boundaries
            .iter()
            .any(|b| *b > start && *b < start + width);
        assert!(!crossed, "field at {start:#04x} split across a chunk");
    }

    assert_eq!(
        chunk_len(1, u16::from(part251::LUMINAIRE_IDENTIFICATION.offset), 60, MEMORY_READ_CHUNK),
        MEMORY_READ_CHUNK
    );
}
