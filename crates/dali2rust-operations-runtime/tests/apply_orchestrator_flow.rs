use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, PublishResult,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, CompactErrorPayload, DaliProgramTarget, DaliSceneTargetState, ErrorCode, FadeWrite,
    GroupApplyExecuteCommand, Origin, PowerState, RoomFadeExecuteCommand, SceneApplyExecuteCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    AdapterReadPort, AdapterView, GroupApplyRowView, GroupApplySnapshot,
    GroupMembershipMatrixView, GroupReadPort, GroupView, OperationReadPort, OperationRoomFadeOutcomeView,
    OperationRoomFadeResultView, OperationView, SceneApplyRowView, SceneApplySnapshot, SceneMatrixView, SceneReadPort,
    SceneView,
};
use dali2rust_domain::rooms::{LampFade, RoomFade, RoomLamp};
use dali2rust_operations_runtime::runtime::apply_pacing::PREEMPT_RETRIES;
use dali2rust_operations_runtime::{
    spawn_apply_orchestrator_worker, spawn_operation_tracker_worker, ApplyOrchestratorCounters, ApplyOrchestratorPorts,
    OperationTrackerCounters, OperationTrackerHttpRead, OperationTrackerInner,
    APPLY_ORCHESTRATOR_HANDLED_COMMANDS, APPLY_ORCHESTRATOR_HANDLED_EVENTS,
    OPERATION_TRACKER_HANDLED_COMMANDS, OPERATION_TRACKER_HANDLED_EVENTS,
};
use dali2rust_test_support::{wait_until, HeldRoomFade, NoChannelParts, NoWireNeighbours};

const APPLIED_SCENE_ID: u8 = 3;

struct StubGroupReadPort {
    rows: Vec<GroupApplyRowView>,
    policy_cells: Vec<dali2rust_domain::registry::PolicyApplyCell>,
    scene_rows: Vec<SceneApplyRowView>,
}

impl AdapterReadPort for StubGroupReadPort {
    fn adapter_count(&self) -> u8 {
        1
    }
    fn adapter_view(&self, _adapter_id: u8) -> Option<AdapterView> {
        None
    }
    fn list_adapter_views(&self) -> Vec<AdapterView> {
        Vec::new()
    }
}

impl GroupReadPort for StubGroupReadPort {
    fn group_view(&self, _adapter_id: u8, _group_id: u8) -> Option<GroupView> {
        None
    }
    fn list_group_views(&self, _adapter_id: u8) -> Vec<GroupView> {
        Vec::new()
    }
    fn group_membership_matrix_view(&self, _adapter_id: u8) -> Option<GroupMembershipMatrixView> {
        None
    }
    fn group_apply_snapshot(&self, adapter_id: u8) -> Option<GroupApplySnapshot> {
        (adapter_id == 0).then(|| GroupApplySnapshot {
            adapter_id,
            rows: self.rows.clone(),
        })
    }

}

impl dali2rust_domain::registry::PolicyApplyReadPort for StubGroupReadPort {
    fn policy_apply_targets(
        &self,
        adapter_id: u8,
    ) -> Option<Vec<dali2rust_domain::registry::PolicyApplyCell>> {
        (adapter_id == 0).then(|| self.policy_cells.clone())
    }
}

impl SceneReadPort for StubGroupReadPort {
    fn scene_view(&self, _adapter_id: u8, _scene_id: u8) -> Option<SceneView> {
        None
    }
    fn list_scene_views(&self, _adapter_id: u8) -> Vec<SceneView> {
        Vec::new()
    }
    fn scene_matrix_view(&self, _adapter_id: u8, _scene_id: u8) -> Option<SceneMatrixView> {
        None
    }
    fn scene_apply_snapshot(&self, adapter_id: u8, scene_id: u8) -> Option<SceneApplySnapshot> {
        (adapter_id == 0 && scene_id == APPLIED_SCENE_ID).then(|| SceneApplySnapshot {
            adapter_id,
            scene_id,
            rows: self.scene_rows.clone(),
        })
    }
}

struct Harness {
    _host: dali2rust_bus::BusHost,
    publisher: BusPublisher,
    read: OperationTrackerHttpRead,
    _fake_dali: std::thread::JoinHandle<()>,
    fake_dali_peak_backlog: Arc<AtomicU32>,
    orchestrator_counters: Arc<ApplyOrchestratorCounters>,
    attribute_writes: Arc<Mutex<Vec<u8>>>,
}

fn spawn_harness(rows: Vec<GroupApplyRowView>) -> Harness {
    spawn_harness_with_mute(rows, Arc::new(AtomicBool::new(false)))
}

fn spawn_harness_with_mute(rows: Vec<GroupApplyRowView>, mute: Arc<AtomicBool>) -> Harness {
    spawn_harness_full(rows, Vec::new(), Vec::new(), mute)
}

fn spawn_harness_with_policy(
    policy_cells: Vec<dali2rust_domain::registry::PolicyApplyCell>,
) -> Harness {
    spawn_harness_full(
        Vec::new(),
        policy_cells,
        Vec::new(),
        Arc::new(AtomicBool::new(false)),
    )
}

fn spawn_harness_with_scene(scene_rows: Vec<SceneApplyRowView>) -> Harness {
    spawn_harness_full(
        Vec::new(),
        Vec::new(),
        scene_rows,
        Arc::new(AtomicBool::new(false)),
    )
}

fn spawn_harness_full(
    rows: Vec<GroupApplyRowView>,
    policy_cells: Vec<dali2rust_domain::registry::PolicyApplyCell>,
    scene_rows: Vec<SceneApplyRowView>,
    mute: Arc<AtomicBool>,
) -> Harness {
    spawn_harness_over(StubGroupReadPort { rows, policy_cells, scene_rows }, HeldRoomFade::default(), mute)
}

fn spawn_harness_over(registry: StubGroupReadPort, fades: HeldRoomFade, mute: Arc<AtomicBool>) -> Harness {
    const FAKE_DALI_HANDLED: &[&str] = &[
        "DaliProgramGroupMembershipCommand",
        "DaliProgramSceneCommand",
        "DaliWriteAttributesCommand",
    ];
    let config = BusConfig {
        commands_ingress: 4,
        ..BusConfig::default()
    };
    let (host, publisher, (apply_cmd_rx, tracker_cmd_rx, dali_cmd_rx, apply_ev_rx, tracker_ev_rx, tracker_conf_rx)) =
        BusHost::spawn(config, |reg| {
            (
                reg.subscribe_commands(4, APPLY_ORCHESTRATOR_HANDLED_COMMANDS),
                reg.subscribe_commands(16, OPERATION_TRACKER_HANDLED_COMMANDS),
                reg.subscribe_commands(1, FAKE_DALI_HANDLED),
                reg.subscribe_events(16, APPLY_ORCHESTRATOR_HANDLED_EVENTS),
                reg.subscribe_events(64, OPERATION_TRACKER_HANDLED_EVENTS),
                reg.subscribe_confirmations(16),
            )
        });

    let tracker = Arc::new(Mutex::new(OperationTrackerInner::new()));
    let _tracker_join = spawn_operation_tracker_worker(
        tracker_cmd_rx,
        tracker_ev_rx,
        tracker_conf_rx,
        publisher.clone(),
        BusId::default(),
        Arc::clone(&tracker),
        Arc::new(OperationTrackerCounters::default()),
    );
    let orchestrator_counters = Arc::new(ApplyOrchestratorCounters::default());
    let ports = ApplyOrchestratorPorts {
        publisher: publisher.clone(),
        bus_id: BusId::default(),
        read_port: Arc::new(registry),
        operations: Arc::new(OperationTrackerHttpRead(Arc::clone(&tracker))),
        lamps: Arc::new(NoChannelParts),
        wire: Arc::new(NoWireNeighbours),
        fades: Arc::new(fades),
        counters: Arc::clone(&orchestrator_counters),
    };
    let _orch_join = spawn_apply_orchestrator_worker(apply_cmd_rx, apply_ev_rx, ports);

    let fake_dali_peak_backlog = Arc::new(AtomicU32::new(0));
    let peak = Arc::clone(&fake_dali_peak_backlog);
    let attribute_writes = Arc::new(Mutex::new(Vec::new()));
    let writes = Arc::clone(&attribute_writes);
    let fake_publisher = publisher.clone();
    let dali_rx: BusSubscriberRx = dali_cmd_rx;
    let fake_dali = std::thread::spawn(move || {
        while let Ok(frame) = dali_rx.recv() {
            let mut backlog = 1u32;
            let mut frames = vec![frame];
            while let Ok(extra) = dali_rx.try_recv() {
                backlog += 1;
                frames.push(extra);
            }
            peak.fetch_max(backlog, Ordering::Relaxed);
            if mute.load(Ordering::Relaxed) {
                continue;
            }
            for frame in frames {
                answer_program_command(&fake_publisher, &frame, &writes);
            }
        }
    });

    Harness {
        _host: host,
        publisher,
        read: OperationTrackerHttpRead(tracker),
        _fake_dali: fake_dali,
        fake_dali_peak_backlog,
        orchestrator_counters,
        attribute_writes,
    }
}

fn answer_program_command(
    publisher: &BusPublisher,
    frame: &BusFrame,
    attribute_writes: &Arc<Mutex<Vec<u8>>>,
) {
    let BusFrame::Command(ce) = frame else {
        return;
    };
    match &ce.payload {
        BusCommandPayload::DaliProgramGroupMembershipCommand(cmd) => {
            answer_group_membership(publisher, ce.meta.correlation_id, ce.meta.target_adapter_id, cmd);
        }
        BusCommandPayload::DaliProgramSceneCommand(cmd) => {
            answer_program_scene(publisher, ce.meta.correlation_id, ce.meta.target_adapter_id, cmd);
        }
        BusCommandPayload::DaliWriteAttributesCommand(cmd) => {
            attribute_writes.lock().expect("writes").push(cmd.short_address);
            answer_write_attributes(publisher, ce.meta.correlation_id, ce.meta.target_adapter_id, cmd);
        }
        _ => {}
    }
}

const REFUSING_ADAPTER: u8 = 1;
const YIELDS_AFTER_ITS_FADE_TIME: u8 = 26;
const ALWAYS_YIELDS: u8 = 27;
const REFUSALS: [(u8, ErrorCode, &str); 4] = [
    (ALWAYS_YIELDS, ErrorCode::Preempted, "preempted"),
    (22, ErrorCode::VerifyFailed, "verify_failed"),
    (23, ErrorCode::VerifyUnanswered, "verify_unanswered"),
    (24, ErrorCode::UnsupportedCapability, "no_extended_fade_time"),
];

fn refusal_of(cmd: &dali2rust_contracts::msg::DaliWriteAttributesCommand) -> Option<CompactErrorPayload> {
    let refuses = |(short, _, _): &&(u8, ErrorCode, &str)| (cmd.registry_adapter_id, cmd.short_address) == (REFUSING_ADAPTER, *short);
    if (cmd.registry_adapter_id, cmd.short_address) == (REFUSING_ADAPTER, YIELDS_AFTER_ITS_FADE_TIME) && cmd.fade_time_ms.is_some() {
        return Some(CompactErrorPayload::new(ErrorCode::Preempted, "preempted"));
    }
    REFUSALS.iter().find(refuses).map(|(_, code, message)| CompactErrorPayload::new(*code, *message))
}

fn answer_write_attributes(
    publisher: &BusPublisher,
    correlation_id: u64,
    target_adapter_id: u16,
    cmd: &dali2rust_contracts::msg::DaliWriteAttributesCommand,
) {
    let written = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        target_adapter_id,
        Some(Origin::Internal),
        dali2rust_contracts::msg::DaliAttributesWrittenEvent {
            short_address: cmd.short_address,
            registry_adapter_id: cmd.registry_adapter_id,
            fade_time_ms: cmd.fade_time_ms.filter(|_| cmd.short_address != ALWAYS_YIELDS),
            fade_rate: None,
            power_on_level: cmd.power_on_level,
            system_failure_level: cmd.system_failure_level,
            extended_fade_time_ms: None,
            tc_coolest_mirek: None,
            tc_warmest_mirek: None,
            min_level: None,
            max_level: None,
            dimming_curve: None, switching: Default::default(),
            error: refusal_of(cmd),
        },
    );
    publish_until_queued(publisher, written);
    if !cmd.signals_operation {
        return;
    }
    for signal in [
        dali2rust_contracts::msg::OperationWorkerSignalEvent::started(correlation_id),
        dali2rust_contracts::msg::OperationWorkerSignalEvent::succeeded(correlation_id),
    ] {
        let ev = dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            correlation_id,
            target_adapter_id,
            Some(Origin::Internal),
            signal,
        );
        publish_until_queued(publisher, ev);
    }
}

fn answer_group_membership(
    publisher: &BusPublisher,
    correlation_id: u64,
    target_adapter_id: u16,
    cmd: &dali2rust_contracts::msg::DaliProgramGroupMembershipCommand,
) {
    let DaliProgramTarget::VirtualLamp { virtual_lamp_id } = cmd.target else {
        return;
    };
    let outcome = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        target_adapter_id,
        Some(Origin::Internal),
        dali2rust_contracts::msg::DaliGroupMembershipProgrammedEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            target: cmd.target,
            group_id: cmd.group_id,
            action: cmd.action,
            physical_short_address: Some(virtual_lamp_id),
            membership: Some(1u16 << cmd.group_id),
            error: None,
        },
    );
    publish_until_queued(publisher, outcome);
}

fn answer_program_scene(
    publisher: &BusPublisher,
    correlation_id: u64,
    target_adapter_id: u16,
    cmd: &dali2rust_contracts::msg::DaliProgramSceneCommand,
) {
    let DaliProgramTarget::VirtualLamp { virtual_lamp_id } = cmd.target else {
        return;
    };
    let outcome = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        target_adapter_id,
        Some(Origin::Internal),
        dali2rust_contracts::msg::DaliSceneProgrammedEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            target: cmd.target,
            scene_id: cmd.scene_id,
            action: cmd.action,
            physical_short_address: Some(virtual_lamp_id),
            target_state: cmd.target_state,
            scene_level: cmd.target_state.and_then(|state| state.level),
            error: None,
        },
    );
    publish_until_queued(publisher, outcome);
}

fn publish_until_queued(
    publisher: &BusPublisher,
    event: dali2rust_contracts::msg::EventEnvelope,
) {
    wait_until(
        || {
            publisher.try_publish(BusChannel::Events, BusFrame::event(event.clone()))
                == PublishResult::Queued
        },
        Duration::from_secs(1),
    );
}

fn bound_row(vl: u8, changed_groups: u16) -> GroupApplyRowView {
    GroupApplyRowView {
        virtual_lamp_id: vl,
        desired_groups_mask: changed_groups,
        applied_groups_mask: 0,
        binding_short: Some(vl),
    }
}

fn unbound_row(vl: u8, changed_groups: u16) -> GroupApplyRowView {
    GroupApplyRowView {
        virtual_lamp_id: vl,
        desired_groups_mask: changed_groups,
        applied_groups_mask: 0,
        binding_short: None,
    }
}

fn open_operation(
    publisher: &BusPublisher,
    workflow: u64,
    operation_key: &str,
    operation_type: dali2rust_contracts::msg::OperationType,
) {
    let begin = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(Origin::Api),
        dali2rust_contracts::msg::OperationBeginCommand::with_defaults(&dali2rust_contracts::msg::OperationKey::whole(operation_key), operation_type),
    );
    assert_eq!(
        publisher.try_publish(BusChannel::Commands, BusFrame::command(begin)),
        PublishResult::Queued
    );
}

fn publish_execute(publisher: &BusPublisher, workflow: u64, operation_key: &str) {
    open_operation(publisher, workflow, operation_key, dali2rust_contracts::msg::OperationType::GroupApply);
    let execute = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(Origin::Api),
        GroupApplyExecuteCommand {
            registry_adapter_id: 0,
            operation_key: dali2rust_contracts::msg::fixed_text_32(operation_key),
        },
    );
    assert_eq!(
        publisher.try_publish(BusChannel::Commands, BusFrame::command(execute)),
        PublishResult::Queued
    );
}

#[test]
fn paced_apply_converges_through_a_one_slot_worker_inbox() {
    let mut rows: Vec<GroupApplyRowView> = (0..4).map(|vl| bound_row(vl, 0xFFFF)).collect();
    rows.push(unbound_row(10, 0xFFFF));
    rows.push(unbound_row(11, 0xFFFF));
    let harness = spawn_harness(rows);

    publish_execute(&harness.publisher, 7001, "grp-apply-0-7001");
    wait_until(
        || {
            harness
                .read
                .operation_view("grp-apply-0-7001")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_secs(10),
    );
    let view = harness
        .read
        .operation_view("grp-apply-0-7001")
        .expect("operation view");
    assert_eq!(view.status, "succeeded", "view: {view:?}");
    let result = view.result.expect("group apply result");
    let result = result.as_group_apply().expect("group apply variant").clone();
    assert_eq!(result.programmed_total, 64);
    assert_eq!(result.skipped_total, 32);
    assert_eq!(result.failed_total, 0);
    assert_eq!(
        harness.fake_dali_peak_backlog.load(Ordering::Relaxed),
        1,
        "window-of-1: never more than one program command in flight"
    );
    assert_eq!(
        harness
            .orchestrator_counters
            .cells_published
            .load(Ordering::Relaxed),
        64
    );
    assert_eq!(
        harness
            .orchestrator_counters
            .terminal_signal_publish_failed
            .load(Ordering::Relaxed),
        0,
        "terminal safety-net signal must publish on the success path"
    );
}

#[test]
fn missing_adapter_snapshot_fails_the_operation() {
    let harness = spawn_harness(Vec::new());
    open_operation(
        &harness.publisher,
        7002,
        "grp-apply-3-7002",
        dali2rust_contracts::msg::OperationType::GroupApply,
    );
    let execute = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        7002,
        BusId::default().0,
        Some(Origin::Api),
        GroupApplyExecuteCommand {
            registry_adapter_id: 3,
            operation_key: dali2rust_contracts::msg::fixed_text_32("grp-apply-3-7002"),
        },
    );
    assert_eq!(
        harness
            .publisher
            .try_publish(BusChannel::Commands, BusFrame::command(execute)),
        PublishResult::Queued
    );
    wait_until(
        || {
            harness
                .read
                .operation_view("grp-apply-3-7002")
                .map(|view| view.status == "failed")
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    );
    let view = harness
        .read
        .operation_view("grp-apply-3-7002")
        .expect("operation view");
    assert_eq!(view.status, "failed");
    assert_eq!(view.error.expect("error").code, "not_found");
}

#[test]
fn empty_diff_run_succeeds_with_zero_outcomes() {
    let rows = vec![GroupApplyRowView {
        virtual_lamp_id: 0,
        desired_groups_mask: 0b1010,
        applied_groups_mask: 0b1010,
        binding_short: Some(0),
    }];
    let harness = spawn_harness(rows);
    publish_execute(&harness.publisher, 7003, "grp-apply-0-7003");
    wait_until(
        || {
            harness
                .read
                .operation_view("grp-apply-0-7003")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    );
    assert_eq!(
        harness
            .read
            .operation_view("grp-apply-0-7003")
            .map(|view| view.status.to_string()),
        Some("succeeded".to_string())
    );
}

#[test]
fn a_run_aborts_when_its_operation_ends_even_with_no_event_to_hear() {
    assert!(
        !APPLY_ORCHESTRATOR_HANDLED_EVENTS.contains(&"OperationStatusChangedEvent"),
        "this test proves the POLL carries the abort; if the event is routed \
         here again it could be carrying it instead"
    );

    let mute = Arc::new(AtomicBool::new(true));
    let rows: Vec<GroupApplyRowView> = (0..4).map(|vl| bound_row(vl, 0xFFFF)).collect();
    let harness = spawn_harness_with_mute(rows, Arc::clone(&mute));

    publish_execute(&harness.publisher, 7010, "grp-apply-0-7010");
    wait_until(
        || {
            harness
                .orchestrator_counters
                .cells_published
                .load(Ordering::Relaxed)
                > 0
        },
        Duration::from_secs(5),
    );

    let reset = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        7011,
        BusId::default().0,
        Some(Origin::Api),
        dali2rust_contracts::msg::OperationRegistryResetCommand::default(),
    );
    assert_eq!(
        harness
            .publisher
            .try_publish(BusChannel::Commands, BusFrame::command(reset)),
        PublishResult::Queued
    );

    wait_until(
        || {
            harness
                .orchestrator_counters
                .runs_aborted
                .load(Ordering::Relaxed)
                > 0
        },
        Duration::from_millis(2_000),
    );
    assert_eq!(
        harness
            .orchestrator_counters
            .runs_aborted
            .load(Ordering::Relaxed),
        1,
        "the run must abandon an operation nobody is waiting on"
    );
    assert_eq!(
        harness.orchestrator_counters.runs_aborted_ended.load(Ordering::Relaxed),
        1,
        "its operation ended: the abort's cause is the ending"
    );
    let published = harness
        .orchestrator_counters
        .cells_published
        .load(Ordering::Relaxed);
    assert!(
        published < 64,
        "the run kept driving the wire after its operation ended: {published} of 64 cells"
    );
    drop(mute);
}

#[test]
fn a_policy_apply_reaches_every_device_and_not_only_the_first() {
    let cells: Vec<dali2rust_domain::registry::PolicyApplyCell> = (0..6)
        .map(|short_address| dali2rust_domain::registry::PolicyApplyCell {
            short_address,
            system_failure_level: Some(0),
            power_on_level: Some(0),
            known_device_types: None,
            excepted: false,
        })
        .collect();
    let harness = spawn_harness_with_policy(cells);
    publish_policy_execute(&harness.publisher, 7020, "policy-apply-0-7020");

    wait_until(
        || {
            harness
                .read
                .operation_view("policy-apply-0-7020")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_secs(10),
    );
    let view = harness
        .read
        .operation_view("policy-apply-0-7020")
        .expect("operation view");
    assert_eq!(view.status, "succeeded", "view: {view:?}");
    assert_eq!(
        *harness.attribute_writes.lock().expect("writes"),
        vec![0u8, 1, 2, 3, 4, 5],
        "every known device is written, in order",
    );
    assert_eq!(
        harness
            .orchestrator_counters
            .runs_aborted
            .load(Ordering::Relaxed),
        0,
        "a cell's own worker signal must not end the run's operation",
    );
    assert_eq!(
        harness
            .orchestrator_counters
            .outcome_timeouts
            .load(Ordering::Relaxed),
        0,
        "the written event is the cell's outcome and must be routed here",
    );
}

const EXCEPTED_SHORTS: [u8; 2] = [1, 3];

fn policy_cell(short_address: u8) -> dali2rust_domain::registry::PolicyApplyCell {
    dali2rust_domain::registry::PolicyApplyCell {
        short_address,
        system_failure_level: Some(0),
        power_on_level: Some(0),
        known_device_types: None,
        excepted: EXCEPTED_SHORTS.contains(&short_address),
    }
}

fn outcome_shorts(rows: &[dali2rust_domain::registry::OperationPolicyApplyOutcomeView]) -> Vec<u8> {
    rows.iter().map(|row| row.short_address).collect()
}

#[test]
fn a_policy_apply_skips_an_excepted_device_and_reports_it_skipped_not_written() {
    let harness = spawn_harness_with_policy((0..4).map(policy_cell).collect());
    publish_policy_execute(&harness.publisher, 7021, "policy-apply-0-7021");
    let finished = || harness.read.operation_view("policy-apply-0-7021");
    wait_until(|| finished().is_some_and(|view| view.status == "succeeded"), Duration::from_secs(10));
    let view = finished().expect("operation view");
    assert_eq!(view.status, "succeeded", "view: {view:?}");
    assert_eq!(*harness.attribute_writes.lock().expect("writes"), vec![0u8, 2], "an excepted device is never written");
    let result = view.result.expect("policy apply result");
    let result = result.as_policy_apply().expect("policy apply variant").clone();
    assert_eq!(outcome_shorts(&result.written), vec![0, 2]);
    assert_eq!(outcome_shorts(&result.skipped), EXCEPTED_SHORTS.to_vec());
    assert!(result.failed.is_empty(), "a skip is not a failure: {result:?}");
    assert_eq!((result.written_total, result.skipped_total, result.failed_total), (2, 2, 0));
    let reasons = result.skipped.iter().map(|row| row.reason.as_deref());
    assert!(reasons.into_iter().all(|reason| reason == Some("policy_exception")), "{result:?}");
}

fn publish_policy_execute(publisher: &BusPublisher, workflow: u64, operation_key: &str) {
    open_operation(publisher, workflow, operation_key, dali2rust_contracts::msg::OperationType::PolicyApply);
    let execute = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(Origin::Api),
        dali2rust_contracts::msg::PolicyApplyExecuteCommand {
            registry_adapter_id: 0,
            operation_key: dali2rust_contracts::msg::fixed_text_32(operation_key),
        },
    );
    assert_eq!(
        publisher.try_publish(BusChannel::Commands, BusFrame::command(execute)),
        PublishResult::Queued
    );
}

const FADE_TIME_MS: u32 = 1_000;

fn spawn_harness_with_fade(room: Option<RoomFade>) -> Harness {
    let nothing = StubGroupReadPort { rows: Vec::new(), policy_cells: Vec::new(), scene_rows: Vec::new() };
    spawn_harness_over(nothing, HeldRoomFade(room), Arc::new(AtomicBool::new(false)))
}

const fn lamp_fade(adapter_id: u8, id: u8, short_address: Option<u8>) -> LampFade {
    let lamp = RoomLamp { adapter_id, id };
    LampFade { lamp, short_address, fade_time_ms: None, extended_fade_time_ms: None, version: None, fade_rate: None }
}

const FADE_WORKFLOW: u64 = 7030;
const FADE_KEY: &str = "room-fade-3-7030";

fn order(harness: &Harness, command: impl Into<BusCommandPayload>) {
    let envelope = dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, FADE_WORKFLOW, BusId::default().0, Some(Origin::Api), command);
    assert_eq!(harness.publisher.try_publish(BusChannel::Commands, BusFrame::command(envelope)), PublishResult::Queued);
}

fn order_the_fade(harness: &Harness, fade: FadeWrite) {
    order(harness, RoomFadeExecuteCommand { room_id: 3, fade, operation_key: dali2rust_contracts::msg::fixed_text_32(FADE_KEY) });
}

fn ending_of_the_fade(harness: &Harness) -> OperationView {
    let ended = || harness.read.operation_view(FADE_KEY).filter(|view| ["succeeded", "failed", "cancelled"].contains(&view.status.as_ref()));
    wait_until(|| ended().is_some(), Duration::from_secs(10));
    ended().expect("the operation ends")
}

fn write_the_fade(harness: &Harness, fade: FadeWrite) -> OperationView {
    open_operation(&harness.publisher, FADE_WORKFLOW, FADE_KEY, dali2rust_contracts::msg::OperationType::RoomFade);
    order_the_fade(harness, fade);
    ending_of_the_fade(harness)
}

fn fade_result(view: &OperationView) -> OperationRoomFadeResultView {
    view.result.as_ref().and_then(|result| result.as_room_fade()).expect("the result of a room's fade").clone()
}

fn told(rows: &[OperationRoomFadeOutcomeView]) -> Vec<(Option<u8>, u8, Option<&str>)> {
    rows.iter().map(|row| (row.adapter_id, row.id, row.reason.as_deref())).collect()
}

fn failure(view: &OperationView) -> Option<(&str, &str)> {
    view.error.as_ref().map(|error| (error.code.as_ref(), error.message.as_str()))
}

#[test]
fn a_room_deleted_before_its_lamps_are_written_fails_its_operation() {
    let fade = FadeWrite { fade_rate: Some(7), ..Default::default() };
    let view = write_the_fade(&spawn_harness_with_fade(None), fade);
    assert_eq!(failure(&view), Some(("not_found", "room_unknown")));
}

#[test]
fn a_lamp_that_refuses_its_fade_stops_no_other_and_the_first_refusal_ends_the_operation() {
    let lamps = vec![
        lamp_fade(0, 5, None),
        lamp_fade(REFUSING_ADAPTER, 1, Some(22)),
        lamp_fade(0, 1, Some(22)),
        lamp_fade(REFUSING_ADAPTER, 3, Some(24)),
        lamp_fade(REFUSING_ADAPTER, 2, Some(23)),
        lamp_fade(REFUSING_ADAPTER, 4, Some(25)),
    ];
    let harness = spawn_harness_with_fade(Some(RoomFade { lamps, channels: vec![9] }));
    let view = write_the_fade(&harness, FadeWrite { fade_time_ms: Some(0), extended_fade_time_ms: Some(300), fade_rate: None });
    assert_eq!(failure(&view), Some(("verify_failed", "verify_failed")));
    assert_eq!(*harness.attribute_writes.lock().expect("writes"), [22, 22, 24, 23, 25], "each lamp once, in the order of the rows");
    let result = fade_result(&view);
    assert_eq!(told(&result.written), [(Some(0), 1, None), (Some(REFUSING_ADAPTER), 4, None)]);
    assert_eq!(told(&result.failed), [(Some(REFUSING_ADAPTER), 1, Some("verify_failed")), (Some(REFUSING_ADAPTER), 2, Some("verify_unanswered"))]);
    let skipped = [(None, 9, Some("cluster_channel")), (Some(0), 5, Some("vl_unbound")), (Some(REFUSING_ADAPTER), 3, Some("no_extended_fade_time"))];
    assert_eq!(told(&result.skipped), skipped);
    assert_eq!((result.written_total, result.skipped_total, result.failed_total), (2, 3, 2));
}

#[test]
fn a_lamp_that_gives_way_to_an_operator_gets_only_what_it_does_not_hold_yet() {
    let write = |short| {
        let lamps = vec![lamp_fade(REFUSING_ADAPTER, 1, Some(short))];
        let harness = spawn_harness_with_fade(Some(RoomFade { lamps, channels: Vec::new() }));
        let view = write_the_fade(&harness, FadeWrite { fade_time_ms: Some(FADE_TIME_MS), fade_rate: Some(7), ..Default::default() });
        let writes = harness.attribute_writes.lock().expect("writes").len();
        (view, writes)
    };
    let (view, writes) = write(YIELDS_AFTER_ITS_FADE_TIME);
    assert_eq!((view.status.as_ref(), writes), ("succeeded", 2));
    let (view, writes) = write(ALWAYS_YIELDS);
    assert_eq!((failure(&view), writes), (Some(("preempted", "preempted")), usize::from(PREEMPT_RETRIES) + 1));
}

#[test]
fn a_room_of_nothing_but_lights_left_out_tells_every_one_of_them() {
    let lamps = (0..64).map(|id| lamp_fade(0, id, None)).collect();
    let harness = spawn_harness_with_fade(Some(RoomFade { lamps, channels: (0..64).collect() }));
    let view = write_the_fade(&harness, FadeWrite { fade_rate: Some(7), ..Default::default() });
    assert_eq!((view.status.as_ref(), fade_result(&view).skipped_total), ("succeeded", 128));
}

#[test]
fn an_operation_that_has_ended_gets_nothing_written() {
    let harness = spawn_harness_with_fade(Some(RoomFade { lamps: vec![lamp_fade(0, 1, Some(1))], channels: vec![9] }));
    open_operation(&harness.publisher, FADE_WORKFLOW, FADE_KEY, dali2rust_contracts::msg::OperationType::RoomFade);
    order(&harness, dali2rust_contracts::msg::OperationRegistryResetCommand::default());
    ending_of_the_fade(&harness);
    order_the_fade(&harness, FadeWrite { fade_rate: Some(7), ..Default::default() });
    let counted = |counter: &AtomicU32| counter.load(Ordering::Relaxed);
    let counters = &harness.orchestrator_counters;
    wait_until(|| counted(&counters.runs_aborted_ended) == 1, Duration::from_secs(5));
    assert_eq!((counted(&counters.runs_aborted_ended), counted(&counters.cells_published)), (1, 0));
}

#[test]
fn a_lamp_without_the_extended_time_is_written_when_it_takes_the_rest() {
    let extended = FadeWrite { extended_fade_time_ms: Some(300), ..Default::default() };
    let lands = |fade| {
        let lamps = vec![lamp_fade(REFUSING_ADAPTER, 3, Some(24))];
        let result = fade_result(&write_the_fade(&spawn_harness_with_fade(Some(RoomFade { lamps, channels: Vec::new() })), fade));
        (told(&result.written).len(), told(&result.skipped).len(), result.written.iter().chain(&result.skipped).all(|row| row.reason.as_deref() == Some("no_extended_fade_time")))
    };
    assert_eq!(lands(FadeWrite { fade_rate: Some(7), ..extended }), (1, 0, true));
    assert_eq!(lands(FadeWrite { fade_time_ms: Some(FADE_TIME_MS), ..extended }), (1, 0, true));
    assert_eq!(lands(FadeWrite { fade_time_ms: Some(0), ..extended }), (0, 1, true), "a zero alone is not given to it");
    assert_eq!(lands(extended), (0, 1, true));
}

#[test]
fn lights_left_out_fail_nothing_and_an_extended_time_that_waits_is_told() {
    let holding = |id, fade_time_ms| LampFade { fade_time_ms, ..lamp_fade(0, id, Some(id)) };
    let lamps = vec![holding(1, Some(FADE_TIME_MS)), holding(2, Some(0)), holding(3, None), lamp_fade(REFUSING_ADAPTER, 4, Some(24))];
    let waits = |fade| {
        let harness = spawn_harness_with_fade(Some(RoomFade { lamps: lamps.clone(), channels: vec![9] }));
        let view = write_the_fade(&harness, fade);
        assert_eq!((view.status.as_ref(), failure(&view)), ("succeeded", None));
        let result = fade_result(&view);
        assert!(result.skipped.iter().all(|row| !row.extended_waits), "{result:?}");
        result.written.iter().map(|row| row.extended_waits).collect::<Vec<_>>()
    };
    let extended = FadeWrite { extended_fade_time_ms: Some(300), ..Default::default() };
    assert_eq!(waits(extended), [true, false, false], "by what each lamp holds");
    assert_eq!(waits(FadeWrite { fade_time_ms: Some(0), ..extended }), [false; 3]);
    assert_eq!(waits(FadeWrite { fade_time_ms: Some(FADE_TIME_MS), ..extended }), [true, true, true, false], "the last has no such time");
    assert_eq!(waits(FadeWrite { extended_fade_time_ms: Some(0), ..extended }), [false; 3], "none is nothing to wait for");
    assert!(!waits(FadeWrite { fade_rate: Some(7), ..Default::default() }).contains(&true));
}

fn scene_target(level: u8) -> DaliSceneTargetState {
    DaliSceneTargetState {
        power: Some(PowerState::On),
        level: Some(level),
        color: None,
    }
}

fn scene_row(
    vl: u8,
    desired: Option<DaliSceneTargetState>,
    applied: Option<DaliSceneTargetState>,
    binding_short: Option<u8>,
) -> SceneApplyRowView {
    SceneApplyRowView {
        virtual_lamp_id: vl,
        desired_included: desired.is_some(),
        desired_target: desired,
        applied_included: applied.is_some(),
        applied_target: applied,
        binding_short,
    }
}

fn publish_scene_execute(
    publisher: &BusPublisher,
    workflow: u64,
    operation_key: &str,
    scene_id: u8,
) {
    open_operation(publisher, workflow, operation_key, dali2rust_contracts::msg::OperationType::SceneApply);
    let execute = dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow,
        BusId::default().0,
        Some(Origin::Api),
        SceneApplyExecuteCommand {
            registry_adapter_id: 0,
            scene_id,
            operation_key: dali2rust_contracts::msg::fixed_text_32(operation_key),
        },
    );
    assert_eq!(
        publisher.try_publish(BusChannel::Commands, BusFrame::command(execute)),
        PublishResult::Queued
    );
}

#[test]
fn a_scene_apply_programs_its_own_scene_and_skips_what_is_unbound() {
    let rows = vec![
        scene_row(1, Some(scene_target(100)), None, Some(1)),
        scene_row(2, Some(scene_target(180)), Some(scene_target(100)), Some(2)),
        scene_row(3, None, Some(scene_target(60)), Some(3)),
        scene_row(9, Some(scene_target(100)), None, None),
    ];
    let harness = spawn_harness_with_scene(rows);
    publish_scene_execute(&harness.publisher, 7030, "scene-apply-0-7030", APPLIED_SCENE_ID);

    wait_until(
        || {
            harness
                .read
                .operation_view("scene-apply-0-7030")
                .map(|view| view.status == "succeeded")
                .unwrap_or(false)
        },
        Duration::from_secs(10),
    );
    let view = harness
        .read
        .operation_view("scene-apply-0-7030")
        .expect("operation view");
    assert_eq!(view.status, "succeeded", "view: {view:?}");
    let result = view.result.expect("scene apply result");
    let result = result.as_scene_apply().expect("scene apply variant").clone();
    assert_eq!(
        (
            result.written_total,
            result.updated_total,
            result.cleared_total,
            result.skipped_total,
            result.failed_total,
        ),
        (1, 1, 1, 1, 0),
    );
    let counters = &harness.orchestrator_counters;
    assert_eq!(counters.runs_started.load(Ordering::Relaxed), 1);
    assert_eq!(counters.cells_published.load(Ordering::Relaxed), 3);
    assert_eq!(counters.skips_published.load(Ordering::Relaxed), 1);
    assert_eq!(counters.runs_aborted.load(Ordering::Relaxed), 0);
}

#[test]
fn a_scene_apply_for_a_scene_with_no_snapshot_fails_the_operation() {
    let harness = spawn_harness_with_scene(Vec::new());
    publish_scene_execute(&harness.publisher, 7031, "scene-apply-0-7031", APPLIED_SCENE_ID + 1);

    wait_until(
        || {
            harness
                .read
                .operation_view("scene-apply-0-7031")
                .map(|view| view.status == "failed")
                .unwrap_or(false)
        },
        Duration::from_secs(5),
    );
    let view = harness
        .read
        .operation_view("scene-apply-0-7031")
        .expect("operation view");
    assert_eq!(view.error.expect("error").code, "not_found");
}
