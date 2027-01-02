use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_api::http::handlers::operation_dispatch::publish_begin_then_paced_series;
use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId, CommandArrivalObserver};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{fixed_text_64, BusCommandPayload, BusEnvelope, BusEventPayload, RuleRunCommand};
use dali2rust_test_support::recv_event_matching;

const WORKFLOW: u64 = 77;
const EVENT_DEADLINE: Duration = Duration::from_secs(3);

#[derive(Default)]
struct FullAtEachFirstAttempt {
    attempts: AtomicU32,
}

impl CommandArrivalObserver for FullAtEachFirstAttempt {
    fn admits_command(&self, _meta: &BusEnvelope, _payload: &BusCommandPayload) -> bool {
        self.attempts.fetch_add(1, Ordering::Relaxed) % 2 == 0
    }

    fn observe_command(&self, _meta: &BusEnvelope, _payload: &BusCommandPayload) {}

    fn withdraw_command(&self, _meta: &BusEnvelope, _payload: &BusCommandPayload) {}
}

fn frames(count: usize) -> Vec<BusFrame> {
    let run = RuleRunCommand { name: fixed_text_64("r"), dry: false };
    let frame = BusFrame::command(command_envelope(0, WORKFLOW, BusId::default().0, None, run));
    vec![frame; count]
}

#[test]
fn the_frames_of_one_request_share_one_wait_for_a_full_ingress() {
    for (count, status) in [(1, None), (2, Some(503)), (129, Some(503))] {
        let busy = Arc::new(FullAtEachFirstAttempt::default());
        let observer = Arc::clone(&busy) as Arc<dyn CommandArrivalObserver>;
        let (_host, publisher, events) = BusHost::spawn_with_command_observer(BusConfig::default(), Some(observer), |reg| {
            reg.subscribe_commands_and_events(8, &[], &["OperationWorkerSignalEvent"])
        });
        let sent = publish_begin_then_paced_series(&publisher, BusId::default(), WORKFLOW, "rules-77", frames(count));
        assert_eq!(sent.err().map(|refusal| refusal.status), status, "{count} frames");
        if status.is_some() {
            assert_eq!(busy.attempts.load(Ordering::Relaxed), 4, "the begin, a frame that waited and one with no wait left");
            recv_event_matching(&events, EVENT_DEADLINE, |event| {
                matches!(event, BusEventPayload::OperationWorkerSignalEvent(signal) if signal.workflow_correlation_id == WORKFLOW && signal.error.is_some())
            });
        }
    }
}
