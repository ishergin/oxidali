use dali2rust_adapters::dali::transport::mock::{GearFade, MockDaliTransport};
use dali2rust_contracts::msg::{ErrorCode, FadeWrite, NO_EXTENDED_FADE_TIME};
use dali2rust_domain::dali::commands::DaliCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;

use crate::runtime::executor::attributes::{write_short_attributes, WriteAttributesExecution};
use crate::runtime::executor::helpers::{
    SemanticDaliError, VERIFY_FAILED_MESSAGE, VERIFY_UNANSWERED_MESSAGE,
};
use crate::runtime::executor::test_helpers::shared::{setup_controller, short_address};

const SHORT: u8 = 9;
const FIRST_QUERY: u16 = 0x90;
const OPCODE: u16 = 0xFF;
const HELD: GearFade = GearFade { time_and_rate: 0x37, extended: Some(0x00), keeps_its_own: false, is_silent: false };
const WITHOUT: GearFade = GearFade { extended: None, ..HELD };
const SMOOTH: FadeWrite = FadeWrite { fade_time_ms: Some(0), extended_fade_time_ms: Some(300), fade_rate: None };

struct Written {
    execution: WriteAttributesExecution,
    held: GearFade,
    told: Vec<u16>,
    asked: usize,
}

fn question(command: StandardCommand) -> u16 {
    DaliCommand::Standard { address: short_address(SHORT), command }.to_forward_frame().raw()
}

fn write_after(script: impl FnOnce(&MockDaliTransport), held: GearFade, fade: FadeWrite) -> Written {
    let mock = MockDaliTransport::new();
    mock.hold_fade(SHORT, held);
    script(&mock);
    let (transport, mut controller) = setup_controller(mock);
    let FadeWrite { fade_time_ms, extended_fade_time_ms, fade_rate } = fade;
    let execution = write_short_attributes(
        &mut controller, SHORT, fade_time_ms, fade_rate, None, None, extended_fade_time_ms, (None, None), (None, None), None, None,
        Default::default(),
    );
    let mock = transport.lock().expect("transport");
    let is_question = |frame: &u16| (FIRST_QUERY..=OPCODE).contains(&(frame & OPCODE));
    let (asked, told): (Vec<u16>, Vec<u16>) = mock.sent_frames().into_iter().partition(is_question);
    Written { execution, held: mock.held_fade(SHORT).expect("held"), told, asked: asked.len() }
}

fn write(held: GearFade, fade: FadeWrite) -> Written {
    write_after(|_| {}, held, fade)
}

fn failed(message: &'static str) -> Option<SemanticDaliError> {
    Some(SemanticDaliError::OperationFailed(message))
}

#[test]
fn a_zero_fade_time_goes_after_the_extended_one_it_brings_into_force() {
    let written = write(HELD, SMOOTH);
    assert_eq!(written.told, [0xA312, 0x1330, 0x1330, 0xA300, 0x132E, 0x132E]);
    assert_eq!((written.held.time_and_rate, written.held.extended), (0x07, Some(0x12)));
    assert_eq!(written.execution.error, None);
    let confirmed = written.execution.confirmed;
    assert_eq!((confirmed.fade_time_ms, confirmed.extended_fade_time_ms), (Some(0), Some(300)));
}

#[test]
fn a_fade_time_goes_before_the_extended_one_it_puts_out_of_force() {
    let written = write(HELD, FadeWrite { fade_time_ms: Some(1_000), ..SMOOTH });
    assert_eq!(written.told, [0xA302, 0x132E, 0x132E, 0xA312, 0x1330, 0x1330]);
    assert_eq!((written.held.time_and_rate, written.held.extended), (0x27, Some(0x12)));
}

#[test]
fn a_fade_time_stays_when_the_extended_one_is_not_confirmed() {
    let written = write(GearFade { keeps_its_own: true, ..HELD }, SMOOTH);
    assert!(!written.told.contains(&0x132E), "{:04X?}", written.told);
    assert_eq!(written.execution.confirmed.fade_time_ms, None);
    assert!(written.execution.refused);
    assert_eq!(written.execution.error, failed(VERIFY_FAILED_MESSAGE), "a value that was asked for and never sent is no success");
}

#[test]
fn a_gear_without_the_extended_fade_time_is_told_neither_of_the_two() {
    let written = write(WITHOUT, SMOOTH);
    assert_eq!((written.told.len(), written.held), (0, WITHOUT));
    assert_eq!(written.asked, 4, "the silence is asked about twice, each time beside a question it answers");
    let error = written.execution.error.expect("the cause");
    assert_eq!((error, error.code()), (failed(NO_EXTENDED_FADE_TIME).expect("it"), ErrorCode::UnsupportedCapability));
}

#[test]
fn a_gear_without_the_extended_fade_time_still_takes_the_rest() {
    let written = write(WITHOUT, FadeWrite { fade_time_ms: Some(1_000), extended_fade_time_ms: Some(300), fade_rate: Some(9) });
    assert_eq!(written.told, [0xA302, 0x132E, 0x132E, 0xA309, 0x132F, 0x132F]);
    assert_eq!(written.execution.error, failed(NO_EXTENDED_FADE_TIME));
}

#[test]
fn no_extended_fade_time_at_all_is_what_such_a_gear_already_has() {
    let none = FadeWrite { extended_fade_time_ms: Some(0), ..SMOOTH };
    let written = write(WITHOUT, none);
    assert_eq!(written.told, [0xA300, 0x132E, 0x132E]);
    assert_eq!((written.execution.error, written.execution.confirmed.fade_time_ms), (None, Some(0)));
}

#[test]
fn an_answer_missed_once_is_not_the_lack_of_an_extended_fade_time() {
    let missed = |mock: &MockDaliTransport| {
        mock.expect_forward_frame_with_backward(question(StandardCommand::QueryExtendedFadeTime), None);
    };
    let written = write_after(missed, HELD, SMOOTH);
    assert_eq!((written.held.extended, written.execution.error), (Some(0x12), None));
}

#[test]
fn an_answer_that_cannot_be_read_is_still_an_answer() {
    let garbled = |mock: &MockDaliTransport| {
        mock.expect_forward_frame_corrupted_in_window(question(StandardCommand::QueryExtendedFadeTime));
    };
    let written = write_after(garbled, HELD, SMOOTH);
    assert_eq!((written.held.extended, written.execution.error), (Some(0x12), None));
}

#[test]
fn a_silent_gear_is_told_nothing_and_named_silent() {
    let written = write(GearFade { is_silent: true, ..HELD }, FadeWrite { fade_rate: Some(9), ..SMOOTH });
    assert_eq!((written.told.len(), written.asked), (0, 2));
    assert_eq!(written.execution.error, failed(VERIFY_UNANSWERED_MESSAGE));
}

#[test]
fn a_value_the_gear_refuses_is_told_before_the_one_it_lacks() {
    let written = write(GearFade { keeps_its_own: true, ..WITHOUT }, FadeWrite { fade_rate: Some(9), ..SMOOTH });
    assert_eq!(written.execution.failing_a_refusal(true).error, failed(VERIFY_FAILED_MESSAGE));
}
