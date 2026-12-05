use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_contracts::msg::{
    MANUAL_CONFIG_WRITTEN_103, MANUAL_CONFIG_WRITTEN_3XX, MANUAL_CONFIG_WRITTEN_FEATURE,
};
use dali2rust_dali_runtime::runtime::controller::DaliController;
use dali2rust_dali_runtime::runtime::executor::dev103_manual::{
    set_manual_config_verified, ManualConfigBytes, ManualConfigProof, ManualConfigScope,
    MANUAL_CONFIG_NOT_SUPPORTED, MANUAL_CONFIG_UNANSWERED, MANUAL_CONFIG_WOULD_READDRESS,
    MANUAL_CONFIG_WOULD_UNADDRESS,
};
use dali2rust_dali_runtime::runtime::executor::dev103::set_event_priority_verified;
use dali2rust_dali_runtime::runtime::executor::helpers::{
    VERIFY_FAILED_MESSAGE, VERIFY_UNANSWERED_MESSAGE,
};
use dali2rust_platform::dali::TransferOutcome;
use dali2rust_test_support::StoppedClock;

const SHORT: u8 = 0;
const INSTANCE: ManualConfigScope = ManualConfigScope::Instance(0);
const DEVICE: ManualConfigScope = ManualConfigScope::Device;

const DTR0_READ: [u8; 3] = [0x01, 0xFE, 0x36];
const INSTANCE_CAPABILITY_103: [u8; 3] = [0x01, 0x20, 0x0C];
const INSTANCE_CAPABILITY_3XX: [u8; 3] = [0x01, 0x20, 0x0D];
const INSTANCE_SET_103: [u8; 3] = [0x01, 0x20, 0x00];
const INSTANCE_SET_3XX: [u8; 3] = [0x01, 0x20, 0x01];
const INSTANCE_HELD_103: [u8; 3] = [0x01, 0x20, 0x0E];
const INSTANCE_HELD_3XX: [u8; 3] = [0x01, 0x20, 0x0F];
const DEVICE_CAPABILITY: [u8; 3] = [0x01, 0xFC, 0x0C];
const DEVICE_SET: [u8; 3] = [0x01, 0xFC, 0x00];
const DEVICE_HELD: [u8; 3] = [0x01, 0xFC, 0x0E];

const fn dtr0(value: u8) -> [u8; 3] {
    [0xC1, 0x30, value]
}

const fn only_103(value: u8) -> ManualConfigBytes {
    ManualConfigBytes { part_103: Some(value), part_3xx: None, feature: None }
}

fn write(
    scope: ManualConfigScope,
    wanted: ManualConfigBytes,
    answers: &[([u8; 3], u8)],
) -> (ManualConfigProof, Vec<[u8; 3]>) {
    let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    for (frame, answer) in answers {
        transport.lock().expect("mock lock").script_frame24_answer(*frame, *answer);
    }
    let proof = set_manual_config_verified(&mut controller, SHORT, scope, wanted);
    let frames = transport.lock().expect("mock lock").sent_frames24();
    (proof, frames)
}

fn refusal(proof: &ManualConfigProof) -> &'static str {
    proof.outcome.expect_err("the write is refused").message()
}

// IEC 62386-333 §11.11.1
#[test]
fn a_part_is_written_as_capability_dtr0_proof_pair_and_read_back() {
    let answers = [(INSTANCE_CAPABILITY_103, 0x7F), (DTR0_READ, 0x08), (INSTANCE_HELD_103, 0x08)];
    let (proof, frames) = write(INSTANCE, only_103(0x08), &answers);
    assert_eq!(proof.outcome, Ok(()));
    assert_eq!((proof.touched, proof.seen), (MANUAL_CONFIG_WRITTEN_103, only_103(0x08)));
    let expected =
        [INSTANCE_CAPABILITY_103, dtr0(0x08), DTR0_READ, INSTANCE_SET_103, INSTANCE_SET_103, INSTANCE_HELD_103];
    assert_eq!(frames, expected);
}

#[test]
fn a_bit_the_device_cannot_hold_is_refused_before_dtr0() {
    for (capability, value) in [(0x07, 0x08), (0x00, 0x01), (0x7E, 0x7F)] {
        let (proof, frames) = write(INSTANCE, only_103(value), &[(INSTANCE_CAPABILITY_103, capability)]);
        assert_eq!(refusal(&proof), MANUAL_CONFIG_NOT_SUPPORTED, "capability {capability:#04X}");
        assert_eq!((proof.touched, frames), (0, vec![INSTANCE_CAPABILITY_103]));
    }
}

#[test]
fn handing_every_variable_back_needs_no_capability_bit() {
    let answers = [(INSTANCE_CAPABILITY_103, 0x00), (DTR0_READ, 0x00), (INSTANCE_HELD_103, 0x00)];
    let (proof, _) = write(INSTANCE, only_103(0x00), &answers);
    assert_eq!(proof.outcome, Ok(()));
}

#[test]
fn a_capability_nobody_answered_or_outside_its_table_sends_nothing() {
    let (silent, frames) = write(INSTANCE, only_103(0), &[]);
    assert_eq!(refusal(&silent), MANUAL_CONFIG_UNANSWERED);
    assert_eq!(frames, [INSTANCE_CAPABILITY_103]);

    for (scope, question, reserved) in [(INSTANCE, INSTANCE_CAPABILITY_103, 0x80), (DEVICE, DEVICE_CAPABILITY, 0x20)] {
        let (garbled, frames) = write(scope, only_103(0), &[(question, reserved)]);
        assert_eq!(refusal(&garbled), VERIFY_FAILED_MESSAGE, "capability {reserved:#04X}");
        assert_eq!((garbled.touched, frames), (0, vec![question]));
    }
}

#[test]
fn a_dtr0_that_did_not_take_the_value_keeps_the_pair_off_the_wire() {
    let answers = [(INSTANCE_CAPABILITY_103, 0x7F), (DTR0_READ, 0x55)];
    let (proof, frames) = write(INSTANCE, only_103(0x08), &answers);
    assert_eq!(refusal(&proof), VERIFY_FAILED_MESSAGE);
    assert_eq!(proof.touched, 0, "no pair left, so the record keeps what it holds");
    assert!(!frames.contains(&INSTANCE_SET_103));
}

#[test]
fn a_pair_nobody_read_back_leaves_the_part_unknown() {
    let answers = [(INSTANCE_CAPABILITY_103, 0x7F), (DTR0_READ, 0x00)];
    let (proof, _) = write(INSTANCE, only_103(0x00), &answers);
    assert_eq!(refusal(&proof), VERIFY_UNANSWERED_MESSAGE);
    assert_eq!((proof.touched, proof.seen.part_103), (MANUAL_CONFIG_WRITTEN_103, None));
}

#[test]
fn a_byte_the_device_did_not_take_fails_and_carries_what_it_holds() {
    let answers = [(INSTANCE_CAPABILITY_103, 0x7F), (DTR0_READ, 0x00), (INSTANCE_HELD_103, 0x08)];
    let (proof, _) = write(INSTANCE, only_103(0x00), &answers);
    assert_eq!(refusal(&proof), VERIFY_FAILED_MESSAGE);
    assert_eq!((proof.touched, proof.seen.part_103), (MANUAL_CONFIG_WRITTEN_103, Some(0x08)));

    let reserved = [(INSTANCE_CAPABILITY_103, 0x7F), (DTR0_READ, 0x00), (INSTANCE_HELD_103, 0x80)];
    let (proof, _) = write(INSTANCE, only_103(0x00), &reserved);
    assert_eq!(refusal(&proof), VERIFY_FAILED_MESSAGE);
    assert_eq!(proof.seen.part_103, None, "a byte outside Table 6 is not a value");
}

// IEC 62386-101 §9.2
#[test]
fn a_pair_destroyed_on_the_wire_counts_even_when_the_rerun_stops_before_its_own() {
    let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    for outcome in [
        TransferOutcome::Answer(0x7F),
        TransferOutcome::NoAnswer,
        TransferOutcome::Answer(0x00),
        TransferOutcome::NoAnswer,
        TransferOutcome::Collision,
        TransferOutcome::NoAnswer,
        TransferOutcome::Answer(0x55),
    ] {
        transport.lock().expect("mock lock").script_frame24_outcome(outcome);
    }
    let proof = set_manual_config_verified(&mut controller, SHORT, INSTANCE, only_103(0x00));
    assert_eq!(refusal(&proof), VERIFY_FAILED_MESSAGE);
    assert_eq!((proof.touched, proof.seen.part_103), (MANUAL_CONFIG_WRITTEN_103, None));
    let frames = transport.lock().expect("mock lock").sent_frames24();
    let expected = [
        INSTANCE_CAPABILITY_103, dtr0(0x00), DTR0_READ, INSTANCE_SET_103, INSTANCE_SET_103, dtr0(0x00), DTR0_READ,
    ];
    assert_eq!(frames, expected);
}

#[test]
fn the_device_has_no_3xx_byte_and_none_is_sent() {
    let wanted = ManualConfigBytes { part_103: None, part_3xx: Some(0), feature: None };
    let (proof, frames) = write(DEVICE, wanted, &[]);
    assert_eq!((proof.outcome, proof.touched), (Ok(()), 0));
    assert_eq!(frames, Vec::<[u8; 3]>::new());
}

#[test]
fn a_failed_part_stops_the_parts_after_it() {
    let wanted = ManualConfigBytes { part_103: Some(0), part_3xx: Some(0), feature: Some(0) };
    let answers = [
        (INSTANCE_CAPABILITY_103, 0x7F),
        (DTR0_READ, 0x00),
        (INSTANCE_HELD_103, 0x00),
        (INSTANCE_CAPABILITY_3XX, 0x0F),
        (INSTANCE_HELD_3XX, 0x04),
    ];
    let (proof, frames) = write(INSTANCE, wanted, &answers);
    assert_eq!(refusal(&proof), VERIFY_FAILED_MESSAGE);
    assert_eq!(proof.touched, MANUAL_CONFIG_WRITTEN_103 | MANUAL_CONFIG_WRITTEN_3XX);
    assert_eq!(proof.touched & MANUAL_CONFIG_WRITTEN_FEATURE, 0);
    assert_eq!((proof.seen.part_103, proof.seen.part_3xx), (Some(0), Some(4)));
    assert_eq!(frames.iter().filter(|frame| **frame == INSTANCE_SET_3XX).count(), 2);
    assert!(!frames.contains(&[0x01, 0x20, 0x09]), "the feature part is never asked");
}

// IEC 62386-333 §9.4.3.4, §9.4.5.2
#[test]
fn a_write_never_moves_the_short_address_bit() {
    let refused = [
        (0x03, 0x02, MANUAL_CONFIG_WOULD_UNADDRESS, "released, the address becomes MASK"),
        (0x01, 0x00, MANUAL_CONFIG_WOULD_UNADDRESS, "handing everything back releases it too"),
        (0x02, 0x03, MANUAL_CONFIG_WOULD_READDRESS, "taken, the address becomes what the device's own means say"),
        (0x00, 0x01, MANUAL_CONFIG_WOULD_READDRESS, "the bit alone"),
    ];
    for (held, value, message, why) in refused {
        let (proof, frames) = write(DEVICE, only_103(value), &[(DEVICE_CAPABILITY, 0x1F), (DEVICE_HELD, held)]);
        assert_eq!(refusal(&proof), message, "{why}");
        assert_eq!((proof.touched, frames), (0, vec![DEVICE_CAPABILITY, DEVICE_HELD]), "{why}");
    }
}

#[test]
fn a_device_byte_nobody_could_read_is_not_written() {
    let (unknown, frames) = write(DEVICE, only_103(0x02), &[(DEVICE_CAPABILITY, 0x1F)]);
    assert_eq!(refusal(&unknown), MANUAL_CONFIG_UNANSWERED, "an unread byte is not a released one");
    assert!(!frames.contains(&DEVICE_SET));

    let (reserved, frames) = write(DEVICE, only_103(0x02), &[(DEVICE_CAPABILITY, 0x1F), (DEVICE_HELD, 0x22)]);
    assert_eq!(refusal(&reserved), VERIFY_FAILED_MESSAGE, "a byte outside Table 5 says nothing about bit 0");
    assert!(!frames.contains(&DEVICE_SET));
}

#[test]
fn a_device_write_that_leaves_the_short_address_bit_alone_goes_out() {
    for (held, value) in [(0x1F, 0x01), (0x03, 0x03), (0x1E, 0x00), (0x00, 0x1E)] {
        let answers = [(DEVICE_CAPABILITY, 0x1F), (DEVICE_HELD, held), (DTR0_READ, value)];
        let (proof, frames) = write(DEVICE, only_103(value), &answers);
        let expected =
            [DEVICE_CAPABILITY, DEVICE_HELD, dtr0(value), DTR0_READ, DEVICE_SET, DEVICE_SET, DEVICE_HELD];
        assert_eq!(frames, expected, "held {held:#04X} → {value:#04X}");
        let landed = held == value;
        assert_eq!(proof.outcome.is_ok(), landed, "the static read-back still says {held:#04X}");
        assert_eq!(proof.touched, MANUAL_CONFIG_WRITTEN_103);
    }
}

const SIM_SWITCH_SHORT: u8 = 1;
const SIM_INSTANCE: u8 = 2;
const PRIORITY_HELD_LOCALLY: u8 = 0x10;

// IEC 62386-333 §9.4.5.1
#[test]
fn a_stateful_unit_discards_a_write_until_the_variable_is_handed_back() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    let instance = ManualConfigScope::Instance(SIM_INSTANCE);

    let discarded = set_event_priority_verified(&mut controller, SIM_SWITCH_SHORT, SIM_INSTANCE, 4);
    assert_eq!(discarded.expect_err("held locally").message(), VERIFY_FAILED_MESSAGE);

    let beyond = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, instance, only_103(0x08));
    assert_eq!(refusal(&beyond), MANUAL_CONFIG_NOT_SUPPORTED);
    let kept = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, instance, only_103(PRIORITY_HELD_LOCALLY));
    assert_eq!((kept.outcome, kept.seen.part_103), (Ok(()), Some(PRIORITY_HELD_LOCALLY)));

    let wanted = ManualConfigBytes { part_103: Some(0), part_3xx: Some(0), feature: None };
    let proof = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, instance, wanted);
    assert_eq!(proof.outcome, Ok(()));
    assert_eq!((proof.seen.part_103, proof.seen.part_3xx), (Some(0), Some(0)));
    set_event_priority_verified(&mut controller, SIM_SWITCH_SHORT, SIM_INSTANCE, 4).expect("on the bus again");

    let device = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, DEVICE, only_103(0x00));
    assert_eq!((device.outcome, device.seen.part_103), (Ok(()), Some(0x00)));
}
