use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_contracts::msg::{
    MANUAL_CONFIG_WRITTEN_103, MANUAL_CONFIG_WRITTEN_3XX, MANUAL_CONFIG_WRITTEN_FEATURE,
};
use dali2rust_dali_runtime::runtime::controller::DaliController;
use dali2rust_dali_runtime::runtime::executor::dev103_manual::{
    set_manual_config_verified, ManualConfigBytes, ManualConfigProof, ManualConfigScope,
    MANUAL_CONFIG_NOT_SUPPORTED, MANUAL_CONFIG_UNANSWERED, MANUAL_CONFIG_WOULD_UNADDRESS,
};
use dali2rust_dali_runtime::runtime::executor::helpers::{
    VERIFY_FAILED_MESSAGE, VERIFY_UNANSWERED_MESSAGE,
};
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

// IEC 62386-333 §9.4.5.2
#[test]
fn releasing_the_short_address_is_refused_only_while_the_device_holds_it() {
    let held = [(DEVICE_CAPABILITY, 0x1F), (DEVICE_HELD, 0x03)];
    let (proof, frames) = write(DEVICE, only_103(0x02), &held);
    assert_eq!(refusal(&proof), MANUAL_CONFIG_WOULD_UNADDRESS);
    assert_eq!((proof.touched, frames), (0, vec![DEVICE_CAPABILITY, DEVICE_HELD]));

    let (unknown, frames) = write(DEVICE, only_103(0x02), &[(DEVICE_CAPABILITY, 0x1F)]);
    assert_eq!(refusal(&unknown), MANUAL_CONFIG_UNANSWERED, "an unread byte is not a released one");
    assert!(!frames.contains(&DEVICE_SET));

    let (kept, frames) = write(DEVICE, only_103(0x03), &[(DEVICE_CAPABILITY, 0x1F), (DTR0_READ, 0x03), (DEVICE_HELD, 0x03)]);
    assert_eq!(kept.outcome, Ok(()));
    let expected = [DEVICE_CAPABILITY, dtr0(0x03), DTR0_READ, DEVICE_SET, DEVICE_SET, DEVICE_HELD];
    assert_eq!(frames, expected, "a value that keeps the bit asks nothing more");
}

#[test]
fn a_device_already_on_the_bus_for_its_address_may_be_written_without_the_bit() {
    let script = |held: u8| [(DEVICE_CAPABILITY, 0x1F), (DEVICE_HELD, held), (DTR0_READ, 0x00)];
    let (proof, frames) = write(DEVICE, only_103(0x00), &script(0x00));
    assert_eq!(proof.outcome, Ok(()));
    assert_eq!(frames.iter().filter(|frame| **frame == DEVICE_SET).count(), 2);
}

const SIM_SWITCH_SHORT: u8 = 1;

#[test]
fn a_stateful_unit_hands_its_variables_back_and_keeps_its_address() {
    let transport = Arc::new(Mutex::new(SimDaliTransport::demo_bus()));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StoppedClock::at(0)));
    let instance = ManualConfigScope::Instance(2);
    let wanted = ManualConfigBytes { part_103: Some(0x20), part_3xx: Some(0), feature: None };

    let proof = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, instance, wanted);
    assert_eq!(proof.outcome, Ok(()));
    assert_eq!((proof.seen.part_103, proof.seen.part_3xx), (Some(0x20), Some(0)));

    let beyond = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, instance, only_103(0x08));
    assert_eq!(refusal(&beyond), MANUAL_CONFIG_NOT_SUPPORTED);

    let release = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, DEVICE, only_103(0x18));
    assert_eq!(refusal(&release), MANUAL_CONFIG_WOULD_UNADDRESS);
    let kept = set_manual_config_verified(&mut controller, SIM_SWITCH_SHORT, DEVICE, only_103(0x01));
    assert_eq!((kept.outcome, kept.seen.part_103), (Ok(()), Some(0x01)));
}
