use dali2rust_contracts::msg::GroupPresence;
use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;

use crate::runtime::executor::helpers::{send_standard_response, SemanticDaliError};

pub fn probe_group_presence(controller: &mut impl DaliApplicationController, group: u8) -> GroupPresence {
    let asked = send_standard_response(controller, DaliAddress::Group(group), StandardCommand::QueryControlGearPresent);
    match asked {
        Ok(DaliResponse::NoAnswer) => {}
        Ok(DaliResponse::Answer(_) | DaliResponse::Violation) => return GroupPresence::Occupied,
        Err(error) => return unknown(error),
    }
    match send_standard_response(controller, DaliAddress::Broadcast, StandardCommand::QueryControlGearPresent) {
        Ok(DaliResponse::NoAnswer) => GroupPresence::ControlSilent,
        Ok(DaliResponse::Answer(_) | DaliResponse::Violation) => GroupPresence::Empty,
        Err(error) => unknown(error),
    }
}

fn unknown(error: SemanticDaliError) -> GroupPresence {
    if error.held_as_preempted().is_preempted() {
        GroupPresence::Preempted
    } else {
        GroupPresence::Failed
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
    use dali2rust_domain::dali::commands::DaliCommand;

    use crate::runtime::clock::StdClock;
    use crate::runtime::controller::DaliController;

    use super::*;

    const GROUP: u8 = 9;
    const GROUP_PRESENT: u16 = 0x9391;
    const BROADCAST_PRESENT: u16 = 0xFF91;

    enum Window {
        Answer(Option<u8>),
        Corrupted,
        SendError,
    }

    fn probe(script: &[(u16, Window)]) -> GroupPresence {
        let mock = MockDaliTransport::new();
        for (frame, window) in script {
            match window {
                Window::Answer(answer) => mock.expect_forward_frame_with_backward(*frame, *answer),
                Window::Corrupted => mock.expect_forward_frame_corrupted_in_window(*frame),
                Window::SendError => mock.expect_forward_frame_send_error(*frame),
            }
        }
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let presence = probe_group_presence(&mut controller, GROUP);
        let guard = transport.lock().expect("transport lock");
        let expected: Vec<u16> = script.iter().map(|(frame, _)| *frame).collect();
        assert_eq!(guard.sent_frames(), expected, "the group first, then the broadcast control");
        assert_eq!(guard.scripted_exchanges_remaining(), 0);
        presence
    }

    #[test]
    fn the_frames_are_query_control_gear_present_to_the_group_and_to_broadcast() {
        let group = DaliCommand::Standard { address: DaliAddress::Group(GROUP), command: StandardCommand::QueryControlGearPresent };
        let broadcast = DaliCommand::Standard { address: DaliAddress::Broadcast, command: StandardCommand::QueryControlGearPresent };
        assert_eq!(group.to_forward_frame().raw(), GROUP_PRESENT, "address byte 0x80|2·9|1, opcode 0x91");
        assert_eq!(broadcast.to_forward_frame().raw(), BROADCAST_PRESENT);
    }

    #[test]
    fn an_answer_from_the_group_is_occupied_and_needs_no_control() {
        assert_eq!(probe(&[(GROUP_PRESENT, Window::Answer(Some(0xFF)))]), GroupPresence::Occupied);
    }

    #[test]
    fn several_answers_from_the_group_are_occupied() {
        assert_eq!(probe(&[(GROUP_PRESENT, Window::Corrupted)]), GroupPresence::Occupied);
    }

    #[test]
    fn silence_from_the_group_with_the_control_answering_is_empty() {
        let script = [(GROUP_PRESENT, Window::Answer(None)), (BROADCAST_PRESENT, Window::Answer(Some(0xFF)))];
        assert_eq!(probe(&script), GroupPresence::Empty);
    }

    #[test]
    fn silence_from_the_group_and_from_the_control_proves_nothing() {
        let script = [(GROUP_PRESENT, Window::Answer(None)), (BROADCAST_PRESENT, Window::Answer(None))];
        assert_eq!(probe(&script), GroupPresence::ControlSilent);
    }

    #[test]
    fn a_wire_that_fails_the_query_is_unknown() {
        assert_eq!(probe(&[(GROUP_PRESENT, Window::SendError)]), GroupPresence::Failed);
    }
}
