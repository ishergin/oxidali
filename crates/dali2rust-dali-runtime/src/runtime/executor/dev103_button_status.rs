use dali2rust_contracts::msg::ButtonAnswer;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::dev103::bus_unit::{tells_a_power_cycle, STATUS_POWER_CYCLE_SEEN};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command};
use dali2rust_domain::dali::pres::DaliResponse;
use dali2rust_domain::registry::DEFAULT_CONTROLLERS_GROUP;

use super::dev103::{send, send_twice, verify_readback};
use crate::runtime::executor::SemanticDaliError;

const SILENCES_OF_AN_EMPTY_GROUP: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonStatusRead {
    pub answer: ButtonAnswer,
    pub controllers_group: Option<u8>,
}

pub fn read_button_status(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    find_controllers_group: bool,
) -> Result<ButtonStatusRead, SemanticDaliError> {
    let silent_group = if find_controllers_group { last_silent_group(controller)? } else { None };
    let answer = match ask_status(controller, Device103Address::Short(short_address))? {
        DaliResponse::NoAnswer => ButtonAnswer::Silence,
        DaliResponse::Violation => ButtonAnswer::Garbled,
        DaliResponse::Answer(status) => ButtonAnswer::Status(status),
    };
    let controllers_group = silent_group.filter(|_| answer != ButtonAnswer::Silence);
    Ok(ButtonStatusRead { answer, controllers_group })
}

// IEC 62386-103 §9.14.3
pub fn left_for_after_the_identification(answer: ButtonAnswer) -> ButtonAnswer {
    match answer {
        ButtonAnswer::Status(status) => ButtonAnswer::Status(status & !STATUS_POWER_CYCLE_SEEN),
        other => other,
    }
}

pub fn note_a_power_cycle(controller: &mut impl DaliApplicationController, short_address: u8, answer: ButtonAnswer) {
    if !tells_a_power_cycle(answer) {
        return;
    }
    let reset = Device103Command::ResetPowerCycleSeen.frame(Device103Address::Short(short_address));
    if let Err(error) = send_twice(controller, reset) {
        log::debug!("button {short_address}: the power cycle is noted again at the next query: {error:?}");
    }
}

pub fn read_device_status(controller: &mut impl DaliApplicationController, short_address: u8) -> Result<u8, SemanticDaliError> {
    verify_readback(ask_status(controller, Device103Address::Short(short_address))?, |_| true)
}

fn last_silent_group(controller: &mut impl DaliApplicationController) -> Result<Option<u8>, SemanticDaliError> {
    for group in (0..=DEFAULT_CONTROLLERS_GROUP).rev() {
        if is_silent(controller, group)? {
            return Ok(Some(group));
        }
    }
    Ok(None)
}

fn is_silent(controller: &mut impl DaliApplicationController, group: u8) -> Result<bool, SemanticDaliError> {
    for _ in 0..SILENCES_OF_AN_EMPTY_GROUP {
        if ask_status(controller, Device103Address::Group(group))? != DaliResponse::NoAnswer {
            return Ok(false);
        }
    }
    Ok(true)
}

fn ask_status(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
) -> Result<DaliResponse, SemanticDaliError> {
    send(controller, Device103Command::QueryDeviceStatus.frame(address), true)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
    use dali2rust_platform::dali::TransferOutcome;

    use crate::runtime::clock::StdClock;
    use crate::runtime::controller::DaliController;

    use super::*;

    const BUTTON: u8 = 5;
    const CONTENDED_TRIES: usize = 64;
    const ARMED: u8 = 0x08;
    const ASK_BUTTON: [u8; 3] = [0x0B, 0xFE, 0x30];
    const KNOWS_THE_CYCLE: [u8; 3] = [0x0B, 0xFE, 0x01];
    const ASK_GROUP_31: [u8; 3] = [0xBF, 0xFE, 0x30];
    const ASK_GROUP_30: [u8; 3] = [0xBD, 0xFE, 0x30];
    const ASK_GROUP_0: [u8; 3] = [0x81, 0xFE, 0x30];

    type Asked = (Result<ButtonStatusRead, SemanticDaliError>, Vec<[u8; 3]>);

    fn ask(script: impl FnOnce(&MockDaliTransport), find_controllers_group: bool) -> Asked {
        let mock = MockDaliTransport::new();
        script(&mock);
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let read = read_button_status(&mut controller, BUTTON, find_controllers_group);
        if let Ok(read) = &read {
            note_a_power_cycle(&mut controller, BUTTON, read.answer);
        }
        let sent = transport.lock().expect("transport lock").sent_frames24();
        (read, sent)
    }

    fn read(answer: ButtonAnswer, controllers_group: Option<u8>) -> Result<ButtonStatusRead, SemanticDaliError> {
        Ok(ButtonStatusRead { answer, controllers_group })
    }

    #[test]
    fn a_button_is_asked_for_its_status_and_nobody_else_is() {
        let (answered, sent) = ask(|mock| mock.script_frame24_answer(ASK_BUTTON, ARMED), false);
        assert_eq!(answered, read(ButtonAnswer::Status(ARMED), None));
        assert_eq!(sent, [ASK_BUTTON]);
    }

    #[test]
    fn a_button_that_lost_power_is_told_once_that_the_controller_knows() {
        let cycled = ARMED | STATUS_POWER_CYCLE_SEEN;
        let (answered, sent) = ask(|mock| mock.script_frame24_answer(ASK_BUTTON, cycled), false);
        assert_eq!(answered, read(ButtonAnswer::Status(cycled), None));
        assert_eq!(sent, [ASK_BUTTON, KNOWS_THE_CYCLE, KNOWS_THE_CYCLE]);
    }

    #[test]
    fn a_power_cycle_left_for_later_is_all_that_is_taken_out_of_the_answer() {
        let cycled = ButtonAnswer::Status(ARMED | STATUS_POWER_CYCLE_SEEN);
        assert_eq!(left_for_after_the_identification(cycled), ButtonAnswer::Status(ARMED));
        for other in [ButtonAnswer::Status(ARMED), ButtonAnswer::Silence, ButtonAnswer::Garbled] {
            assert_eq!(left_for_after_the_identification(other), other);
        }
    }

    #[test]
    fn silence_and_a_garbled_answer_are_two_different_things() {
        assert_eq!(ask(|_| {}, false).0, read(ButtonAnswer::Silence, None));
        let garbled = |mock: &MockDaliTransport| mock.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
        assert_eq!(ask(garbled, false).0, read(ButtonAnswer::Garbled, None));
    }

    #[test]
    fn a_wire_that_gave_no_window_for_the_answer_is_no_silence() {
        for outcome in [TransferOutcome::Collision, TransferOutcome::BusBusy, TransferOutcome::ForeignInWindow] {
            let contended = |mock: &MockDaliTransport| {
                (0..CONTENDED_TRIES).for_each(|_| mock.script_frame24_outcome(outcome));
            };
            for find_controllers_group in [false, true] {
                assert!(ask(contended, find_controllers_group).0.is_err(), "{outcome:?}");
            }
        }
    }

    #[test]
    fn the_last_group_is_taken_when_it_is_silent_twice_and_the_button_answers() {
        let (answered, sent) = ask(|mock| mock.script_frame24_answer(ASK_BUTTON, ARMED), true);
        assert_eq!(answered, read(ButtonAnswer::Status(ARMED), Some(31)));
        assert_eq!(sent, [ASK_GROUP_31, ASK_GROUP_31, ASK_BUTTON], "the button's answer proves the silence");
    }

    #[test]
    fn a_silence_the_button_does_not_answer_after_proves_no_group() {
        assert_eq!(ask(|_| {}, true).0, read(ButtonAnswer::Silence, None));
    }

    #[test]
    fn a_group_somebody_answers_in_is_passed_by() {
        let taken = |mock: &MockDaliTransport| {
            mock.script_frame24_answer(ASK_BUTTON, ARMED);
            mock.script_frame24_answer(ASK_GROUP_31, 0);
        };
        let (answered, sent) = ask(taken, true);
        assert_eq!(answered, read(ButtonAnswer::Status(ARMED), Some(30)));
        assert_eq!(sent, [ASK_GROUP_31, ASK_GROUP_30, ASK_GROUP_30, ASK_BUTTON]);
    }

    #[test]
    fn a_member_heard_only_the_second_time_still_takes_the_group() {
        let lost_once = |mock: &MockDaliTransport| {
            mock.script_frame24_answer(ASK_BUTTON, ARMED);
            mock.script_frame24_outcome(TransferOutcome::NoAnswer);
            mock.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
        };
        let (answered, sent) = ask(lost_once, true);
        assert_eq!(answered, read(ButtonAnswer::Status(ARMED), Some(30)));
        assert_eq!(sent[..2], [ASK_GROUP_31, ASK_GROUP_31]);
    }

    #[test]
    fn a_segment_with_every_group_taken_gives_none_and_still_reads_the_button() {
        let every_group = |mock: &MockDaliTransport| {
            mock.script_frame24_answer(ASK_BUTTON, ARMED);
            for group in 0..=DEFAULT_CONTROLLERS_GROUP {
                let query = Device103Command::QueryDeviceStatus.frame(Device103Address::Group(group));
                mock.script_frame24_answer(query.as_bytes(), 0);
            }
        };
        let (answered, sent) = ask(every_group, true);
        assert_eq!(answered, read(ButtonAnswer::Status(ARMED), None));
        assert_eq!(sent[sent.len() - 2..], [ASK_GROUP_0, ASK_BUTTON]);
    }
}
