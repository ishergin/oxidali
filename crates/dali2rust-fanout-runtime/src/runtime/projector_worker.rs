use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::{esp_thread, std_thread_stack};
use dali2rust_bus::{
    wait_then_drain, BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx,
    RequiredPublishOutcome,
};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusEventPayload, ColorFamily, ColorMode, DaliAttributeReadChunk,
    DaliAttributeReadOutcomesEvent, DaliLevelTransitionAppliedEvent, DaliObservedFrameEvent,
    DaliSceneRecalledEvent, DaliSceneTargetState, DaliTargetScope, DaliTargetStateAppliedEvent,
    LastDapcSource, LevelTransition, LightSetpoint, ObservedKind, Origin, PowerState,
    RegistryLevelTransitionCommand, RegistryRuntimeUpdateCommand,
    RuntimeObservation, RuntimeRegistryUpdateEntry, RuntimeSource,
};
use dali2rust_contracts::{rule_command_depth, rules_echo_correlation, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::{ProjectorReadPort, VirtualLampCapabilityView};

#[derive(Debug, Default)]
pub struct ProjectorCounters {
    pub runtime_updates_published: AtomicU32,
    pub runtime_updates_retried: AtomicU32,
    pub group_expansions: AtomicU32,
    pub scene_expansions: AtomicU32,
    pub broadcast_expansions: AtomicU32,
    pub coalesced_observed: AtomicU32,
    pub skipped_unknown_observed: AtomicU32,
    pub skipped_unbound: AtomicU32,
    pub transitions_expanded: AtomicU32,
    pub publish_failed: AtomicU32,
    pub ignored_events: AtomicU32,
    pub ignored_nothing_to_project: AtomicU32,
    pub ignored_unresolved: AtomicU32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IgnoredCause {
    NothingToProject,
    Unresolved,
}

impl ProjectorCounters {
    pub fn note_ignored(&self, cause: IgnoredCause) {
        let part = match cause {
            IgnoredCause::NothingToProject => &self.ignored_nothing_to_project,
            IgnoredCause::Unresolved => &self.ignored_unresolved,
        };
        part.fetch_add(1, Ordering::Relaxed);
        self.ignored_events.fetch_add(1, Ordering::Relaxed);
    }
}

const PENDING_OBSERVED_FACTS: usize = 4;

struct ObservedCoalescer {
    pending: Vec<DaliObservedFrameEvent>,
}

impl Default for ObservedCoalescer {
    fn default() -> Self {
        Self {
            pending: Vec::with_capacity(PENDING_OBSERVED_FACTS),
        }
    }
}

impl ObservedCoalescer {
    fn coalesce_key(body: &DaliObservedFrameEvent) -> (u8, DaliTargetScope, u8) {
        let id = body
            .short_address
            .or(body.group_id)
            .unwrap_or(u8::MAX);
        (body.registry_adapter_id, body.scope, id)
    }

    fn holds_another_target(&self, body: &DaliObservedFrameEvent) -> bool {
        self.pending
            .first()
            .is_some_and(|held| Self::coalesce_key(held) != Self::coalesce_key(body))
    }

    fn fold(&mut self, body: &DaliObservedFrameEvent) -> u32 {
        let held = self.pending.len();
        if self.pending.last().is_some_and(|earlier| repeats_a_dim(body, earlier)) {
            self.pending.pop();
        }
        self.pending.retain(|earlier| !restates(body, earlier));
        u32::try_from(held - self.pending.len()).unwrap_or(u32::MAX)
    }

    fn oldest_if_full(&mut self) -> Option<DaliObservedFrameEvent> {
        (self.pending.len() >= PENDING_OBSERVED_FACTS).then(|| self.pending.remove(0))
    }

    fn push(&mut self, body: &DaliObservedFrameEvent) {
        self.pending.push(body.clone());
    }
}

// IEC 62386-102 §9.8.2
fn repeats_a_dim(later: &DaliObservedFrameEvent, earlier: &DaliObservedFrameEvent) -> bool {
    let dims = |body: &DaliObservedFrameEvent| body.observed_kind == ObservedKind::DimmingObserved;
    dims(later) && dims(earlier) && later.level_transition == earlier.level_transition
}

fn restates(later: &DaliObservedFrameEvent, earlier: &DaliObservedFrameEvent) -> bool {
    let (Some(now), Some(then)) = (&later.setpoint, &earlier.setpoint) else {
        return false;
    };
    (now.states_level() || !then.states_level())
        && restates_colour(later, earlier)
        && (later.dapc_observed || !earlier.dapc_observed)
        && (sets_last_active_level(now) || !sets_last_active_level(then))
}

fn restates_colour(later: &DaliObservedFrameEvent, earlier: &DaliObservedFrameEvent) -> bool {
    let colour = |body: &DaliObservedFrameEvent| {
        let mode = body.setpoint.as_ref()?.color.as_ref()?.mode;
        mode.speaks_of_a_colour().then_some((mode, body.unknown_color_family))
    };
    colour(earlier).is_none() || colour(later) == colour(earlier)
}

// IEC 62386-102 §9.4
fn sets_last_active_level(setpoint: &LightSetpoint) -> bool {
    setpoint.dapc_level().is_some_and(|level| level > 0)
}

pub fn spawn_projector_worker(
    ev_rx: BusSubscriberRx,
    publisher: BusPublisher,
    bus_id: BusId,
    read_port: Arc<dyn ProjectorReadPort>,
    counters: Arc<ProjectorCounters>,
) -> std::thread::JoinHandle<()> {
    esp_thread::spawn_named_stack_in(
        c"fanout_projector_worker",
        std_thread_stack::EVENT_WORKER_STACK,
        esp_thread::StackHome::ExternalOnXip,
        move || {
            let ctx = Ctx {
                publisher: &publisher,
                bus_id,
                read_port: read_port.as_ref(),
                counters: &counters,
            };
            let mut coalescer = ObservedCoalescer::default();
            loop {
                let turn = wait_then_drain(&ev_rx, |frame| {
                    handle_event_frame(&frame, &ctx, &mut coalescer);
                });
                if turn.is_err() {
                    break;
                }
                flush_coalesced(&ctx, &mut coalescer);
            }
        },
    )
}

struct Ctx<'a> {
    publisher: &'a BusPublisher,
    bus_id: BusId,
    read_port: &'a dyn ProjectorReadPort,
    counters: &'a Arc<ProjectorCounters>,
}

#[inline(never)]
fn flush_coalesced(ctx: &Ctx<'_>, coalescer: &mut ObservedCoalescer) {
    for body in coalescer.pending.drain(..) {
        handle_observed_frame(ctx.publisher, ctx.bus_id, ctx.read_port, ctx.counters, &body);
    }
}

#[inline(never)]
fn hold_observed(ctx: &Ctx<'_>, coalescer: &mut ObservedCoalescer, body: &DaliObservedFrameEvent) {
    if coalescer.holds_another_target(body) {
        flush_coalesced(ctx, coalescer);
    }
    let folded = coalescer.fold(body);
    ctx.counters
        .coalesced_observed
        .fetch_add(folded, Ordering::Relaxed);
    if let Some(oldest) = coalescer.oldest_if_full() {
        handle_observed_frame(ctx.publisher, ctx.bus_id, ctx.read_port, ctx.counters, &oldest);
    }
    coalescer.push(body);
}

fn handle_event_frame(frame: &BusFrame, ctx: &Ctx<'_>, coalescer: &mut ObservedCoalescer) {
    let Some(ev) = frame.event_for(ctx.bus_id) else {
        return;
    };
    let meta = &ev.meta;
    if let BusEventPayload::DaliObservedFrameEvent(body) = &ev.payload {
        if matches!(body.observed_kind, ObservedKind::TargetStateObserved | ObservedKind::DimmingObserved) {
            hold_observed(ctx, coalescer, body);
            return;
        }
    }
    flush_coalesced(ctx, coalescer);
    dispatch_projector_event(
        &ev.payload,
        ctx.publisher,
        ctx.bus_id,
        ctx.read_port,
        ctx.counters,
        meta.correlation_id,
    );
}

dali2rust_contracts::dispatch_bus_events! {
    pub const PROJECTOR_HANDLED_EVENTS;
    fn dispatch_projector_event(
        payload: &BusEventPayload,
        publisher: &BusPublisher,
        bus_id: BusId,
        read_port: &dyn ProjectorReadPort,
        counters: &Arc<ProjectorCounters>,
        corr: u64,
    );
    payload = payload;
    ignored = { counters.note_ignored(IgnoredCause::NothingToProject); };
    DaliTargetStateAppliedEvent(body) =>
        handle_target_state_applied(publisher, bus_id, read_port, counters, corr, body),
    DaliSceneRecalledEvent(body) =>
        handle_scene_recalled(publisher, bus_id, read_port, counters, corr, body),
    DaliLevelTransitionAppliedEvent(body) =>
        handle_level_transition_applied(publisher, bus_id, read_port, counters, corr, body),
    DaliObservedFrameEvent(body) =>
        handle_observed_frame(publisher, bus_id, read_port, counters, body),
    DaliAttributeReadOutcomesEvent(body) =>
        handle_read_outcomes(publisher, bus_id, counters, body),
    DaliAttributesReadEvent(body) => {
        if let DaliAttributeReadChunk::RuntimeStatus {
            setpoint,
            observation,
            read_started_mono_ms,
        } = &body.chunk
        {
            handle_runtime_status_chunk(
                publisher,
                bus_id,
                counters,
                body.registry_adapter_id,
                body.short_address,
                setpoint.as_ref(),
                observation,
                *read_started_mono_ms,
            );
        }
    },
}

struct RuntimeFact {
    registry_adapter_id: u8,
    virtual_lamp_id: Option<u8>,
    short_address: Option<u8>,
    setpoint: LightSetpoint,
    observation: RuntimeObservation,
    last_dapc_source: Option<LastDapcSource>,
    source: RuntimeSource,
    hold_hcl: bool,
    correlation_id: u64,
    observed_at_mono_ms: Option<u32>,
}

const EXPANSION_BATCH: usize = 8;

const EXPANSION_PAUSE: Duration = Duration::from_millis(15);

const EXPANSION_BUDGET_MS: u32 = 1_525;

struct ExpansionPace {
    remaining_ms: u32,
    since_pause: usize,
}

impl ExpansionPace {
    fn new() -> Self {
        Self {
            remaining_ms: EXPANSION_BUDGET_MS,
            since_pause: 0,
        }
    }

    fn publish(
        &mut self,
        publisher: &BusPublisher,
        bus_id: BusId,
        counters: &Arc<ProjectorCounters>,
        fact: RuntimeFact,
    ) {
        self.pause_between_batches();
        let outcome = publish_required_fact(publisher, bus_id, counters, fact, self.remaining_ms);
        self.remaining_ms = self.remaining_ms.saturating_sub(outcome);
    }

    fn pause_between_batches(&mut self) {
        if self.since_pause >= EXPANSION_BATCH {
            self.since_pause = 0;
            // sleep-ok: bounded inter-batch pacing, ADR-007 mass-command policy
            std::thread::sleep(EXPANSION_PAUSE);
        }
        self.since_pause += 1;
    }

    fn publish_transition(
        &mut self,
        publisher: &BusPublisher,
        bus_id: BusId,
        counters: &Arc<ProjectorCounters>,
        correlation_id: u64,
        command: RegistryLevelTransitionCommand,
    ) {
        self.pause_between_batches();
        let outcome = dali2rust_bus::publish_required(
            publisher,
            BusChannel::Commands,
            BusFrame::command(command_envelope(
                SOURCE_ID_UNSPECIFIED,
                correlation_id,
                bus_id.0,
                Some(Origin::Internal),
                command,
            )),
            &dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS,
            self.remaining_ms,
            "projector-level-transition",
        );
        self.remaining_ms = self.remaining_ms.saturating_sub(count_required_outcome(counters, &outcome));
    }
}

fn publish_fact(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<ProjectorCounters>,
    fact: RuntimeFact,
) {
    publish_required_fact(publisher, bus_id, counters, fact, EXPANSION_BUDGET_MS);
}

#[inline(never)]
fn publish_required_fact(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<ProjectorCounters>,
    fact: RuntimeFact,
    budget_ms: u32,
) -> u32 {
    let outcome = dali2rust_bus::publish_required(
        publisher,
        BusChannel::Commands,
        BusFrame::command(command_envelope(
            SOURCE_ID_UNSPECIFIED,
            fact.correlation_id,
            bus_id.0,
            Some(Origin::Internal),
            RegistryRuntimeUpdateCommand::internal(
                fact.registry_adapter_id,
                RuntimeRegistryUpdateEntry {
                    virtual_lamp_id: fact.virtual_lamp_id,
                    short_address: fact.short_address,
                    setpoint: Some(fact.setpoint),
                    observation: Some(fact.observation),
                    last_dapc_source: fact.last_dapc_source,
                    source: fact.source,
                    observed_at_mono_ms: fact.observed_at_mono_ms,
                    hold_hcl: fact.hold_hcl,
                },
            ),
        )),
        &dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS,
        budget_ms,
        "state-fanout",
    );
    count_required_outcome(counters, &outcome)
}

fn count_required_outcome(counters: &ProjectorCounters, outcome: &RequiredPublishOutcome) -> u32 {
    if outcome.retries > 0 {
        counters
            .runtime_updates_retried
            .fetch_add(outcome.retries, Ordering::Relaxed);
    }
    if outcome.queued {
        counters
            .runtime_updates_published
            .fetch_add(1, Ordering::Relaxed);
    } else {
        counters.publish_failed.fetch_add(1, Ordering::Relaxed);
    }
    outcome.slept_ms
}

fn filter_setpoint_for_capabilities(
    setpoint: &LightSetpoint,
    lamp: &VirtualLampCapabilityView,
    unknown_color_family: ColorFamily,
) -> LightSetpoint {
    let color = setpoint
        .color
        .as_ref()
        .filter(|c| colour_reaches(c.mode, unknown_color_family, lamp))
        .cloned();
    LightSetpoint {
        color,
        ..setpoint.clone()
    }
}

fn colour_reaches(mode: ColorMode, unknown_color_family: ColorFamily, lamp: &VirtualLampCapabilityView) -> bool {
    if mode != ColorMode::Unknown {
        return lamp.takes_color_mode(mode);
    }
    let takes = |mode| lamp.takes_color_mode(mode);
    match unknown_color_family {
        ColorFamily::None => false,
        ColorFamily::Xy => takes(ColorMode::Xy),
        ColorFamily::Channels => takes(ColorMode::Rgb) || takes(ColorMode::Rgbwaf),
        ColorFamily::XyAndChannels => takes(ColorMode::Xy) || takes(ColorMode::Rgb) || takes(ColorMode::Rgbwaf),
        ColorFamily::Tc => takes(ColorMode::Cct),
    }
}

fn unknown_colour_within(
    setpoint: &LightSetpoint,
    lamp: &VirtualLampCapabilityView,
    unknown_color_family: ColorFamily,
) -> LightSetpoint {
    match &setpoint.color {
        Some(color) if color.mode == ColorMode::Unknown => {
            filter_setpoint_for_capabilities(setpoint, lamp, unknown_color_family)
        }
        _ => setpoint.clone(),
    }
}

fn product_last_dapc(dapc: bool, mass: bool) -> Option<LastDapcSource> {
    match (dapc, mass) {
        (false, _) => None,
        (true, false) => Some(LastDapcSource::Unknown),
        (true, true) => Some(LastDapcSource::Group),
    }
}

fn mass_correlation(source: RuntimeSource, command: u64) -> u64 {
    let of_a_rule = (source == RuntimeSource::Rules).then(|| rule_command_depth(command)).flatten();
    of_a_rule.map_or(CORRELATION_NONE, rules_echo_correlation)
}

fn handle_target_state_applied(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    corr: u64,
    body: &DaliTargetStateAppliedEvent,
) {
    let now = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
    match body.scope {
        DaliTargetScope::Short | DaliTargetScope::VirtualLamp => {
            publish_applied_direct(publisher, bus_id, counters, corr, body, now);
        }
        DaliTargetScope::Group => match body.group_id {
            Some(group_id) => expand_group(publisher, bus_id, read_port, counters, GroupExpansion {
                registry_adapter_id: body.registry_adapter_id,
                group_id,
                setpoint: &body.setpoint,
                unknown_color_family: ColorFamily::None,
                source: body.source,
                hold_hcl: body.hold_hcl,
                correlation_id: mass_correlation(body.source, corr),
                last_dapc_source: product_last_dapc(body.dapc_applied, true),
                last_seen_ms: now,
                observed_at_mono_ms: Some(body.applied_at_mono_ms),
            }),
            None => {
                counters.note_ignored(IgnoredCause::Unresolved);
            }
        },
        DaliTargetScope::Broadcast => {
            expand_broadcast(publisher, bus_id, read_port, counters, BroadcastExpansion {
                registry_adapter_id: body.registry_adapter_id,
                setpoint: &body.setpoint,
                unknown_color_family: ColorFamily::None,
                source: body.source,
                hold_hcl: body.hold_hcl,
                correlation_id: mass_correlation(body.source, corr),
                last_dapc_source: product_last_dapc(body.dapc_applied, true),
                last_seen_ms: now,
                observed_at_mono_ms: Some(body.applied_at_mono_ms),
            });
        }
        DaliTargetScope::AddressRange => {
            counters.note_ignored(IgnoredCause::Unresolved);
        }
    }
}

fn publish_applied_direct(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<ProjectorCounters>,
    corr: u64,
    body: &DaliTargetStateAppliedEvent,
    now: u64,
) {
    publish_fact(
        publisher,
        bus_id,
        counters,
        RuntimeFact {
            registry_adapter_id: body.registry_adapter_id,
            virtual_lamp_id: body.virtual_lamp_id,
            short_address: body.short_address,
            setpoint: body.setpoint.clone(),
            observation: RuntimeObservation::timestamped(body.source, now),
            last_dapc_source: product_last_dapc(body.dapc_applied, false),
            source: body.source,
            hold_hcl: body.hold_hcl,
            correlation_id: corr,
            observed_at_mono_ms: Some(body.applied_at_mono_ms),
        },
    );
}

struct GroupExpansion<'a> {
    registry_adapter_id: u8,
    group_id: u8,
    setpoint: &'a LightSetpoint,
    unknown_color_family: ColorFamily,
    source: RuntimeSource,
    hold_hcl: bool,
    correlation_id: u64,
    last_dapc_source: Option<LastDapcSource>,
    last_seen_ms: u64,
    observed_at_mono_ms: Option<u32>,
}

#[inline(never)]
fn expand_group(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    exp: GroupExpansion<'_>,
) {
    let Some(snapshot) = read_port.group_apply_snapshot(exp.registry_adapter_id) else {
        counters.note_ignored(IgnoredCause::Unresolved);
        return;
    };
    let Some(bit) = group_mask_bit(exp.group_id) else {
        counters.note_ignored(IgnoredCause::Unresolved);
        return;
    };
    let mut pace = ExpansionPace::new();
    for row in snapshot
        .rows
        .iter()
        .filter(|row| row.applied_groups_mask & bit != 0)
    {
        let lamp = read_port.virtual_lamp_capability_view(exp.registry_adapter_id, row.virtual_lamp_id);
        pace.publish(
            publisher,
            bus_id,
            counters,
            RuntimeFact {
                registry_adapter_id: exp.registry_adapter_id,
                virtual_lamp_id: Some(row.virtual_lamp_id),
                short_address: None,
                setpoint: filter_setpoint_for_capabilities(exp.setpoint, &lamp, exp.unknown_color_family),
                observation: RuntimeObservation::timestamped(exp.source, exp.last_seen_ms),
                last_dapc_source: exp.last_dapc_source,
                source: exp.source,
                hold_hcl: exp.hold_hcl,
                correlation_id: exp.correlation_id,
                observed_at_mono_ms: exp.observed_at_mono_ms,
            },
        );
    }
    counters.group_expansions.fetch_add(1, Ordering::Relaxed);
}

struct BroadcastExpansion<'a> {
    registry_adapter_id: u8,
    setpoint: &'a LightSetpoint,
    unknown_color_family: ColorFamily,
    source: RuntimeSource,
    hold_hcl: bool,
    correlation_id: u64,
    last_dapc_source: Option<LastDapcSource>,
    last_seen_ms: u64,
    observed_at_mono_ms: Option<u32>,
}

#[inline(never)]
fn expand_broadcast(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    exp: BroadcastExpansion<'_>,
) {
    let mut pace = ExpansionPace::new();
    for view in read_port.list_virtual_lamp_capability_views(exp.registry_adapter_id) {
        if view.binding_short.is_none() {
            counters.skipped_unbound.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        pace.publish(
            publisher,
            bus_id,
            counters,
            RuntimeFact {
                registry_adapter_id: exp.registry_adapter_id,
                virtual_lamp_id: Some(view.virtual_lamp_id),
                short_address: None,
                setpoint: filter_setpoint_for_capabilities(
                    exp.setpoint,
                    &view,
                    exp.unknown_color_family,
                ),
                observation: RuntimeObservation::timestamped(exp.source, exp.last_seen_ms),
                last_dapc_source: exp.last_dapc_source,
                source: exp.source,
                hold_hcl: exp.hold_hcl,
                correlation_id: exp.correlation_id,
                observed_at_mono_ms: exp.observed_at_mono_ms,
            },
        );
    }
    counters.broadcast_expansions.fetch_add(1, Ordering::Relaxed);
}

struct SceneRecallExpansion {
    registry_adapter_id: u8,
    scene_id: u8,
    group_id: Option<u8>,
    short_address: Option<u8>,
    source: RuntimeSource,
    hold_hcl: bool,
    correlation_id: u64,
    last_seen_ms: u64,
    observed_at_mono_ms: Option<u32>,
}

#[inline(never)]
fn expand_scene_recall(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    exp: SceneRecallExpansion,
) {
    let Some(snapshot) = read_port.scene_apply_snapshot(exp.registry_adapter_id, exp.scene_id)
    else {
        counters.note_ignored(IgnoredCause::Unresolved);
        return;
    };
    let Ok(member_mask) =
        resolve_member_mask(read_port, counters, exp.registry_adapter_id, exp.group_id)
    else {
        return;
    };
    let mut pace = ExpansionPace::new();
    for row in snapshot.rows.iter().filter(|row| row.applied_included) {
        if !recall_reaches_row(member_mask, exp.short_address, row) {
            continue;
        }
        publish_scene_row(publisher, bus_id, read_port, counters, &exp, row, &mut pace);
    }
    counters.scene_expansions.fetch_add(1, Ordering::Relaxed);
}

#[allow(clippy::too_many_arguments, reason = "the expansion's context, threaded whole")]
fn publish_scene_row(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    exp: &SceneRecallExpansion,
    row: &dali2rust_domain::registry::SceneApplyRowView,
    pace: &mut ExpansionPace,
) {
    let Some(target) = row.applied_target.as_ref() else {
        return;
    };
    let lamp = read_port.virtual_lamp_capability_view(exp.registry_adapter_id, row.virtual_lamp_id);
    let setpoint =
        filter_setpoint_for_capabilities(&scene_target_to_setpoint(target), &lamp, ColorFamily::None);
    pace.publish(
        publisher,
        bus_id,
        counters,
        RuntimeFact {
            registry_adapter_id: exp.registry_adapter_id,
            virtual_lamp_id: Some(row.virtual_lamp_id),
            short_address: None,
            setpoint,
            observation: RuntimeObservation::timestamped(exp.source, exp.last_seen_ms),
            last_dapc_source: Some(LastDapcSource::Scene),
            source: exp.source,
            hold_hcl: exp.hold_hcl,
            correlation_id: exp.correlation_id,
            observed_at_mono_ms: exp.observed_at_mono_ms,
        },
    );
}

fn resolve_member_mask(
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    registry_adapter_id: u8,
    group_id: Option<u8>,
) -> Result<Option<u64>, ()> {
    match group_id {
        None => Ok(None),
        Some(group_id) => {
            match applied_group_members(read_port, registry_adapter_id, group_id) {
                Some(members) => Ok(Some(members)),
                None => {
                    counters.note_ignored(IgnoredCause::Unresolved);
                    Err(())
                }
            }
        }
    }
}

fn recall_reaches_row(
    member_mask: Option<u64>,
    short_address: Option<u8>,
    row: &dali2rust_domain::registry::SceneApplyRowView,
) -> bool {
    if let Some(members) = member_mask {
        if members & (1u64 << row.virtual_lamp_id) == 0 {
            return false;
        }
    }
    match short_address {
        Some(short) => row.binding_short == Some(short),
        None => true,
    }
}

fn applied_group_members(
    read_port: &dyn ProjectorReadPort,
    registry_adapter_id: u8,
    group_id: u8,
) -> Option<u64> {
    read_port.applied_group_member_mask(registry_adapter_id, group_id)
}

fn group_mask_bit(group_id: u8) -> Option<u16> {
    (group_id <= 15).then(|| 1u16 << group_id)
}

fn handle_scene_recalled(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    corr: u64,
    body: &DaliSceneRecalledEvent,
) {
    if body.error.is_some() {
        return;
    }
    let Some((group_id, short_address)) = recalled_reach(body) else {
        counters.note_ignored(IgnoredCause::Unresolved);
        return;
    };
    expand_scene_recall(
        publisher,
        bus_id,
        read_port,
        counters,
        SceneRecallExpansion {
            registry_adapter_id: body.registry_adapter_id,
            scene_id: body.scene_id,
            group_id,
            short_address,
            source: body.source,
            hold_hcl: body.hold_hcl,
            correlation_id: mass_correlation(body.source, corr),
            last_seen_ms: dali2rust_bsp::unix_clock::unix_wall_clock_millis(),
            observed_at_mono_ms: Some(body.recalled_at_mono_ms),
        },
    );
}

fn recalled_reach(body: &DaliSceneRecalledEvent) -> Option<(Option<u8>, Option<u8>)> {
    match body.scope {
        DaliTargetScope::Broadcast => Some((None, None)),
        DaliTargetScope::Group => Some((Some(body.group_id), None)),
        DaliTargetScope::Short => Some((None, Some(body.short_address))),
        DaliTargetScope::VirtualLamp | DaliTargetScope::AddressRange => None,
    }
}

fn scene_target_to_setpoint(target: &DaliSceneTargetState) -> LightSetpoint {
    LightSetpoint {
        power: target
            .power
            .unwrap_or_else(|| target.level.map_or(PowerState::Unknown, PowerState::for_level)),
        level: target.level,
        color: target.color,
    }
}

#[inline(never)]
fn handle_observed_frame(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    body: &DaliObservedFrameEvent,
) {
    match body.observed_kind {
        ObservedKind::UnknownObserved => {
            counters
                .skipped_unknown_observed
                .fetch_add(1, Ordering::Relaxed);
        }
        ObservedKind::TargetStateObserved => handle_observed_target_state(
            publisher, bus_id, read_port, counters, body,
        ),
        ObservedKind::LevelTransitionObserved | ObservedKind::DimmingObserved => {
            handle_observed_level_transition(publisher, bus_id, read_port, counters, body)
        }
        ObservedKind::SceneRecallObserved
        | ObservedKind::SceneWriteObserved
        | ObservedKind::SceneRemovalObserved
        | ObservedKind::GroupAddObserved
        | ObservedKind::GroupRemovalObserved
        | ObservedKind::FadeStopObserved => {}
    }
}

struct TransitionTarget {
    registry_adapter_id: u8,
    scope: DaliTargetScope,
    virtual_lamp_id: Option<u8>,
    short_address: Option<u8>,
    group_id: Option<u8>,
}

struct TransitionFact {
    target: TransitionTarget,
    transition: LevelTransition,
    observation: RuntimeObservation,
    source: RuntimeSource,
    observed_at_mono_ms: u32,
    hold_hcl: bool,
    correlation_id: u64,
}

fn transition_members(
    read_port: &dyn ProjectorReadPort,
    body: &TransitionTarget,
) -> Option<Vec<(Option<u8>, Option<u8>)>> {
    let aid = body.registry_adapter_id;
    match body.scope {
        DaliTargetScope::Short => body.short_address.map(|short| vec![(None, Some(short))]),
        DaliTargetScope::Group => {
            let bit = body.group_id.and_then(group_mask_bit)?;
            read_port.group_apply_snapshot(aid).map(|snapshot| {
                snapshot
                    .rows
                    .iter()
                    .filter(|row| row.applied_groups_mask & bit != 0)
                    .map(|row| (Some(row.virtual_lamp_id), None))
                    .collect()
            })
        }
        DaliTargetScope::Broadcast => Some(
            read_port
                .list_virtual_lamp_capability_views(aid)
                .into_iter()
                .filter(|view| view.binding_short.is_some())
                .map(|view| (Some(view.virtual_lamp_id), None))
                .collect(),
        ),
        DaliTargetScope::VirtualLamp => body.virtual_lamp_id.map(|vl| vec![(Some(vl), body.short_address)]),
        DaliTargetScope::AddressRange => None,
    }
}

#[inline(never)]
fn handle_observed_level_transition(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    body: &DaliObservedFrameEvent,
) {
    let Some(transition) = body.level_transition else {
        counters.note_ignored(IgnoredCause::NothingToProject);
        return;
    };
    expand_transition(publisher, bus_id, read_port, counters, TransitionFact {
        target: TransitionTarget {
            registry_adapter_id: body.registry_adapter_id,
            scope: body.scope,
            virtual_lamp_id: None,
            short_address: body.short_address,
            group_id: body.group_id,
        },
        transition,
        observation: RuntimeObservation::sniffer_timestamped(body.observed_at_ms),
        source: RuntimeSource::Sniffer,
        observed_at_mono_ms: body.observed_at_mono_ms,
        hold_hcl: true,
        correlation_id: CORRELATION_NONE,
    });
}

fn handle_level_transition_applied(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    corr: u64,
    body: &DaliLevelTransitionAppliedEvent,
) {
    let now = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
    expand_transition(publisher, bus_id, read_port, counters, TransitionFact {
        target: TransitionTarget {
            registry_adapter_id: body.registry_adapter_id,
            scope: body.scope,
            virtual_lamp_id: body.virtual_lamp_id,
            short_address: body.short_address,
            group_id: body.group_id,
        },
        transition: body.transition,
        observation: RuntimeObservation::timestamped(body.source, now),
        source: body.source,
        observed_at_mono_ms: body.applied_at_mono_ms,
        hold_hcl: body.hold_hcl,
        correlation_id: if body.scope.names_one_lamp() { corr } else { mass_correlation(body.source, corr) },
    });
}

#[inline(never)]
fn expand_transition(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    fact: TransitionFact,
) {
    let Some(members) = transition_members(read_port, &fact.target) else {
        counters.note_ignored(IgnoredCause::Unresolved);
        return;
    };
    if members.is_empty() {
        counters.note_ignored(IgnoredCause::NothingToProject);
        return;
    }
    let mut pace = ExpansionPace::new();
    for (virtual_lamp_id, short_address) in members {
        pace.publish_transition(publisher, bus_id, counters, fact.correlation_id, RegistryLevelTransitionCommand {
            adapter_id: fact.target.registry_adapter_id,
            virtual_lamp_id,
            short_address,
            transition: fact.transition,
            observation: Some(fact.observation.clone()),
            source: fact.source,
            observed_at_mono_ms: Some(fact.observed_at_mono_ms),
            hold_hcl: fact.hold_hcl,
        });
    }
    counters
        .transitions_expanded
        .fetch_add(1, Ordering::Relaxed);
}

fn handle_observed_target_state(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    body: &DaliObservedFrameEvent,
) {
    let Some(setpoint) = body.setpoint.as_ref() else {
        counters.note_ignored(IgnoredCause::NothingToProject);
        return;
    };
    match body.scope {
        DaliTargetScope::Short => match body.short_address {
            Some(short) => {
                observed_short_fact(publisher, bus_id, read_port, counters, body, short, setpoint)
            }
            None => {
                counters.note_ignored(IgnoredCause::Unresolved);
            }
        },
        DaliTargetScope::Group | DaliTargetScope::Broadcast => {
            observed_mass_fact(publisher, bus_id, read_port, counters, body, setpoint);
        }
        DaliTargetScope::VirtualLamp | DaliTargetScope::AddressRange => {
            counters.note_ignored(IgnoredCause::Unresolved);
        }
    }
}

fn observed_mass_fact(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    body: &DaliObservedFrameEvent,
    setpoint: &LightSetpoint,
) {
    let last_dapc_source = body.dapc_observed.then_some(LastDapcSource::Group);
    if body.scope == DaliTargetScope::Group {
        let Some(group_id) = body.group_id else {
            counters.note_ignored(IgnoredCause::Unresolved);
            return;
        };
        expand_group(publisher, bus_id, read_port, counters, GroupExpansion {
            registry_adapter_id: body.registry_adapter_id,
            group_id,
            setpoint,
            unknown_color_family: body.unknown_color_family,
            source: RuntimeSource::Sniffer,
            hold_hcl: true,
            correlation_id: CORRELATION_NONE,
            last_dapc_source,
            last_seen_ms: body.observed_at_ms,
            observed_at_mono_ms: Some(body.observed_at_mono_ms),
        });
    } else {
        expand_broadcast(publisher, bus_id, read_port, counters, BroadcastExpansion {
            registry_adapter_id: body.registry_adapter_id,
            setpoint,
            unknown_color_family: body.unknown_color_family,
            source: RuntimeSource::Sniffer,
            hold_hcl: true,
            correlation_id: CORRELATION_NONE,
            last_dapc_source,
            last_seen_ms: body.observed_at_ms,
            observed_at_mono_ms: Some(body.observed_at_mono_ms),
        });
    }
}

fn observed_short_fact(
    publisher: &BusPublisher,
    bus_id: BusId,
    read_port: &dyn ProjectorReadPort,
    counters: &Arc<ProjectorCounters>,
    body: &DaliObservedFrameEvent,
    short: u8,
    setpoint: &LightSetpoint,
) {
    let (bound_vl, setpoint) = bound_short_setpoint(read_port, body, short, setpoint);
    publish_fact(
        publisher,
        bus_id,
        counters,
        RuntimeFact {
            registry_adapter_id: body.registry_adapter_id,
            virtual_lamp_id: bound_vl,
            short_address: Some(short),
            setpoint,
            observation: RuntimeObservation::sniffer_timestamped(body.observed_at_ms),
            last_dapc_source: body.dapc_observed.then_some(LastDapcSource::Sniffer),
            source: RuntimeSource::Sniffer,
            hold_hcl: true,
            correlation_id: CORRELATION_NONE,
            observed_at_mono_ms: Some(body.observed_at_mono_ms),
        },
    );
}

fn bound_short_setpoint(
    read_port: &dyn ProjectorReadPort,
    body: &DaliObservedFrameEvent,
    short: u8,
    setpoint: &LightSetpoint,
) -> (Option<u8>, LightSetpoint) {
    let bound = read_port
        .list_virtual_lamp_capability_views(body.registry_adapter_id)
        .into_iter()
        .find(|view| view.binding_short == Some(short));
    match bound {
        Some(view) => (
            Some(view.virtual_lamp_id),
            unknown_colour_within(setpoint, &view, body.unknown_color_family),
        ),
        None => (None, setpoint.clone()),
    }
}

fn handle_read_outcomes(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<ProjectorCounters>,
    body: &DaliAttributeReadOutcomesEvent,
) {
    if !body.any_section_absent() {
        counters.note_ignored(IgnoredCause::NothingToProject);
        return;
    }
    publish_fact(
        publisher,
        bus_id,
        counters,
        RuntimeFact {
            registry_adapter_id: body.registry_adapter_id,
            virtual_lamp_id: None,
            short_address: Some(body.short_address),
            setpoint: LightSetpoint::default(),
            observation: RuntimeObservation::device_absent(RuntimeSource::Poller),
            last_dapc_source: None,
            source: RuntimeSource::Poller,
            hold_hcl: true,
            correlation_id: CORRELATION_NONE,
            observed_at_mono_ms: None,
        },
    );
}

#[allow(clippy::too_many_arguments, reason = "mirrors the dispatch-arm signature")]
fn handle_runtime_status_chunk(
    publisher: &BusPublisher,
    bus_id: BusId,
    counters: &Arc<ProjectorCounters>,
    registry_adapter_id: u8,
    short_address: u8,
    setpoint: Option<&LightSetpoint>,
    observation: &RuntimeObservation,
    read_started_mono_ms: u32,
) {
    let Some(setpoint) = setpoint else {
        counters.note_ignored(IgnoredCause::NothingToProject);
        return;
    };
    publish_fact(
        publisher,
        bus_id,
        counters,
        RuntimeFact {
            registry_adapter_id,
            virtual_lamp_id: None,
            short_address: Some(short_address),
            setpoint: setpoint.clone(),
            observation: observation.clone(),
            last_dapc_source: None,
            source: RuntimeSource::Readback,
            hold_hcl: true,
            correlation_id: CORRELATION_NONE,
            observed_at_mono_ms: Some(read_started_mono_ms),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_ignored_cause_adds_to_its_own_part_and_the_parts_sum_to_the_total() {
        for (cause, expected) in [(IgnoredCause::NothingToProject, (1, 0)), (IgnoredCause::Unresolved, (0, 1))] {
            let counters = ProjectorCounters::default();
            counters.note_ignored(cause);
            let parts = (
                counters.ignored_nothing_to_project.load(Ordering::Relaxed),
                counters.ignored_unresolved.load(Ordering::Relaxed),
            );
            assert_eq!(parts, expected, "{cause:?}");
            assert_eq!(counters.ignored_events.load(Ordering::Relaxed), parts.0 + parts.1, "{cause:?}");
        }
    }
}
