use std::cell::RefCell;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusEventPayload, ClusterLampsAction, ClusterLampsEntry, ClusterLampsExecuteCommand, ClusterLampsProgressEvent,
    ClusterLampsRequest, ClusterLampsStage, ClusterLampsUpdateCommand, ClusterRecordKind, DaliGroupPresenceProbeCommand,
    ErrorCode, GroupPresence, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    collect_group_apply_diff_in, ClusterLampsApplyReadPort, ClusterPartView, ClusterRecordConflict,
    ClusterWireGroupsReadPort, GROUP_COUNT, MAX_ADAPTERS,
};

use super::apply_orchestrator_worker::ApplyWorker;
use super::apply_pacing::{
    pace_cells, publish_terminal_signal, publish_with_backoff, pump_events_until, CellWait, RunState, WaitStep,
    CELL_OUTCOME_TIMEOUT_MS,
};

pub const CLUSTER_GROUP_UNKNOWN: &str = "cluster_group_unknown";
pub const CLUSTER_LAMPS_FRAMES: &str = "cluster_lamps_frames";
pub const CLUSTER_LAMPS_UNCOMMITTED: &str = "cluster_lamps_uncommitted";
pub const CLUSTER_LAMPS_NO_MATRIX: &str = "cluster_lamps_no_matrix";

const ALL_GROUPS: u16 = u16::MAX;

pub const PROBE_PREEMPT_RETRIES: u8 = 16;

pub(crate) struct LampsPorts<'a> {
    pub(crate) parts: &'a dyn ClusterLampsApplyReadPort,
    pub(crate) wire: &'a dyn ClusterWireGroupsReadPort,
}

#[derive(Default)]
pub(crate) struct LampsIntake {
    workflow: u64,
    requests: Vec<ClusterLampsRequest>,
}

type Failure = Option<(ErrorCode, String)>;

fn failed(message: &str) -> Failure {
    Some((ErrorCode::Conflict, message.to_string()))
}

pub(crate) fn take_frame(cx: &ApplyWorker<'_>, intake: &RefCell<LampsIntake>, body: &ClusterLampsExecuteCommand, workflow: u64) {
    let mut held = intake.borrow_mut();
    if body.index == 0 || held.workflow != workflow {
        *held = LampsIntake { workflow, requests: Vec::with_capacity(usize::from(body.entries)) };
    }
    let in_order = usize::from(body.index) == held.requests.len() && body.index < body.entries;
    if in_order {
        held.requests.push(body.request);
    }
    if in_order && held.requests.len() < usize::from(body.entries) {
        return;
    }
    let requests = core::mem::take(&mut held.requests);
    drop(held);
    let run = RunState::begin(cx, workflow, requests.first().map_or(0, |request| request.adapter), body.operation_key.as_str());
    cx.counters.runs_started.fetch_add(1, Ordering::Relaxed);
    if !in_order {
        return publish_terminal_signal(&run, Some((ErrorCode::InvalidValue, CLUSTER_LAMPS_FRAMES.to_string())));
    }
    while cx.ev_rx.try_recv().is_ok() {}
    run_batch(cx, &run, &requests);
}

fn run_batch(cx: &ApplyWorker<'_>, run: &RunState<'_>, requests: &[ClusterLampsRequest]) {
    let ports = cx.lamps();
    let planned = match plan_batch(&ports, run, requests) {
        Ok(planned) => planned,
        Err(Stop::Aborted) => return note_aborted(run),
        Err(Stop::Failed(failure)) => return publish_terminal_signal(run, failure),
    };
    match commit(run, &planned) {
        Ok(()) => planned.iter().for_each(|entry| progress(run, entry.adapter, entry.record.number, Some(entry.group), settled(entry))),
        Err(Stop::Aborted) => return note_aborted(run),
        Err(Stop::Failed(failure)) => return publish_terminal_signal(run, failure),
    }
    match write_membership(cx, run, &planned) {
        Some(failure) => publish_terminal_signal(run, failure),
        None => note_aborted(run),
    }
}

fn note_aborted(run: &RunState<'_>) {
    run.counters.runs_aborted.fetch_add(1, Ordering::Relaxed);
}

const fn settled(entry: &ClusterLampsEntry) -> ClusterLampsStage {
    match entry.action {
        ClusterLampsAction::Take { probed: true } => ClusterLampsStage::Taken,
        ClusterLampsAction::Take { probed: false } => ClusterLampsStage::Reused,
        ClusterLampsAction::Compose => ClusterLampsStage::Composed,
        ClusterLampsAction::Release => ClusterLampsStage::Released,
    }
}

enum Stop {
    Aborted,
    Failed(Failure),
}

enum Intent {
    Ready(ClusterLampsEntry),
    NeedsGroup(ClusterLampsRequest),
}

fn held_part(ports: &LampsPorts<'_>, request: &ClusterLampsRequest) -> Option<ClusterPartView> {
    let keys = ports.parts.cluster_part_keys(ClusterRecordKind::Channel);
    let on_adapter = keys.iter().filter(|(adapter, _)| *adapter == request.adapter);
    let part = |(adapter, group): (u8, u8)| ports.parts.cluster_part(ClusterRecordKind::Channel, adapter, group);
    on_adapter.filter_map(part).find(|view| view.record.number == request.record.number)
}

fn intent(ports: &LampsPorts<'_>, request: &ClusterLampsRequest) -> Result<Intent, Stop> {
    let entry = |group, action| ClusterLampsEntry { adapter: request.adapter, group, record: request.record, lamps: request.lamps, action };
    match held_part(ports, request) {
        Some(view) if view.record != request.record => Err(Stop::Failed(failed(ClusterRecordConflict::RecordNotLive.message()))),
        Some(view) if view.lamps.taken && (request.release || request.lamps == 0) => {
            Ok(Intent::Ready(entry(view.local, ClusterLampsAction::Release)))
        }
        Some(_) if request.release => Err(Stop::Failed(failed(ClusterRecordConflict::RecordLinked.message()))),
        Some(view) => Ok(Intent::Ready(entry(view.local, ClusterLampsAction::Compose))),
        None if request.release => Err(Stop::Failed(failed("cluster_part_not_found"))),
        None if request.lamps == 0 => Err(Stop::Failed(failed(ClusterRecordConflict::PartEmpty.message()))),
        None => Ok(Intent::NeedsGroup(*request)),
    }
}

struct Claims {
    taken: [u16; MAX_ADAPTERS as usize],
}

impl Claims {
    fn claim(&mut self, adapter: u8, group: u8) {
        if let Some(mask) = self.taken.get_mut(usize::from(adapter)) {
            *mask |= 1 << group;
        }
    }

    fn of(&self, adapter: u8) -> u16 {
        self.taken.get(usize::from(adapter)).copied().unwrap_or(ALL_GROUPS)
    }
}

fn free_groups(ports: &LampsPorts<'_>, adapter: u8) -> u16 {
    let own = ports.parts.group_occupancy(adapter).map_or(ALL_GROUPS, |map| map.occupied());
    !(own | ports.wire.neighbours_occupied(adapter))
}

fn plan_batch(ports: &LampsPorts<'_>, run: &RunState<'_>, requests: &[ClusterLampsRequest]) -> Result<Vec<ClusterLampsEntry>, Stop> {
    let intents = requests.iter().map(|request| intent(ports, request)).collect::<Result<Vec<_>, _>>()?;
    refuse_beyond_free(ports, &intents)?;
    let mut claims = Claims { taken: [0; MAX_ADAPTERS as usize] };
    let mut planned = Vec::with_capacity(intents.len());
    for intent in intents {
        let entry = match intent {
            Intent::Ready(entry) => entry,
            Intent::NeedsGroup(request) => choose_group(ports, run, &request, &claims)?,
        };
        claims.claim(entry.adapter, entry.group);
        planned.push(entry);
    }
    Ok(planned)
}

fn refuse_beyond_free(ports: &LampsPorts<'_>, intents: &[Intent]) -> Result<(), Stop> {
    for adapter in 0..MAX_ADAPTERS {
        let fresh = |request: &&ClusterLampsRequest| request.adapter == adapter && ports.wire.neighbour_taken_group(adapter, request.record).is_none();
        let needed = intents.iter().filter_map(|intent| match intent {
            Intent::NeedsGroup(request) => Some(request),
            Intent::Ready(_) => None,
        });
        let needed = needed.filter(fresh).count();
        if needed > free_groups(ports, adapter).count_ones() as usize {
            return Err(Stop::Failed(failed(ClusterRecordConflict::NoFreeGroup.message())));
        }
    }
    Ok(())
}

fn choose_group(ports: &LampsPorts<'_>, run: &RunState<'_>, request: &ClusterLampsRequest, claims: &Claims) -> Result<ClusterLampsEntry, Stop> {
    let entry = |group, probed| ClusterLampsEntry {
        adapter: request.adapter,
        group,
        record: request.record,
        lamps: request.lamps,
        action: ClusterLampsAction::Take { probed },
    };
    if let Some(group) = ports.wire.neighbour_taken_group(request.adapter, request.record) {
        return Ok(entry(group, false));
    }
    let free = free_groups(ports, request.adapter) & !claims.of(request.adapter);
    for group in (0..GROUP_COUNT).filter(|group| free & (1 << group) != 0) {
        progress(run, request.adapter, request.record.number, Some(group), ClusterLampsStage::Checking);
        match probe(run, request.adapter, group)? {
            GroupPresence::Empty => return Ok(entry(group, true)),
            GroupPresence::Occupied => progress(run, request.adapter, request.record.number, Some(group), ClusterLampsStage::Occupied),
            GroupPresence::ControlSilent | GroupPresence::Preempted | GroupPresence::Failed => {
                progress(run, request.adapter, request.record.number, Some(group), ClusterLampsStage::Unknown);
                return Err(Stop::Failed(failed(CLUSTER_GROUP_UNKNOWN)));
            }
        }
    }
    progress(run, request.adapter, request.record.number, None, ClusterLampsStage::NoFreeGroup);
    Err(Stop::Failed(failed(ClusterRecordConflict::NoFreeGroup.message())))
}

fn probe(run: &RunState<'_>, adapter: u8, group: u8) -> Result<GroupPresence, Stop> {
    let mut presence = probe_once(run, adapter, group)?;
    for _ in 0..PROBE_PREEMPT_RETRIES {
        if presence != GroupPresence::Preempted {
            break;
        }
        presence = probe_once(run, adapter, group)?;
    }
    Ok(presence)
}

fn probe_once(run: &RunState<'_>, adapter: u8, group: u8) -> Result<GroupPresence, Stop> {
    let command = DaliGroupPresenceProbeCommand { registry_adapter_id: adapter, group_id: group };
    let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Api), command);
    if !publish_with_backoff(run, BusChannel::Commands, BusFrame::command(envelope)) {
        return Err(Stop::Failed(Some((ErrorCode::CommandsIngressOverload, "probe_ingress_overload".to_string()))));
    }
    let mut presence = None;
    let answer_deadline = Instant::now() + Duration::from_millis(CELL_OUTCOME_TIMEOUT_MS);
    let wait = pump_events_until(run, answer_deadline, |ev| match &ev.payload {
        BusEventPayload::DaliGroupPresenceProbedEvent(probed)
            if ev.meta.correlation_id == run.workflow && (probed.registry_adapter_id, probed.group_id) == (adapter, group) =>
        {
            presence = Some(probed.presence);
            WaitStep::Done
        }
        _ => WaitStep::Continue,
    });
    match (wait, presence) {
        (CellWait::Done { .. }, Some(presence)) => Ok(presence),
        (CellWait::TimedOut, _) => Ok(GroupPresence::Failed),
        _ => Err(Stop::Aborted),
    }
}

fn commit(run: &RunState<'_>, planned: &[ClusterLampsEntry]) -> Result<(), Stop> {
    let frames = u8::try_from(planned.len()).map_err(|_| Stop::Failed(failed(CLUSTER_LAMPS_FRAMES)))?;
    for (index, entry) in (0..frames).zip(planned) {
        let command = ClusterLampsUpdateCommand { series: run.workflow, index, frames, entry: *entry };
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Api), command);
        if !publish_with_backoff(run, BusChannel::Commands, BusFrame::command(envelope)) {
            return Err(Stop::Failed(Some((ErrorCode::CommandsIngressOverload, "commit_ingress_overload".to_string()))));
        }
    }
    let mut refusal = None;
    let deadline = Instant::now() + Duration::from_millis(CELL_OUTCOME_TIMEOUT_MS);
    let wait = pump_events_until(run, deadline, |ev| match &ev.payload {
        BusEventPayload::ClusterLampsCommittedEvent(committed) if committed.series == run.workflow => {
            refusal = Some(committed.refusal.clone());
            WaitStep::Done
        }
        _ => WaitStep::Continue,
    });
    match (wait, refusal) {
        (CellWait::Done { .. }, Some(None)) => Ok(()),
        (CellWait::Done { .. }, Some(Some(message))) => Err(Stop::Failed(failed(message.as_str()))),
        (CellWait::Aborted, _) => Err(Stop::Aborted),
        _ => Err(Stop::Failed(Some((ErrorCode::ExecutionFailed, CLUSTER_LAMPS_UNCOMMITTED.to_string())))),
    }
}

fn write_membership(cx: &ApplyWorker<'_>, run: &RunState<'_>, planned: &[ClusterLampsEntry]) -> Option<Failure> {
    let mut first: Failure = None;
    for adapter in 0..MAX_ADAPTERS {
        let groups = planned.iter().filter(|entry| entry.adapter == adapter).fold(0_u16, |mask, entry| mask | 1 << entry.group);
        if groups == 0 {
            continue;
        }
        let Some(snapshot) = cx.channel_apply_snapshot(adapter) else {
            first = first.or(Some((ErrorCode::ExecutionFailed, CLUSTER_LAMPS_NO_MATRIX.to_string())));
            continue;
        };
        let cells = collect_group_apply_diff_in(&snapshot, groups);
        let failure = pace_cells(&run.for_adapter(adapter), &cells)?;
        first = first.or(failure);
    }
    Some(first)
}

fn progress(run: &RunState<'_>, adapter: u8, record_number: u8, group: Option<u8>, stage: ClusterLampsStage) {
    let workflow_correlation_id = run.workflow;
    let event = ClusterLampsProgressEvent { workflow_correlation_id, adapter, record_number, group, stage };
    let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, run.workflow, run.bus_id.0, Some(Origin::Internal), event);
    let _ = publish_with_backoff(run, BusChannel::Events, BusFrame::event(envelope));
}
