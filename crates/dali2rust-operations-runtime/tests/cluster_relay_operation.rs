use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, PublishResult};
use dali2rust_contracts::msg::{
    fixed_text_32, ClusterRelayOutcome, ClusterRelayOutcomeEvent, OperationBeginCommand, OperationType, Origin,
    OPERATION_TTL_MS,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{OperationClusterRelayResultView, OperationReadPort, OperationView};
use dali2rust_operations_runtime::{
    spawn_operation_tracker_worker, OperationTrackerCounters, OperationTrackerHttpRead, OperationTrackerInner,
    OPERATION_TRACKER_CONFIRMATION_INBOX, OPERATION_TRACKER_HANDLED_EVENTS,
};
use dali2rust_test_support::wait_until;

const WAIT: Duration = Duration::from_secs(2);
const RETENTION_MS: u32 = 60_000;
const NODE: u8 = 1;
const KEY: &str = "relay-00000000000000a1";
const WORKFLOW: u64 = 0xa1;
const RESENT: u64 = 0xa2;
const SHORT_TTL_MS: u32 = 200;
const CONTROL_KEY: &str = "relay-00000000000000c0";
const CONTROL: u64 = 0xc0;

struct Tracker {
    publisher: BusPublisher,
    counters: Arc<OperationTrackerCounters>,
    state: Arc<Mutex<OperationTrackerInner>>,
    read: OperationTrackerHttpRead,
    _host: BusHost,
}

fn tracker() -> Tracker {
    let (host, publisher, (cmd_rx, ev_rx, conf_rx)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands(16, dali2rust_contracts::msg::COMMAND_VARIANT_NAMES),
            reg.subscribe_events(32, OPERATION_TRACKER_HANDLED_EVENTS),
            reg.subscribe_confirmations(OPERATION_TRACKER_CONFIRMATION_INBOX),
        )
    });
    let state = Arc::new(Mutex::new(OperationTrackerInner::new()));
    let counters = Arc::new(OperationTrackerCounters::default());
    let _join = spawn_operation_tracker_worker(
        cmd_rx,
        ev_rx,
        conf_rx,
        publisher.clone(),
        BusId::default(),
        Arc::clone(&state),
        Arc::clone(&counters),
    );
    Tracker { publisher, counters, read: OperationTrackerHttpRead(Arc::clone(&state)), state, _host: host }
}

impl Tracker {
    fn begin(&self) {
        self.begin_run(KEY, WORKFLOW, OPERATION_TTL_MS);
    }

    fn begin_run(&self, key: &str, workflow: u64, ttl_ms: u32) {
        let begin = OperationBeginCommand {
            operation_key: fixed_text_32(key),
            operation_type: OperationType::ClusterRelay,
            ttl_ms,
            finished_retention_ms: RETENTION_MS,
            resource_len: u8::try_from(key.len()).expect("a short key"),
        };
        let envelope = dali2rust_contracts::bus::command_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            BusId::default().0,
            Some(Origin::Internal),
            begin,
        );
        assert_eq!(self.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
    }

    fn outcome(&self, outcome: ClusterRelayOutcome, status: u16, error: &str, message: &str) {
        self.run_outcome(WORKFLOW, outcome, status, error, message);
    }

    fn run_outcome(&self, workflow: u64, outcome: ClusterRelayOutcome, status: u16, error: &str, message: &str) {
        let event = ClusterRelayOutcomeEvent {
            workflow_correlation_id: workflow,
            node: NODE,
            outcome,
            status,
            error: fixed_text_32(error),
            message: fixed_text_32(message),
        };
        let envelope = dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            BusId::default().0,
            Some(Origin::Internal),
            event,
        );
        assert_eq!(self.publisher.try_publish(BusChannel::Events, BusFrame::event(envelope)), PublishResult::Queued);
    }

    fn view(&self) -> Option<OperationView> {
        self.read.operation_view(KEY)
    }

    fn reaches(&self, status: &str, outcome: &str) -> OperationView {
        let reached = |view: &OperationView| {
            view.status == status
                && view.result.as_ref().and_then(|result| result.as_cluster_relay()).is_some_and(|r| r.outcome == outcome)
        };
        wait_until(|| self.view().is_some_and(|view| reached(&view)), WAIT);
        self.view().expect("the operation")
    }
}

fn relay_result(view: &OperationView) -> OperationClusterRelayResultView {
    view.result.as_ref().and_then(|result| result.as_cluster_relay()).cloned().expect("a relay result")
}

#[test]
fn a_relay_is_accepted_then_running_once_sent_and_succeeds_when_applied() {
    let tracker = tracker();
    tracker.begin();
    wait_until(|| tracker.view().is_some_and(|view| view.status == "accepted"), WAIT);
    tracker.outcome(ClusterRelayOutcome::Sent, 0, "", "");
    tracker.reaches("running", "sent");
    tracker.outcome(ClusterRelayOutcome::Applied, 200, "", "");
    let view = tracker.reaches("succeeded", "applied");
    assert_eq!(view.error, None);
    assert_eq!(relay_result(&view).node, NODE);
}

#[test]
fn a_refusal_fails_the_operation_and_keeps_the_neighbours_status_code_and_cause_word_for_word() {
    let tracker = tracker();
    tracker.begin();
    tracker.outcome(ClusterRelayOutcome::Sent, 0, "", "");
    tracker.outcome(ClusterRelayOutcome::Refused, 409, "conflict", "cluster_part_taken");
    let view = tracker.reaches("failed", "refused");
    let result = relay_result(&view);
    assert_eq!((result.status, result.error.as_deref(), result.message.as_deref()), (Some(409), Some("conflict"), Some("cluster_part_taken")));
    assert_eq!(result.cause, None);
    assert_eq!(view.error.map(|error| error.message), Some("refused".to_owned()));
}

#[test]
fn an_unknown_outcome_keeps_the_operation_running_until_the_announcements_resolve_it() {
    let tracker = tracker();
    tracker.begin();
    tracker.outcome(ClusterRelayOutcome::Sent, 0, "", "");
    tracker.outcome(ClusterRelayOutcome::Unknown, 0, "deadline", "");
    let view = tracker.reaches("running", "unknown");
    assert_eq!(relay_result(&view).cause.as_deref(), Some("deadline"));
    tracker.outcome(ClusterRelayOutcome::NotApplied, 0, "deadline", "");
    let view = tracker.reaches("failed", "not_applied");
    assert_eq!(view.error.map(|error| error.message), Some("not_applied".to_owned()));
}

#[test]
fn an_outcome_that_arrives_before_its_begin_waits_for_it() {
    let tracker = tracker();
    tracker.outcome(ClusterRelayOutcome::Unreachable, 0, "no_socket", "");
    let held = || tracker.state.lock().expect("tracker").pending_cluster_relay_correlations() == 1;
    wait_until(held, WAIT);
    assert_eq!(tracker.view(), None);
    tracker.begin();
    let view = tracker.reaches("failed", "unreachable");
    let result = relay_result(&view);
    assert_eq!((result.cause.as_deref(), result.status, result.error), (Some("no_socket"), None, None));
}

#[test]
fn a_relay_sent_again_under_its_id_is_never_overwritten_by_the_run_it_replaced() {
    let tracker = tracker();
    tracker.begin_run(KEY, WORKFLOW, SHORT_TTL_MS);
    tracker.outcome(ClusterRelayOutcome::Sent, 0, "", "");
    tracker.outcome(ClusterRelayOutcome::Unknown, 0, "deadline", "");
    tracker.reaches("running", "unknown");
    tracker.begin_run(KEY, RESENT, OPERATION_TTL_MS);
    tracker.begin_run(CONTROL_KEY, CONTROL, SHORT_TTL_MS);
    tracker.run_outcome(RESENT, ClusterRelayOutcome::Applied, 200, "", "");
    tracker.reaches("succeeded", "applied");
    tracker.outcome(ClusterRelayOutcome::NotApplied, 0, "deadline", "");
    let control_ended = || tracker.read.operation_view(CONTROL_KEY).is_some_and(|view| view.status == "timed_out");
    wait_until(control_ended, WAIT);
    let view = tracker.view().expect("the operation");
    assert_eq!((&*view.status, relay_result(&view).outcome.as_str()), ("succeeded", "applied"));
    assert_eq!(tracker.counters.totals().in_flight(), 0, "the replaced run still counts as running");
}
