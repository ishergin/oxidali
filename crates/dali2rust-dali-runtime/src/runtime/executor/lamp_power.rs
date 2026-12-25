use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_domain::dali::types::DaliAddress;

use crate::runtime::executor::helpers::send_standard_response;

pub fn read_lamp_power(controller: &mut impl DaliApplicationController, address: DaliAddress) -> Option<bool> {
    if says_yes(controller, address, StandardCommand::QueryLampPowerOn)? {
        return Some(true);
    }
    says_yes(controller, address, StandardCommand::QueryControlGearPresent)?.then_some(false)
}

fn says_yes(controller: &mut impl DaliApplicationController, address: DaliAddress, query: StandardCommand) -> Option<bool> {
    send_standard_response(controller, address, query).ok().map(|answer| answer != DaliResponse::NoAnswer)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dali2rust_adapters::dali::transport::mock::MockDaliTransport;

    use crate::runtime::clock::StdClock;
    use crate::runtime::controller::DaliController;

    use super::*;

    const LAMP_IS_ON: u16 = 0x0D93;
    const LAMP_PRESENT: u16 = 0x0D91;
    const GROUP_IS_ON: u16 = 0x8593;

    enum Window {
        Silent,
        Yes,
        Garbled,
        SendError,
    }

    fn read(address: DaliAddress, script: &[(u16, Window)]) -> Option<bool> {
        let mock = MockDaliTransport::new();
        for (frame, window) in script {
            match window {
                Window::Silent => mock.expect_forward_frame_with_backward(*frame, None),
                Window::Yes => mock.expect_forward_frame_with_backward(*frame, Some(0xFF)),
                Window::Garbled => mock.expect_forward_frame_corrupted_in_window(*frame),
                Window::SendError => mock.expect_forward_frame_send_error(*frame),
            }
        }
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let lit = read_lamp_power(&mut controller, address);
        let guard = transport.lock().expect("transport lock");
        assert_eq!(guard.sent_frames(), script.iter().map(|(frame, _)| *frame).collect::<Vec<_>>());
        lit
    }

    // IEC 62386-102 §11.5.6, §11.5.3
    #[test]
    fn an_answer_is_a_lit_lamp_and_silence_is_a_dark_one_only_when_the_lamp_is_there() {
        let lamp = DaliAddress::Short(6);
        assert_eq!(read(lamp, &[(LAMP_IS_ON, Window::Yes)]), Some(true));
        assert_eq!(read(lamp, &[(LAMP_IS_ON, Window::Silent), (LAMP_PRESENT, Window::Yes)]), Some(false));
        assert_eq!(read(lamp, &[(LAMP_IS_ON, Window::Silent), (LAMP_PRESENT, Window::Silent)]), None);
    }

    #[test]
    fn several_lamps_that_answer_together_are_lit() {
        assert_eq!(read(DaliAddress::Group(2), &[(GROUP_IS_ON, Window::Garbled)]), Some(true));
    }

    #[test]
    fn a_wire_that_fails_either_question_tells_nothing() {
        let lamp = DaliAddress::Short(6);
        assert_eq!(read(lamp, &[(LAMP_IS_ON, Window::SendError)]), None);
        assert_eq!(read(lamp, &[(LAMP_IS_ON, Window::Silent), (LAMP_PRESENT, Window::SendError)]), None);
    }
}
