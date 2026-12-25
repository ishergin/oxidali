use std::cell::{Ref, RefCell};
use std::ops::Deref;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusSubscriberRx, PublishResult,
};
use dali2rust_contracts::msg::{
    BusEventPayload, DaliProgramTarget, ErrorCode, GroupMembershipAction, OperationStatus,
    OperationType, OperationWorkerSignal, OperationWorkerSignalEvent as Sig, SceneProgramAction,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    OperationApplyResultView, OperationGroupApplyOutcomeView, OperationGroupApplyResultView,
    OperationReadPort, OperationView,
};
use dali2rust_operations_runtime::{
    spawn_operation_tracker_worker, OperationTrackerCounters, OperationTrackerHttpRead,
    OperationTrackerInner, MAX_PENDING_CORRELATIONS, OPERATION_TRACKER_CONFIRMATION_INBOX,
    OPERATION_TRACKER_HANDLED_EVENTS,
};
use dali2rust_test_support::wait_until;

const TRANSITION_EVENTS: &[&str] = &["OperationStatusChangedEvent"];

const TRANSITION_INBOX: usize = 64;

struct Transition {
    operation_key: String,
    status: OperationStatus,
    error_code: Option<ErrorCode>,
}

struct Transitions {
    tap: BusSubscriberRx,
    seen: RefCell<Vec<Transition>>,
}

impl Transitions {
    fn new(tap: BusSubscriberRx) -> Self {
        Self {
            tap,
            seen: RefCell::new(Vec::new()),
        }
    }

    fn collected(&self) -> Ref<'_, Vec<Transition>> {
        let mut seen = self.seen.borrow_mut();
        while let Ok(frame) = self.tap.try_recv() {
            let BusFrame::Event(event) = frame else {
                continue;
            };
            let BusEventPayload::OperationStatusChangedEvent(body) = &event.payload else {
                continue;
            };
            seen.push(Transition {
                operation_key: body.operation_key.as_str().to_string(),
                status: body.status,
                error_code: body.error.as_ref().map(|error| error.code),
            });
        }
        drop(seen);
        self.seen.borrow()
    }
}

struct TrackerHandle {
    state: Arc<Mutex<OperationTrackerInner>>,
    transitions: Transitions,
}

impl Deref for TrackerHandle {
    type Target = Arc<Mutex<OperationTrackerInner>>;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

fn spawn_harness() -> (
    dali2rust_bus::BusPublisher,
    TrackerHandle,
    BusHost,
) {
    let (publisher, tracker, _counters, host) = spawn_harness_with_counters();
    (publisher, tracker, host)
}

fn spawn_harness_with_counters() -> (
    dali2rust_bus::BusPublisher,
    TrackerHandle,
    Arc<OperationTrackerCounters>,
    BusHost,
) {
    let (host, publisher, (cmd_rx, ev_rx, conf_rx, transition_tap)) = BusHost::spawn(
        BusConfig::default(),
        |reg| {
            (
                reg.subscribe_commands(16, dali2rust_contracts::msg::COMMAND_VARIANT_NAMES),
                reg.subscribe_events(32, OPERATION_TRACKER_HANDLED_EVENTS),
                reg.subscribe_confirmations(OPERATION_TRACKER_CONFIRMATION_INBOX),
                reg.subscribe_events(TRANSITION_INBOX, TRANSITION_EVENTS),
            )
        },
    );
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
    let tracker = TrackerHandle {
        state,
        transitions: Transitions::new(transition_tap),
    };
    (publisher, tracker, counters, host)
}

fn publish(publisher: &dali2rust_bus::BusPublisher, channel: BusChannel, frame: BusFrame) {
    assert_eq!(publisher.try_publish(channel, frame), PublishResult::Queued);
}

const DEFAULT_FINISHED_RETENTION_MS: u32 = 60_000;

fn begin_envelope_full(
    correlation_id: u64,
    key: &str,
    op_type: OperationType,
    ttl_ms: u32,
    finished_retention_ms: u32,
    target_adapter_id: u16,
) -> BusFrame {
    let (resource, _serial) = key.rsplit_once('-').expect("a test key is <resource>-<serial>");
    let begin = dali2rust_contracts::msg::OperationBeginCommand {
        operation_key: dali2rust_contracts::msg::fixed_text_32(key),
        operation_type: op_type,
        ttl_ms,
        finished_retention_ms,
        resource_len: u8::try_from(resource.len()).expect("a short resource"),
    };
    BusFrame::command(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, target_adapter_id, Some(dali2rust_contracts::msg::Origin::Internal), begin))
}

fn begin_envelope(correlation_id: u64, key: &str, op_type: OperationType, ttl_ms: u32) -> BusFrame {
    begin_envelope_full(correlation_id, key, op_type, ttl_ms, DEFAULT_FINISHED_RETENTION_MS, BusId::default().0)
}

fn signal_event(correlation_id: u64, signal: OperationWorkerSignal, code: ErrorCode) -> BusFrame {
    signal_event_with_origin(
        correlation_id,
        signal,
        code,
        dali2rust_contracts::msg::Origin::Internal,
    )
}

fn signal_event_with_origin(
    correlation_id: u64,
    signal: OperationWorkerSignal,
    code: ErrorCode,
    origin: dali2rust_contracts::msg::Origin,
) -> BusFrame {
    let body = match signal {
        OperationWorkerSignal::WorkerStarted => Sig::started(correlation_id),
        OperationWorkerSignal::WorkerSucceeded => Sig::succeeded(correlation_id),
        OperationWorkerSignal::WorkerFailed => Sig::failed(correlation_id, code, ""),
        OperationWorkerSignal::WorkerCancelled => Sig::cancelled(correlation_id),
    };
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(origin),
        body,
    ))
}

fn orchestrator_ends(publisher: &dali2rust_bus::BusPublisher, correlation_id: u64, error: Option<(ErrorCode, &str)>) {
    let body = match error {
        None => Sig::succeeded(correlation_id),
        Some((code, message)) => Sig::failed(correlation_id, code, message),
    };
    publish(
        publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            correlation_id,
            BusId::default().0,
            Some(dali2rust_contracts::msg::Origin::Internal),
            body,
        )),
    );
}

fn poller_signal_event(correlation_id: u64, signal: OperationWorkerSignal, code: ErrorCode) -> BusFrame {
    signal_event_with_origin(
        correlation_id,
        signal,
        code,
        dali2rust_contracts::msg::Origin::Poller,
    )
}

fn tail_for(tracker: &TrackerHandle, key: &str) -> Vec<OperationStatus> {
    tracker
        .transitions
        .collected()
        .iter()
        .filter(|e| e.operation_key == key)
        .map(|e| e.status)
        .collect::<Vec<_>>()
}

fn last_error_for(tracker: &TrackerHandle, key: &str) -> Option<ErrorCode> {
    tracker
        .transitions
        .collected()
        .iter()
        .rev()
        .find(|e| e.operation_key == key)
        .and_then(|e| e.error_code)
}

#[test]
fn operation_accepted_then_running_op001() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9001, "op-lifecycle", OperationType::Discovery, 600_000),
    );
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9001, OperationWorkerSignal::WorkerStarted, ErrorCode::InvalidJson),
    );
    wait_until(
        || tail_for(&tracker, "op-lifecycle") == vec![OperationStatus::Accepted, OperationStatus::Running],
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-lifecycle"), vec![OperationStatus::Accepted, OperationStatus::Running]);
}

#[test]
fn an_operation_counts_as_in_flight_from_its_acceptance_to_its_ending() {
    let (publisher, _tracker, counters, _host) = spawn_harness_with_counters();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9020, "op-in-flight", OperationType::Discovery, 600_000),
    );
    wait_until(|| counters.totals().in_flight() == 1, Duration::from_millis(500));
    assert_eq!(counters.totals().in_flight(), 1, "accepted and not ended");

    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9020, OperationWorkerSignal::WorkerFailed, ErrorCode::OperationFailed),
    );
    wait_until(|| counters.totals().failed == 1, Duration::from_millis(500));
    let totals = counters.totals();
    assert_eq!((totals.accepted, totals.failed, totals.in_flight()), (1, 1, 0));
    assert_eq!(failed_parts(&counters), (0, 1), "a worker's failure is reported, not undelivered");
}

fn failed_parts(counters: &OperationTrackerCounters) -> (u32, u32) {
    let load = |part: &std::sync::atomic::AtomicU32| part.load(std::sync::atomic::Ordering::Acquire);
    (load(&counters.failed_undelivered), load(&counters.failed_reported))
}

#[test]
fn operation_failed_with_worker_error_op002() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9002, "op-failed", OperationType::MemoryBankRead, 600_000),
    );
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9002, OperationWorkerSignal::WorkerFailed, ErrorCode::OperationFailed),
    );
    wait_until(
        || tail_for(&tracker, "op-failed").last().copied() == Some(OperationStatus::Failed),
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-failed").last().copied(), Some(OperationStatus::Failed));
    assert_eq!(last_error_for(&tracker, "op-failed"), Some(ErrorCode::OperationFailed));
}

#[test]
fn a_worker_that_was_asked_to_stop_ends_its_operation_as_cancelled() {
    let (publisher, tracker, counters, _host) = spawn_harness_with_counters();
    publish(&publisher, BusChannel::Commands, begin_envelope(9003, "btn-fw-0-9003", OperationType::ButtonFirmwareUpdate, 600_000));
    for signal in [OperationWorkerSignal::WorkerStarted, OperationWorkerSignal::WorkerCancelled] {
        publish(&publisher, BusChannel::Events, signal_event(9003, signal, ErrorCode::InvalidJson));
    }
    let ended = [OperationStatus::Accepted, OperationStatus::Running, OperationStatus::Cancelled];
    wait_until(|| tail_for(&tracker, "btn-fw-0-9003") == ended, Duration::from_millis(500));
    assert_eq!((counters.totals().failed, counters.totals().in_flight()), (0, 0), "a cancelled operation is over and did not fail");
}

#[test]
fn a_rejected_delivery_fails_the_operation_instead_of_waiting_out_the_ttl() {
    let (publisher, tracker, counters, _host) = spawn_harness_with_counters();
    let workflow = 9101;
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(workflow, "op-rejected", OperationType::AttributeWrite, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-rejected") == vec![OperationStatus::Accepted],
        Duration::from_millis(500),
    );

    let semantic = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::DaliWriteAttributesCommand {
            short_address: 3,
            fade_time_ms: Some(400),
            fade_rate: None,
            power_on_level: None,
            system_failure_level: None,
            extended_fade_time_ms: None,
            registry_adapter_id: 0,
            tc_coolest_mirek: None,
            tc_warmest_mirek: None,
            min_level: None,
            max_level: None,
            dimming_curve: None, switching: Default::default(),
            signals_operation: true,
            known_device_types: None,
            refusal_fails: false,
        },
    );
    let rejection = dali2rust_contracts::bus::synthetic_delivery_rejected_envelope(&semantic)
        .expect("the bus builds one for every rejected command");
    publish(
        &publisher,
        BusChannel::Confirmations,
        BusFrame::Confirmation(std::sync::Arc::new(rejection)),
    );

    wait_until(
        || tail_for(&tracker, "op-rejected").last().copied() == Some(OperationStatus::Failed),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "op-rejected").last().copied(),
        Some(OperationStatus::Failed),
        "an undelivered command must not leave the operation accepted for its TTL"
    );
    assert_eq!(
        last_error_for(&tracker, "op-rejected"),
        Some(ErrorCode::CommandsIngressOverload)
    );
    assert_eq!(failed_parts(&counters), (1, 0), "nobody accepted the command: undelivered");
    assert_eq!(counters.totals().failed, 1);
}

#[test]
fn a_rejection_that_arrives_before_the_begin_still_fails_the_operation() {
    let (publisher, tracker, counters, _host) = spawn_harness_with_counters();
    let workflow = 9111;
    let execute = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::SceneApplyExecuteCommand {
            registry_adapter_id: 0,
            scene_id: 3,
            operation_key: dali2rust_contracts::msg::fixed_text_32("scn-apply-0-3-9111"),
        },
    );
    deliver_rejections(&publisher, &tracker, [rejection_of(&execute)], 9112);
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(workflow, "scn-apply-0-3-9111", OperationType::SceneApply, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "scn-apply-0-3-9111").last().copied() == Some(OperationStatus::Failed),
        Duration::from_millis(500),
    );
    assert_eq!(
        last_error_for(&tracker, "scn-apply-0-3-9111"),
        Some(ErrorCode::CommandsIngressOverload),
        "a full orchestrator inbox must not leave the apply accepted for its TTL, \
         holding the 409 gate shut"
    );
    assert_eq!(failed_parts(&counters), (2, 0), "the sentinel and the parked rejection: both undelivered");
}

#[test]
fn operation_times_out_without_worker_signals_op003() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9003, "op-timeout", OperationType::Discovery, 80),
    );
    wait_until(
        || tail_for(&tracker, "op-timeout").last().copied() == Some(OperationStatus::TimedOut),
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-timeout").last().copied(), Some(OperationStatus::TimedOut));
    assert_eq!(
        last_error_for(&tracker, "op-timeout"),
        Some(ErrorCode::ConfirmationTimeout)
    );
}

#[test]
fn second_begin_supersedes_prior_active_operation_op004() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9100, "op-a", OperationType::Discovery, 600_000),
    );
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9101, "op-b", OperationType::Discovery, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-a").last().copied() == Some(OperationStatus::Cancelled),
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-a").last().copied(), Some(OperationStatus::Cancelled));
    assert_eq!(last_error_for(&tracker, "op-a"), Some(ErrorCode::Superseded));
}

#[test]
fn a_coalescing_begin_given_whole_supersedes_only_its_own_key() {
    let (publisher, tracker, _host) = spawn_harness();
    let whole = |corr, key: &str| {
        let begin = dali2rust_contracts::msg::OperationBeginCommand::with_defaults(
            &dali2rust_contracts::msg::OperationKey::whole(key),
            OperationType::FirmwareUpdate,
        );
        BusFrame::command(dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, corr, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), begin))
    };
    publish(&publisher, BusChannel::Commands, whole(9600, "firmware-update"));
    publish(&publisher, BusChannel::Commands, whole(9601, "firmware-rollback"));
    publish(&publisher, BusChannel::Commands, whole(9602, "firmware-update"));
    wait_until(
        || tail_for(&tracker, "firmware-update").contains(&OperationStatus::Cancelled),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "firmware-rollback"),
        vec![OperationStatus::Accepted],
        "a key given whole is its own resource; a sibling sharing its prefix is not superseded"
    );
}

#[test]
fn a_read_of_one_device_does_not_cancel_a_read_of_another() {
    let (publisher, tracker, _host) = spawn_harness();
    let begin = |corr, key: &str| begin_envelope(corr, key, OperationType::AttributeRead, 600_000);
    publish(&publisher, BusChannel::Commands, begin(9800, "pd-attr-0-3-9800"));
    publish(&publisher, BusChannel::Commands, begin(9801, "pd-attr-0-5-9801"));
    publish(&publisher, BusChannel::Commands, begin(9802, "pd-attr-0-3-9802"));
    wait_until(
        || tail_for(&tracker, "pd-attr-0-3-9802").first().copied() == Some(OperationStatus::Accepted),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "pd-attr-0-5-9801"),
        vec![OperationStatus::Accepted],
        "device 5's read is its own work; a read of device 3 must not cancel it"
    );
    assert_eq!(
        tail_for(&tracker, "pd-attr-0-3-9800").last().copied(),
        Some(OperationStatus::Cancelled),
        "a second read of the same device still supersedes the first"
    );
    assert_eq!(last_error_for(&tracker, "pd-attr-0-3-9800"), Some(ErrorCode::Superseded));
}

#[test]
fn an_apply_opened_while_another_runs_waits_its_turn_instead_of_cancelling_it() {
    let (publisher, tracker, _host) = spawn_harness();
    for (round, op_type) in
        [OperationType::GroupApply, OperationType::SceneApply, OperationType::PolicyApply].into_iter().enumerate()
    {
        let running = 9200 + 2 * round as u64;
        let first = format!("{}-running", op_type.rest_name());
        let second = format!("{}-queued", op_type.rest_name());
        publish(&publisher, BusChannel::Commands, begin_envelope(running, &first, op_type, 600_000));
        publish(&publisher, BusChannel::Commands, begin_envelope(running + 1, &second, op_type, 600_000));
        wait_until(
            || tail_for(&tracker, &second).first().copied() == Some(OperationStatus::Accepted),
            Duration::from_millis(500),
        );
        assert_eq!(
            tail_for(&tracker, &first),
            vec![OperationStatus::Accepted],
            "the orchestrator runs one apply at a time; a second request queues behind it"
        );
        orchestrator_ends(&publisher, running, None);
        orchestrator_ends(&publisher, running + 1, None);
        wait_until(
            || tail_for(&tracker, &second).last().copied() == Some(OperationStatus::Succeeded),
            Duration::from_millis(500),
        );
    }
}

#[test]
fn a_commissioning_begin_never_marks_a_running_one_cancelled() {
    let (publisher, tracker, _host) = spawn_harness();
    for op_type in [
        OperationType::CommissioningIdentify,
        OperationType::CommissioningAddressChange,
        OperationType::CommissioningReplaceDevice,
    ] {
        let corr = 9900 + 2 * op_type as u64;
        let (first, second) = (format!("comm-0-{corr}"), format!("comm-0-{}", corr + 1));
        publish(&publisher, BusChannel::Commands, begin_envelope(corr, &first, op_type, 600_000));
        let begin_second = begin_envelope(corr + 1, &second, op_type, 600_000);
        publish(&publisher, BusChannel::Commands, begin_second);
        wait_until(
            || tail_for(&tracker, &second).first().copied() == Some(OperationStatus::Accepted),
            Duration::from_millis(500),
        );
        assert_eq!(
            tail_for(&tracker, &first),
            vec![OperationStatus::Accepted],
            "the wire still runs the first; the per-adapter 409 keeps them apart, not supersession"
        );
    }
}

#[test]
fn a_second_write_or_button_reading_of_one_device_leaves_the_first_its_own_outcome() {
    let (publisher, tracker, _host) = spawn_harness();
    let (write, reading) = (OperationType::AttributeWrite, OperationType::MemoryBankRead);
    for (corr, family, op_type) in [(9950u64, "pd-wattr", write), (9960, "pd-memlum", write), (9970, "inp-btn", reading)] {
        let (first, second) = (format!("{family}-0-3-{corr}"), format!("{family}-0-3-{}", corr + 1));
        for (workflow, key) in [(corr, &first), (corr + 1, &second)] {
            publish(&publisher, BusChannel::Commands, begin_envelope(workflow, key, op_type, 600_000));
        }
        wait_until(
            || tail_for(&tracker, &second).first().copied() == Some(OperationStatus::Accepted),
            Duration::from_millis(500),
        );
        publish(&publisher, BusChannel::Events, signal_event(corr, OperationWorkerSignal::WorkerFailed, ErrorCode::VerifyFailed));
        publish(&publisher, BusChannel::Events, signal_event(corr + 1, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson));
        wait_until(
            || tail_for(&tracker, &second).last().copied() == Some(OperationStatus::Succeeded),
            Duration::from_millis(500),
        );
        assert_eq!(
            tail_for(&tracker, &first),
            vec![OperationStatus::Accepted, OperationStatus::Failed],
            "the worker runs both in turn, so the first's own outcome is the one to show"
        );
        assert_eq!(last_error_for(&tracker, &first), Some(ErrorCode::VerifyFailed));
    }
}

#[test]
fn registry_reset_cancels_active_operations_op005() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9200, "op-reset", OperationType::Discovery, 600_000),
    );
    let reset = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, 77_777, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::OperationRegistryResetCommand {});
    publish(&publisher, BusChannel::Commands, BusFrame::command(reset));
    wait_until(
        || tail_for(&tracker, "op-reset").last().copied() == Some(OperationStatus::Cancelled),
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-reset").last().copied(), Some(OperationStatus::Cancelled));
    assert_eq!(last_error_for(&tracker, "op-reset"), Some(ErrorCode::RegistryReset));
}

#[test]
fn terminal_operation_is_evicted_after_retention_op006() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope_full(9600, "op-evict", OperationType::Discovery, 600_000, 40, BusId::default().0),
    );
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9600, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tail_for(&tracker, "op-evict").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    wait_until(
        || read.operation_view("op-evict").is_none() && read.list_operation_keys().is_empty(),
        Duration::from_millis(1_000),
    );
    assert!(read.operation_view("op-evict").is_none());
    assert!(read.list_operation_keys().is_empty());
    assert_eq!(tail_for(&tracker, "op-evict").last().copied(), Some(OperationStatus::Succeeded));
}

#[test]
fn begin_for_another_adapter_does_not_supersede_op141() {
    let (publisher, tracker, _host) = spawn_harness();
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9700, "op-a", OperationType::GroupApply, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-a").last().copied() == Some(OperationStatus::Accepted),
        Duration::from_millis(500),
    );
    let other_adapter = BusId::default().0 + 1;
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope_full(9701, "op-b", OperationType::GroupApply, 600_000, DEFAULT_FINISHED_RETENTION_MS, other_adapter),
    );
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9702, "op-c", OperationType::Discovery, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-c").last().copied() == Some(OperationStatus::Accepted),
        Duration::from_millis(500),
    );
    assert_eq!(tail_for(&tracker, "op-a"), vec![OperationStatus::Accepted]);
    assert!(tail_for(&tracker, "op-b").is_empty(), "foreign-adapter begin must be filtered out");
    assert_eq!(last_error_for(&tracker, "op-a"), None);
}

#[test]
fn group_apply_outcomes_aggregate_into_operation_view() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9300, "grp-apply-0-9300", OperationType::GroupApply, 600_000),
    );
    publish(
        &publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9300, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 1 }, group_id: 2, action: GroupMembershipAction::Add, physical_short_address: Some(7), membership: Some(1 << 2), error: None })),
    );
    publish(
        &publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9300, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 2 }, group_id: 5, action: GroupMembershipAction::Remove, physical_short_address: None, membership: None, error: (Some((ErrorCode::VlUnbound, "vl_unbound"))).map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)) })),
    );
    publish(
        &publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9300, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 3 }, group_id: 6, action: GroupMembershipAction::Add, physical_short_address: Some(9), membership: None, error: (Some((ErrorCode::OperationFailed, "dali_transport_error"))).map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)) })),
    );
    orchestrator_ends(&publisher, 9300, Some((ErrorCode::OperationFailed, "dali_transport_error")));

    wait_until(
        || {
            read.operation_view("grp-apply-0-9300")
                .map(|view| view.status == "failed")
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );

    let view = read
        .operation_view("grp-apply-0-9300")
        .expect("operation view");
    assert_eq!(view.operation_id, "grp-apply-0-9300");
    assert_eq!(view.operation_type, "group_apply");
    assert_eq!(view.status, "failed");
    assert_eq!(view.error.as_ref().map(|e| e.code.as_ref()), Some("operation_failed"));
    assert_eq!(
        view.error.as_ref().map(|e| e.message.as_str()),
        Some("dali_transport_error")
    );
    let result = view.result.expect("group apply result");
    let result = result.as_group_apply().expect("group apply variant").clone();
    assert_eq!(result.programmed.len(), 1);
    assert_eq!(result.programmed[0].virtual_lamp_id, 1);
    assert_eq!(result.programmed[0].group_id, 2);
    assert_eq!(result.programmed[0].action, "add");
    assert_eq!(result.programmed[0].physical_short_address, Some(7));
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].virtual_lamp_id, 2);
    assert_eq!(result.skipped[0].reason.as_deref(), Some("vl_unbound"));
    assert_eq!(result.failed.len(), 1);
    assert_eq!(result.failed[0].virtual_lamp_id, 3);
    assert_eq!(result.failed[0].reason.as_deref(), Some("dali_transport_error"));
    assert!(!read.has_active_operation(OperationType::GroupApply, 0));
}

#[test]
fn group_apply_succeeds_when_all_programmed() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9400, "grp-apply-0-9400", OperationType::GroupApply, 600_000),
    );
    for (vl, group, action, short) in [
        (1u8, 2u8, GroupMembershipAction::Add, 1u8),
        (1u8, 7u8, GroupMembershipAction::Remove, 1u8),
        (2u8, 1u8, GroupMembershipAction::Add, 2u8),
    ] {
        publish(
            &publisher,
            BusChannel::Events,
            BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9400, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: vl }, group_id: group, action, physical_short_address: Some(short), membership: None, error: None })),
        );
    }
    orchestrator_ends(&publisher, 9400, None);
    wait_until(
        || {
            read.operation_view("grp-apply-0-9400")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );
    let view = read
        .operation_view("grp-apply-0-9400")
        .expect("operation view");
    assert_eq!(view.status, "succeeded");
    assert!(!read.has_active_operation(OperationType::GroupApply, 0));
}

#[test]
fn only_the_orchestrators_signal_closes_an_apply_and_it_is_never_parked() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9450, "grp-apply-0-9450", OperationType::GroupApply, 600_000),
    );
    publish(
        &publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9450, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 1 }, group_id: 2, action: GroupMembershipAction::Add, physical_short_address: Some(1), membership: Some(1 << 2), error: None })),
    );
    wait_until(
        || {
            read.operation_view("grp-apply-0-9450")
                .and_then(|view| view.result)
                .and_then(|r| r.as_group_apply().map(|g| g.programmed_total))
                == Some(1)
        },
        Duration::from_millis(500),
    );
    assert_eq!(
        read.operation_view("grp-apply-0-9450").map(|v| v.status.to_string()),
        Some("running".to_string()),
        "an outcome is a row of the result, not the end of the run"
    );

    orchestrator_ends(&publisher, 9450, None);
    wait_until(
        || read.operation_view("grp-apply-0-9450").is_some_and(|v| v.status == "succeeded"),
        Duration::from_millis(500),
    );
    assert_eq!(
        tracker.lock().expect("tracker").pending_worker_signal_correlations(),
        0,
        "the closing signal found its operation open instead of being parked as early"
    );
}

#[test]
fn group_apply_buffers_outcome_until_begin() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Events,
        BusFrame::event(dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, 9500, BusId::default().0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent { registry_adapter_id: 0, target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: 3 }, group_id: 2, action: GroupMembershipAction::Add, physical_short_address: None, membership: None, error: (Some((ErrorCode::VlUnbound, "vl_unbound"))).map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)) })),
    );
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9500, "grp-apply-0-9500", OperationType::GroupApply, 600_000),
    );
    orchestrator_ends(&publisher, 9500, None);
    wait_until(
        || {
            read.operation_view("grp-apply-0-9500")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );
    let view = read
        .operation_view("grp-apply-0-9500")
        .expect("operation view");
    assert_eq!(view.status, "succeeded");
    let result = view.result.expect("group apply result");
    let result = result.as_group_apply().expect("group apply variant").clone();
    assert_eq!(result.skipped.len(), 1);
    assert_eq!(result.skipped[0].virtual_lamp_id, 3);
}

#[test]
fn worker_signals_before_begin_are_replayed_after_registration() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9600, OperationWorkerSignal::WorkerStarted, ErrorCode::InvalidJson),
    );
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(9600, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );
    assert!(tail_for(&tracker, "op-early-signal").is_empty());

    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9600, "op-early-signal", OperationType::AttributeRead, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-early-signal").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "op-early-signal"),
        vec![
            OperationStatus::Accepted,
            OperationStatus::Running,
            OperationStatus::Succeeded
        ]
    );
    assert_eq!(
        read.operation_view("op-early-signal").map(|v| v.status.to_string()),
        Some("succeeded".to_string())
    );
    assert_eq!(
        tracker.lock().expect("tracker").pending_worker_signal_correlations(),
        0
    );
}

#[test]
fn group_apply_detail_rows_are_capped_but_totals_stay_exact() {
    const EXPECTED: u16 = 200;
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9700, "grp-apply-0-9700", OperationType::GroupApply, 600_000),
    );
    for i in 0..EXPECTED {
        let vl = (i % 64) as u8;
        let group_id = (i / 64) as u8;
        let frame = BusFrame::event(dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            9700,
            BusId::default().0,
            Some(dali2rust_contracts::msg::Origin::Internal),
            dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent {
                registry_adapter_id: 0,
                target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: vl },
                group_id,
                action: GroupMembershipAction::Add,
                physical_short_address: Some(vl),
                membership: Some(1),
                error: None,
            },
        ));
        wait_until(
            || publisher.try_publish(BusChannel::Events, frame.clone()) == PublishResult::Queued,
            Duration::from_secs(1),
        );
        let expected_counted = i + 1;
        wait_until(
            || {
                read.operation_view("grp-apply-0-9700")
                    .and_then(|view| view.result)
                    .and_then(|r| r.as_group_apply().map(|g| g.programmed_total))
                    .map(|total| total == expected_counted)
                    .unwrap_or(false)
            },
            Duration::from_secs(1),
        );
    }
    orchestrator_ends(&publisher, 9700, None);
    wait_until(
        || {
            read.operation_view("grp-apply-0-9700")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_secs(2),
    );
    let view = read
        .operation_view("grp-apply-0-9700")
        .expect("operation view");
    assert_eq!(view.status, "succeeded");
    let result = view.result.expect("group apply result");
    let result = result.as_group_apply().expect("group apply variant").clone();
    assert_eq!(result.programmed.len(), 128, "detail rows capped");
    assert_eq!(result.programmed_total, EXPECTED, "totals stay exact");
    assert_eq!(result.failed_total, 0);
}

#[test]
fn duplicate_cell_outcome_is_counted_once() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9800, "grp-apply-0-9800", OperationType::GroupApply, 600_000),
    );
    let cell_outcome = |vl: u8, group: u8| {
        BusFrame::event(dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            9800,
            BusId::default().0,
            Some(dali2rust_contracts::msg::Origin::Internal),
            dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent {
                registry_adapter_id: 0,
                target: DaliProgramTarget::VirtualLamp { virtual_lamp_id: vl },
                group_id: group,
                action: GroupMembershipAction::Add,
                physical_short_address: Some(vl),
                membership: Some(1 << group),
                error: None,
            },
        ))
    };
    publish(&publisher, BusChannel::Events, cell_outcome(1, 2));
    publish(&publisher, BusChannel::Events, cell_outcome(1, 2));
    wait_until(
        || {
            read.operation_view("grp-apply-0-9800")
                .and_then(|view| view.result)
                .and_then(|r| r.as_group_apply().map(|g| g.programmed_total))
                .map(|total| total == 1)
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );
    let view = read
        .operation_view("grp-apply-0-9800")
        .expect("operation view");
    assert_eq!(view.status, "running", "duplicate must not finish the run");
    assert_eq!(
        view.result
            .expect("result")
            .as_group_apply()
            .expect("group apply variant")
            .programmed_total,
        1
    );

    publish(&publisher, BusChannel::Events, cell_outcome(2, 2));
    orchestrator_ends(&publisher, 9800, None);
    wait_until(
        || {
            read.operation_view("grp-apply-0-9800")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );
    let result = read
        .operation_view("grp-apply-0-9800")
        .expect("operation view")
        .result
        .expect("group apply result");
    let result = result.as_group_apply().expect("group apply variant");
    assert_eq!(result.programmed_total, 2);
    assert_eq!(result.programmed.len(), 2);
}

fn scene_row_outcome(
    correlation_id: u64,
    virtual_lamp_id: u8,
    action: SceneProgramAction,
    error: Option<(ErrorCode, &str)>,
) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliSceneProgrammedEvent {
            registry_adapter_id: 0,
            target: DaliProgramTarget::VirtualLamp { virtual_lamp_id },
            scene_id: 3,
            action,
            physical_short_address: error.is_none().then_some(7),
            target_state: None,
            scene_level: None,
            error: error
                .map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)),
        },
    ))
}

#[test]
fn scene_apply_buckets_written_updated_cleared_skipped_and_failed() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(9900, "scn-apply-0-3-9900", OperationType::SceneApply, 600_000),
    );
    publish(&publisher, BusChannel::Events, scene_row_outcome(9900, 1, SceneProgramAction::Write, None));
    publish(&publisher, BusChannel::Events, scene_row_outcome(9900, 2, SceneProgramAction::Update, None));
    publish(&publisher, BusChannel::Events, scene_row_outcome(9900, 3, SceneProgramAction::Clear, None));
    publish(
        &publisher,
        BusChannel::Events,
        scene_row_outcome(9900, 9, SceneProgramAction::Write, Some((ErrorCode::VlUnbound, "vl_unbound"))),
    );
    publish(&publisher, BusChannel::Events, scene_row_outcome(9900, 1, SceneProgramAction::Write, None));
    publish(
        &publisher,
        BusChannel::Events,
        scene_row_outcome(9900, 4, SceneProgramAction::Update, Some((ErrorCode::OperationFailed, "dali_transport_error"))),
    );
    orchestrator_ends(&publisher, 9900, Some((ErrorCode::OperationFailed, "dali_transport_error")));
    wait_until(
        || {
            read.operation_view("scn-apply-0-3-9900")
                .map(|view| view.status == "failed")
                .unwrap_or(false)
        },
        Duration::from_millis(500),
    );
    let view = read
        .operation_view("scn-apply-0-3-9900")
        .expect("operation view");
    assert_eq!(view.operation_type, "scene_apply");
    let result = view.result.expect("scene apply result");
    let result = result.as_scene_apply().expect("scene apply variant");
    assert_eq!(result.written_total, 1);
    assert_eq!(result.updated_total, 1);
    assert_eq!(result.cleared_total, 1);
    assert_eq!(result.skipped_total, 1);
    assert_eq!(result.failed_total, 1);
    assert_eq!(result.written[0].virtual_lamp_id, 1);
    assert_eq!(result.skipped[0].reason.as_deref(), Some("vl_unbound"));
    assert_eq!(result.failed[0].virtual_lamp_id, 4);
    assert!(!read.has_active_operation(OperationType::SceneApply, 0));
}

#[test]
fn group_apply_result_json_is_byte_identical_through_the_untagged_wrapper() {
    let plain = OperationGroupApplyResultView {
        programmed: vec![OperationGroupApplyOutcomeView {
            virtual_lamp_id: 1,
            group_id: 2,
            action: "add".to_string(),
            physical_short_address: Some(7),
            reason: None,
        }],
        skipped: Vec::new(),
        failed: Vec::new(),
        programmed_total: 1,
        skipped_total: 0,
        failed_total: 0,
    };
    let view = OperationView {
        operation_id: "grp-apply-0-1".to_string(),
        operation_type: "group_apply".into(),
        status: "succeeded".into(),
        error: None,
        result: Some(OperationApplyResultView::GroupApply(plain.clone())),
        attribute_read_outcomes: None,
    };
    let wrapped = serde_json::to_value(&view).expect("serialize view");
    let direct = serde_json::to_value(&plain).expect("serialize plain result");
    assert_eq!(wrapped["result"], direct, "untagged wrapper must be invisible on the wire");
    let back: OperationView = serde_json::from_value(wrapped).expect("deserialize view");
    assert_eq!(
        back.result.expect("result").as_group_apply(),
        Some(&plain)
    );
}

#[test]
fn poller_origin_signals_do_not_starve_a_racing_real_operation() {
    let (publisher, tracker, _host) = spawn_harness();
    for corr in 20_200..20_220 {
        publish(
            &publisher,
            BusChannel::Events,
            poller_signal_event(corr, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
        );
    }
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(20_999, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );

    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(20_999, "op-after-poller-flood", OperationType::AttributeRead, 600_000),
    );
    wait_until(
        || {
            tail_for(&tracker, "op-after-poller-flood").last().copied()
                == Some(OperationStatus::Succeeded)
        },
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "op-after-poller-flood"),
        vec![OperationStatus::Accepted, OperationStatus::Succeeded]
    );
}

#[test]
fn commissioning_active_is_visible_for_its_registry_adapter() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    for (corr, key, op_type) in [
        (9700, "comm-ident-0-5-9700", OperationType::CommissioningIdentify),
        (9710, "comm-addr-0-5-9-9710", OperationType::CommissioningAddressChange),
        (9720, "comm-repl-0-5-9-9720", OperationType::CommissioningReplaceDevice),
    ] {
        publish(
            &publisher,
            BusChannel::Commands,
            begin_envelope(corr, key, op_type, 600_000),
        );
        wait_until(
            || tail_for(&tracker, key).last().copied() == Some(OperationStatus::Accepted),
            Duration::from_millis(500),
        );
        assert!(
            read.has_active_operation(op_type, 0),
            "active {key} must report busy for registry adapter 0"
        );
    }
}

fn identified_event(correlation_id: u64, key: &str, short_address: u8) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliDeviceIdentifiedEvent {
            registry_adapter_id: 0,
            short_address,
            mechanism: dali2rust_contracts::msg::IdentifyMechanism::IdentifyDevice,
            operation_key: dali2rust_contracts::msg::fixed_text_32(key),
            error: None,
        },
    ))
}

fn addressing_completed_event(correlation_id: u64, key: &str, old: u8, new: u8) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliAddressingCompletedEvent {
            registry_adapter_id: 0,
            old_short_address: old,
            new_short_address: new,
            operation_key: dali2rust_contracts::msg::fixed_text_32(key),
            error: None,
        },
    ))
}

fn device_replaced_event(
    correlation_id: u64,
    key: &str,
    (failed, replacement): (u8, u8),
    restored: bool,
) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliDeviceReplacedEvent {
            registry_adapter_id: 0,
            failed_short_address: failed,
            replacement_short_address: replacement,
            restored_metadata_and_overrides: restored,
            operation_key: dali2rust_contracts::msg::fixed_text_32(key),
            error: None,
        },
    ))
}

fn drive_raced_commissioning_op(
    publisher: &dali2rust_bus::BusPublisher,
    tracker: &TrackerHandle,
    corr: u64,
    key: &str,
    op_type: OperationType,
    outcome: BusFrame,
) -> dali2rust_domain::registry::OperationView {
    let read = OperationTrackerHttpRead(Arc::clone(tracker));
    publish(publisher, BusChannel::Events, outcome);
    publish(
        publisher,
        BusChannel::Events,
        signal_event(corr, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );
    publish(publisher, BusChannel::Commands, begin_envelope(corr, key, op_type, 600_000));
    wait_until(
        || tail_for(tracker, key).last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    read.operation_view(key).expect("operation view")
}

#[test]
fn raced_identify_outcome_is_attached_after_begin_m10() {
    let (publisher, tracker, _host) = spawn_harness();
    let key = "comm-ident-0-5-30000";
    let view = drive_raced_commissioning_op(
        &publisher,
        &tracker,
        30_000,
        key,
        OperationType::CommissioningIdentify,
        identified_event(30_000, key, 5),
    );
    assert_eq!(view.status, "succeeded");
    let result = view
        .result
        .expect("raced identify outcome must be attached to the operation (M10)");
    let identify = result.as_identify().expect("identify result variant");
    assert_eq!(identify.short_address, 5);
    assert_eq!(identify.identify_mechanism, "identify_device");
}

#[test]
fn raced_address_change_outcome_is_attached_after_begin_m10() {
    let (publisher, tracker, _host) = spawn_harness();
    let key = "comm-addr-0-5-9-30100";
    let view = drive_raced_commissioning_op(
        &publisher,
        &tracker,
        30_100,
        key,
        OperationType::CommissioningAddressChange,
        addressing_completed_event(30_100, key, 5, 9),
    );
    assert_eq!(view.status, "succeeded");
    let result = view
        .result
        .expect("raced address-change outcome must be attached to the operation (M10)");
    let change = result.as_address_change().expect("address change result variant");
    assert_eq!(change.old_short_address, 5);
    assert_eq!(change.new_short_address, 9);
}

#[test]
fn raced_replace_device_outcome_is_attached_after_begin_m10() {
    let (publisher, tracker, _host) = spawn_harness();
    for (corr, restored) in [(30_200u64, true), (30_210, false)] {
        let key = format!("comm-repl-0-5-9-{corr}");
        let view = drive_raced_commissioning_op(
            &publisher,
            &tracker,
            corr,
            &key,
            OperationType::CommissioningReplaceDevice,
            device_replaced_event(corr, &key, (5, 9), restored),
        );
        assert_eq!(view.status, "succeeded");
        let result = view
            .result
            .expect("raced replace-device outcome must be attached to the operation (M10)");
        let replace = result.as_replace_device().expect("replace device result variant");
        assert_eq!((replace.failed_short_address, replace.replacement_short_address), (5, 9));
        let moved = replace.restored.metadata_and_overrides;
        assert_eq!(moved, restored, "the result names what moved");
    }
}

#[test]
fn expired_pending_entries_age_out_and_free_the_cap_m10() {
    let (publisher, tracker, counters, _host) = spawn_harness_with_counters();
    for corr in 31_000..31_016u64 {
        publish(
            &publisher,
            BusChannel::Events,
            signal_event(corr, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
        );
    }
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 16,
        Duration::from_millis(500),
    );
    tracker.lock().expect("tracker").expire_pending_entries();
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 0,
        Duration::from_millis(500),
    );
    assert_eq!(
        tracker.lock().expect("tracker").pending_worker_signal_correlations(),
        0,
        "pending entries older than the TTL must be evicted (M10)"
    );
    assert!(
        counters
            .pending_outcomes_expired
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 16,
        "eviction must be visible in pending_outcomes_expired (M10)"
    );

    publish(
        &publisher,
        BusChannel::Events,
        signal_event(31_999, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(31_999, "op-after-expiry", OperationType::AttributeRead, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-after-expiry").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "op-after-expiry"),
        vec![OperationStatus::Accepted, OperationStatus::Succeeded],
        "a raced outcome after eviction must land and complete the operation (M10)"
    );
}

#[test]
fn commissioning_active_does_not_block_another_registry_adapter() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(
            9730,
            "comm-ident-0-5-9730",
            OperationType::CommissioningIdentify,
            600_000,
        ),
    );
    wait_until(
        || tail_for(&tracker, "comm-ident-0-5-9730").last().copied()
            == Some(OperationStatus::Accepted),
        Duration::from_millis(500),
    );
    assert!(
        !read.has_active_operation(OperationType::CommissioningIdentify, 1),
        "an identify on registry adapter 0 must not 409 registry adapter 1"
    );
}

#[test]
fn a_bus_job_is_visible_for_its_registry_adapter_only() {
    let (publisher, tracker, _host) = spawn_harness();
    let read = OperationTrackerHttpRead(Arc::clone(&tracker));
    for (corr, adapter_id, key, op_type) in [
        (9740, 10, "inp-comm-10-9740", OperationType::CommissioningAddressChange),
        (9750, 10, "inp-id-10-3-9750", OperationType::CommissioningIdentify),
        (9760, 10, "inp-scan-10-9760", OperationType::Discovery),
        (9770, 11, "pd-disc-11-9770", OperationType::Discovery),
        (9780, 10, "btn-fw-10-9780", OperationType::ButtonFirmwareUpdate),
    ] {
        assert!(!read.has_active_operation(op_type, adapter_id), "{key} has not begun");
        publish(&publisher, BusChannel::Commands, begin_envelope(corr, key, op_type, 600_000));
        wait_until(
            || tail_for(&tracker, key).last().copied() == Some(OperationStatus::Accepted),
            Duration::from_millis(500),
        );
        assert!(read.has_active_operation(op_type, adapter_id), "active {key} must report busy for its adapter");
        for other in [0, 1] {
            let busy = read.has_active_operation(op_type, other);
            assert!(!busy, "active {key} must not 409 registry adapter {other}");
        }
    }
}

const TIMED_OUT_TTL_MS: u32 = 1;

#[test]
fn late_signals_of_closed_operations_leave_room_for_an_early_one() {
    let (publisher, tracker, _host) = spawn_harness();
    let first_closed = 41_000u64;
    let cap = u64::try_from(MAX_PENDING_CORRELATIONS).expect("a correlation count");
    for corr in first_closed..first_closed + cap {
        let key = format!("op-late-{corr}-{corr}");
        publish(
            &publisher,
            BusChannel::Commands,
            begin_envelope(corr, &key, OperationType::Discovery, TIMED_OUT_TTL_MS),
        );
        wait_until(
            || tail_for(&tracker, &key).last().copied() == Some(OperationStatus::TimedOut),
            Duration::from_millis(500),
        );
        publish(
            &publisher,
            BusChannel::Events,
            signal_event(corr, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
        );
    }
    let early = 41_999u64;
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(early, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );

    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(early, "op-early-after-late", OperationType::AttributeRead, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-early-after-late").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    assert_eq!(
        tracker.lock().expect("tracker").pending_worker_signal_correlations(),
        0,
        "a signal for an operation the tracker closed is not held for its TTL"
    );
}

fn flood_unclaimed_signals(publisher: &dali2rust_bus::BusPublisher, tracker: &TrackerHandle, first: u64) {
    let cap = u64::try_from(MAX_PENDING_CORRELATIONS).expect("a correlation count");
    for corr in first..first + cap {
        let api = dali2rust_contracts::msg::Origin::Api;
        let refused = signal_event_with_origin(corr, OperationWorkerSignal::WorkerFailed, ErrorCode::Conflict, api);
        publish(publisher, BusChannel::Events, refused);
    }
    let parked = || tracker.lock().expect("tracker").pending_worker_signal_correlations() == MAX_PENDING_CORRELATIONS;
    wait_until(parked, Duration::from_millis(500));
}

#[test]
fn a_burst_of_unclaimed_signals_never_crowds_out_an_operations_early_one() {
    let (publisher, tracker, _host) = spawn_harness();
    let fence = 44_900u64;
    publish(&publisher, BusChannel::Commands, begin_envelope(fence, "op-fence-44900", OperationType::Discovery, 600_000));
    wait_until(|| tail_for(&tracker, "op-fence-44900") == vec![OperationStatus::Accepted], Duration::from_millis(500));
    flood_unclaimed_signals(&publisher, &tracker, 44_000);
    let early = 44_999u64;
    publish(&publisher, BusChannel::Events, signal_event(early, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson));
    publish(&publisher, BusChannel::Events, signal_event(fence, OperationWorkerSignal::WorkerStarted, ErrorCode::InvalidJson));
    wait_until(|| tail_for(&tracker, "op-fence-44900").last().copied() == Some(OperationStatus::Running), Duration::from_millis(500));

    publish(&publisher, BusChannel::Commands, begin_envelope(early, "op-early-after-burst", OperationType::AttributeRead, 600_000));
    wait_until(
        || tail_for(&tracker, "op-early-after-burst").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
    assert_eq!(
        tail_for(&tracker, "op-early-after-burst").last().copied(),
        Some(OperationStatus::Succeeded),
        "sixteen synchronous outcomes nobody claims must not refuse the 202 operation's own"
    );
}

fn rejection_of(command: &dali2rust_contracts::msg::CommandEnvelope) -> BusFrame {
    let rejection = dali2rust_contracts::bus::synthetic_delivery_rejected_envelope(command)
        .expect("the bus builds one for every rejected command");
    BusFrame::Confirmation(std::sync::Arc::new(rejection))
}

fn rule_enable_rejection(correlation_id: u64) -> BusFrame {
    rejection_of(&dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        BusId::default().0,
        Some(dali2rust_contracts::msg::Origin::Api),
        dali2rust_contracts::msg::RuleEnableCommand {
            name: dali2rust_contracts::msg::fixed_text_64("porch"),
            enabled: true,
        },
    ))
}

fn deliver_rejections(
    publisher: &dali2rust_bus::BusPublisher,
    tracker: &TrackerHandle,
    rejections: impl IntoIterator<Item = BusFrame>,
    sentinel: u64,
) {
    let key = format!("op-sentinel-{sentinel}");
    publish(publisher, BusChannel::Commands, begin_envelope(sentinel, &key, OperationType::AttributeWrite, 600_000));
    wait_until(|| tail_for(tracker, &key) == vec![OperationStatus::Accepted], Duration::from_millis(500));
    for rejection in rejections {
        publish(publisher, BusChannel::Confirmations, rejection);
    }
    publish(publisher, BusChannel::Confirmations, rule_enable_rejection(sentinel));
    wait_until(
        || tail_for(tracker, &key).last().copied() == Some(OperationStatus::Failed),
        Duration::from_millis(500),
    );
}

fn reject_outside_any_operation(publisher: &dali2rust_bus::BusPublisher, tracker: &TrackerHandle, first: u64) {
    let count = u64::try_from(MAX_PENDING_CORRELATIONS).expect("a correlation count");
    let rejections = (first..first + count).map(rule_enable_rejection);
    deliver_rejections(publisher, tracker, rejections, first + count);
}

#[test]
fn rejections_outside_any_operation_leave_room_for_an_early_signal() {
    let (publisher, tracker, _host) = spawn_harness();
    reject_outside_any_operation(&publisher, &tracker, 42_000);

    let early = 42_999u64;
    publish(
        &publisher,
        BusChannel::Events,
        signal_event(early, OperationWorkerSignal::WorkerSucceeded, ErrorCode::InvalidJson),
    );
    wait_until(
        || tracker.lock().expect("tracker").pending_worker_signal_correlations() == 1,
        Duration::from_millis(500),
    );
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(early, "op-early-after-rejections", OperationType::AttributeRead, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-early-after-rejections").last().copied() == Some(OperationStatus::Succeeded),
        Duration::from_millis(500),
    );
}

#[test]
fn an_early_rejection_still_fails_its_operation_after_a_flood_of_foreign_ones() {
    let (publisher, tracker, _host) = spawn_harness();
    reject_outside_any_operation(&publisher, &tracker, 43_000);
    reject_outside_any_operation(&publisher, &tracker, 43_100);

    let live = 43_999u64;
    deliver_rejections(&publisher, &tracker, [rule_enable_rejection(live)], 43_998);
    publish(
        &publisher,
        BusChannel::Commands,
        begin_envelope(live, "op-rejected-after-flood", OperationType::AttributeWrite, 600_000),
    );
    wait_until(
        || tail_for(&tracker, "op-rejected-after-flood").last().copied() == Some(OperationStatus::Failed),
        Duration::from_millis(500),
    );
    assert_eq!(
        last_error_for(&tracker, "op-rejected-after-flood"),
        Some(ErrorCode::CommandsIngressOverload),
        "rejections of commands outside any operation must not crowd out a live one's"
    );
}
