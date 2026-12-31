use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, PublishResult};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    fixed_text_32, BusCommandPayload, ClusterBirthMark, ClusterLampsAction, ClusterLampsCommittedEvent,
    ClusterLampsEntry, ClusterLampsExecuteCommand, ClusterLampsRequest, ClusterRecordKind, ClusterRecordRef,
    CommandEnvelope, DaliGroupMembershipProgrammedEvent, DaliGroupPresenceProbedEvent, DaliProgramTarget,
    ErrorCode, FixedText64, GroupMembershipAction, GroupPresence, OperationBeginCommand, OperationKey, OperationType,
    OperationWorkerSignalEvent, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    AdapterReadPort, AdapterView, ClusterGroupMapReadPort, ClusterPartKeys, ClusterPartLamps, ClusterPartReadPort,
    ClusterPartView, ClusterWireGroupsReadPort, GroupApplyRowView, GroupApplySnapshot, GroupMembershipMatrixView,
    GroupOccupancy, GroupReadPort, GroupView, OperationClusterLampsResultView, OperationReadPort,
    OperationView, PolicyApplyCell, PolicyApplyReadPort, SceneApplySnapshot, SceneMatrixView, SceneReadPort,
    SceneView,
};
use dali2rust_operations_runtime::{
    spawn_apply_orchestrator_worker, spawn_operation_tracker_worker, ApplyOrchestratorCounters, ApplyOrchestratorPorts,
    OperationTrackerCounters, OperationTrackerHttpRead, OperationTrackerInner, APPLY_ORCHESTRATOR_HANDLED_COMMANDS,
    APPLY_ORCHESTRATOR_HANDLED_EVENTS, OPERATION_TRACKER_HANDLED_COMMANDS, OPERATION_TRACKER_HANDLED_EVENTS,
};
use dali2rust_operations_runtime::runtime::apply_pacing::PREEMPT_RETRIES;
use dali2rust_test_support::{wait_until, HeldRoomFade};

const ADAPTER: u8 = 0;
const CHANNEL: u8 = 5;
const LAMPS: u64 = 0b1010;
const RUN_TIMEOUT: Duration = Duration::from_secs(10);
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(1);

fn record() -> ClusterRecordRef {
    ClusterRecordRef { number: CHANNEL, mark: ClusterBirthMark { generation: 3, nonce: 77 } }
}

#[derive(Default)]
struct World {
    occupancy: GroupOccupancy,
    neighbours: u16,
    neighbour_group: Option<u8>,
    taken_part: Option<(u8, u64)>,
    presence: Vec<(u8, GroupPresence)>,
    refusal: Option<&'static str>,
    no_snapshot: bool,
    probe_unanswered: bool,
    end_on_membership: bool,
    committed: Vec<ClusterLampsEntry>,
    probes: Vec<u8>,
    programmed: Vec<(u8, u8, GroupMembershipAction)>,
}

#[derive(Clone)]
struct Stub(Arc<Mutex<World>>);

impl Stub {
    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.0.lock().expect("world")
    }
}

impl AdapterReadPort for Stub {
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

impl GroupReadPort for Stub {
    fn group_view(&self, _adapter_id: u8, _group_id: u8) -> Option<GroupView> {
        None
    }
    fn list_group_views(&self, _adapter_id: u8) -> Vec<GroupView> {
        Vec::new()
    }
    fn group_membership_matrix_view(&self, _adapter_id: u8) -> Option<GroupMembershipMatrixView> {
        None
    }
    fn group_apply_snapshot(&self, _adapter_id: u8) -> Option<GroupApplySnapshot> {
        None
    }
    fn channel_apply_snapshot(&self, adapter_id: u8) -> Option<GroupApplySnapshot> {
        let world = self.world();
        if world.no_snapshot {
            return None;
        }
        let desired = |vl: u8| world.committed.iter().filter(|entry| entry.lamps & (1 << vl) != 0).fold(0, |mask, entry| mask | 1 << entry.group);
        let rows = (0..4).map(|vl| GroupApplyRowView {
            virtual_lamp_id: vl,
            desired_groups_mask: desired(vl),
            applied_groups_mask: 0,
            binding_short: Some(vl),
        });
        Some(GroupApplySnapshot { adapter_id, rows: rows.collect() })
    }
}

impl SceneReadPort for Stub {
    fn scene_view(&self, _adapter_id: u8, _scene_id: u8) -> Option<SceneView> {
        None
    }
    fn list_scene_views(&self, _adapter_id: u8) -> Vec<SceneView> {
        Vec::new()
    }
    fn scene_matrix_view(&self, _adapter_id: u8, _scene_id: u8) -> Option<SceneMatrixView> {
        None
    }
    fn scene_apply_snapshot(&self, _adapter_id: u8, _scene_id: u8) -> Option<SceneApplySnapshot> {
        None
    }
}

impl PolicyApplyReadPort for Stub {
    fn policy_apply_targets(&self, _adapter_id: u8) -> Option<Vec<PolicyApplyCell>> {
        None
    }
}

impl ClusterGroupMapReadPort for Stub {
    fn group_occupancy(&self, _adapter: u8) -> Option<GroupOccupancy> {
        Some(self.world().occupancy)
    }
    fn group_name(&self, _adapter: u8, _group: u8) -> Option<FixedText64> {
        None
    }
    fn unapplied_groups(&self, _adapter: u8) -> u16 {
        0
    }
    fn bound_lamps(&self, _adapter: u8) -> u64 {
        u64::MAX
    }
}

impl ClusterPartReadPort for Stub {
    fn cluster_part(&self, _kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartView> {
        let (group, desired) = self.world().taken_part?;
        (group == local).then_some(ClusterPartView {
            kind: ClusterRecordKind::Channel,
            adapter,
            local,
            record: record(),
            send: true,
            accept: true,
            revision: 1,
            lamps: ClusterPartLamps { taken: true, desired, written: desired },
        })
    }
    fn cluster_part_keys(&self, _kind: ClusterRecordKind) -> ClusterPartKeys {
        let mut keys = ClusterPartKeys::default();
        if let Some((group, _)) = self.world().taken_part {
            keys.insert(ADAPTER, group);
        }
        keys
    }
}

impl ClusterWireGroupsReadPort for Stub {
    fn neighbours_occupied(&self, _adapter: u8) -> u16 {
        self.world().neighbours
    }
    fn neighbour_taken_group(&self, _adapter: u8, wanted: ClusterRecordRef) -> Option<u8> {
        self.world().neighbour_group.filter(|_| wanted == record())
    }
}

struct Harness {
    _host: BusHost,
    publisher: BusPublisher,
    read: OperationTrackerHttpRead,
    stub: Stub,
    counters: Arc<ApplyOrchestratorCounters>,
}

fn spawn(world: World) -> Harness {
    const FAKES: &[&str] = &["DaliGroupPresenceProbeCommand", "ClusterLampsUpdateCommand", "DaliProgramGroupMembershipCommand"];
    let (host, publisher, (orch_cmd, tracker_cmd, fake_cmd, orch_ev, tracker_ev, tracker_conf)) =
        BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(8, APPLY_ORCHESTRATOR_HANDLED_COMMANDS),
                reg.subscribe_commands(16, OPERATION_TRACKER_HANDLED_COMMANDS),
                reg.subscribe_commands(16, FAKES),
                reg.subscribe_events(32, APPLY_ORCHESTRATOR_HANDLED_EVENTS),
                reg.subscribe_events(64, OPERATION_TRACKER_HANDLED_EVENTS),
                reg.subscribe_confirmations(16),
            )
        });
    let tracker = Arc::new(Mutex::new(OperationTrackerInner::new()));
    let counters = Arc::new(OperationTrackerCounters::default());
    let _ = spawn_operation_tracker_worker(tracker_cmd, tracker_ev, tracker_conf, publisher.clone(), BusId::default(), Arc::clone(&tracker), counters);
    let stub = Stub(Arc::new(Mutex::new(world)));
    let orchestrator = Arc::new(ApplyOrchestratorCounters::default());
    let ports = ApplyOrchestratorPorts {
        publisher: publisher.clone(),
        bus_id: BusId::default(),
        read_port: Arc::new(stub.clone()),
        operations: Arc::new(OperationTrackerHttpRead(Arc::clone(&tracker))),
        lamps: Arc::new(stub.clone()),
        wire: Arc::new(stub.clone()),
        fades: Arc::new(HeldRoomFade::default()),
        counters: Arc::clone(&orchestrator),
    };
    let _ = spawn_apply_orchestrator_worker(orch_cmd, orch_ev, ports);
    spawn_fakes(fake_cmd, publisher.clone(), stub.clone());
    Harness { _host: host, publisher, read: OperationTrackerHttpRead(tracker), stub, counters: orchestrator }
}

fn spawn_fakes(rx: BusSubscriberRx, publisher: BusPublisher, stub: Stub) {
    std::thread::spawn(move || {
        while let Ok(frame) = rx.recv() {
            if let BusFrame::Command(ce) = frame {
                answer(&publisher, &stub, &ce);
            }
        }
    });
}

fn answer(publisher: &BusPublisher, stub: &Stub, ce: &CommandEnvelope) {
    let correlation = ce.meta.correlation_id;
    match &ce.payload {
        BusCommandPayload::DaliGroupPresenceProbeCommand(probe) => {
            let presence = answer_probe(stub, probe.group_id);
            if stub.world().probe_unanswered {
                return;
            }
            let event = DaliGroupPresenceProbedEvent { registry_adapter_id: probe.registry_adapter_id, group_id: probe.group_id, presence };
            publish_event(publisher, correlation, event);
        }
        BusCommandPayload::ClusterLampsUpdateCommand(update) => {
            let refusal = stub.world().refusal;
            if refusal.is_none() {
                stub.world().committed.push(update.entry);
            }
            if update.index + 1 == update.frames {
                let event = ClusterLampsCommittedEvent { series: update.series, refusal: refusal.map(fixed_text_32), subject: None };
                publish_event(publisher, correlation, event);
            }
        }
        BusCommandPayload::DaliProgramGroupMembershipCommand(program) => {
            let DaliProgramTarget::VirtualLamp { virtual_lamp_id } = program.target else {
                return;
            };
            if stub.world().end_on_membership {
                let ended = OperationWorkerSignalEvent::failed(correlation, ErrorCode::ExecutionFailed, "ended_elsewhere");
                return publish_event(publisher, correlation, ended);
            }
            stub.world().programmed.push((virtual_lamp_id, program.group_id, program.action));
            let event = DaliGroupMembershipProgrammedEvent {
                registry_adapter_id: program.registry_adapter_id,
                target: program.target,
                group_id: program.group_id,
                action: program.action,
                physical_short_address: Some(virtual_lamp_id),
                membership: Some(1 << program.group_id),
                error: None,
            };
            publish_event(publisher, correlation, event);
        }
        _ => {}
    }
}

fn answer_probe(stub: &Stub, group: u8) -> GroupPresence {
    let mut world = stub.world();
    world.probes.push(group);
    let scripted = world.presence.iter().position(|(probed, _)| *probed == group);
    scripted.map_or(GroupPresence::Empty, |index| world.presence.remove(index).1)
}

fn publish_event(publisher: &BusPublisher, correlation: u64, payload: impl Into<dali2rust_contracts::msg::BusEventPayload>) {
    let event = event_envelope(SOURCE_ID_UNSPECIFIED, correlation, BusId::default().0, Some(Origin::Internal), payload);
    wait_until(|| publisher.try_publish(BusChannel::Events, BusFrame::event(event.clone())) == PublishResult::Queued, PUBLISH_TIMEOUT);
}

fn publish_command(publisher: &BusPublisher, workflow: u64, payload: impl Into<BusCommandPayload>) {
    let command = command_envelope(SOURCE_ID_UNSPECIFIED, workflow, BusId::default().0, Some(Origin::Api), payload);
    wait_until(|| publisher.try_publish(BusChannel::Commands, BusFrame::command(command.clone())) == PublishResult::Queued, PUBLISH_TIMEOUT);
}

fn run(harness: &Harness, workflow: u64, lamps: u64, release: bool) -> OperationView {
    let key = format!("cl-lamps-{ADAPTER}-{workflow}");
    publish_command(&harness.publisher, workflow, OperationBeginCommand::with_defaults(&OperationKey::whole(&key), OperationType::ClusterLamps));
    let request = ClusterLampsRequest { adapter: ADAPTER, record: record(), lamps, release };
    let execute = ClusterLampsExecuteCommand { operation_key: fixed_text_32(&key), index: 0, entries: 1, request };
    publish_command(&harness.publisher, workflow, execute);
    let terminal = || harness.read.operation_view(&key).is_some_and(|view| view.status == "succeeded" || view.status == "failed");
    wait_until(terminal, RUN_TIMEOUT);
    harness.read.operation_view(&key).expect("operation view")
}

fn lamps_result(view: &OperationView) -> OperationClusterLampsResultView {
    view.result.as_ref().and_then(|result| result.as_cluster_lamps()).cloned().expect("lamps result")
}

fn error_message(view: &OperationView) -> &str {
    view.error.as_ref().map_or("", |error| error.message.as_str())
}

#[test]
fn a_new_part_skips_held_and_answering_groups_takes_the_first_silent_one_and_writes_only_its_lamps() {
    let world = World {
        occupancy: GroupOccupancy { gear: 0b0001, named: 0b0010, ..GroupOccupancy::default() },
        neighbours: 0b0100,
        presence: vec![(3, GroupPresence::Occupied)],
        ..World::default()
    };
    let harness = spawn(world);
    let view = run(&harness, 9101, LAMPS, false);
    assert_eq!(view.status, "succeeded", "{view:?}");
    let world = harness.stub.world();
    assert_eq!(world.probes, vec![3, 4], "own, named and the neighbour's groups are never probed");
    let take = ClusterLampsAction::Take { probed: true };
    assert_eq!(world.committed, vec![ClusterLampsEntry { adapter: ADAPTER, group: 4, record: record(), lamps: LAMPS, action: take }]);
    assert_eq!(world.programmed, vec![(1, 4, GroupMembershipAction::Add), (3, 4, GroupMembershipAction::Add)]);
    let stages: Vec<_> = lamps_result(&view).parts.iter().map(|part| (part.group, part.stage.clone())).collect();
    assert_eq!(stages.last(), Some(&(Some(4), "taken".to_string())), "{stages:?}");
}

#[test]
fn a_silent_positive_control_takes_nothing_and_says_the_group_is_unknown() {
    let harness = spawn(World { presence: vec![(0, GroupPresence::ControlSilent)], ..World::default() });
    let view = run(&harness, 9102, LAMPS, false);
    assert_eq!(view.status, "failed", "{view:?}");
    assert_eq!(error_message(&view), "cluster_group_unknown");
    let world = harness.stub.world();
    assert!(world.committed.is_empty() && world.programmed.is_empty(), "nothing taken, nothing written");
}

#[test]
fn a_preempted_probe_is_asked_again_and_the_group_is_taken_once_it_answers() {
    let harness = spawn(World { presence: vec![(0, GroupPresence::Preempted)], ..World::default() });
    let view = run(&harness, 9103, LAMPS, false);
    assert_eq!(view.status, "succeeded", "{view:?}");
    let world = harness.stub.world();
    assert_eq!(world.probes, vec![0, 0], "a preempt is routine: the same group is probed again");
    assert_eq!(world.committed.first().map(|entry| entry.group), Some(0));
}

#[test]
fn a_probe_preempted_beyond_its_retries_takes_nothing_and_says_the_group_is_unknown() {
    let preempts = usize::from(PREEMPT_RETRIES) + 1;
    let harness = spawn(World { presence: vec![(0, GroupPresence::Preempted); preempts], ..World::default() });
    let view = run(&harness, 9110, LAMPS, false);
    assert_eq!(view.status, "failed", "{view:?}");
    assert_eq!(error_message(&view), "cluster_group_unknown");
    let world = harness.stub.world();
    assert_eq!(world.probes, vec![0; preempts]);
    assert!(world.committed.is_empty() && world.programmed.is_empty());
}

#[test]
fn a_probe_whose_answer_is_lost_takes_nothing_and_says_the_group_is_unknown() {
    let harness = spawn(World { probe_unanswered: true, ..World::default() });
    let view = run(&harness, 9111, LAMPS, false);
    assert_eq!(view.status, "failed", "{view:?}");
    assert_eq!(error_message(&view), "cluster_group_unknown");
    let world = harness.stub.world();
    assert_eq!(world.probes, vec![0]);
    assert!(world.committed.is_empty());
}

#[test]
fn a_taken_part_without_a_membership_matrix_fails_instead_of_succeeding_unwritten() {
    let harness = spawn(World { no_snapshot: true, ..World::default() });
    let view = run(&harness, 9109, LAMPS, false);
    assert_eq!(view.status, "failed", "{view:?}");
    assert_eq!(error_message(&view), "cluster_lamps_no_matrix");
    assert!(harness.stub.world().programmed.is_empty());
}

#[test]
fn the_neighbours_announced_group_is_reused_without_a_probe() {
    let harness = spawn(World { neighbours: 1 << 7, neighbour_group: Some(7), ..World::default() });
    let view = run(&harness, 9104, LAMPS, false);
    assert_eq!(view.status, "succeeded", "{view:?}");
    let world = harness.stub.world();
    assert!(world.probes.is_empty(), "{:?}", world.probes);
    assert_eq!(world.committed.first().map(|entry| (entry.group, entry.action)), Some((7, ClusterLampsAction::Take { probed: false })));
}

#[test]
fn a_batch_needing_a_group_beyond_the_free_ones_is_refused_before_any_probe() {
    let occupancy = GroupOccupancy { gear: 0x00FF, ..GroupOccupancy::default() };
    let harness = spawn(World { occupancy, neighbours: 0xFF00, ..World::default() });
    let view = run(&harness, 9105, LAMPS, false);
    assert_eq!(error_message(&view), "cluster_no_free_group");
    assert!(harness.stub.world().probes.is_empty());
}

#[test]
fn a_registry_refusal_writes_no_membership() {
    let harness = spawn(World { refusal: Some("cluster_group_occupied"), ..World::default() });
    let view = run(&harness, 9106, LAMPS, false);
    assert_eq!(error_message(&view), "cluster_group_occupied");
    assert!(harness.stub.world().programmed.is_empty());
}

#[test]
fn an_existing_part_is_composed_without_a_probe_and_releasing_it_clears_its_group() {
    let harness = spawn(World { taken_part: Some((6, LAMPS)), ..World::default() });
    let view = run(&harness, 9107, 0b0110, false);
    assert_eq!(view.status, "succeeded", "{view:?}");
    let released = run(&harness, 9108, 0, true);
    assert_eq!(released.status, "succeeded", "{released:?}");
    let world = harness.stub.world();
    assert!(world.probes.is_empty());
    let actions: Vec<_> = world.committed.iter().map(|entry| (entry.group, entry.action)).collect();
    assert_eq!(actions, vec![(6, ClusterLampsAction::Compose), (6, ClusterLampsAction::Release)]);
}

#[test]
fn a_run_that_ends_while_its_membership_is_written_counts_one_abort() {
    let harness = spawn(World { end_on_membership: true, ..World::default() });
    let ended = run(&harness, 9112, LAMPS, false);
    assert_eq!(ended.status, "failed", "{ended:?}");
    harness.stub.world().end_on_membership = false;
    let next = run(&harness, 9113, LAMPS, false);
    assert_eq!(next.status, "succeeded", "the worker has finished the first run before it starts the second: {next:?}");
    let aborted = harness.counters.runs_aborted.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(aborted, 1, "one run ended mid-write: one abort, not one per layer it unwound");
    let ended = harness.counters.runs_aborted_ended.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(ended, 1, "it ended because its operation ended");
}
