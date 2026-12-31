use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dali2rust_bsp::std_thread_stack;
use dali2rust_bsp::unix_clock::unix_wall_clock_millis;
use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{
    fixed_text_32, ClusterRelayOutcome, ClusterRelayOutcomeEvent, OperationStatusChangedEvent, Origin,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, CompactErrorPayload, DaliAttributeReadOutcomesEvent,
    DaliAttributesWrittenEvent, DaliGroupMembershipProgrammedEvent, DaliSceneProgrammedEvent, ErrorCode, OperationStatus,
    OperationType, OperationWorkerSignal, NO_EXTENDED_FADE_TIME, RoomFadeExtended, RoomFadeLight, RoomFadeOutcomeEvent, SceneProgramAction,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{
    OperationPolicyApplyOutcomeView, OperationPolicyApplyResultView, OperationRoomFadeOutcomeView,
    OperationRoomFadeResultView, MAX_SHORT_ADDRESSES,
    VIRTUAL_LAMP_COUNT,
};
use dali2rust_domain::registry::{
    OperationApplyResultView, OperationAttributeReadOutcomesView, OperationClusterRelayResultView, OperationErrorView,
    OperationGroupApplyOutcomeView, OperationAddressChangeResultView, OperationGroupApplyResultView,
    OperationReplaceDeviceResultView, OperationRestoredSlicesView,
    OperationIdentifyResultView,
    OperationReadPort, OperationSceneApplyOutcomeView, OperationSceneApplyResultView,
    OperationView,
};

use dali2rust_bsp::esp_thread;

use super::operation_totals::OperationTotals;

#[derive(Debug, Default)]
pub struct OperationTrackerCounters {
    pub accepted: AtomicU32,
    pub succeeded: AtomicU32,
    pub failed: AtomicU32,
    pub failed_undelivered: AtomicU32,
    pub failed_reported: AtomicU32,
    pub timed_out: AtomicU32,
    pub cancelled: AtomicU32,
    pub ignored_commands: AtomicU32,
    pub ignored_events: AtomicU32,
    pub pending_outcomes_expired: AtomicU32,
}

impl OperationTrackerCounters {
    #[must_use]
    pub fn totals(&self) -> OperationTotals {
        let succeeded = self.succeeded.load(Ordering::Acquire);
        let failed = self.failed.load(Ordering::Acquire);
        let timed_out = self.timed_out.load(Ordering::Acquire);
        let cancelled = self.cancelled.load(Ordering::Acquire);
        let accepted = self.accepted.load(Ordering::Relaxed);
        OperationTotals { accepted, succeeded, failed, timed_out, cancelled }
    }

    pub fn note_failed(&self, cause: FailCause) {
        let part = match cause {
            FailCause::Undelivered => &self.failed_undelivered,
            FailCause::Reported => &self.failed_reported,
        };
        part.fetch_add(1, Ordering::Release);
        self.failed.fetch_add(1, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailCause {
    Undelivered,
    Reported,
}

const LAMP_SCOPE: &str = "virtual_lamp";
const CHANNEL_SCOPE: &str = "cluster_channel";

const MAX_APPLY_DETAIL_ROWS: usize = 128;

const IDLE_RECV_TIMEOUT: Duration = Duration::from_millis(50);

const PENDING_OUTCOME_TTL: Duration = Duration::from_secs(10);

struct PendingEntry<V> {
    expires_at: Instant,
    value: V,
}

impl<V> PendingEntry<V> {
    fn new(value: V) -> Self {
        Self {
            expires_at: Instant::now() + PENDING_OUTCOME_TTL,
            value,
        }
    }
}

type PendingMap<V> = HashMap<u64, PendingEntry<V>>;

trait PendingBufferOps {
    fn remove_correlation(&mut self, corr: u64);
    fn evict_expired(&mut self, now: Instant) -> u32;
    fn expire_now(&mut self, now: Instant);
}

impl<V> PendingBufferOps for PendingMap<V> {
    fn remove_correlation(&mut self, corr: u64) {
        self.remove(&corr);
    }

    fn evict_expired(&mut self, now: Instant) -> u32 {
        let before = self.len();
        self.retain(|_, entry| now < entry.expires_at);
        (before - self.len()) as u32
    }

    fn expire_now(&mut self, now: Instant) {
        for entry in self.values_mut() {
            entry.expires_at = now;
        }
    }
}

pub const MAX_PENDING_CORRELATIONS: usize = 16;

const MAX_PENDING_OUTCOMES: usize = 256;

const MAX_PENDING_SIGNALS: usize = 4;

const CLOSED_CORRELATIONS_REMEMBERED: usize = 2 * MAX_PENDING_CORRELATIONS;

pub const OPERATION_TRACKER_CONFIRMATION_INBOX: usize = 32;

const REJECTIONS_REMEMBERED: usize = OPERATION_TRACKER_CONFIRMATION_INBOX;

struct RecentCorrelations {
    held: VecDeque<u64>,
    capacity: usize,
}

impl RecentCorrelations {
    fn new(capacity: usize) -> Self {
        Self { held: VecDeque::with_capacity(capacity), capacity }
    }

    fn note(&mut self, correlation: u64) {
        if self.held.len() >= self.capacity {
            self.held.pop_front();
        }
        self.held.push_back(correlation);
    }

    fn holds(&self, correlation: u64) -> bool {
        self.held.contains(&correlation)
    }

    fn take(&mut self, correlation: u64) -> bool {
        let before = self.held.len();
        self.held.retain(|held| *held != correlation);
        self.held.len() != before
    }
}

fn pending_cap_reached<V>(map: &PendingMap<V>, workflow_c: u64) -> bool {
    map.len() >= MAX_PENDING_CORRELATIONS && !map.contains_key(&workflow_c)
}

fn make_room<V>(map: &mut PendingMap<V>, workflow_c: u64, evicted: &AtomicU32) {
    if !pending_cap_reached(map, workflow_c) {
        return;
    }
    let oldest = map.iter().min_by_key(|(_, entry)| entry.expires_at).map(|(corr, _)| *corr);
    if oldest.and_then(|corr| map.remove(&corr)).is_some() {
        evicted.fetch_add(1, Ordering::Relaxed);
    }
}

fn insert_pending_single<V>(map: &mut PendingMap<V>, workflow_c: u64, value: V, evicted: &AtomicU32) {
    make_room(map, workflow_c, evicted);
    map.insert(workflow_c, PendingEntry::new(value));
}

fn queue_pending_list<V>(
    map: &mut PendingMap<Vec<V>>,
    workflow_c: u64,
    value: V,
    max_per_correlation: usize,
    evicted: &AtomicU32,
) {
    make_room(map, workflow_c, evicted);
    let entry = map
        .entry(workflow_c)
        .or_insert_with(|| PendingEntry::new(Vec::new()));
    if entry.value.len() < max_per_correlation {
        entry.value.push(value);
    }
}

fn replay_pending<V>(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    take: fn(&mut OperationTrackerInner) -> &mut PendingMap<Vec<V>>,
    mut apply: impl FnMut(&mut OperationTrackerInner, &V),
) {
    let pending = take(guard)
        .remove(&workflow_c)
        .map(|entry| entry.value)
        .unwrap_or_default();
    for item in pending {
        apply(guard, &item);
        if !guard.active.contains_key(&workflow_c) {
            break;
        }
    }
}

fn lock_tracker(state: &Mutex<OperationTrackerInner>) -> MutexGuard<'_, OperationTrackerInner> {
    state.lock().unwrap_or_else(|e| {
        log::error!("operation tracker state poisoned by a previous panic; recovering");
        state.clear_poison();
        e.into_inner()
    })
}

#[derive(Clone, Default)]
struct GroupApplyAccumulator {
    programmed: Vec<OperationGroupApplyOutcomeView>,
    skipped: Vec<OperationGroupApplyOutcomeView>,
    failed: Vec<OperationGroupApplyOutcomeView>,
    programmed_total: u16,
    skipped_total: u16,
    failed_total: u16,
    seen_cells: [u64; 16],
    waiting: Vec<OperationGroupApplyOutcomeView>,
    waiting_total: u16,
    holds_readback: bool,
}

#[derive(Clone, Default)]
struct SceneApplyAccumulator {
    written: Vec<OperationSceneApplyOutcomeView>,
    updated: Vec<OperationSceneApplyOutcomeView>,
    cleared: Vec<OperationSceneApplyOutcomeView>,
    skipped: Vec<OperationSceneApplyOutcomeView>,
    failed: Vec<OperationSceneApplyOutcomeView>,
    written_total: u16,
    updated_total: u16,
    cleared_total: u16,
    skipped_total: u16,
    failed_total: u16,
    seen_rows: u64,
}

#[derive(Clone, Default)]
struct PolicyApplyAccumulator {
    written: Vec<OperationPolicyApplyOutcomeView>,
    skipped: Vec<OperationPolicyApplyOutcomeView>,
    failed: Vec<OperationPolicyApplyOutcomeView>,
    written_total: u16,
    skipped_total: u16,
    failed_total: u16,
    seen_shorts: u64,
}

#[derive(Clone, Default)]
struct RoomFadeAccumulator(OperationRoomFadeResultView);

fn push_capped<T>(list: &mut Vec<T>, outcome: T) {
    if list.len() < MAX_APPLY_DETAIL_ROWS {
        list.push(outcome);
    }
}

#[derive(Clone)]
enum OperationDetailState {
    None,
    GroupApply(GroupApplyAccumulator),
    SceneApply(SceneApplyAccumulator),
    PolicyApply(PolicyApplyAccumulator),
    AttributeRead(OperationAttributeReadOutcomesView),
    Identify(OperationIdentifyResultView),
    AddressChange(OperationAddressChangeResultView),
    ReplaceDevice(OperationReplaceDeviceResultView),
    HaDiscovery(dali2rust_domain::registry::OperationHaDiscoveryResultView),
    ClusterRelay(OperationClusterRelayResultView),
    ClusterLamps(ClusterLampsAccumulator),
    RoomFade(RoomFadeAccumulator),
}

#[derive(Clone, Default)]
struct ClusterLampsAccumulator {
    parts: Vec<dali2rust_domain::registry::OperationClusterLampsPartView>,
    cells: GroupApplyAccumulator,
}

impl ClusterLampsAccumulator {
    fn note(&mut self, body: &dali2rust_contracts::msg::ClusterLampsProgressEvent) {
        let part = dali2rust_domain::registry::OperationClusterLampsPartView {
            adapter: body.adapter,
            channel: body.record_number,
            group: body.group,
            stage: body.stage.rest_name().to_string(),
        };
        let same = |held: &&mut dali2rust_domain::registry::OperationClusterLampsPartView| {
            (held.adapter, held.channel) == (part.adapter, part.channel)
        };
        match self.parts.iter_mut().find(|held| same(held)) {
            Some(held) => *held = part,
            None => push_capped(&mut self.parts, part),
        }
    }

    fn begun() -> Self {
        let cells = GroupApplyAccumulator { holds_readback: true, ..GroupApplyAccumulator::default() };
        Self { parts: Vec::new(), cells }
    }

    fn result_view(&self) -> dali2rust_domain::registry::OperationClusterLampsResultView {
        dali2rust_domain::registry::OperationClusterLampsResultView {
            parts: self.parts.clone(),
            waiting: self.cells.waiting.clone(),
            waiting_total: self.cells.waiting_total,
            cells: self.cells.result_view(),
        }
    }
}

#[derive(Clone)]
struct TrackedOp {
    workflow_correlation_id: u64,
    operation_key: String,
    resource_len: u8,
    op_type: OperationType,
    adapter_id: u32,
    status: OperationStatus,
    deadline: Instant,
    finished_retention_ms: u32,
    started_at_unix_ms: u64,
    detail: OperationDetailState,
}

impl TrackedOp {
    fn resource(&self) -> &str {
        self.operation_key.get(..usize::from(self.resource_len)).unwrap_or(&self.operation_key)
    }
}

pub struct HttpOpRow {
    pub view: OperationView,
    pub expires_after: Option<Instant>,
}

pub struct OperationTrackerInner {
    pub http_by_key: HashMap<String, HttpOpRow>,
    active: HashMap<u64, TrackedOp>,
    coalesce: HashMap<CoalesceKey, u64>,
    pending_group_apply: PendingMap<Vec<DaliGroupMembershipProgrammedEvent>>,
    pending_scene_apply: PendingMap<Vec<DaliSceneProgrammedEvent>>,
    pending_policy_apply: PendingMap<Vec<DaliAttributesWrittenEvent>>,
    pending_room_fade: PendingMap<Vec<RoomFadeOutcomeEvent>>,
    pending_attribute_read: PendingMap<OperationAttributeReadOutcomesView>,
    pending_identify: PendingMap<OperationIdentifyResultView>,
    pending_address_change: PendingMap<OperationAddressChangeResultView>,
    pending_replace_device: PendingMap<OperationReplaceDeviceResultView>,
    pending_worker_signals: PendingMap<Vec<dali2rust_contracts::msg::OperationWorkerSignalEvent>>,
    pending_cluster_relay: PendingMap<Vec<ClusterRelayOutcomeEvent>>,
    closed: RecentCorrelations,
    rejected: RecentCorrelations,
}

impl Default for OperationTrackerInner {
    fn default() -> Self {
        Self::new()
    }
}

impl OperationTrackerInner {
    pub fn new() -> Self {
        Self {
            http_by_key: HashMap::new(),
            active: HashMap::new(),
            coalesce: HashMap::new(),
            pending_group_apply: HashMap::new(),
            pending_scene_apply: HashMap::new(),
            pending_policy_apply: HashMap::new(),
            pending_room_fade: HashMap::new(),
            pending_attribute_read: HashMap::new(),
            pending_identify: HashMap::new(),
            pending_address_change: HashMap::new(),
            pending_replace_device: HashMap::new(),
            pending_worker_signals: HashMap::new(),
            pending_cluster_relay: HashMap::new(),
            closed: RecentCorrelations::new(CLOSED_CORRELATIONS_REMEMBERED),
            rejected: RecentCorrelations::new(REJECTIONS_REMEMBERED),
        }
    }

    pub fn pending_worker_signal_correlations(&self) -> usize {
        self.pending_worker_signals.len()
    }

    pub fn pending_cluster_relay_correlations(&self) -> usize {
        self.pending_cluster_relay.len()
    }

    fn for_each_pending_buffer(&mut self, mut f: impl FnMut(&mut dyn PendingBufferOps)) {
        let Self {
            http_by_key: _,
            active: _,
            coalesce: _,
            pending_group_apply,
            pending_scene_apply,
            pending_policy_apply,
            pending_room_fade,
            pending_attribute_read,
            pending_identify,
            pending_address_change,
            pending_replace_device,
            pending_worker_signals,
            pending_cluster_relay,
            closed: _,
            rejected: _,
        } = self;
        f(pending_group_apply);
        f(pending_scene_apply);
        f(pending_policy_apply);
        f(pending_room_fade);
        f(pending_attribute_read);
        f(pending_identify);
        f(pending_address_change);
        f(pending_replace_device);
        f(pending_worker_signals);
        f(pending_cluster_relay);
    }

    pub fn expire_pending_entries(&mut self) {
        let now = Instant::now();
        self.for_each_pending_buffer(|buf| buf.expire_now(now));
    }

    fn status_name(s: OperationStatus) -> &'static str {
        s.rest_name()
    }

    fn operation_type_name(op_type: OperationType) -> &'static str {
        op_type.rest_name()
    }

    fn upsert_http(
        &mut self,
        key: &str,
        view: OperationView,
        retention: Option<Instant>,
    ) {
        self.http_by_key.insert(
            key.to_string(),
            HttpOpRow {
                view,
                expires_after: retention,
            },
        );
    }

    fn remove_http_if_expired(&mut self, now: Instant) {
        self.http_by_key
            .retain(|_, row| row.expires_after.is_none_or(|t| now < t));
    }
}

impl GroupApplyAccumulator {
    fn result_view(&self) -> OperationGroupApplyResultView {
        OperationGroupApplyResultView {
            programmed: self.programmed.clone(),
            skipped: self.skipped.clone(),
            failed: self.failed.clone(),
            programmed_total: self.programmed_total,
            skipped_total: self.skipped_total,
            failed_total: self.failed_total,
        }
    }
}

impl SceneApplyAccumulator {
    fn result_view(&self) -> OperationSceneApplyResultView {
        OperationSceneApplyResultView {
            written: self.written.clone(),
            updated: self.updated.clone(),
            cleared: self.cleared.clone(),
            skipped: self.skipped.clone(),
            failed: self.failed.clone(),
            written_total: self.written_total,
            updated_total: self.updated_total,
            cleared_total: self.cleared_total,
            skipped_total: self.skipped_total,
            failed_total: self.failed_total,
        }
    }
}

impl PolicyApplyAccumulator {
    fn result_view(&self) -> OperationPolicyApplyResultView {
        OperationPolicyApplyResultView {
            written: self.written.clone(),
            skipped: self.skipped.clone(),
            failed: self.failed.clone(),
            written_total: self.written_total,
            skipped_total: self.skipped_total,
            failed_total: self.failed_total,
        }
    }
}

impl OperationDetailState {
    fn from_begin(op_type: OperationType) -> Self {
        match op_type {
            OperationType::GroupApply => Self::GroupApply(GroupApplyAccumulator::default()),
            OperationType::ClusterLamps => Self::ClusterLamps(ClusterLampsAccumulator::begun()),
            OperationType::SceneApply => Self::SceneApply(SceneApplyAccumulator::default()),
            OperationType::PolicyApply => Self::PolicyApply(PolicyApplyAccumulator::default()),
            OperationType::RoomFade => Self::RoomFade(RoomFadeAccumulator::default()),
            _ => Self::None,
        }
    }

    fn result_view(&self) -> Option<OperationApplyResultView> {
        match self {
            OperationDetailState::GroupApply(result) => {
                Some(OperationApplyResultView::GroupApply(result.result_view()))
            }
            OperationDetailState::ClusterLamps(result) => {
                Some(OperationApplyResultView::ClusterLamps(result.result_view()))
            }
            OperationDetailState::SceneApply(result) => {
                Some(OperationApplyResultView::SceneApply(result.result_view()))
            }
            OperationDetailState::PolicyApply(result) => {
                Some(OperationApplyResultView::PolicyApply(result.result_view()))
            }
            OperationDetailState::RoomFade(result) => Some(OperationApplyResultView::RoomFade(result.0.clone())),
            OperationDetailState::Identify(result) => {
                Some(OperationApplyResultView::Identify(result.clone()))
            }
            OperationDetailState::AddressChange(result) => {
                Some(OperationApplyResultView::AddressChange(result.clone()))
            }
            OperationDetailState::ReplaceDevice(result) => {
                Some(OperationApplyResultView::ReplaceDevice(result.clone()))
            }
            OperationDetailState::HaDiscovery(result) => {
                Some(OperationApplyResultView::HaDiscoveryPublish(*result))
            }
            OperationDetailState::ClusterRelay(result) => {
                Some(OperationApplyResultView::ClusterRelay(result.clone()))
            }
            _ => None,
        }
    }

    fn attribute_read_view(&self) -> Option<OperationAttributeReadOutcomesView> {
        match self {
            OperationDetailState::AttributeRead(view) => Some(view.clone()),
            _ => None,
        }
    }
}

fn attribute_read_outcomes_view(
    body: &DaliAttributeReadOutcomesEvent,
) -> OperationAttributeReadOutcomesView {
    OperationAttributeReadOutcomesView {
        identity: body.identity.as_str().to_string(),
        runtime_status: body.runtime_status.as_str().to_string(),
        common_102: body.common_102.as_str().to_string(),
        dt8_color: body.dt8_color.as_str().to_string(),
        dt6_led: body.dt6_led.as_str().to_string(),
        dt7_switching: body.dt7_switching.as_str().to_string(),
        groups: body.groups.as_str().to_string(),
        scenes: body.scenes.as_str().to_string(),
        extended: body.extended.as_str().to_string(),
        memory_banks: body.memory_banks.as_str().to_string(),
    }
}

fn ttl_remaining_ms(deadline: Instant) -> u32 {
    deadline
        .saturating_duration_since(Instant::now())
        .as_millis()
        .min(u128::from(u32::MAX)) as u32
}

fn error_code_name(code: ErrorCode) -> &'static str {
    code.rest_name()
}

fn error_view(error_payload: Option<(ErrorCode, &str)>) -> Option<OperationErrorView> {
    error_payload.map(|(code, message)| OperationErrorView {
        code: error_code_name(code).into(),
        message: message.to_string(),
    })
}

fn operation_view_for(
    op: &TrackedOp,
    status: OperationStatus,
    error_payload: Option<(ErrorCode, &str)>,
) -> OperationView {
    OperationView {
        operation_id: op.operation_key.clone(),
        operation_type: OperationTrackerInner::operation_type_name(op.op_type).into(),
        status: OperationTrackerInner::status_name(status).into(),
        error: error_view(error_payload),
        result: op.detail.result_view(),
        attribute_read_outcomes: op.detail.attribute_read_view(),
    }
}

fn publish_operation_status_changed(
    publisher: &BusPublisher,
    bus_id: BusId,
    op: &TrackedOp,
    status: OperationStatus,
    finished_at_ms: Option<u64>,
    ttl_remaining_ms: u32,
    error_payload: Option<(ErrorCode, &str)>,
) {
    let error = error_payload.map(|(code, msg)| CompactErrorPayload::new(code, msg));
    let env = event_envelope(
        SOURCE_ID_UNSPECIFIED,
        op.workflow_correlation_id,
        bus_id.0,
        Some(Origin::Internal),
        OperationStatusChangedEvent {
            operation_type: op.op_type,
            status,
            error,
            started_at_ms: op.started_at_unix_ms,
            finished_at_ms,
            ttl_remaining_ms,
            operation_key: fixed_text_32(op.operation_key.as_str()),
        },
    );
    let frame = BusFrame::event(env);
    publish_or_drop(publisher, BusChannel::Events, frame, "operations");
}

fn bump_counter(counters: &OperationTrackerCounters, status: OperationStatus) {
    match status {
        OperationStatus::Accepted => {
            counters.accepted.fetch_add(1, Ordering::Relaxed);
        }
        OperationStatus::Running => {}
        OperationStatus::Succeeded => {
            counters.succeeded.fetch_add(1, Ordering::Release);
        }
        OperationStatus::Failed => counters.note_failed(FailCause::Reported),
        OperationStatus::TimedOut => {
            counters.timed_out.fetch_add(1, Ordering::Release);
        }
        OperationStatus::Cancelled => {
            counters.cancelled.fetch_add(1, Ordering::Release);
        }
    }
}

fn transition_ttl_remaining_ms(op: &TrackedOp, status: OperationStatus) -> u32 {
    if matches!(
        status,
        OperationStatus::Succeeded
            | OperationStatus::Failed
            | OperationStatus::TimedOut
            | OperationStatus::Cancelled
    ) {
        0
    } else {
        ttl_remaining_ms(op.deadline)
    }
}

#[derive(Clone, Copy)]
struct Emitter<'a> {
    publisher: &'a BusPublisher,
    bus_id: BusId,
    counters: &'a OperationTrackerCounters,
}

fn expired_counter<'a>(out: &Emitter<'a>) -> &'a AtomicU32 {
    &out.counters.pending_outcomes_expired
}

fn emit_transition(
    out: &Emitter<'_>,
    inner: &mut OperationTrackerInner,
    op: &TrackedOp,
    status: OperationStatus,
    finished_at: Option<u64>,
    error_payload: Option<(ErrorCode, &str)>,
) {
    let ttl_rem = transition_ttl_remaining_ms(op, status);
    publish_operation_status_changed(
        out.publisher,
        out.bus_id,
        op,
        status,
        finished_at,
        ttl_rem,
        error_payload,
    );

    bump_counter(out.counters, status);

    let view = operation_view_for(op, status, error_payload);
    inner.upsert_http(&op.operation_key, view, None);
}

fn clear_active_entry(
    inner: &mut OperationTrackerInner,
    workflow_correlation_id: u64,
    op: &TrackedOp,
) {
    inner.active.remove(&workflow_correlation_id);
    inner.closed.note(workflow_correlation_id);
    inner.for_each_pending_buffer(|buf| buf.remove_correlation(workflow_correlation_id));
    let k = coalesce_key(op.op_type, op.adapter_id, op.resource());
    if inner.coalesce.get(&k).copied() == Some(workflow_correlation_id) {
        inner.coalesce.remove(&k);
    }
}

fn apply_terminal(
    out: &Emitter<'_>,
    inner: &mut OperationTrackerInner,
    workflow_correlation_id: u64,
    op: &TrackedOp,
    status: OperationStatus,
    error_payload: Option<(ErrorCode, &str)>,
) {
    let finished_at = Some(unix_wall_clock_millis());
    let retention =
        Instant::now() + Duration::from_millis(u64::from(op.finished_retention_ms.max(1)));
    emit_transition(out, inner, op, status, finished_at, error_payload);
    let view = operation_view_for(op, status, error_payload);
    inner.upsert_http(&op.operation_key, view, Some(retention));
    clear_active_entry(inner, workflow_correlation_id, op);
}

fn emit_terminal_with_retention(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    op: &TrackedOp,
    status: OperationStatus,
    code: ErrorCode,
) {
    publish_operation_status_changed(
        out.publisher,
        out.bus_id,
        op,
        status,
        Some(unix_wall_clock_millis()),
        0,
        Some((code, "")),
    );
    if status == OperationStatus::Failed {
        out.counters.note_failed(FailCause::Undelivered);
    } else {
        bump_counter(out.counters, status);
    }
    let ret =
        Instant::now() + Duration::from_millis(u64::from(op.finished_retention_ms.max(1)));
    guard.upsert_http(
        &op.operation_key,
        operation_view_for(op, status, Some((code, ""))),
        Some(ret),
    );
}

pub fn spawn_operation_tracker_worker(
    cmd_rx: BusSubscriberRx,
    ev_rx: BusSubscriberRx,
    conf_rx: BusSubscriberRx,
    publisher: BusPublisher,
    bus_id: BusId,
    state: Arc<Mutex<OperationTrackerInner>>,
    counters: Arc<OperationTrackerCounters>,
) -> std::thread::JoinHandle<()> {
    esp_thread::spawn_named_stack_in(
        c"operation_tracker_worker",
        std_thread_stack::STATE_WORKER_STACK,
        esp_thread::StackHome::ExternalOnXip,
        move || {
            let out = Emitter { publisher: &publisher, bus_id, counters: &counters };
            loop {
                match cmd_rx.recv_timeout(IDLE_RECV_TIMEOUT) {
                    Ok(frame) => {
                        handle_command_frame(&frame, &out, &state);
                        while let Ok(frame) = cmd_rx.try_recv() {
                            handle_command_frame(&frame, &out, &state);
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                while let Ok(frame) = ev_rx.try_recv() {
                    handle_event_frame(&frame, &out, &state);
                }
                drain_rejected_deliveries(&conf_rx, &out, &state);
                tick_deadlines(&out, &state);
            }
        },
    )
}

fn handle_command_frame(
    frame: &BusFrame,
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
) {
    let Some(ce) = frame.command_for(out.bus_id) else {
        return;
    };
    let meta = &ce.meta;
    dispatch_tracker_command(
        &ce.payload,
        out,
        state,
        meta.correlation_id,
        meta.target_adapter_id as u32,
    );
}

dali2rust_contracts::dispatch_bus_commands! {
    pub const OPERATION_TRACKER_HANDLED_COMMANDS;
    fn dispatch_tracker_command(
        payload: &BusCommandPayload,
        out: &Emitter<'_>,
        state: &Arc<Mutex<OperationTrackerInner>>,
        corr: u64,
        adapter_id: u32,
    );
    payload = payload;
    ignored = { out.counters.ignored_commands.fetch_add(1, Ordering::Relaxed); };
    OperationBeginCommand(body) =>
        handle_operation_begin(out, state, corr, adapter_id, body),
    OperationRegistryResetCommand(_) =>
        handle_operation_registry_reset(out, state),
}

fn handle_operation_begin(
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
    corr: u64,
    adapter_id: u32,
    body: &dali2rust_contracts::msg::OperationBeginCommand,
) {
    let op_type = body.operation_type;
    let deadline = Instant::now() + Duration::from_millis(u64::from(body.ttl_ms.max(1)));
    let mut guard = lock_tracker(state);
    let key = coalesce_key(op_type, adapter_id, body.resource());
    let coalesces = op_type.coalesces_per_resource();
    if coalesces {
        supersede_stale_operation(out, &mut guard, &key, corr);
    }
    retire_reused_key(out, &mut guard, body.operation_key.as_str(), corr);
    let op = TrackedOp {
        workflow_correlation_id: corr,
        operation_key: body.operation_key.as_str().to_string(),
        resource_len: body.resource_len,
        op_type,
        adapter_id,
        status: OperationStatus::Accepted,
        deadline,
        finished_retention_ms: body.finished_retention_ms.max(1),
        started_at_unix_ms: unix_wall_clock_millis(),
        detail: OperationDetailState::from_begin(op_type),
    };
    emit_transition(out, &mut guard, &op, OperationStatus::Accepted, None, None);
    if coalesces {
        guard.coalesce.insert(key, corr);
    }
    guard.active.insert(corr, op);
    flush_begin_backlog(out, &mut guard, corr, op_type);
}

type CoalesceKey = (u8, u32, String);

fn coalesce_key(op_type: OperationType, adapter_id: u32, resource: &str) -> CoalesceKey {
    (op_type as u8, adapter_id, resource.to_owned())
}

fn retire_reused_key(out: &Emitter<'_>, guard: &mut OperationTrackerInner, operation_key: &str, corr: u64) {
    let stale: Vec<u64> = guard
        .active
        .iter()
        .filter(|(c, op)| **c != corr && op.operation_key == operation_key)
        .map(|(c, _)| *c)
        .collect();
    for c in stale {
        if let Some(op) = guard.active.get(&c).cloned() {
            bump_counter(out.counters, OperationStatus::Cancelled);
            clear_active_entry(guard, c, &op);
        }
    }
}

fn supersede_stale_operation(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    coalesce_key: &CoalesceKey,
    corr: u64,
) {
    if let Some(old_c) = guard.coalesce.get(coalesce_key).copied() {
        if old_c != corr {
            if let Some(old_op) = guard.active.remove(&old_c) {
                guard.closed.note(old_c);
                emit_terminal_with_retention(
                    out,
                    guard,
                    &old_op,
                    OperationStatus::Cancelled,
                    ErrorCode::Superseded,
                );
                guard.coalesce.remove(coalesce_key);
            }
        }
    }
}

fn flush_begin_backlog(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    corr: u64,
    op_type: OperationType,
) {
    if matches!(op_type, OperationType::GroupApply | OperationType::ClusterLamps) {
        flush_pending_apply_outcomes::<GroupApplyAccumulator>(
            out, guard, corr,
        );
    }
    if matches!(op_type, OperationType::SceneApply) {
        flush_pending_apply_outcomes::<SceneApplyAccumulator>(
            out, guard, corr,
        );
    }
    if matches!(op_type, OperationType::PolicyApply) {
        flush_pending_apply_outcomes::<PolicyApplyAccumulator>(out, guard, corr);
    }
    if matches!(op_type, OperationType::RoomFade) {
        flush_pending_apply_outcomes::<RoomFadeAccumulator>(out, guard, corr);
    }
    if matches!(op_type, OperationType::AttributeRead) {
        if let Some(entry) = guard.pending_attribute_read.remove(&corr) {
            attach_attribute_read_outcomes(guard, corr, entry.value);
        }
    }
    flush_pending_commissioning_outcome(guard, corr, op_type);
    if matches!(op_type, OperationType::ClusterRelay) {
        replay_pending(guard, corr, pending_cluster_relay_mut, |guard, outcome| {
            apply_cluster_relay_outcome(out, guard, outcome);
        });
    }
    flush_pending_worker_signals(out, guard, corr);
    fail_on_parked_rejection(out, guard, corr);
}

fn flush_pending_commissioning_outcome(
    guard: &mut OperationTrackerInner,
    corr: u64,
    op_type: OperationType,
) {
    let detail = match op_type {
        OperationType::CommissioningIdentify => guard
            .pending_identify
            .remove(&corr)
            .map(|entry| OperationDetailState::Identify(entry.value)),
        OperationType::CommissioningAddressChange => guard
            .pending_address_change
            .remove(&corr)
            .map(|entry| OperationDetailState::AddressChange(entry.value)),
        OperationType::CommissioningReplaceDevice => guard
            .pending_replace_device
            .remove(&corr)
            .map(|entry| OperationDetailState::ReplaceDevice(entry.value)),
        _ => None,
    };
    let Some(detail) = detail else {
        return;
    };
    if let Some(op) = guard.active.get_mut(&corr) {
        op.detail = detail;
    }
}

fn attach_attribute_read_outcomes(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    view: OperationAttributeReadOutcomesView,
) {
    let Some(op) = guard.active.get_mut(&workflow_c) else {
        return;
    };
    if !matches!(op.op_type, OperationType::AttributeRead) {
        return;
    }
    op.detail = OperationDetailState::AttributeRead(view);
    let current = op.clone();
    guard.upsert_http(
        &current.operation_key,
        operation_view_for(&current, current.status, None),
        None,
    );
}

fn attach_or_buffer_result<V>(
    guard_active: &mut HashMap<u64, TrackedOp>,
    pending: &mut PendingMap<V>,
    closed: &RecentCorrelations,
    workflow_c: u64,
    view: V,
    into_detail: impl FnOnce(V) -> OperationDetailState,
    evicted: &AtomicU32,
) {
    if let Some(op) = guard_active.get_mut(&workflow_c) {
        op.detail = into_detail(view);
        return;
    }
    if !closed.holds(workflow_c) {
        insert_pending_single(pending, workflow_c, view, evicted);
    }
}

fn apply_identify_outcome(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    body: &dali2rust_contracts::msg::DaliDeviceIdentifiedEvent,
    evicted: &AtomicU32,
) {
    attach_or_buffer_result(
        &mut guard.active,
        &mut guard.pending_identify,
        &guard.closed,
        workflow_c,
        OperationIdentifyResultView {
            short_address: body.short_address,
            identify_mechanism: identify_mechanism_name(body.mechanism).to_string(),
        },
        OperationDetailState::Identify,
        evicted,
    );
}

fn apply_address_change_outcome(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    body: &dali2rust_contracts::msg::DaliAddressingCompletedEvent,
    evicted: &AtomicU32,
) {
    attach_or_buffer_result(
        &mut guard.active,
        &mut guard.pending_address_change,
        &guard.closed,
        workflow_c,
        OperationAddressChangeResultView {
            old_short_address: body.old_short_address,
            new_short_address: body.new_short_address,
        },
        OperationDetailState::AddressChange,
        evicted,
    );
}

fn apply_replace_device_outcome(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    body: &dali2rust_contracts::msg::DaliDeviceReplacedEvent,
    evicted: &AtomicU32,
) {
    attach_or_buffer_result(
        &mut guard.active,
        &mut guard.pending_replace_device,
        &guard.closed,
        workflow_c,
        OperationReplaceDeviceResultView {
            failed_short_address: body.failed_short_address,
            replacement_short_address: body.replacement_short_address,
            restored: OperationRestoredSlicesView {
                metadata_and_overrides: body.restored_metadata_and_overrides,
            },
        },
        OperationDetailState::ReplaceDevice,
        evicted,
    );
}

fn identify_mechanism_name(mechanism: dali2rust_contracts::msg::IdentifyMechanism) -> &'static str {
    match mechanism {
        dali2rust_contracts::msg::IdentifyMechanism::BlinkRecallMaxMin => "blink_recall_max_min",
        dali2rust_contracts::msg::IdentifyMechanism::IdentifyDevice => "identify_device",
    }
}

fn apply_attribute_read_outcomes(
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    body: &DaliAttributeReadOutcomesEvent,
    origin: Origin,
    evicted: &AtomicU32,
) {
    let view = attribute_read_outcomes_view(body);
    if guard.active.contains_key(&workflow_c) {
        attach_attribute_read_outcomes(guard, workflow_c, view);
        return;
    }
    if origin.is_background() || guard.closed.holds(workflow_c) {
        return;
    }
    insert_pending_single(&mut guard.pending_attribute_read, workflow_c, view, evicted);
}

fn handle_operation_registry_reset(
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
) {
    let mut guard = lock_tracker(state);
    let corrs: Vec<u64> = guard.active.keys().copied().collect();
    for c in corrs {
        let Some(op) = guard.active.get(&c).cloned() else {
            continue;
        };
        emit_terminal_with_retention(
            out,
            &mut guard,
            &op,
            OperationStatus::Cancelled,
            ErrorCode::RegistryReset,
        );
        guard.closed.note(c);
    }
    guard.active.clear();
    guard.coalesce.clear();
}


fn readback_holds(body: &DaliGroupMembershipProgrammedEvent) -> bool {
    let added = matches!(body.action, dali2rust_contracts::msg::GroupMembershipAction::Add);
    body.membership.is_some_and(|mask| ((mask >> body.group_id) & 1 == 1) == added)
}

fn group_action_name(action: dali2rust_contracts::msg::GroupMembershipAction) -> &'static str {
    match action {
        dali2rust_contracts::msg::GroupMembershipAction::Add => "add",
        dali2rust_contracts::msg::GroupMembershipAction::Remove => "remove",
    }
}

fn target_virtual_lamp_id(target: &dali2rust_contracts::msg::DaliProgramTarget) -> u8 {
    match target {
        dali2rust_contracts::msg::DaliProgramTarget::VirtualLamp { virtual_lamp_id } => *virtual_lamp_id,
        dali2rust_contracts::msg::DaliProgramTarget::Short { short_address } => *short_address,
    }
}

fn promote_running(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    op: &TrackedOp,
) {
    if op.status != OperationStatus::Accepted {
        return;
    }
    publish_operation_status_changed(
        out.publisher,
        out.bus_id,
        op,
        OperationStatus::Running,
        None,
        ttl_remaining_ms(op.deadline),
        None,
    );
    if let Some(slot) = guard.active.get_mut(&workflow_c) {
        slot.status = OperationStatus::Running;
    }
    let mut running_op = op.clone();
    running_op.status = OperationStatus::Running;
    guard.upsert_http(
        &op.operation_key,
        operation_view_for(&running_op, OperationStatus::Running, None),
        None,
    );
}

type Bucket<'a, O> = (&'a mut Vec<O>, &'a mut u16);

fn bump_bucket<O>((rows, total): Bucket<'_, O>, outcome: O) {
    *total = total.saturating_add(1);
    push_capped(rows, outcome);
}

enum OutcomeBucket {
    Success,
    Skipped,
    Failed,
}

fn row_bit_already_set(row: &mut u64, virtual_lamp_id: u8) -> bool {
    let bit = 1u64 << virtual_lamp_id;
    if *row & bit != 0 {
        return true;
    }
    *row |= bit;
    false
}

trait ApplyFamily: Sized {
    type Body: Clone;
    type Outcome;
    const SKIP: ErrorCode;

    fn from_detail(detail: &mut OperationDetailState) -> Option<&mut Self>;
    fn pending(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<Self::Body>>;
    fn already_counted(&mut self, body: &Self::Body) -> bool;
    fn outcome_view(body: &Self::Body) -> Self::Outcome;
    fn error(body: &Self::Body) -> Option<&CompactErrorPayload>;
    fn bucket_mut(
        &mut self,
        body: &Self::Body,
        bucket: OutcomeBucket,
    ) -> Bucket<'_, Self::Outcome>;
}

impl ApplyFamily for GroupApplyAccumulator {
    type Body = DaliGroupMembershipProgrammedEvent;
    type Outcome = OperationGroupApplyOutcomeView;
    const SKIP: ErrorCode = ErrorCode::VlUnbound;

    fn from_detail(detail: &mut OperationDetailState) -> Option<&mut Self> {
        match detail {
            OperationDetailState::GroupApply(result) => Some(result),
            OperationDetailState::ClusterLamps(result) => Some(&mut result.cells),
            _ => None,
        }
    }

    fn pending(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<Self::Body>> {
        &mut inner.pending_group_apply
    }

    fn already_counted(&mut self, body: &Self::Body) -> bool {
        let dali2rust_contracts::msg::DaliProgramTarget::VirtualLamp { virtual_lamp_id } =
            body.target
        else {
            return false;
        };
        if virtual_lamp_id >= VIRTUAL_LAMP_COUNT || usize::from(body.group_id) >= self.seen_cells.len() {
            return false;
        }
        let row = &mut self.seen_cells[usize::from(body.group_id)];
        row_bit_already_set(row, virtual_lamp_id)
    }

    fn outcome_view(body: &Self::Body) -> Self::Outcome {
        OperationGroupApplyOutcomeView {
            virtual_lamp_id: target_virtual_lamp_id(&body.target),
            group_id: body.group_id,
            action: group_action_name(body.action).to_string(),
            physical_short_address: body.physical_short_address,
            reason: body
                .error
                .as_ref()
                .map(|error| error.message.as_str().to_string()),
        }
    }

    fn error(body: &Self::Body) -> Option<&CompactErrorPayload> {
        body.error.as_ref()
    }

    fn bucket_mut(
        &mut self,
        body: &Self::Body,
        bucket: OutcomeBucket,
    ) -> Bucket<'_, Self::Outcome> {
        match bucket {
            OutcomeBucket::Success if self.holds_readback && !readback_holds(body) => {
                (&mut self.waiting, &mut self.waiting_total)
            }
            OutcomeBucket::Success => (&mut self.programmed, &mut self.programmed_total),
            OutcomeBucket::Skipped => (&mut self.skipped, &mut self.skipped_total),
            OutcomeBucket::Failed => (&mut self.failed, &mut self.failed_total),
        }
    }


}

impl ApplyFamily for SceneApplyAccumulator {
    type Body = DaliSceneProgrammedEvent;
    type Outcome = OperationSceneApplyOutcomeView;
    const SKIP: ErrorCode = ErrorCode::VlUnbound;

    fn from_detail(detail: &mut OperationDetailState) -> Option<&mut Self> {
        match detail {
            OperationDetailState::SceneApply(result) => Some(result),
            _ => None,
        }
    }

    fn pending(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<Self::Body>> {
        &mut inner.pending_scene_apply
    }

    fn already_counted(&mut self, body: &Self::Body) -> bool {
        let dali2rust_contracts::msg::DaliProgramTarget::VirtualLamp { virtual_lamp_id } =
            body.target
        else {
            return false;
        };
        if virtual_lamp_id >= VIRTUAL_LAMP_COUNT {
            return false;
        }
        row_bit_already_set(&mut self.seen_rows, virtual_lamp_id)
    }

    fn outcome_view(body: &Self::Body) -> Self::Outcome {
        OperationSceneApplyOutcomeView {
            virtual_lamp_id: target_virtual_lamp_id(&body.target),
            action: scene_action_name(body.action).to_string(),
            physical_short_address: body.physical_short_address,
            reason: body
                .error
                .as_ref()
                .map(|error| error.message.as_str().to_string()),
        }
    }

    fn error(body: &Self::Body) -> Option<&CompactErrorPayload> {
        body.error.as_ref()
    }

    fn bucket_mut(
        &mut self,
        body: &Self::Body,
        bucket: OutcomeBucket,
    ) -> Bucket<'_, Self::Outcome> {
        match bucket {
            OutcomeBucket::Success => match body.action {
                SceneProgramAction::Write => (&mut self.written, &mut self.written_total),
                SceneProgramAction::Update => (&mut self.updated, &mut self.updated_total),
                SceneProgramAction::Clear => (&mut self.cleared, &mut self.cleared_total),
            },
            OutcomeBucket::Skipped => (&mut self.skipped, &mut self.skipped_total),
            OutcomeBucket::Failed => (&mut self.failed, &mut self.failed_total),
        }
    }


}

impl ApplyFamily for PolicyApplyAccumulator {
    type Body = DaliAttributesWrittenEvent;
    type Outcome = OperationPolicyApplyOutcomeView;
    const SKIP: ErrorCode = ErrorCode::PolicyException;

    fn from_detail(detail: &mut OperationDetailState) -> Option<&mut Self> {
        match detail {
            OperationDetailState::PolicyApply(result) => Some(result),
            _ => None,
        }
    }

    fn pending(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<Self::Body>> {
        &mut inner.pending_policy_apply
    }

    fn already_counted(&mut self, body: &Self::Body) -> bool {
        if usize::from(body.short_address) >= MAX_SHORT_ADDRESSES {
            return false;
        }
        row_bit_already_set(&mut self.seen_shorts, body.short_address)
    }

    fn outcome_view(body: &Self::Body) -> Self::Outcome {
        OperationPolicyApplyOutcomeView {
            short_address: body.short_address,
            reason: body.error.as_ref().map(|error| error.message.as_str().to_string()),
        }
    }

    fn error(body: &Self::Body) -> Option<&CompactErrorPayload> {
        body.error.as_ref()
    }

    fn bucket_mut(
        &mut self,
        _body: &Self::Body,
        bucket: OutcomeBucket,
    ) -> Bucket<'_, Self::Outcome> {
        match bucket {
            OutcomeBucket::Success => (&mut self.written, &mut self.written_total),
            OutcomeBucket::Skipped => (&mut self.skipped, &mut self.skipped_total),
            OutcomeBucket::Failed => (&mut self.failed, &mut self.failed_total),
        }
    }
}

impl ApplyFamily for RoomFadeAccumulator {
    type Body = RoomFadeOutcomeEvent;
    type Outcome = OperationRoomFadeOutcomeView;
    const SKIP: ErrorCode = ErrorCode::UnsupportedCapability;

    fn from_detail(detail: &mut OperationDetailState) -> Option<&mut Self> {
        match detail {
            OperationDetailState::RoomFade(result) => Some(result),
            _ => None,
        }
    }

    fn pending(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<Self::Body>> {
        &mut inner.pending_room_fade
    }

    fn already_counted(&mut self, _body: &Self::Body) -> bool {
        false
    }

    fn outcome_view(body: &Self::Body) -> Self::Outcome {
        let (scope, adapter_id, id, short_address) = match body.light {
            RoomFadeLight::Lamp { registry_adapter_id, virtual_lamp_id, short_address } => {
                (LAMP_SCOPE, Some(registry_adapter_id), virtual_lamp_id, short_address)
            }
            RoomFadeLight::Channel(number) => (CHANNEL_SCOPE, None, number, None),
        };
        let absent = (body.extended == RoomFadeExtended::Absent).then_some(NO_EXTENDED_FADE_TIME);
        OperationRoomFadeOutcomeView {
            scope: scope.to_string(),
            adapter_id,
            id,
            short_address,
            reason: body.error.as_ref().map(|error| error.message.as_str()).or(absent).map(str::to_string),
            extended_waits: body.extended == RoomFadeExtended::Waits,
        }
    }

    fn error(body: &Self::Body) -> Option<&CompactErrorPayload> {
        body.error.as_ref()
    }

    fn bucket_mut(&mut self, _body: &Self::Body, bucket: OutcomeBucket) -> Bucket<'_, Self::Outcome> {
        let result = &mut self.0;
        match bucket {
            OutcomeBucket::Success => (&mut result.written, &mut result.written_total),
            OutcomeBucket::Skipped => (&mut result.skipped, &mut result.skipped_total),
            OutcomeBucket::Failed => (&mut result.failed, &mut result.failed_total),
        }
    }
}

fn awaits_policy_outcomes(guard: &OperationTrackerInner, workflow_c: u64) -> bool {
    let policy_apply = |op: &TrackedOp| op.op_type == OperationType::PolicyApply;
    guard.active.get(&workflow_c).is_none_or(policy_apply)
}

fn route_apply_outcome<F: ApplyFamily>(result: &mut F, body: &F::Body) {
    let outcome = F::outcome_view(body);
    let bucket = match F::error(body).map(|error| error.code) {
        None => OutcomeBucket::Success,
        Some(code) if code == F::SKIP => OutcomeBucket::Skipped,
        Some(_) => OutcomeBucket::Failed,
    };
    bump_bucket(result.bucket_mut(body, bucket), outcome);
}

fn record_apply_outcome<F: ApplyFamily>(detail: &mut OperationDetailState, body: &F::Body) -> bool {
    let Some(result) = F::from_detail(detail) else {
        return false;
    };
    if result.already_counted(body) {
        return false;
    }
    route_apply_outcome(result, body);
    true
}

fn apply_apply_outcome<F: ApplyFamily>(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    body: &F::Body,
) {
    let Some(op) = guard.active.get(&workflow_c).cloned() else {
        if !guard.closed.holds(workflow_c) {
            queue_pending_list(F::pending(guard), workflow_c, body.clone(), MAX_PENDING_OUTCOMES, expired_counter(out));
        }
        return;
    };
    promote_running(out, guard, workflow_c, &op);
    let Some(slot) = guard.active.get_mut(&workflow_c) else {
        return;
    };
    if !record_apply_outcome::<F>(&mut slot.detail, body) {
        return;
    }
    let current = slot.clone();
    guard.upsert_http(
        &current.operation_key,
        operation_view_for(&current, current.status, None),
        None,
    );
}

fn flush_pending_apply_outcomes<F: ApplyFamily>(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
) {
    replay_pending(guard, workflow_c, F::pending, |guard, body| {
        apply_apply_outcome::<F>(out, guard, workflow_c, body);
    });
}


fn scene_action_name(action: SceneProgramAction) -> &'static str {
    match action {
        SceneProgramAction::Write => "write",
        SceneProgramAction::Update => "update",
        SceneProgramAction::Clear => "clear",
    }
}

fn handle_event_frame(
    frame: &BusFrame,
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
) {
    let Some(ev) = frame.event_for(out.bus_id) else {
        return;
    };
    let meta = &ev.meta;
    let workflow_c = meta.correlation_id;
    dispatch_tracker_event(&ev.payload, out, state, workflow_c, meta.origin);
}

dali2rust_contracts::dispatch_bus_events! {
    pub const OPERATION_TRACKER_HANDLED_EVENTS;
    fn dispatch_tracker_event(
        payload: &BusEventPayload,
        out: &Emitter<'_>,
        state: &Arc<Mutex<OperationTrackerInner>>,
        workflow_c: u64,
        origin: Origin,
    );
    payload = payload;
    ignored = { out.counters.ignored_events.fetch_add(1, Ordering::Relaxed); };
    DaliGroupMembershipProgrammedEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_apply_outcome::<GroupApplyAccumulator>(
            out, &mut guard, workflow_c, body,
        );
    },
    DaliSceneProgrammedEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_apply_outcome::<SceneApplyAccumulator>(
            out, &mut guard, workflow_c, body,
        );
    },
    DaliAttributesWrittenEvent(body) => {
        let mut guard = lock_tracker(state);
        if awaits_policy_outcomes(&guard, workflow_c) {
            apply_apply_outcome::<PolicyApplyAccumulator>(out, &mut guard, workflow_c, body);
        }
    },
    RoomFadeOutcomeEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_apply_outcome::<RoomFadeAccumulator>(out, &mut guard, workflow_c, body);
    },
    DaliAttributeReadOutcomesEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_attribute_read_outcomes(&mut guard, workflow_c, body, origin, expired_counter(out));
    },
    DaliDeviceIdentifiedEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_identify_outcome(&mut guard, workflow_c, body, expired_counter(out));
    },
    DaliAddressingCompletedEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_address_change_outcome(&mut guard, workflow_c, body, expired_counter(out));
    },
    HomeAssistantDiscoveryPublishedEvent(body) => {
        let mut guard = lock_tracker(state);
        if let Some(op) = guard.active.get_mut(&workflow_c) {
            op.detail = OperationDetailState::HaDiscovery(
                dali2rust_domain::registry::OperationHaDiscoveryResultView {
                    entities_published: body.entities_published,
                    entities_failed: body.entities_failed,
                },
            );
        }
    },
    DaliDeviceReplacedEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_replace_device_outcome(&mut guard, workflow_c, body, expired_counter(out));
    },
    OperationWorkerSignalEvent(sig) => handle_worker_signal(
        out,
        state,
        workflow_c,
        sig,
        origin,
    ),
    ClusterLampsProgressEvent(body) => {
        let mut guard = lock_tracker(state);
        if let Some(op) = guard.active.get_mut(&body.workflow_correlation_id) {
            if let OperationDetailState::ClusterLamps(result) = &mut op.detail {
                result.note(body);
            }
        }
    },
    ClusterRelayOutcomeEvent(body) => {
        let mut guard = lock_tracker(state);
        apply_cluster_relay_outcome(out, &mut guard, body);
    },
}

fn pending_cluster_relay_mut(inner: &mut OperationTrackerInner) -> &mut PendingMap<Vec<ClusterRelayOutcomeEvent>> {
    &mut inner.pending_cluster_relay
}

fn cluster_relay_view(body: &ClusterRelayOutcomeEvent) -> OperationClusterRelayResultView {
    let text = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let refused = body.outcome == ClusterRelayOutcome::Refused;
    let (error, message) = (text(body.error.as_str()), text(body.message.as_str()));
    OperationClusterRelayResultView {
        node: body.node,
        outcome: body.outcome.rest_name().to_owned(),
        status: (body.status != 0).then_some(body.status),
        error: if refused { error.clone() } else { None },
        message: if refused { message } else { None },
        cause: if refused { None } else { error },
    }
}

fn apply_cluster_relay_outcome(out: &Emitter<'_>, guard: &mut OperationTrackerInner, body: &ClusterRelayOutcomeEvent) {
    let workflow_c = body.workflow_correlation_id;
    let Some(op) = guard.active.get_mut(&workflow_c).filter(|op| op.op_type == OperationType::ClusterRelay) else {
        if !guard.closed.holds(workflow_c) && !guard.active.contains_key(&workflow_c) {
            queue_pending_list(pending_cluster_relay_mut(guard), workflow_c, body.clone(), MAX_PENDING_SIGNALS, expired_counter(out));
        }
        return;
    };
    op.detail = OperationDetailState::ClusterRelay(cluster_relay_view(body));
    let op = op.clone();
    match body.outcome {
        ClusterRelayOutcome::Sent | ClusterRelayOutcome::Unknown if op.status == OperationStatus::Accepted => {
            promote_running(out, guard, workflow_c, &op);
        }
        ClusterRelayOutcome::Sent | ClusterRelayOutcome::Unknown => {
            guard.upsert_http(&op.operation_key, operation_view_for(&op, op.status, None), None);
        }
        ClusterRelayOutcome::Applied => apply_terminal(out, guard, workflow_c, &op, OperationStatus::Succeeded, None),
        ended => {
            let error = Some((ErrorCode::OperationFailed, ended.rest_name()));
            apply_terminal(out, guard, workflow_c, &op, OperationStatus::Failed, error);
        }
    }
}

fn handle_worker_signal(
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
    workflow_c: u64,
    sig: &dali2rust_contracts::msg::OperationWorkerSignalEvent,
    origin: Origin,
) {
    let mut guard = lock_tracker(state);
    apply_worker_signal(out, &mut guard, workflow_c, sig, origin);
}

fn pending_worker_signals_mut(
    inner: &mut OperationTrackerInner,
) -> &mut PendingMap<Vec<dali2rust_contracts::msg::OperationWorkerSignalEvent>> {
    &mut inner.pending_worker_signals
}

fn flush_pending_worker_signals(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
) {
    replay_pending(guard, workflow_c, pending_worker_signals_mut, |guard, sig| {
        apply_worker_signal(out, guard, workflow_c, sig, Origin::Internal);
    });
}

fn apply_worker_signal(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    sig: &dali2rust_contracts::msg::OperationWorkerSignalEvent,
    origin: Origin,
) {
    let Some(op) = guard.active.get(&workflow_c).cloned() else {
        if !origin.is_background() && !guard.closed.holds(workflow_c) {
            let signals = pending_worker_signals_mut(guard);
            queue_pending_list(signals, workflow_c, sig.clone(), MAX_PENDING_SIGNALS, expired_counter(out));
        }
        return;
    };
    match sig.signal {
        OperationWorkerSignal::WorkerStarted => {
            promote_running(out, guard, workflow_c, &op);
        }
        OperationWorkerSignal::WorkerSucceeded => {
            apply_terminal(out, guard, workflow_c, &op, OperationStatus::Succeeded, None);
        }
        OperationWorkerSignal::WorkerFailed => {
            apply_worker_failure(out, guard, workflow_c, &op, sig);
        }
        OperationWorkerSignal::WorkerCancelled => {
            apply_terminal(out, guard, workflow_c, &op, OperationStatus::Cancelled, None);
        }
    }
}

fn apply_worker_failure(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    workflow_c: u64,
    op: &TrackedOp,
    sig: &dali2rust_contracts::msg::OperationWorkerSignalEvent,
) {
    let error = sig.error.as_ref();
    let code = error.map_or(ErrorCode::OperationFailed, |e| e.code);
    let msg_owned = error.map(|e| e.message.clone()).unwrap_or_default();
    apply_terminal(
        out,
        guard,
        workflow_c,
        op,
        OperationStatus::Failed,
        Some((code, msg_owned.as_str())),
    );
}

fn due_operation_correlations(guard: &OperationTrackerInner, now: Instant) -> Vec<u64> {
    guard
        .active
        .iter()
        .filter(|(_, o)| now >= o.deadline)
        .filter(|(_, o)| {
            matches!(
                o.status,
                OperationStatus::Accepted | OperationStatus::Running
            )
        })
        .map(|(c, _)| *c)
        .collect()
}

fn drain_rejected_deliveries(
    conf_rx: &BusSubscriberRx,
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
) {
    while let Ok(frame) = conf_rx.try_recv() {
        let BusFrame::Confirmation(conf) = frame else {
            continue;
        };
        if conf.status != dali2rust_contracts::msg::DeliveryStatus::DeliveryRejected {
            continue;
        }
        let correlation = conf.meta.correlation_id;
        let mut guard = lock_tracker(state);
        if guard.active.contains_key(&correlation) {
            fail_undelivered(out, &mut guard, correlation);
        } else if !guard.closed.holds(correlation) {
            guard.rejected.note(correlation);
        }
    }
}

fn fail_on_parked_rejection(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    correlation: u64,
) {
    if guard.rejected.take(correlation) {
        fail_undelivered(out, guard, correlation);
    }
}

fn fail_undelivered(
    out: &Emitter<'_>,
    guard: &mut OperationTrackerInner,
    correlation: u64,
) {
    let Some(op) = guard.active.get(&correlation).cloned() else {
        return;
    };
    emit_terminal_with_retention(
        out,
        guard,
        &op,
        OperationStatus::Failed,
        ErrorCode::CommandsIngressOverload,
    );
    clear_active_entry(guard, correlation, &op);
}

fn evict_expired_pending_outcomes(
    guard: &mut OperationTrackerInner,
    counters: &OperationTrackerCounters,
    now: Instant,
) {
    let mut expired = 0u32;
    guard.for_each_pending_buffer(|buf| {
        expired = expired.saturating_add(buf.evict_expired(now));
    });
    if expired > 0 {
        counters
            .pending_outcomes_expired
            .fetch_add(expired, Ordering::Relaxed);
    }
}

fn tick_deadlines(
    out: &Emitter<'_>,
    state: &Arc<Mutex<OperationTrackerInner>>,
) {
    let now = Instant::now();
    let mut guard = lock_tracker(state);
    guard.remove_http_if_expired(now);
    evict_expired_pending_outcomes(&mut guard, out.counters, now);
    let due = due_operation_correlations(&guard, now);
    for c in due {
        let Some(op) = guard.active.get(&c).cloned() else {
            continue;
        };
        emit_terminal_with_retention(
            out,
            &mut guard,
            &op,
            OperationStatus::TimedOut,
            ErrorCode::ConfirmationTimeout,
        );
        clear_active_entry(&mut guard, c, &op);
    }
}

pub struct OperationTrackerHttpRead(pub Arc<Mutex<OperationTrackerInner>>);

impl OperationReadPort for OperationTrackerHttpRead {
    fn operation_status(&self, id: &str) -> Option<Cow<'static, str>> {
        self.0
            .lock()
            .ok()?
            .http_by_key
            .get(id)
            .map(|row| row.view.status.clone())
    }

    fn operation_view(&self, id: &str) -> Option<OperationView> {
        self.0
            .lock()
            .ok()?
            .http_by_key
            .get(id)
            .map(|row| row.view.clone())
    }

    fn list_operation_keys(&self) -> Vec<String> {
        self.0
            .lock()
            .ok()
            .map(|g| g.http_by_key.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn has_active_operation(&self, operation_type: OperationType, adapter_id: u8) -> bool {
        let Ok(guard) = self.0.lock() else {
            return false;
        };
        let families = adapter_scoped_key_families(operation_type);
        guard.active.values().any(|op| {
            op.op_type == operation_type
                && matches!(op.status, OperationStatus::Accepted | OperationStatus::Running)
                && match families {
                    Some(families) => key_on_adapter(&op.operation_key, families, adapter_id),
                    None => op.adapter_id == u32::from(adapter_id),
                }
        })
    }
}

const fn adapter_scoped_key_families(
    operation_type: OperationType,
) -> Option<&'static [&'static str]> {
    match operation_type {
        OperationType::Discovery => Some(&["pd-disc", "inp-scan"]),
        OperationType::GroupApply => Some(&["grp-apply"]),
        OperationType::ClusterLamps => Some(&["cl-lamps"]),
        OperationType::SceneApply => Some(&["scn-apply"]),
        OperationType::PolicyApply => Some(&["policy-apply"]),
        OperationType::RoomFade => Some(&["room-fade"]),
        OperationType::ButtonFirmwareUpdate => Some(&["btn-fw"]),
        OperationType::CommissioningIdentify => Some(&["comm-ident", "inp-id"]),
        OperationType::CommissioningAddressChange => Some(&["comm-addr", "inp-comm"]),
        OperationType::CommissioningReplaceDevice => Some(&["comm-repl"]),
        _ => None,
    }
}

fn key_on_adapter(key: &str, families: &[&str], adapter_id: u8) -> bool {
    families.iter().any(|family| {
        key.strip_prefix(family)
            .and_then(|rest| rest.strip_prefix('-'))
            .and_then(|rest| rest.split_once('-'))
            .is_some_and(|(adapter, _)| adapter.parse::<u8>() == Ok(adapter_id))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_fail_cause_adds_to_its_own_part_and_the_parts_sum_to_failed() {
        for (cause, expected) in [(FailCause::Undelivered, (1, 0)), (FailCause::Reported, (0, 1))] {
            let counters = OperationTrackerCounters::default();
            counters.note_failed(cause);
            let parts = (counters.failed_undelivered.load(Ordering::Acquire), counters.failed_reported.load(Ordering::Acquire));
            assert_eq!(parts, expected, "{cause:?}");
            assert_eq!(counters.failed.load(Ordering::Acquire), parts.0 + parts.1, "{cause:?}");
        }
    }

    #[test]
    fn lock_tracker_recovers_and_heals_http_reader() {
        let state = Arc::new(Mutex::new(OperationTrackerInner::new()));

        let poisoner = Arc::clone(&state);
        let handle = std::thread::spawn(move || {
            let _g = poisoner.lock().expect("operation tracker state");
            panic!("poison the tracker state");
        });
        assert!(handle.join().is_err(), "holder thread must panic");
        assert!(state.lock().is_err(), "mutex must be poisoned");

        {
            let mut g = lock_tracker(&state);
            g.http_by_key.insert(
                "op-1".to_string(),
                HttpOpRow {
                    view: OperationView {
                        operation_id: "op-1".to_string(),
                        operation_type: "discovery".into(),
                        status: "running".into(),
                        error: None,
                        result: None,
                        attribute_read_outcomes: None,
                    },
                    expires_after: None,
                },
            );
        }

        let reader = OperationTrackerHttpRead(Arc::clone(&state));
        assert_eq!(reader.operation_status("op-1").as_deref(), Some("running"));
    }

    const GROUP: u8 = 3;

    fn added(virtual_lamp_id: u8, membership: Option<u16>) -> DaliGroupMembershipProgrammedEvent {
        DaliGroupMembershipProgrammedEvent {
            registry_adapter_id: 0,
            target: dali2rust_contracts::msg::DaliProgramTarget::VirtualLamp { virtual_lamp_id },
            group_id: GROUP,
            action: dali2rust_contracts::msg::GroupMembershipAction::Add,
            physical_short_address: Some(virtual_lamp_id),
            membership,
            error: None,
        }
    }

    fn lamps(detail: &OperationDetailState) -> (Vec<u8>, Vec<u8>) {
        let OperationDetailState::ClusterLamps(result) = detail else { panic!("a lamps operation") };
        let view = result.result_view();
        let ids = |rows: &[OperationGroupApplyOutcomeView]| rows.iter().map(|row| row.virtual_lamp_id).collect();
        (ids(&view.cells.programmed), ids(&view.waiting))
    }

    #[test]
    fn a_lamp_whose_readback_does_not_hold_the_bit_is_waiting_never_programmed() {
        let mut detail = OperationDetailState::from_begin(OperationType::ClusterLamps);
        for body in [added(1, Some(1 << GROUP)), added(2, None), added(3, Some(0))] {
            assert!(record_apply_outcome::<GroupApplyAccumulator>(&mut detail, &body));
        }
        assert_eq!(lamps(&detail), (vec![1], vec![2, 3]));
    }

    #[test]
    fn a_full_pending_map_lets_the_oldest_entry_go_for_the_newest() {
        let evicted = AtomicU32::new(0);
        let mut map: PendingMap<u8> = HashMap::new();
        let cap = u64::try_from(MAX_PENDING_CORRELATIONS).expect("a correlation count");
        for corr in 0..cap {
            insert_pending_single(&mut map, corr, 0, &evicted);
            if let Some(entry) = map.get_mut(&corr) {
                entry.expires_at -= Duration::from_millis(cap - corr);
            }
        }
        insert_pending_single(&mut map, cap, 1, &evicted);
        assert_eq!(map.len(), MAX_PENDING_CORRELATIONS);
        assert!(map.contains_key(&cap) && !map.contains_key(&0), "the newest stays, the oldest goes");
        assert_eq!(evicted.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_group_apply_keeps_counting_a_driven_pair_as_programmed() {
        let mut detail = OperationDetailState::from_begin(OperationType::GroupApply);
        assert!(record_apply_outcome::<GroupApplyAccumulator>(&mut detail, &added(2, None)));
        let OperationDetailState::GroupApply(result) = &detail else { panic!("a group apply") };
        assert_eq!(result.result_view().programmed_total, 1);
    }
}
