use std::time::Duration;

use dali2rust_contracts::msg::ProbeAudience;
use dali2rust_domain::dali::dev103::address::Device103Address;
use dali2rust_domain::dali::dev103::bus_unit::ANSWER_YES;
use dali2rust_domain::dali::dev103::command::Device103Command;
use dali2rust_domain::dali::dev103::press_duty::PRESS_SILENCE_MS;
use dali2rust_domain::dali::pres::DaliResponse;
use dali2rust_domain::dali::DaliApplicationController;

use super::dev103::{send, send_once};
use super::SemanticDaliError;

const PEER_TURN_MS: u32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeVerdict {
    pub owned: bool,
    pub outside_the_group: bool,
    pub confirmed_group: Option<u8>,
}

impl ProbeVerdict {
    // DiiA 351 §7
    const fn from_answer(answer: DaliResponse) -> Self {
        let owned = !matches!(answer, DaliResponse::NoAnswer);
        Self { owned, outside_the_group: false, confirmed_group: None }
    }

    const fn after_a_silent_group(answer: DaliResponse) -> Self {
        let verdict = Self::from_answer(answer);
        Self { outside_the_group: verdict.owned, ..verdict }
    }
}

pub fn probe_application_controller(
    controller: &mut impl DaliApplicationController,
    audience: ProbeAudience,
) -> Result<ProbeVerdict, SemanticDaliError> {
    match audience {
        ProbeAudience::Segment => ask(controller, Device103Address::Broadcast).map(ProbeVerdict::from_answer),
        ProbeAudience::Group(group) => ask(controller, Device103Address::Group(group)).map(ProbeVerdict::from_answer),
        ProbeAudience::GroupThenSegment(group) => ask_group_then_segment(controller, group),
    }
}

fn ask_group_then_segment(
    controller: &mut impl DaliApplicationController,
    group: u8,
) -> Result<ProbeVerdict, SemanticDaliError> {
    let answer = ask(controller, Device103Address::Group(group))?;
    if answer == DaliResponse::NoAnswer {
        return controller.step(|c| ask(c, Device103Address::Broadcast)).map(ProbeVerdict::after_a_silent_group);
    }
    let confirmed_group = (answer == DaliResponse::Answer(ANSWER_YES)).then_some(group);
    Ok(ProbeVerdict { confirmed_group, ..ProbeVerdict::from_answer(answer) })
}

fn ask(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
) -> Result<DaliResponse, SemanticDaliError> {
    send_once(controller, Device103Command::QueryApplicationControlEnabled.frame(address), true)
}

// IEC 62386-103 §11.6.16
pub fn enable_peer_controller(
    controller: &mut impl DaliApplicationController,
    peer: u8,
) -> Result<(), SemanticDaliError> {
    let Some(address) = short_address(peer) else {
        return Err(SemanticDaliError::Conflict(PEER_ADDRESS_INVALID));
    };
    let answer = controller.transaction(|c| {
        super::dev103::send_twice(c, Device103Command::EnableApplicationController.frame(address))?;
        ask_the_peer(c, address)
    })?;
    if answer != DaliResponse::NoAnswer || !controller.may_repeat() {
        return peer_enabled(answer);
    }
    controller.pause(Duration::from_millis(u64::from(PRESS_SILENCE_MS + PEER_TURN_MS)));
    controller.transaction(|c| ask_the_peer(c, address)).and_then(peer_enabled)
}

fn ask_the_peer(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
) -> Result<DaliResponse, SemanticDaliError> {
    send(controller, Device103Command::QueryApplicationControlEnabled.frame(address), true)
}

// IEC 62386-101 §8.2.5
fn peer_enabled(answer: DaliResponse) -> Result<(), SemanticDaliError> {
    match answer {
        DaliResponse::Answer(_) => Ok(()),
        DaliResponse::Violation => Err(SemanticDaliError::Conflict(PEER_ANSWER_CONTENDED)),
        DaliResponse::NoAnswer => Err(SemanticDaliError::Conflict(PEER_NOT_ENABLED)),
    }
}

const PEER_ADDRESS_INVALID: &str = "peer_address_invalid";
const PEER_NOT_ENABLED: &str = "peer_not_enabled";
const PEER_ANSWER_CONTENDED: &str = "peer_answer_contended";

fn short_address(value: u8) -> Option<Device103Address> {
    (value <= dali2rust_domain::dali::dev103::address::MAX_SHORT_ADDRESS)
        .then_some(Device103Address::Short(value))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
    use dali2rust_platform::dali::TransferOutcome;

    use crate::runtime::clock::StdClock;
    use crate::runtime::controller::DaliController;

    use super::*;

    #[test]
    fn an_out_of_range_peer_address_is_refused_rather_than_clamped() {
        assert!(short_address(64).is_none());
        assert!(short_address(63).is_some());
    }

    const GROUP: u8 = 31;
    const ASK_GROUP: [u8; 3] = [0xBF, 0xFE, 0x3D];
    const ASK_SEGMENT: [u8; 3] = [0xFF, 0xFE, 0x3D];

    type Probed = (Result<ProbeVerdict, SemanticDaliError>, Vec<[u8; 3]>);

    fn probe(audience: ProbeAudience, script: impl FnOnce(&MockDaliTransport)) -> Probed {
        let mock = MockDaliTransport::new();
        script(&mock);
        let transport = Arc::new(Mutex::new(mock));
        let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
        let verdict = probe_application_controller(&mut controller, audience);
        let sent = transport.lock().expect("transport lock").sent_frames24();
        (verdict, sent)
    }

    fn verdict(owned: bool, confirmed_group: Option<u8>) -> Result<ProbeVerdict, SemanticDaliError> {
        Ok(ProbeVerdict { owned, outside_the_group: false, confirmed_group })
    }

    #[test]
    fn the_segment_and_a_proved_group_are_each_asked_one_question() {
        for (audience, frame) in [(ProbeAudience::Segment, ASK_SEGMENT), (ProbeAudience::Group(GROUP), ASK_GROUP)] {
            assert_eq!(probe(audience, |_| {}), (verdict(false, None), vec![frame]), "{audience:?} silent");
            for answer in [0xFF, 0x00] {
                let answered = probe(audience, |mock| mock.script_frame24_answer(frame, answer));
                assert_eq!(answered, (verdict(true, None), vec![frame]), "{audience:?} {answer:#04X}");
            }
        }
    }

    #[test]
    fn a_proved_group_s_silence_is_final_though_the_segment_would_answer() {
        let button = |mock: &MockDaliTransport| mock.script_frame24_answer(ASK_SEGMENT, 0xFF);
        assert_eq!(probe(ProbeAudience::Group(GROUP), button), (verdict(false, None), vec![ASK_GROUP]));
    }

    #[test]
    fn an_unproved_group_s_silence_is_decided_by_the_segment() {
        let audience = ProbeAudience::GroupThenSegment(GROUP);
        let both = vec![ASK_GROUP, ASK_SEGMENT];
        assert_eq!(probe(audience, |_| {}), (verdict(false, None), both.clone()));
        let segment = |mock: &MockDaliTransport| mock.script_frame24_answer(ASK_SEGMENT, 0xFF);
        let outside = Ok(ProbeVerdict { owned: true, outside_the_group: true, confirmed_group: None });
        assert_eq!(probe(audience, segment), (outside, both), "the segment's YES proves no group");
    }

    #[test]
    fn the_first_yes_proves_the_group_and_spares_the_segment() {
        let answers = |mock: &MockDaliTransport| mock.script_frame24_answer(ASK_GROUP, 0xFF);
        let probed = probe(ProbeAudience::GroupThenSegment(GROUP), answers);
        assert_eq!(probed, (verdict(true, Some(GROUP)), vec![ASK_GROUP]));
    }

    #[test]
    fn a_garbled_answer_means_owned_and_proves_no_group() {
        let garbled = |mock: &MockDaliTransport| mock.script_frame24_outcome(TransferOutcome::CorruptedInWindow);
        for audience in [ProbeAudience::Segment, ProbeAudience::Group(GROUP), ProbeAudience::GroupThenSegment(GROUP)] {
            let (answered, sent) = probe(audience, garbled);
            assert_eq!((answered, sent.len()), (verdict(true, None), 1), "{audience:?}");
        }
        let not_yes = |mock: &MockDaliTransport| mock.script_frame24_answer(ASK_GROUP, 0x7F);
        let probed = probe(ProbeAudience::GroupThenSegment(GROUP), not_yes);
        assert_eq!(probed, (verdict(true, None), vec![ASK_GROUP]));
    }

    #[test]
    fn a_wire_that_gave_no_window_is_no_verdict_in_either_question() {
        let audience = ProbeAudience::GroupThenSegment(GROUP);
        for outcome in [TransferOutcome::Collision, TransferOutcome::BusBusy, TransferOutcome::ForeignInWindow] {
            let (first, sent) = probe(audience, |mock| mock.script_frame24_outcome(outcome));
            assert!(first.is_err(), "{outcome:?}");
            assert!(!sent.contains(&ASK_SEGMENT), "{outcome:?} is no silence, so the segment is not asked");
            let second = |mock: &MockDaliTransport| {
                mock.script_frame24_outcome(TransferOutcome::NoAnswer);
                mock.script_frame24_outcome(outcome);
            };
            assert!(probe(audience, second).0.is_err(), "{outcome:?}");
        }
    }
}
