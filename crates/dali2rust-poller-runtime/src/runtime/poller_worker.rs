use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dali2rust_bsp::{esp_thread, std_thread_stack};
use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    AttributeGroupReadOutcome, BusEventPayload, DaliAttributeGroup,
    BusHealthVerdict, ConfirmationEnvelope, DaliAttributeReadOutcomesEvent, DaliBusHealthProbeCommand,
    Dali103ButtonStatusReadEvent, DaliBusHealthProbedEvent, DaliReadAttributesCommand,
    DeliveryStatus, ErrorCode, MemoryBankReadPreset, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::dali::frame::HoldCause;
use dali2rust_domain::registry::{ButtonWatchReadPort, OperationReadPort, PollTargetView, PollerReadPort, PollerSettingsView};

use super::button_watch::{
    ask_a_button, give_up_a_lost_question, note_button_answer, note_no_answer, note_settings_read, observe_buttons, ButtonWatch,
};
use super::power_cycle::{short_bit, PollerConfig, PowerCycleWatch};
use super::settle::{
    moved_by_a_foreign_master, moved_by_us, settle_shorts, stopped_by_us, switched_on_by_us, UnsettledTarget,
};

const MAX_IDLE_WAIT: Duration = Duration::from_secs(1);
const MIN_IDLE_WAIT: Duration = Duration::from_millis(10);
const OUTSTANDING_ABANDON_TTL: Duration = Duration::from_secs(16 * 60);
const MAX_CHARGEABLE_WAIT: Duration = Duration::from_secs(30);
const CORRELATION_TOMBSTONES_MAX: usize = 8;
const MIN_INTERVAL_MS: u32 = 200;
const COOLDOWN_MULTIPLE: u32 = 3;

const ABSENT_COOLDOWN_MULTIPLES: [u32; 3] = [3, 6, 12];

fn absent_cooldown_multiple(strikes: u8) -> u32 {
    let idx = usize::from(strikes.saturating_sub(1)).min(ABSENT_COOLDOWN_MULTIPLES.len() - 1);
    ABSENT_COOLDOWN_MULTIPLES[idx]
}

#[derive(Debug, Default)]
pub struct PollerCounters {
    pub cycles_total: AtomicU32,
    pub reads_published: AtomicU32,
    pub health_probes_published: AtomicU32,
    pub health_probes_invalid: AtomicU32,
    pub health_probes_clear: AtomicU32,
    pub health_probes_one_failure: AtomicU32,
    pub health_probes_several_failures: AtomicU32,
    pub health_probes_expired: AtomicU32,
    pub health_probes_refused: AtomicU32,
    pub health_probes_no_verdict: AtomicU32,
    pub health_probes_power_failure: AtomicU32,
    pub sweeps: AtomicU32,
    pub sweep_reads: AtomicU32,
    pub reads_completed: AtomicU32,
    pub reads_failed: AtomicU32,
    pub reads_preempted: AtomicU32,
    pub outstanding_expired: AtomicU32,
    pub skipped_inbox_full: AtomicU32,
    pub duty_deferred: AtomicU32,
    pub interactive_deferred: AtomicU32,
    pub reads_absent: AtomicU32,
    pub targets_excluded: AtomicU32,
    pub window_deferred: AtomicU32,
    pub device_cooldowns: AtomicU32,
    pub ignored_events: AtomicU32,
}

#[derive(Clone, Copy, Debug)]
struct DeviceCooldown {
    until: Instant,
    absent_strikes: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadPurpose {
    Cycle,
    PowerCycleSweep,
    Settle { contended: u8, fading_since: Option<Instant> },
}

const FIRST_SETTLE_READ: ReadPurpose = ReadPurpose::Settle { contended: 0, fading_since: None };

#[derive(Clone, Copy, Debug)]
struct PollTarget {
    adapter_id: u8,
    short_address: u8,
    groups_mask: u16,
    memory_banks: MemoryBankReadPreset,
    purpose: ReadPurpose,
}

impl PollTarget {
    fn settles(&self) -> bool {
        matches!(self.purpose, ReadPurpose::Settle { .. })
    }
}

#[derive(Clone, Copy, Debug)]
struct Outstanding {
    correlation_id: u64,
    target: PollTarget,
    published_at: Instant,
    deadline: Instant,
}

#[derive(Clone, Copy, Debug)]
struct PendingProbe {
    correlation_id: u64,
    published_at: Instant,
    deadline: Instant,
    watch_power_cycles: bool,
}

#[derive(Clone, Copy, Debug)]
struct CorrelationTombstone {
    correlation_id: u64,
    published_at: Instant,
}

struct PollerState {
    settings: PollerSettingsView,
    queue: VecDeque<PollTarget>,
    sweep_queue: VecDeque<PollTarget>,
    outstanding: Option<Outstanding>,
    probe_due: VecDeque<u8>,
    pending_probe: Option<PendingProbe>,
    probe_cursor: u8,
    last_probe: Instant,
    power_cycles: PowerCycleWatch,
    tombstones: VecDeque<CorrelationTombstone>,
    cooldown: HashMap<(u8, u8), DeviceCooldown>,
    bank_reads: HashMap<(u8, u8, u8), Instant>,
    rest_until: Instant,
    duty_deferred_for: Option<Instant>,
    interactive_deferred_open: bool,
    cursor: Option<(u8, u8)>,
    last_cycle: Instant,
    next_cycle: Instant,
    buttons: ButtonWatch,
}

impl PollerState {
    fn boot(settings: PollerSettingsView) -> Self {
        let now = Instant::now();
        Self {
            settings,
            queue: VecDeque::new(),
            sweep_queue: VecDeque::new(),
            outstanding: None,
            probe_due: VecDeque::new(),
            pending_probe: None,
            probe_cursor: 0,
            last_probe: now,
            power_cycles: PowerCycleWatch::default(),
            tombstones: VecDeque::new(),
            cooldown: HashMap::new(),
            bank_reads: HashMap::new(),
            rest_until: now,
            duty_deferred_for: None,
            interactive_deferred_open: false,
            cursor: None,
            last_cycle: now,
            next_cycle: now,
            buttons: ButtonWatch::default(),
        }
    }
}

pub struct PollerWiring {
    pub publisher: BusPublisher,
    pub read_port: Arc<dyn PollerReadPort>,
    pub buttons: Arc<dyn ButtonWatchReadPort>,
    pub operations: Arc<dyn OperationReadPort>,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub bus_id: BusId,
    pub adapter_count: u8,
    pub counters: Arc<PollerCounters>,
    pub role: Arc<dyn dali2rust_domain::registry::DaliSettingsReadPort>,
    pub interactive: Arc<dali2rust_platform::dali::WireActivity>,
    pub hold: Arc<dali2rust_platform::firmware::MaintenanceHold>,
    pub transfer: Arc<dali2rust_platform::firmware::MaintenanceHold>,
    pub config: PollerConfig,
}

pub fn spawn_poller_worker(
    ev_rx: BusSubscriberRx,
    conf_rx: BusSubscriberRx,
    deps: PollerWiring,
) -> std::thread::JoinHandle<()> {
    esp_thread::spawn_named_stack_in(
        c"poller",
        std_thread_stack::EVENT_WORKER_STACK,
        esp_thread::StackHome::ExternalOnXip,
        move || run_loop(ev_rx, conf_rx, deps),
    )
}

#[inline(never)]
fn boot_state(settings: PollerSettingsView) -> Box<PollerState> {
    Box::new(PollerState::boot(settings))
}

fn run_loop(ev_rx: BusSubscriberRx, conf_rx: BusSubscriberRx, deps: PollerWiring) {
    let mut state = boot_state(deps.read_port.poller_settings_view());
    loop {
        if Instant::now() >= state.next_cycle {
            start_cycle(&mut state, &deps);
        }
        let next_probe_round = watch_probe_round_at(&state, &deps);
        if next_probe_round.is_some_and(|at| Instant::now() >= at) {
            start_probe_round(&mut state, &deps);
        }
        pump_queue(&mut state, &deps);
        observe_buttons(&mut state.buttons, &deps);
        ask_a_due_button(&mut state, &deps);
        match ev_rx.recv_timeout(next_wait(&state, next_probe_round)) {
            Ok(frame) => apply_event(&mut state, &deps, &frame),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        drain_confirmations(&mut state, &deps, &conf_rx);
        sweep_stale(&mut state, &deps);
    }
}

fn next_wait(state: &PollerState, next_probe_round: Option<Instant>) -> Duration {
    let now = Instant::now();
    let rest_ends = (state.rest_until > now && work_is_ready(state)).then_some(state.rest_until);
    let next_button = state.buttons.next_at(now, state.rest_until, INTERACTIVE_QUIET);
    [Some(state.next_cycle), next_probe_round, rest_ends, next_button]
        .into_iter()
        .flatten()
        .min()
        .map_or(MAX_IDLE_WAIT, |at| at.saturating_duration_since(now))
        .clamp(MIN_IDLE_WAIT, MAX_IDLE_WAIT)
}

fn work_is_ready(state: &PollerState) -> bool {
    probe_ready(state) || read_ready(state)
}

fn probe_ready(state: &PollerState) -> bool {
    state.pending_probe.is_none() && !state.probe_due.is_empty()
}

fn read_ready(state: &PollerState) -> bool {
    state.outstanding.is_none() && !(state.sweep_queue.is_empty() && state.queue.is_empty())
}

fn watch_probe_round_at(state: &PollerState, deps: &PollerWiring) -> Option<Instant> {
    state
        .settings
        .power_cycle_watch
        .then(|| state.last_probe + deps.config.probe_period)
}

fn cycle_period(settings: &PollerSettingsView) -> Duration {
    Duration::from_millis(u64::from(settings.interval_ms.max(MIN_INTERVAL_MS)))
}

fn probe_rota(cursor: u8, enabled_adapters: &[u8]) -> VecDeque<u8> {
    let start = enabled_adapters
        .iter()
        .position(|adapter_id| *adapter_id >= cursor)
        .unwrap_or(0);
    enabled_adapters[start..]
        .iter()
        .chain(&enabled_adapters[..start])
        .copied()
        .collect()
}

fn start_cycle(state: &mut PollerState, deps: &PollerWiring) {
    deps.counters.cycles_total.fetch_add(1, Ordering::Relaxed);
    state.last_cycle = Instant::now();
    state.next_cycle = state.last_cycle + cycle_period(&state.settings);
    if !state.queue.is_empty() {
        deps.counters.window_deferred.fetch_add(1, Ordering::Relaxed);
    }
    state.queue = if !stand_down_if_passive(state, deps) && state.settings.enabled {
        let (queue, enabled_adapters) = select_targets(state, deps);
        arm_probe_round(state, &enabled_adapters);
        queue
    } else {
        deps.counters.targets_excluded.store(0, Ordering::Relaxed);
        if !state.settings.power_cycle_watch {
            state.probe_due.clear();
        }
        VecDeque::new()
    };
}

fn start_probe_round(state: &mut PollerState, deps: &PollerWiring) {
    if stand_down_if_passive(state, deps) {
        state.last_probe = Instant::now();
        return;
    }
    let enabled_adapters: Vec<u8> = (0..deps.adapter_count)
        .filter(|adapter_id| deps.read_port.list_poll_targets(*adapter_id).adapter_enabled)
        .collect();
    arm_probe_round(state, &enabled_adapters);
}

fn arm_probe_round(state: &mut PollerState, enabled_adapters: &[u8]) {
    state.last_probe = Instant::now();
    state.probe_due = probe_rota(state.probe_cursor, enabled_adapters);
    state.sweep_queue.retain(|target| enabled_adapters.contains(&target.adapter_id));
    state.power_cycles.keep_only(enabled_adapters);
}

fn stand_down_if_passive(state: &mut PollerState, deps: &PollerWiring) -> bool {
    if deps.role.dali_settings_view().application_active {
        return false;
    }
    state.queue.clear();
    state.probe_due.clear();
    state.sweep_queue.retain(PollTarget::settles);
    state.power_cycles = PowerCycleWatch::default();
    if let Some(probe) = &mut state.pending_probe {
        probe.watch_power_cycles = false;
    }
    true
}

#[inline(never)]
fn publish_health_probe(state: &mut PollerState, deps: &PollerWiring) {
    let Some(adapter_id) = state.probe_due.pop_front() else {
        return;
    };
    let correlation_id = deps.correlation.next_id();
    let cmd = command_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        deps.bus_id.0,
        Some(Origin::Poller),
        DaliBusHealthProbeCommand {
            registry_adapter_id: adapter_id,
            query_power_failure: state.settings.power_cycle_watch,
        },
    );
    if deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(cmd))
        == PublishResult::Queued
    {
        let now = Instant::now();
        state.pending_probe = Some(PendingProbe {
            correlation_id,
            published_at: now,
            deadline: now + OUTSTANDING_ABANDON_TTL,
            watch_power_cycles: state.settings.power_cycle_watch,
        });
        state.probe_cursor = adapter_id.wrapping_add(1);
        deps.counters.health_probes_published.fetch_add(1, Ordering::Relaxed);
    } else {
        deps.counters.skipped_inbox_full.fetch_add(1, Ordering::Relaxed);
    }
}

fn select_targets(state: &mut PollerState, deps: &PollerWiring) -> (VecDeque<PollTarget>, Vec<u8>) {
    let mut queue = VecDeque::new();
    let mut listed: std::collections::HashSet<(u8, u8)> = std::collections::HashSet::new();
    let mut excluded: u32 = 0;
    let mut enabled_adapters = Vec::new();
    for adapter_id in 0..deps.adapter_count {
        let selection = deps.read_port.list_poll_targets(adapter_id);
        if selection.adapter_enabled {
            enabled_adapters.push(adapter_id);
        }
        excluded += u32::from(selection.excluded_unbound);
        for target in selection.targets {
            listed.insert((adapter_id, target.short_address));
            if state.cooldown.get(&(adapter_id, target.short_address)).is_some_and(|c| Instant::now() < c.until) {
                continue;
            }
            if already_outstanding(state, adapter_id, target.short_address) {
                continue;
            }
            let groups_mask = groups_mask_for(&state.settings, &target);
            let memory_banks = due_bank_preset(state, adapter_id, &target);
            queue.push_back(PollTarget {
                adapter_id,
                short_address: target.short_address,
                groups_mask,
                memory_banks,
                purpose: ReadPurpose::Cycle,
            });
        }
    }
    deps.counters.targets_excluded.store(excluded, Ordering::Relaxed);
    prune_delisted_device_state(state, &listed);
    (rotate_after_cursor(queue, state.cursor), enabled_adapters)
}

fn prune_delisted_device_state(state: &mut PollerState, listed: &std::collections::HashSet<(u8, u8)>) {
    state.cooldown.retain(|key, _| listed.contains(key));
    state
        .bank_reads
        .retain(|(adapter, short, _), _| listed.contains(&(*adapter, *short)));
}

fn rotate_after_cursor(
    mut queue: VecDeque<PollTarget>,
    cursor: Option<(u8, u8)>,
) -> VecDeque<PollTarget> {
    let Some(cursor) = cursor else {
        return queue;
    };
    let resume = queue
        .iter()
        .position(|t| (t.adapter_id, t.short_address) > cursor)
        .unwrap_or(0);
    queue.rotate_left(resume);
    queue
}

fn already_outstanding(state: &PollerState, adapter_id: u8, short_address: u8) -> bool {
    state.outstanding.is_some_and(|o| {
        o.target.adapter_id == adapter_id && o.target.short_address == short_address
    })
}

fn groups_mask_for(settings: &PollerSettingsView, target: &PollTargetView) -> u16 {
    let mut mask = DaliAttributeGroup::polled_mask(settings.attribute_groups_mask);
    if settings.include_dt8_color && target.is_dt8 {
        mask |= DaliAttributeGroup::Dt8Color.mask_bit();
    }
    if !target.is_dt6 {
        mask &= !DaliAttributeGroup::Dt6Led.mask_bit();
    }
    if !target.declares_switching {
        mask &= !DaliAttributeGroup::Dt7Switching.mask_bit();
    }
    mask
}

// DiiA 252 §9.2.7
// DiiA 253 §9.2.9
const POWER_MIN_INTERVAL: Duration = Duration::from_secs(30);
const ENERGY_MIN_INTERVAL: Duration = Duration::from_secs(600);
const DIAGNOSTICS_MIN_INTERVAL: Duration = Duration::from_secs(300);

fn due_bank_preset(
    state: &PollerState,
    adapter_id: u8,
    target: &PollTargetView,
) -> MemoryBankReadPreset {
    let now = Instant::now();
    let mut best: Option<(Duration, MemoryBankReadPreset)> = None;
    for (preset, interval) in bank_series_for(&state.settings, target) {
        let key = (adapter_id, target.short_address, preset as u8);
        let overdue = match state.bank_reads.get(&key) {
            None => Duration::MAX,
            Some(last) => {
                let Some(interval) = interval else { continue };
                let elapsed = now.saturating_duration_since(*last);
                match elapsed.checked_sub(interval) {
                    Some(over) => over,
                    None => continue,
                }
            }
        };
        if best.is_none_or(|(best_over, _)| overdue > best_over) {
            best = Some((overdue, preset));
        }
    }
    best.map_or(MemoryBankReadPreset::None, |(_, preset)| preset)
}

fn bank_series_for(
    settings: &PollerSettingsView,
    target: &PollTargetView,
) -> Vec<(MemoryBankReadPreset, Option<Duration>)> {
    let mut series = Vec::new();
    if settings.include_energy && target.declares_energy {
        series.push((MemoryBankReadPreset::Power, Some(POWER_MIN_INTERVAL)));
        series.push((MemoryBankReadPreset::Energy, Some(ENERGY_MIN_INTERVAL)));
    }
    if settings.include_diagnostics && target.declares_diagnostics {
        series.push((
            MemoryBankReadPreset::Diagnostics,
            Some(DIAGNOSTICS_MIN_INTERVAL),
        ));
        series.push((MemoryBankReadPreset::LuminaireData, None));
    }
    series
}

const INTERACTIVE_QUIET: Duration = Duration::from_millis(400);

const SETTLE_READ_ATTEMPTS: u8 = 3;

// IEC 62386-102 §9.5.2
const LONGEST_FADE_TIME: Duration = Duration::from_millis(99_600);

const BACKGROUND_WIRE_REST_MULTIPLE: u32 = 3;

impl PollerWiring {
    pub(crate) fn is_held(&self) -> bool {
        self.hold.engaged() || self.transfer.engaged()
    }
}

fn pump_queue(state: &mut PollerState, deps: &PollerWiring) {
    if !state.settings.enabled {
        state.queue.clear();
        if !state.settings.power_cycle_watch {
            state.probe_due.clear();
        }
    }
    if stand_down_if_passive(state, deps) || deps.is_held() || deps.role.quiescent_remaining_ms().is_some() {
        return;
    }
    let probe_ready = probe_ready(state);
    let read_ready = read_ready(state);
    if !(probe_ready || read_ready) || !background_may_start(state, deps) {
        return;
    }
    if probe_ready {
        publish_health_probe(state, deps);
    }
    if let Some(target) = read_ready.then(|| next_read(state, deps)).flatten() {
        publish_read(state, deps, target);
    }
}

fn next_read(state: &mut PollerState, deps: &PollerWiring) -> Option<PollTarget> {
    while let Some(target) = state.sweep_queue.pop_front() {
        if !target.settles() || deps.read_port.may_be_read(target.adapter_id, target.short_address) {
            return Some(target);
        }
    }
    state.queue.pop_front()
}

fn background_may_start(state: &mut PollerState, deps: &PollerWiring) -> bool {
    if !deps.interactive.quiet_for(INTERACTIVE_QUIET) {
        charge_interactive_deferral(state, deps);
        return false;
    }
    state.interactive_deferred_open = false;
    if Instant::now() < state.rest_until {
        charge_duty_deferral(state, deps);
        return false;
    }
    true
}

fn ask_a_due_button(state: &mut PollerState, deps: &PollerWiring) {
    if state.buttons.is_due(Instant::now()) && background_may_start(state, deps) {
        ask_a_button(&mut state.buttons, deps);
    }
}

fn charge_duty_deferral(state: &mut PollerState, deps: &PollerWiring) {
    if state.duty_deferred_for == Some(state.rest_until) {
        return;
    }
    state.duty_deferred_for = Some(state.rest_until);
    deps.counters.duty_deferred.fetch_add(1, Ordering::Relaxed);
}

fn charge_interactive_deferral(state: &mut PollerState, deps: &PollerWiring) {
    if state.interactive_deferred_open {
        return;
    }
    state.interactive_deferred_open = true;
    deps.counters.interactive_deferred.fetch_add(1, Ordering::Relaxed);
}

fn charge_wire_time(state: &mut PollerState, cost: Duration) {
    let charged = cost.min(MAX_CHARGEABLE_WAIT);
    state.rest_until = state
        .rest_until
        .max(Instant::now() + charged * BACKGROUND_WIRE_REST_MULTIPLE);
}

#[inline(never)]
fn publish_read(state: &mut PollerState, deps: &PollerWiring, target: PollTarget) {
    let correlation_id = deps.correlation.next_id();
    let cmd = command_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        deps.bus_id.0,
        Some(Origin::Poller),
        DaliReadAttributesCommand {
            registry_adapter_id: target.adapter_id,
            short_address: target.short_address,
            attribute_groups_mask: target.groups_mask,
            memory_banks: target.memory_banks,
        },
    );
    let result = deps.publisher.try_publish(BusChannel::Commands, BusFrame::command(cmd));
    if result == PublishResult::Queued {
        hold_published_read(state, deps, correlation_id, target);
    } else {
        deps.counters.skipped_inbox_full.fetch_add(1, Ordering::Relaxed);
        requeue_target(state, target);
    }
}

fn hold_published_read(state: &mut PollerState, deps: &PollerWiring, correlation_id: u64, target: PollTarget) {
    let now = Instant::now();
    state.outstanding = Some(Outstanding {
        correlation_id,
        target,
        published_at: now,
        deadline: now + OUTSTANDING_ABANDON_TTL,
    });
    match target.purpose {
        ReadPurpose::Cycle => state.cursor = Some((target.adapter_id, target.short_address)),
        ReadPurpose::PowerCycleSweep => {
            deps.counters.sweep_reads.fetch_add(1, Ordering::Relaxed);
        }
        ReadPurpose::Settle { .. } => {}
    }
    deps.counters.reads_published.fetch_add(1, Ordering::Relaxed);
}

fn drain_confirmations(state: &mut PollerState, deps: &PollerWiring, conf_rx: &BusSubscriberRx) {
    while let Ok(frame) = conf_rx.try_recv() {
        let BusFrame::Confirmation(conf) = frame else {
            continue;
        };
        if conf.status == DeliveryStatus::Ok {
            continue;
        }
        if let Some(probe) = take_pending_probe(state, conf.meta.correlation_id) {
            end_probe_without_verdict(state, deps, &conf, probe);
            continue;
        }
        if let Some(asked_at) = note_no_answer(&mut state.buttons, deps, conf.meta.correlation_id) {
            charge_a_lost_question(state, &conf, asked_at);
            continue;
        }
        end_read_without_outcome(state, deps, &conf);
    }
}

fn end_read_without_outcome(state: &mut PollerState, deps: &PollerWiring, ended: &ConfirmationEnvelope) {
    let rejected = ended.status == DeliveryStatus::DeliveryRejected;
    if !rejected && !refused_before_the_wire(ended) {
        return;
    }
    let Some(outstanding) = state.outstanding.filter(|o| o.correlation_id == ended.meta.correlation_id) else {
        return;
    };
    state.outstanding = None;
    if rejected {
        deps.counters.skipped_inbox_full.fetch_add(1, Ordering::Relaxed);
    }
    let target = outstanding.target;
    let waits_out_the_role = target.settles() && refused_as(ended, HoldCause::Passive);
    if rejected || refused_as(ended, HoldCause::Quiescent) || waits_out_the_role {
        requeue_target(state, target);
    }
}

fn refused_as(ended: &ConfirmationEnvelope, cause: HoldCause) -> bool {
    ended.confirmation.error.as_ref().is_some_and(|error| error.message.as_str() == cause.message())
}

fn end_probe_without_verdict(state: &mut PollerState, deps: &PollerWiring, ended: &ConfirmationEnvelope, probe: PendingProbe) {
    let rejected = ended.status == DeliveryStatus::DeliveryRejected;
    if rejected {
        deps.counters.skipped_inbox_full.fetch_add(1, Ordering::Relaxed);
    }
    if rejected || refused_before_the_wire(ended) {
        deps.counters.health_probes_refused.fetch_add(1, Ordering::Relaxed);
    } else {
        deps.counters.health_probes_no_verdict.fetch_add(1, Ordering::Relaxed);
        charge_wire_time(state, probe.published_at.elapsed());
    }
}

fn charge_a_lost_question(state: &mut PollerState, ended: &ConfirmationEnvelope, asked_at: Instant) {
    if ended.status != DeliveryStatus::DeliveryRejected && !refused_before_the_wire(ended) {
        charge_wire_time(state, asked_at.elapsed());
    }
}

fn refused_before_the_wire(ended: &ConfirmationEnvelope) -> bool {
    ended.confirmation.error.as_ref().is_some_and(|error| error.code == ErrorCode::Conflict)
}

fn sweep_stale(state: &mut PollerState, deps: &PollerWiring) {
    sweep_stale_probe(state, deps);
    if let Some((correlation_id, asked_at)) = give_up_a_lost_question(&mut state.buttons, deps) {
        push_tombstone(state, correlation_id, asked_at);
    }
    let Some(o) = state.outstanding.filter(|o| o.deadline <= Instant::now()) else {
        return;
    };
    state.outstanding = None;
    deps.counters.outstanding_expired.fetch_add(1, Ordering::Relaxed);
    push_tombstone(state, o.correlation_id, o.published_at);
    close_sweep_read(state, o.target, &ReadVerdict::Failed);
}

fn sweep_stale_probe(state: &mut PollerState, deps: &PollerWiring) {
    if let Some(p) = state
        .pending_probe
        .filter(|p| p.deadline <= Instant::now())
    {
        state.pending_probe = None;
        deps.counters.health_probes_expired.fetch_add(1, Ordering::Relaxed);
        push_tombstone(state, p.correlation_id, p.published_at);
    }
}

fn push_tombstone(state: &mut PollerState, correlation_id: u64, published_at: Instant) {
    if state.tombstones.len() == CORRELATION_TOMBSTONES_MAX {
        state.tombstones.pop_front();
    }
    state.tombstones.push_back(CorrelationTombstone {
        correlation_id,
        published_at,
    });
}

fn take_tombstone(state: &mut PollerState, correlation_id: u64) -> Option<CorrelationTombstone> {
    let idx = state
        .tombstones
        .iter()
        .position(|t| t.correlation_id == correlation_id)?;
    state.tombstones.remove(idx)
}

fn take_outstanding(state: &mut PollerState, correlation_id: u64) -> Option<Outstanding> {
    let o = state
        .outstanding
        .filter(|o| o.correlation_id == correlation_id)?;
    state.outstanding = None;
    charge_wire_time(state, o.published_at.elapsed());
    Some(o)
}

fn take_pending_probe(state: &mut PollerState, correlation_id: u64) -> Option<PendingProbe> {
    let p = state
        .pending_probe
        .filter(|p| p.correlation_id == correlation_id)?;
    state.pending_probe = None;
    Some(p)
}

fn apply_event(state: &mut PollerState, deps: &PollerWiring, frame: &BusFrame) {
    let BusFrame::Event(envelope) = frame else {
        deps.counters.ignored_events.fetch_add(1, Ordering::Relaxed);
        return;
    };
    let corr = envelope.meta.correlation_id;
    dispatch_poller_event(&envelope.payload, state, deps, corr);
}

dali2rust_contracts::dispatch_bus_events! {
    pub const POLLER_HANDLED_EVENTS;
    fn dispatch_poller_event(
        payload: &BusEventPayload,
        state: &mut PollerState,
        deps: &PollerWiring,
        corr: u64,
    );
    payload = payload;
    ignored = { deps.counters.ignored_events.fetch_add(1, Ordering::Relaxed); };
    PollerSettingsChangedEvent(_changed) => adopt_settings(state, deps.read_port.poller_settings_view()),
    RegistrySliceReloadedEvent(_reloaded) => adopt_settings(state, deps.read_port.poller_settings_view()),
    DaliAttributeReadOutcomesEvent(body) => complete_read(state, deps, corr, body),
    DaliBusHealthProbedEvent(body) => record_health_probe(state, deps, corr, body),
    DaliLevelTransitionAppliedEvent(body) => queue_settle_reads(state, deps, moved_by_us(body)),
    DaliTargetStateAppliedEvent(body) => queue_settle_reads(state, deps, switched_on_by_us(body)),
    DaliStopFadeAppliedEvent(body) => queue_settle_reads(state, deps, Some(stopped_by_us(body))),
    DaliObservedFrameEvent(body) => settle_a_foreign_move(state, deps, moved_by_a_foreign_master(body)),
    Dali103ButtonReadEvent(body) => state.buttons.found_by_a_scan(body, deps.config.buttons, Instant::now()),
    Dali103ButtonStatusReadEvent(body) => hear_a_button(state, deps, corr, body),
    Dali103ButtonSettingsReadEvent(_body) => {
        let asked_at = note_settings_read(&mut state.buttons, deps, corr);
        charge_a_button_question(state, corr, asked_at);
    },
}

fn hear_a_button(state: &mut PollerState, deps: &PollerWiring, corr: u64, body: &Dali103ButtonStatusReadEvent) {
    let asked_at = note_button_answer(&mut state.buttons, deps, corr, body);
    charge_a_button_question(state, corr, asked_at);
}

fn charge_a_button_question(state: &mut PollerState, corr: u64, asked_at: Option<Instant>) {
    if let Some(at) = asked_at.or_else(|| take_tombstone(state, corr).map(|late| late.published_at)) {
        charge_wire_time(state, at.elapsed());
    }
}

fn settle_a_foreign_move(state: &mut PollerState, deps: &PollerWiring, moved: Option<UnsettledTarget>) {
    if moved.is_some() {
        deps.interactive.note_activity();
        queue_settle_reads(state, deps, moved);
    }
}

fn queue_settle_reads(state: &mut PollerState, deps: &PollerWiring, moved: Option<UnsettledTarget>) {
    let Some(moved) = moved else {
        return;
    };
    let adapter_id = moved.adapter_id;
    let targets = || deps.read_port.list_poll_targets(adapter_id).targets;
    for short_address in settle_shorts(&moved, targets) {
        owe_a_first_settle_read(
            state,
            PollTarget {
                adapter_id,
                short_address,
                groups_mask: DaliAttributeGroup::RuntimeStatus.mask_bit(),
                memory_banks: MemoryBankReadPreset::None,
                purpose: FIRST_SETTLE_READ,
            },
        );
    }
}

fn owed_settle_read<'a>(state: &'a mut PollerState, target: &PollTarget) -> Option<&'a mut PollTarget> {
    state.sweep_queue.iter_mut().find(|queued| {
        queued.settles()
            && queued.adapter_id == target.adapter_id
            && queued.short_address == target.short_address
    })
}

fn owe_a_first_settle_read(state: &mut PollerState, target: PollTarget) {
    match owed_settle_read(state, &target) {
        Some(owed) => owed.purpose = target.purpose,
        None => state.sweep_queue.push_back(target),
    }
}

fn queue_settle_read(state: &mut PollerState, target: PollTarget) {
    if owed_settle_read(state, &target).is_none() {
        state.sweep_queue.push_back(target);
    }
}

fn retry_contended_settle_read(state: &mut PollerState, target: PollTarget) {
    let ReadPurpose::Settle { contended, fading_since } = target.purpose else {
        return;
    };
    let contended = contended.saturating_add(1);
    if contended < SETTLE_READ_ATTEMPTS {
        queue_settle_read(state, PollTarget { purpose: ReadPurpose::Settle { contended, fading_since }, ..target });
    }
}

fn read_again_while_the_fade_runs(state: &mut PollerState, target: PollTarget, fade_running: bool) {
    let ReadPurpose::Settle { fading_since, .. } = target.purpose else {
        return;
    };
    let since = fading_since.unwrap_or_else(Instant::now);
    if fade_running && since.elapsed() < LONGEST_FADE_TIME {
        let purpose = ReadPurpose::Settle { contended: 0, fading_since: Some(since) };
        queue_settle_read(state, PollTarget { purpose, ..target });
    }
}

fn record_health_probe(
    state: &mut PollerState,
    deps: &PollerWiring,
    corr: u64,
    body: &DaliBusHealthProbedEvent,
) {
    let pending = take_pending_probe(state, corr);
    if let Some(probe) = pending {
        charge_wire_time(state, probe.published_at.elapsed());
    } else if let Some(t) = take_tombstone(state, corr) {
        charge_wire_time(state, t.published_at.elapsed());
        return;
    }
    if !body.control_answered {
        deps.counters.health_probes_invalid.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let counter = match body.lamp_failure {
        BusHealthVerdict::Clear => &deps.counters.health_probes_clear,
        BusHealthVerdict::One => &deps.counters.health_probes_one_failure,
        BusHealthVerdict::Several => &deps.counters.health_probes_several_failures,
    };
    counter.fetch_add(1, Ordering::Relaxed);
    if !stand_down_if_passive(state, deps) && pending.is_none_or(|probe| probe.watch_power_cycles) {
        watch_power_cycles(state, deps, body);
    }
}

fn watch_power_cycles(state: &mut PollerState, deps: &PollerWiring, body: &DaliBusHealthProbedEvent) {
    if !state.settings.power_cycle_watch {
        return;
    }
    if cycle_reads_status(&state.settings) {
        forget_absences_on_news(state, body);
    } else {
        sweep_after_power_cycles(state, deps, body);
    }
    if body.power_cycle_seen {
        deps.counters.health_probes_power_failure.fetch_add(1, Ordering::Relaxed);
    }
}

fn cycle_reads_status(settings: &PollerSettingsView) -> bool {
    let polled = DaliAttributeGroup::polled_mask(settings.attribute_groups_mask);
    settings.enabled && polled & DaliAttributeGroup::RuntimeStatus.mask_bit() != 0
}

fn forget_absences_on_news(state: &mut PollerState, body: &DaliBusHealthProbedEvent) {
    let adapter_id = body.registry_adapter_id;
    if state.power_cycles.news(adapter_id, body.power_cycle_seen) {
        state
            .cooldown
            .retain(|(adapter, _), cooldown| *adapter != adapter_id || cooldown.absent_strikes == 0);
    }
}

fn sweep_after_power_cycles(state: &mut PollerState, deps: &PollerWiring, body: &DaliBusHealthProbedEvent) {
    let adapter_id = body.registry_adapter_id;
    let listed = if body.power_cycle_seen { listed_shorts(deps, adapter_id) } else { Vec::new() };
    let listed_set = listed.iter().fold(0, |set, short| set | short_bit(*short));
    let order = state.power_cycles.answer(adapter_id, body.power_cycle_seen, listed_set);
    state.sweep_queue.retain(|target| {
        target.adapter_id != adapter_id
            || target.purpose != ReadPurpose::PowerCycleSweep
            || state.power_cycles.owes(adapter_id, target.short_address)
    });
    if let Some(order) = order {
        let owed = listed.into_iter().filter(|short| order.owed & short_bit(*short) != 0);
        if queue_power_cycle_sweep(state, adapter_id, owed) && order.fresh {
            deps.counters.sweeps.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn listed_shorts(deps: &PollerWiring, adapter_id: u8) -> Vec<u8> {
    let targets = deps.read_port.list_poll_targets(adapter_id).targets;
    targets.iter().map(|target| target.short_address).collect()
}

fn queue_power_cycle_sweep(state: &mut PollerState, adapter_id: u8, owed: impl Iterator<Item = u8>) -> bool {
    let queued = state.sweep_queue.len();
    for short_address in owed {
        if sweep_holds(state, adapter_id, short_address) {
            continue;
        }
        state.sweep_queue.push_back(PollTarget {
            adapter_id,
            short_address,
            groups_mask: DaliAttributeGroup::RuntimeStatus.mask_bit(),
            memory_banks: MemoryBankReadPreset::None,
            purpose: ReadPurpose::PowerCycleSweep,
        });
    }
    state.sweep_queue.len() > queued
}

fn sweep_holds(state: &PollerState, adapter_id: u8, short_address: u8) -> bool {
    let is_it = |target: &PollTarget| {
        target.purpose == ReadPurpose::PowerCycleSweep
            && target.adapter_id == adapter_id
            && target.short_address == short_address
    };
    state.sweep_queue.iter().any(is_it)
        || state
            .outstanding
            .is_some_and(|o| is_it(&o.target))
}

fn adopt_settings(state: &mut PollerState, settings: PollerSettingsView) {
    if !settings.power_cycle_watch || cycle_reads_status(&state.settings) != cycle_reads_status(&settings) {
        state.sweep_queue.retain(PollTarget::settles);
        state.power_cycles = PowerCycleWatch::default();
    }
    state.settings = settings;
    state.next_cycle = state.last_cycle + cycle_period(&state.settings);
}

fn complete_read(state: &mut PollerState, deps: &PollerWiring, corr: u64, body: &DaliAttributeReadOutcomesEvent) {
    let Some(outstanding) = take_outstanding(state, corr) else {
        if let Some(t) = take_tombstone(state, corr) {
            charge_wire_time(state, t.published_at.elapsed());
        }
        return;
    };
    let target = outstanding.target;
    let verdict = read_verdict(body);
    match verdict {
        ReadVerdict::Completed => {
            record_completed_read(state, &deps.counters, target);
            read_again_while_the_fade_runs(state, target, body.fade_running);
        }
        ReadVerdict::Preempted => {
            deps.counters.reads_preempted.fetch_add(1, Ordering::Relaxed);
            requeue_target(state, target);
        }
        ReadVerdict::Absent => cool_absent_device(state, &deps.counters, target.adapter_id, target.short_address),
        ReadVerdict::Contended => {
            fail_device(state, &deps.counters, target.adapter_id, target.short_address);
            retry_contended_settle_read(state, target);
        }
        ReadVerdict::Failed => fail_device(state, &deps.counters, target.adapter_id, target.short_address),
    }
    close_sweep_read(state, target, &verdict);
}

fn close_sweep_read(state: &mut PollerState, target: PollTarget, verdict: &ReadVerdict) {
    if target.purpose != ReadPurpose::PowerCycleSweep {
        return;
    }
    match verdict {
        ReadVerdict::Completed | ReadVerdict::Absent => state.power_cycles.settle(target.adapter_id, target.short_address),
        ReadVerdict::Failed => state.power_cycles.fail(target.adapter_id, target.short_address),
        ReadVerdict::Contended | ReadVerdict::Preempted => {}
    }
}

fn record_completed_read(state: &mut PollerState, counters: &PollerCounters, target: PollTarget) {
    counters.reads_completed.fetch_add(1, Ordering::Relaxed);
    if target.memory_banks != MemoryBankReadPreset::None {
        state.bank_reads.insert(
            (target.adapter_id, target.short_address, target.memory_banks as u8),
            Instant::now(),
        );
    }
    state.cooldown.remove(&(target.adapter_id, target.short_address));
}

#[derive(Debug, PartialEq, Eq)]
enum ReadVerdict {
    Completed,
    Preempted,
    Absent,
    Contended,
    Failed,
}

fn read_verdict(body: &DaliAttributeReadOutcomesEvent) -> ReadVerdict {
    let sections = body.section_outcomes();
    if sections.contains(&AttributeGroupReadOutcome::Preempted) {
        ReadVerdict::Preempted
    } else if sections.contains(&AttributeGroupReadOutcome::DeviceAbsent) {
        ReadVerdict::Absent
    } else if sections
        .iter()
        .all(|o| matches!(o, AttributeGroupReadOutcome::NotRequested | AttributeGroupReadOutcome::Success))
    {
        ReadVerdict::Completed
    } else if lost_only_to_the_busy_wire(&sections) {
        ReadVerdict::Contended
    } else {
        ReadVerdict::Failed
    }
}

fn lost_only_to_the_busy_wire(sections: &[AttributeGroupReadOutcome]) -> bool {
    sections.contains(&AttributeGroupReadOutcome::ContendedAbort)
        && sections.iter().all(|o| {
            matches!(
                o,
                AttributeGroupReadOutcome::NotRequested
                    | AttributeGroupReadOutcome::Success
                    | AttributeGroupReadOutcome::ContendedAbort
                    | AttributeGroupReadOutcome::NotAttempted
            )
        })
}

fn requeue_target(state: &mut PollerState, target: PollTarget) {
    match target.purpose {
        ReadPurpose::Cycle => state.queue.push_back(target),
        ReadPurpose::PowerCycleSweep if state.power_cycles.owes(target.adapter_id, target.short_address) => {
            state.sweep_queue.push_back(target);
        }
        ReadPurpose::PowerCycleSweep => {}
        ReadPurpose::Settle { .. } => queue_settle_read(state, target),
    }
}

fn failure_cooldown(interval_ms: u32) -> Duration {
    Duration::from_millis(u64::from(interval_ms) * u64::from(COOLDOWN_MULTIPLE))
}

fn fail_device(state: &mut PollerState, counters: &PollerCounters, adapter_id: u8, short_address: u8) {
    state.cooldown.insert(
        (adapter_id, short_address),
        DeviceCooldown {
            until: Instant::now() + failure_cooldown(state.settings.interval_ms),
            absent_strikes: 0,
        },
    );
    counters.reads_failed.fetch_add(1, Ordering::Relaxed);
    counters.device_cooldowns.fetch_add(1, Ordering::Relaxed);
}

fn cool_absent_device(state: &mut PollerState, counters: &PollerCounters, adapter_id: u8, short_address: u8) {
    let entry = state
        .cooldown
        .entry((adapter_id, short_address))
        .or_insert(DeviceCooldown {
            until: Instant::now(),
            absent_strikes: 0,
        });
    entry.absent_strikes = entry.absent_strikes.saturating_add(1);
    let cooldown_ms = u64::from(state.settings.interval_ms)
        * u64::from(absent_cooldown_multiple(entry.absent_strikes));
    entry.until = Instant::now() + Duration::from_millis(cooldown_ms);
    counters.reads_absent.fetch_add(1, Ordering::Relaxed);
    counters.device_cooldowns.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::{
        ButtonAnswer, DaliLevelTransitionAppliedEvent, DaliTargetScope, LevelTransition, RuntimeSource,
    };
    use dali2rust_test_support::{try_wait_until, ActiveRole, RunningOperation, WatchedButtons};

    fn outcomes(identity: AttributeGroupReadOutcome) -> DaliAttributeReadOutcomesEvent {
        let unrequested = AttributeGroupReadOutcome::NotRequested;
        DaliAttributeReadOutcomesEvent {
            registry_adapter_id: 0,
            short_address: 0,
            identity,
            runtime_status: unrequested,
            common_102: unrequested,
            dt8_color: unrequested,
            dt6_led: unrequested,
            dt7_switching: unrequested,
            groups: unrequested,
            scenes: unrequested,
            extended: unrequested,
            memory_banks: unrequested,
            scene_colours: unrequested,
            fade_running: false,
        }
    }

    #[test]
    fn an_absent_device_is_its_own_verdict_not_a_generic_failure() {
        assert_eq!(
            read_verdict(&outcomes(AttributeGroupReadOutcome::DeviceAbsent)),
            ReadVerdict::Absent
        );
        assert_eq!(
            read_verdict(&outcomes(AttributeGroupReadOutcome::Success)),
            ReadVerdict::Completed
        );
        assert_eq!(
            read_verdict(&outcomes(AttributeGroupReadOutcome::Preempted)),
            ReadVerdict::Preempted,
            "a yield is still not a device fault"
        );
        assert_eq!(
            read_verdict(&outcomes(AttributeGroupReadOutcome::TransportAbort)),
            ReadVerdict::Failed,
            "a transport abort keeps the flat failure cooldown"
        );
        assert_eq!(read_verdict(&outcomes(AttributeGroupReadOutcome::ContendedAbort)), ReadVerdict::Contended);
    }

    #[test]
    fn a_read_is_lost_to_the_busy_wire_only_when_nothing_else_failed() {
        let mut contended = outcomes(AttributeGroupReadOutcome::ContendedAbort);
        contended.runtime_status = AttributeGroupReadOutcome::NotAttempted;
        assert_eq!(read_verdict(&contended), ReadVerdict::Contended, "what the abort left unread is the wire's too");
        let mut mixed = outcomes(AttributeGroupReadOutcome::ContendedAbort);
        mixed.runtime_status = AttributeGroupReadOutcome::TransportAbort;
        assert_eq!(read_verdict(&mixed), ReadVerdict::Failed);
        assert_eq!(
            read_verdict(&outcomes(AttributeGroupReadOutcome::NotAttempted)),
            ReadVerdict::Failed,
            "a read never started without a contended abort is no busy wire"
        );
    }

    #[test]
    fn scene_colours_are_never_polled_whatever_the_settings_hold() {
        let settings = PollerSettingsView {
            enabled: true,
            interval_ms: 5_000,
            attribute_groups_mask: DaliAttributeGroup::RuntimeStatus.mask_bit()
                | DaliAttributeGroup::SceneColours.mask_bit(),
            include_dt8_color: true,
            include_energy: false,
            include_diagnostics: false,
            skip_unbound_virtual_lamps: true,
            power_cycle_watch: false,
            button_watch: true,
        };
        let target = PollTargetView {
            short_address: 3,
            is_dt8: true,
            is_dt6: false,
            declares_energy: false,
            declares_diagnostics: false,
            declares_switching: false,
            dali_groups: 0,
            last_active_level_known: true,
            level_limits_known: true,
        };
        let mask = groups_mask_for(&settings, &target);
        assert_eq!(mask & DaliAttributeGroup::SceneColours.mask_bit(), 0);
        assert_ne!(mask & DaliAttributeGroup::RuntimeStatus.mask_bit(), 0);
        assert_ne!(mask & DaliAttributeGroup::Dt8Color.mask_bit(), 0);
    }

    #[test]
    fn a_failed_read_rests_the_device_for_three_whole_intervals() {
        assert_eq!(failure_cooldown(200), Duration::from_millis(600));
        assert_eq!(failure_cooldown(1_000), Duration::from_millis(3_000));
    }

    #[test]
    fn absent_cooldown_escalates_and_caps() {
        assert_eq!(absent_cooldown_multiple(1), 3);
        assert_eq!(absent_cooldown_multiple(2), 6);
        assert_eq!(absent_cooldown_multiple(3), 12);
        assert_eq!(absent_cooldown_multiple(4), 12, "capped, not unbounded");
        assert_eq!(absent_cooldown_multiple(u8::MAX), 12);
    }

    fn test_state() -> PollerState {
        PollerState::boot(PollerSettingsView {
            enabled: true,
            interval_ms: 100,
            attribute_groups_mask: 0,
            include_dt8_color: false,
            include_energy: false,
            include_diagnostics: false,
            skip_unbound_virtual_lamps: false,
            power_cycle_watch: false,
            button_watch: true,
        })
    }

    #[test]
    fn success_removes_the_cooldown_entry_and_its_strikes() {
        let mut state = test_state();
        let counters = PollerCounters::default();
        cool_absent_device(&mut state, &counters, 0, 7);
        cool_absent_device(&mut state, &counters, 0, 7);
        assert_eq!(state.cooldown[&(0, 7)].absent_strikes, 2);

        state.cooldown.remove(&(0, 7));
        assert!(state.cooldown.is_empty());
        cool_absent_device(&mut state, &counters, 0, 7);
        assert_eq!(
            state.cooldown[&(0, 7)].absent_strikes, 1,
            "strikes restart from scratch after a success"
        );
        assert_eq!(counters.reads_absent.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn delisted_devices_lose_their_cooldown_but_listed_keep_strikes() {
        let mut state = test_state();
        let counters = PollerCounters::default();
        cool_absent_device(&mut state, &counters, 0, 7);
        cool_absent_device(&mut state, &counters, 0, 9);
        let listed: std::collections::HashSet<(u8, u8)> = [(0u8, 9u8)].into_iter().collect();
        prune_delisted_device_state(&mut state, &listed);
        assert!(!state.cooldown.contains_key(&(0, 7)), "delisted -> forgotten");
        assert_eq!(
            state.cooldown[&(0, 9)].absent_strikes, 1,
            "still listed -> strike memory survives (lapse-pruning would erase it)"
        );
    }

    use std::sync::atomic::AtomicBool;

    use crate::runtime::power_cycle::{RESWEEP_AFTER_YES, SWEEP_READ_ATTEMPTS};

    use dali2rust_bus::{BusConfig, BusHost};
    use dali2rust_domain::registry::{PollTargetReadPort, PollTargetSelection, PollerSettingsReadPort};

    struct NullPort;

    impl PollTargetReadPort for NullPort {
        fn list_poll_targets(&self, _adapter_id: u8) -> PollTargetSelection {
            PollTargetSelection { targets: Vec::new(), excluded_unbound: 0, adapter_enabled: true }
        }

        fn may_be_read(&self, _adapter_id: u8, _short_address: u8) -> bool {
            true
        }
    }

    impl PollerSettingsReadPort for NullPort {
        fn poller_settings_view(&self) -> PollerSettingsView {
            test_state().settings
        }
    }

    struct TestDeps {
        deps: PollerWiring,
        _host: BusHost,
    }

    fn test_deps() -> TestDeps {
        test_deps_on(Arc::new(NullPort))
    }

    fn test_deps_on(read_port: Arc<dyn PollerReadPort>) -> TestDeps {
        let (_host, publisher, ()) = BusHost::spawn(BusConfig::default(), |_| ());
        let deps = PollerWiring {
            role: Arc::new(ActiveRole),
            publisher,
            read_port,
            buttons: Arc::new(WatchedButtons::default()),
            operations: Arc::new(RunningOperation::default()),
            correlation: Arc::new(CorrelationIdAllocator::new()),
            bus_id: BusId::default(),
            adapter_count: 1,
            counters: Arc::new(PollerCounters::default()),
            interactive: Arc::new(dali2rust_platform::dali::WireActivity::new()),
            hold: Arc::new(dali2rust_platform::firmware::MaintenanceHold::new()),
            transfer: Arc::default(),
            config: PollerConfig::default(),
        };
        TestDeps { deps, _host }
    }

    fn poll_target(short_address: u8) -> PollTarget {
        PollTarget {
            adapter_id: 0,
            short_address,
            groups_mask: 0,
            memory_banks: MemoryBankReadPreset::None,
            purpose: ReadPurpose::Cycle,
        }
    }

    struct QuiescentRole;

    impl dali2rust_domain::registry::DaliSettingsReadPort for QuiescentRole {
        fn dali_settings_view(&self) -> dali2rust_domain::registry::DaliSettingsView {
            ActiveRole.dali_settings_view()
        }

        fn quiescent_remaining_ms(&self) -> Option<u32> {
            Some(1)
        }
    }

    #[test]
    fn another_controller_s_quiescent_mode_parks_every_background_read_without_failing_it() {
        let mut t = test_deps();
        t.deps.role = Arc::new(QuiescentRole);
        let mut state = test_state();
        state.queue.push_back(poll_target(9));
        state.probe_due.push_back(0);
        pump_queue(&mut state, &t.deps);
        assert!(state.outstanding.is_none() && state.pending_probe.is_none(), "nothing is published");
        assert_eq!((state.queue.len(), state.probe_due.len()), (1, 1), "and nothing is dropped");
        assert_eq!(t.deps.counters.reads_published.load(Ordering::Relaxed), 0);
        assert_eq!(t.deps.counters.reads_failed.load(Ordering::Relaxed), 0);
        t.deps.role = Arc::new(ActiveRole);
        pump_queue(&mut state, &t.deps);
        assert!(state.outstanding.is_some(), "the parked read goes out once quiescent mode ends");
        assert!(state.pending_probe.is_some(), "and so does the parked probe");
    }

    fn ended(correlation_id: u64, code: ErrorCode, cause: &str) -> ConfirmationEnvelope {
        dali2rust_contracts::bus::build_confirmation_envelope_with_product_error(
            correlation_id,
            DeliveryStatus::ExecutionFailed,
            0,
            SOURCE_ID_UNSPECIFIED,
            Some((code, cause)),
        )
    }

    #[test]
    fn a_read_a_gate_refused_in_flight_goes_out_again_once_the_gate_opens() {
        let t = test_deps();
        let mut state = test_state();
        publish_read(&mut state, &t.deps, poll_target(9));
        let corr = state.outstanding.expect("armed read").correlation_id;
        end_read_without_outcome(&mut state, &t.deps, &ended(corr, ErrorCode::Conflict, "controller_quiescent"));
        assert!(state.outstanding.is_none(), "the slot is free at once, not after the abandon TTL");
        assert_eq!(state.queue.front().map(|t| t.short_address), Some(9), "and the target waits its turn");
        assert_eq!(t.deps.counters.skipped_inbox_full.load(Ordering::Relaxed), 0, "a refusal is not a full inbox");
        pump_queue(&mut state, &t.deps);
        assert_eq!(t.deps.counters.duty_deferred.load(Ordering::Relaxed), 0, "nothing reached the wire, so nothing buys rest");
        assert_eq!(state.outstanding.map(|o| o.target.short_address), Some(9));
    }

    #[test]
    fn a_settle_read_refused_as_passive_waits_for_the_role_and_goes_out_with_it() {
        let mut t = test_deps();
        let mut state = test_state();
        publish_read(&mut state, &t.deps, PollTarget { purpose: FIRST_SETTLE_READ, ..poll_target(9) });
        let corr = state.outstanding.expect("armed read").correlation_id;
        t.deps.role = Arc::new(PassiveRole);
        end_read_without_outcome(&mut state, &t.deps, &ended(corr, ErrorCode::Conflict, "controller_passive"));
        pump_queue(&mut state, &t.deps);
        assert!(state.outstanding.is_none(), "a passive controller puts nothing on the wire");
        t.deps.role = Arc::new(ActiveRole);
        pump_queue(&mut state, &t.deps);
        assert_eq!(state.outstanding.map(|read| read.target.short_address), Some(9));
    }

    #[test]
    fn a_gear_that_never_ends_its_fade_is_not_read_for_ever() {
        for (fading_for, read_again) in [(LONGEST_FADE_TIME / 2, true), (LONGEST_FADE_TIME, false)] {
            let mut state = test_state();
            let since = Instant::now().checked_sub(fading_for).expect("the clock runs longer than a fade");
            let purpose = ReadPurpose::Settle { contended: 0, fading_since: Some(since) };
            read_again_while_the_fade_runs(&mut state, PollTarget { purpose, ..poll_target(9) }, true);
            let queued: Vec<_> = state.sweep_queue.iter().map(|target| target.purpose).collect();
            let kept: &[ReadPurpose] = if read_again { &[purpose] } else { &[] };
            assert_eq!(queued, kept, "the fade is timed from the first read that saw it, {fading_for:?} ago");
        }
    }

    fn dimmed_again(state: &mut PollerState, deps: &PollerWiring) {
        let applied = DaliLevelTransitionAppliedEvent {
            registry_adapter_id: 0,
            scope: DaliTargetScope::Short,
            virtual_lamp_id: None,
            short_address: Some(9),
            group_id: None,
            transition: LevelTransition::Up,
            source: RuntimeSource::Api,
            applied_at_mono_ms: 0,
            hold_hcl: false,
        };
        queue_settle_reads(state, deps, moved_by_us(&applied));
    }

    #[test]
    fn a_fresh_move_starts_the_fade_of_the_read_its_gear_already_owes_anew() {
        let t = test_deps();
        let since = Instant::now().checked_sub(LONGEST_FADE_TIME).expect("the clock runs longer than a fade");
        let late = ReadPurpose::Settle { contended: 2, fading_since: Some(since) };
        let mut state = test_state();
        queue_settle_read(&mut state, PollTarget { purpose: late, ..poll_target(9) });
        dimmed_again(&mut state, &t.deps);
        let purposes = |state: &PollerState| state.sweep_queue.iter().map(|target| target.purpose).collect::<Vec<_>>();
        assert_eq!(purposes(&state), [FIRST_SETTLE_READ], "one read, and all of the new fade ahead of it");
        requeue_target(&mut state, PollTarget { purpose: late, ..poll_target(9) });
        assert_eq!(purposes(&state), [FIRST_SETTLE_READ], "a read on its way back takes nothing from the newer one");
    }

    #[test]
    fn a_settle_read_kept_while_passive_goes_to_no_forgotten_gear_and_no_disabled_adapter() {
        let ports: [(Arc<dyn PollerReadPort>, Option<u8>); 3] = [
            (Arc::new(ListsGears(&[1])), Some(1)),
            (Arc::new(ListsGears(&[2])), None),
            (Arc::new(TwoAdapters { zero_enabled: AtomicBool::new(false) }), None),
        ];
        for (port, read) in ports {
            let mut t = test_deps();
            t.deps.role = Arc::new(PassiveRole);
            let mut state = test_state();
            state.settings.enabled = false;
            queue_settle_read(&mut state, PollTarget { purpose: FIRST_SETTLE_READ, ..poll_target(1) });
            pump_queue(&mut state, &t.deps);
            assert_eq!(state.sweep_queue.len(), 1, "a passive controller keeps what it owes");
            (t.deps.role, t.deps.read_port) = (Arc::new(ActiveRole), port);
            pump_queue(&mut state, &t.deps);
            assert_eq!(state.outstanding.map(|out| out.target.short_address), read);
            assert!(state.sweep_queue.is_empty());
        }
    }

    #[test]
    fn a_read_that_reached_the_wire_waits_for_its_outcome() {
        let t = test_deps();
        let mut state = test_state();
        publish_read(&mut state, &t.deps, poll_target(9));
        let corr = state.outstanding.expect("armed read").correlation_id;
        end_read_without_outcome(&mut state, &t.deps, &ended(corr, ErrorCode::OperationFailed, "cause"));
        assert_eq!(state.outstanding.map(|o| o.correlation_id), Some(corr));
        assert!(state.queue.is_empty());
    }

    #[test]
    fn a_read_refused_for_a_lasting_cause_frees_its_slot_and_waits_for_the_next_cycle() {
        for cause in ["adapter_disabled", "controller_passive"] {
            let t = test_deps();
            let mut state = test_state();
            publish_read(&mut state, &t.deps, poll_target(9));
            let corr = state.outstanding.expect("armed read").correlation_id;
            end_read_without_outcome(&mut state, &t.deps, &ended(corr, ErrorCode::Conflict, cause));
            assert!(state.outstanding.is_none(), "{cause}: the slot is free at once");
            assert!(state.queue.is_empty(), "{cause}: the read is not sent again into the same refusal");
        }
    }

    #[test]
    fn an_armed_read_or_probe_outlives_a_commissioning_bracket() {
        let t = test_deps();
        let mut state = test_state();
        publish_read(&mut state, &t.deps, poll_target(9));
        let o = state.outstanding.expect("armed read");
        assert!(
            o.deadline.duration_since(o.published_at) >= Duration::from_secs(15 * 60),
            "the slot must outlive the longest legal queue wait (ADR-013: Never granularity, ~15 min)"
        );
        state.probe_due.push_back(0);
        publish_health_probe(&mut state, &t.deps);
        let p = state.pending_probe.expect("armed probe");
        assert!(
            p.deadline.duration_since(p.published_at) >= Duration::from_secs(15 * 60),
            "the probe rides the same queue and is parked by the same brackets"
        );
    }

    #[test]
    fn a_late_outcome_for_an_abandoned_read_still_charges_wire_time() {
        let t = test_deps();
        let mut state = test_state();
        publish_read(&mut state, &t.deps, poll_target(9));
        let corr = state.outstanding.expect("armed").correlation_id;
        {
            let o = state.outstanding.as_mut().expect("armed");
            o.published_at = Instant::now() - Duration::from_secs(10);
            o.deadline = Instant::now() - Duration::from_millis(1);
        }
        sweep_stale(&mut state, &t.deps);
        assert!(state.outstanding.is_none(), "the leak guard still frees the slot");
        assert_eq!(t.deps.counters.outstanding_expired.load(Ordering::Relaxed), 1);

        let before = Instant::now();
        complete_read(&mut state, &t.deps, corr, &outcomes(AttributeGroupReadOutcome::Success));
        assert!(
            state.rest_until >= before + Duration::from_secs(20),
            "a ~10 s read owes ~3x itself in rest even when it outlived the guard"
        );
        assert_eq!(
            t.deps.counters.reads_completed.load(Ordering::Relaxed),
            0,
            "already accounted as expired: the late outcome settles the bill, not the ledger"
        );
    }

    fn gear_view(short_address: u8) -> PollTargetView {
        PollTargetView {
            short_address,
            is_dt8: false,
            is_dt6: false,
            declares_energy: false,
            declares_diagnostics: false,
            declares_switching: false,
            dali_groups: 0,
            last_active_level_known: true,
            level_limits_known: true,
        }
    }

    struct ListsGears(&'static [u8]);

    impl PollTargetReadPort for ListsGears {
        fn list_poll_targets(&self, _adapter_id: u8) -> PollTargetSelection {
            let targets = self.0.iter().map(|short| gear_view(*short)).collect();
            PollTargetSelection { targets, excluded_unbound: 0, adapter_enabled: true }
        }

        fn may_be_read(&self, _adapter_id: u8, short_address: u8) -> bool {
            self.0.contains(&short_address)
        }
    }

    impl PollerSettingsReadPort for ListsGears {
        fn poller_settings_view(&self) -> PollerSettingsView {
            watch_state().settings
        }
    }

    fn watch_state() -> PollerState {
        let mut state = test_state();
        state.settings.power_cycle_watch = true;
        state
    }

    fn power_cycle_yes(state: &mut PollerState, deps: &PollerWiring) {
        power_cycle_answer(state, deps, 0, true);
    }

    fn power_cycle_answer(state: &mut PollerState, deps: &PollerWiring, adapter: u8, seen: bool) {
        record_health_probe(state, deps, 0, &health_answer(adapter, seen));
    }

    fn health_answer(adapter: u8, seen: bool) -> DaliBusHealthProbedEvent {
        DaliBusHealthProbedEvent {
            registry_adapter_id: adapter,
            control_answered: true,
            lamp_failure: BusHealthVerdict::Clear,
            power_cycle_seen: seen,
        }
    }

    struct PassiveRole;

    impl dali2rust_domain::registry::DaliSettingsReadPort for PassiveRole {
        fn dali_settings_view(&self) -> dali2rust_domain::registry::DaliSettingsView {
            dali2rust_domain::registry::DaliSettingsView { application_active: false, ..ActiveRole.dali_settings_view() }
        }
    }

    #[test]
    fn going_passive_between_cycle_and_dispatch_retires_the_queued_work() {
        let mut t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        start_cycle(&mut state, &t.deps);
        power_cycle_yes(&mut state, &t.deps);
        assert!(probe_ready(&state) && read_ready(&state) && state.power_cycles.owes(0, 1));
        t.deps.role = Arc::new(PassiveRole);
        pump_queue(&mut state, &t.deps);
        assert!(state.outstanding.is_none() && state.pending_probe.is_none());
        assert!(state.queue.is_empty() && state.sweep_queue.is_empty() && state.probe_due.is_empty());
        assert!(!state.power_cycles.owes(0, 1));
        t.deps.role = Arc::new(ActiveRole);
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(sweeps(&t.deps), 2, "the first YES after resuming starts a fresh sweep");
    }

    #[test]
    fn going_passive_retires_a_pending_probes_verdict_but_still_charges_the_wire() {
        for resume in [false, true] {
            let mut t = test_deps_on(Arc::new(ListsGears(&[1])));
            let mut state = watch_state();
            start_probe_round(&mut state, &t.deps);
            pump_queue(&mut state, &t.deps);
            let probe = state.pending_probe.as_mut().expect("probe in flight");
            probe.published_at = Instant::now() - Duration::from_secs(10);
            let corr = probe.correlation_id;
            t.deps.role = Arc::new(PassiveRole);
            if resume {
                pump_queue(&mut state, &t.deps);
                assert!(state.pending_probe.is_some(), "the in-flight probe still owns its slot");
                t.deps.role = Arc::new(ActiveRole);
            }
            record_health_probe(&mut state, &t.deps, corr, &health_answer(0, true));
            assert!(state.pending_probe.is_none() && state.rest_until > Instant::now());
            assert!(state.sweep_queue.is_empty() && !state.power_cycles.owes(0, 1));
            assert_eq!(sweeps(&t.deps), 0);
        }
    }

    #[test]
    fn maintenance_parks_settle_reads_even_with_the_cycle_and_watch_disabled() {
        let t = test_deps();
        let mut state = test_state();
        state.settings.enabled = false;
        let purpose = FIRST_SETTLE_READ;
        queue_settle_read(&mut state, PollTarget { purpose, ..poll_target(1) });
        for hold in [Arc::clone(&t.deps.hold), Arc::clone(&t.deps.transfer)] {
            hold.engage();
            pump_queue(&mut state, &t.deps);
            assert!(state.outstanding.is_none());
            hold.release();
        }
        pump_queue(&mut state, &t.deps);
        assert_eq!(state.outstanding.map(|read| read.target.purpose), Some(purpose));
    }

    #[test]
    fn a_no_retires_only_the_answering_adapters_unsent_sweep_reads() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        power_cycle_answer(&mut state, &t.deps, 1, true);
        let settle = FIRST_SETTLE_READ;
        queue_settle_read(&mut state, PollTarget { purpose: settle, ..poll_target(1) });

        power_cycle_answer(&mut state, &t.deps, 0, false);
        let queued: Vec<_> = state.sweep_queue.iter().map(|t| (t.adapter_id, t.purpose)).collect();
        assert_eq!(queued, [(1, ReadPurpose::PowerCycleSweep), (0, settle)]);
    }

    #[test]
    fn a_follow_up_yes_retires_delisted_gear_before_its_sweep_read_can_start() {
        let mut t = test_deps_on(Arc::new(ListsGears(&[1, 2])));
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        t.deps.read_port = Arc::new(ListsGears(&[2, 3]));
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(read_the_next_sweep_target(&mut state, &t.deps, AttributeGroupReadOutcome::Success), 2);
        assert!(state.sweep_queue.is_empty(), "the original sweep owes neither 1 nor 3");
    }

    #[test]
    fn a_sweep_read_the_guard_expired_waits_for_the_next_yes_not_for_the_next_slot() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        let target = state.sweep_queue.pop_front().expect("the YES queues gear 1");
        publish_read(&mut state, &t.deps, target);
        state.outstanding.as_mut().expect("in flight").deadline = Instant::now() - Duration::from_millis(1);
        sweep_stale(&mut state, &t.deps);
        assert_eq!(t.deps.counters.outstanding_expired.load(Ordering::Relaxed), 1);
        assert!(
            state.sweep_queue.is_empty(),
            "a read nobody answered is not retried at once, where it could hold the slot for another guard"
        );
        power_cycle_yes(&mut state, &t.deps);
        let owed: Vec<u8> = state.sweep_queue.iter().map(|target| target.short_address).collect();
        assert_eq!(owed, vec![1], "the gear is still owed, so the next YES reads it");
        assert_eq!(t.deps.counters.sweeps.load(Ordering::Relaxed), 1, "the same sweep");
    }

    struct TwoAdapters {
        zero_enabled: AtomicBool,
    }

    impl PollTargetReadPort for TwoAdapters {
        fn list_poll_targets(&self, adapter_id: u8) -> PollTargetSelection {
            let enabled = adapter_id != 0 || self.zero_enabled.load(Ordering::Relaxed);
            let targets = if enabled { vec![gear_view(1)] } else { Vec::new() };
            PollTargetSelection { targets, excluded_unbound: 0, adapter_enabled: enabled }
        }

        fn may_be_read(&self, adapter_id: u8, short_address: u8) -> bool {
            self.list_poll_targets(adapter_id).targets.iter().any(|gear| gear.short_address == short_address)
        }
    }

    impl PollerSettingsReadPort for TwoAdapters {
        fn poller_settings_view(&self) -> PollerSettingsView {
            test_state().settings
        }
    }

    fn pump_after_rest(state: &mut PollerState, deps: &PollerWiring) -> Option<u8> {
        state.rest_until = Instant::now();
        pump_queue(state, deps);
        state.outstanding.map(|o| o.target.adapter_id)
    }

    #[test]
    fn a_cycle_read_the_guard_expired_waits_for_the_next_cycle_not_for_the_next_slot() {
        let port = Arc::new(TwoAdapters { zero_enabled: AtomicBool::new(true) });
        let mut t = test_deps_on(Arc::clone(&port) as Arc<dyn PollerReadPort>);
        t.deps.adapter_count = 2;
        let mut state = test_state();
        start_cycle(&mut state, &t.deps);
        assert_eq!(pump_after_rest(&mut state, &t.deps), Some(0));
        port.zero_enabled.store(false, Ordering::Relaxed);
        state.outstanding.as_mut().expect("in flight").deadline = Instant::now() - Duration::from_millis(1);
        sweep_stale(&mut state, &t.deps);
        assert_eq!(pump_after_rest(&mut state, &t.deps), Some(1));
        let corr = state.outstanding.expect("adapter 1 in flight").correlation_id;
        complete_read(&mut state, &t.deps, corr, &outcomes(AttributeGroupReadOutcome::Success));
        assert_eq!(
            pump_after_rest(&mut state, &t.deps),
            None,
            "a read nobody answered is not retried in this cycle, where a disabled adapter's read would take the slot back after every guard"
        );
        port.zero_enabled.store(true, Ordering::Relaxed);
        start_cycle(&mut state, &t.deps);
        let listed: Vec<u8> = state.queue.iter().map(|target| target.adapter_id).collect();
        assert_eq!(listed, vec![0, 1], "the next cycle lists it again, in its turn after the cursor");
    }

    fn preempt_the_sweep_read_in_flight(state: &mut PollerState, deps: &PollerWiring) {
        let target = state.sweep_queue.pop_front().expect("a sweep read to publish");
        publish_read(state, deps, target);
        let corr = state.outstanding.expect("in flight").correlation_id;
        complete_read(state, deps, corr, &outcomes(AttributeGroupReadOutcome::Preempted));
    }

    #[test]
    fn a_preempted_sweep_read_returns_only_while_the_watch_still_owes_its_target() {
        let port = Arc::new(TwoAdapters { zero_enabled: AtomicBool::new(true) });
        let t = test_deps_on(Arc::clone(&port) as Arc<dyn PollerReadPort>);
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        preempt_the_sweep_read_in_flight(&mut state, &t.deps);
        assert_eq!(state.sweep_queue.len(), 1, "an owed target yields to the operator and goes back to the sweep");
        let target = state.sweep_queue.pop_front().expect("owed");
        publish_read(&mut state, &t.deps, target);
        let corr = state.outstanding.expect("in flight").correlation_id;
        port.zero_enabled.store(false, Ordering::Relaxed);
        start_probe_round(&mut state, &t.deps);
        complete_read(&mut state, &t.deps, corr, &outcomes(AttributeGroupReadOutcome::Preempted));
        assert!(
            state.sweep_queue.is_empty(),
            "the round dropped the disabled adapter, so its preempted read is not put back to hold the slot for a guard"
        );
        assert_eq!(pump_after_rest(&mut state, &t.deps), None);
    }

    #[test]
    fn a_preempted_sweep_read_after_a_no_is_not_requeued() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        let target = state.sweep_queue.pop_front().expect("the YES queues gear 1");
        publish_read(&mut state, &t.deps, target);
        let corr = state.outstanding.expect("in flight").correlation_id;
        power_cycle_answer(&mut state, &t.deps, 0, false);
        complete_read(&mut state, &t.deps, corr, &outcomes(AttributeGroupReadOutcome::Preempted));
        assert!(state.sweep_queue.is_empty(), "a NO ended the sweep: no gear's bit is set to read");
    }

    fn read_the_next_sweep_target(state: &mut PollerState, deps: &PollerWiring, outcome: AttributeGroupReadOutcome) -> u8 {
        let target = state.sweep_queue.pop_front().expect("a sweep target");
        let corr = deps.correlation.next_id();
        hold_published_read(state, deps, corr, target);
        complete_read(state, deps, corr, &outcomes(outcome));
        target.short_address
    }

    fn sweeps(deps: &PollerWiring) -> u32 {
        deps.counters.sweeps.load(Ordering::Relaxed)
    }

    #[test]
    fn a_target_whose_sweep_reads_keep_failing_leaves_the_sweep_to_the_hold_off() {
        let t = test_deps_on(Arc::new(ListsGears(&[1, 2])));
        let mut state = watch_state();
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(read_the_next_sweep_target(&mut state, &t.deps, AttributeGroupReadOutcome::TransportAbort), 1);
        assert_eq!(read_the_next_sweep_target(&mut state, &t.deps, AttributeGroupReadOutcome::Success), 2);
        for _ in 0..RESWEEP_AFTER_YES * 2 {
            power_cycle_yes(&mut state, &t.deps);
            if sweeps(&t.deps) > 1 {
                break;
            }
            if !state.sweep_queue.is_empty() {
                assert_eq!(read_the_next_sweep_target(&mut state, &t.deps, AttributeGroupReadOutcome::TransportAbort), 1);
            }
        }
        assert_eq!(
            sweeps(&t.deps),
            2,
            "gear 1 left the sweep after its failed reads, so the hold-off ran out and a new cycle of gear 2 is swept"
        );
        let owed: Vec<u8> = state.sweep_queue.iter().map(|target| target.short_address).collect();
        assert_eq!(owed, vec![1, 2], "the fresh sweep asks gear 1 again too");
    }

    #[test]
    fn a_sweep_read_the_busy_wire_aborted_says_nothing_about_the_gear() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        for _ in 0..SWEEP_READ_ATTEMPTS {
            power_cycle_yes(&mut state, &t.deps);
            assert_eq!(read_the_next_sweep_target(&mut state, &t.deps, AttributeGroupReadOutcome::ContendedAbort), 1);
        }
        power_cycle_yes(&mut state, &t.deps);
        let owed: Vec<u8> = state.sweep_queue.iter().map(|target| target.short_address).collect();
        assert_eq!(owed, vec![1], "a contended abort is the wire's, like a preemption, so the gear stays owed");
        assert_eq!(
            t.deps.counters.reads_failed.load(Ordering::Relaxed),
            u32::from(SWEEP_READ_ATTEMPTS),
            "it is still a failed read with its cooldown"
        );
    }

    #[test]
    fn a_sweep_read_the_guard_expires_counts_as_a_failed_one() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = watch_state();
        for _ in 0..SWEEP_READ_ATTEMPTS {
            power_cycle_yes(&mut state, &t.deps);
            let target = state.sweep_queue.pop_front().expect("gear 1 is still owed");
            hold_published_read(&mut state, &t.deps, t.deps.correlation.next_id(), target);
            state.outstanding.as_mut().expect("in flight").deadline = Instant::now() - Duration::from_millis(1);
            sweep_stale(&mut state, &t.deps);
        }
        power_cycle_yes(&mut state, &t.deps);
        assert!(state.sweep_queue.is_empty(), "a read that never returns leaves the sweep like one that keeps failing");
    }

    fn cycle_state() -> PollerState {
        let mut state = watch_state();
        state.settings.attribute_groups_mask = DaliAttributeGroup::RuntimeStatus.mask_bit();
        state.settings.interval_ms = 60_000;
        state
    }

    fn cycle_lists(state: &mut PollerState, deps: &PollerWiring) -> Vec<u8> {
        start_cycle(state, deps);
        state.queue.iter().map(|target| target.short_address).collect()
    }

    #[test]
    fn a_yes_that_is_news_lets_the_cycle_read_a_gear_it_saw_absent_through_the_outage() {
        let t = test_deps_on(Arc::new(ListsGears(&[1, 2])));
        let mut state = cycle_state();
        for _ in 0..ABSENT_COOLDOWN_MULTIPLES.len() {
            cool_absent_device(&mut state, &t.deps.counters, 0, 1);
        }
        fail_device(&mut state, &t.deps.counters, 0, 2);
        assert!(cycle_lists(&mut state, &t.deps).is_empty(), "gear 1 cools for twelve intervals, gear 2 for three");
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(
            cycle_lists(&mut state, &t.deps),
            vec![1],
            "the YES says the outage is over, so the absent cooldown is stale; a failed read's cooldown is not about absence"
        );
        assert!(state.sweep_queue.is_empty() && sweeps(&t.deps) == 0, "the cycle reads the status, so nothing is swept");
        cool_absent_device(&mut state, &t.deps.counters, 0, 1);
        for answer in 1..RESWEEP_AFTER_YES {
            power_cycle_yes(&mut state, &t.deps);
            assert!(
                cycle_lists(&mut state, &t.deps).is_empty(),
                "standing YES number {answer} is not news, so the absent cooldown holds"
            );
        }
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(cycle_lists(&mut state, &t.deps), vec![1], "news again where a sweep would sweep again");
    }

    #[test]
    fn reloading_the_same_cycle_keeps_a_standing_yes_from_cancelling_absence_again() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = cycle_state();
        power_cycle_yes(&mut state, &t.deps);
        cool_absent_device(&mut state, &t.deps.counters, 0, 1);
        let same = state.settings;
        adopt_settings(&mut state, same);
        power_cycle_yes(&mut state, &t.deps);
        assert!(cycle_lists(&mut state, &t.deps).is_empty(), "the absent gear still cools");
        power_cycle_answer(&mut state, &t.deps, 0, false);
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(cycle_lists(&mut state, &t.deps), [1], "a NO rearms the watch");
    }

    #[test]
    fn a_poller_that_stops_reading_the_status_sweeps_at_the_first_yes() {
        let t = test_deps_on(Arc::new(ListsGears(&[1])));
        let mut state = cycle_state();
        power_cycle_yes(&mut state, &t.deps);
        let mut stopped = state.settings;
        stopped.enabled = false;
        adopt_settings(&mut state, stopped);
        power_cycle_yes(&mut state, &t.deps);
        assert_eq!(
            sweeps(&t.deps),
            1,
            "the hold-off the cycle began is not the sweep's: the cycle may not have read every gear yet"
        );
    }

    #[test]
    fn a_probe_refused_before_the_wire_owes_no_rest_and_one_that_reached_it_does() {
        let t = test_deps();
        for (code, reached_the_wire) in [
            (ErrorCode::Conflict, false),
            (ErrorCode::OperationFailed, true),
            (ErrorCode::Preempted, true),
        ] {
            let mut state = test_state();
            let probe = PendingProbe {
                correlation_id: 1,
                published_at: Instant::now() - Duration::from_secs(10),
                deadline: Instant::now() + OUTSTANDING_ABANDON_TTL,
                watch_power_cycles: false,
            };
            let ended = dali2rust_contracts::bus::build_confirmation_envelope_with_product_error(
                1,
                DeliveryStatus::ExecutionFailed,
                0,
                SOURCE_ID_UNSPECIFIED,
                Some((code, "cause")),
            );
            let before = Instant::now();
            end_probe_without_verdict(&mut state, &t.deps, &ended, probe);
            assert_eq!(
                state.rest_until >= before + Duration::from_secs(20),
                reached_the_wire,
                "{code:?}: only a probe that reached the wire buys rest; a gate's refusal sent nothing"
            );
        }
    }

    fn a_button_due(t: &mut TestDeps) -> PollerState {
        t.deps.buttons = Arc::new(WatchedButtons::at(&[5], Some(31)));
        let mut state = test_state();
        observe_buttons(&mut state.buttons, &t.deps);
        state
    }

    fn silence_of_the_button() -> Dali103ButtonStatusReadEvent {
        Dali103ButtonStatusReadEvent {
            registry_adapter_id: 0,
            short_address: 5,
            answer: ButtonAnswer::Silence,
            controllers_group: None,
        }
    }

    #[test]
    fn a_question_to_a_button_waits_for_the_operator_and_for_the_background_s_rest() {
        let mut t = test_deps();
        let mut state = a_button_due(&mut t);
        t.deps.interactive.note_activity();
        ask_a_due_button(&mut state, &t.deps);
        assert_eq!(state.buttons.asked_now(), None, "the operator is on the wire");
        t.deps.interactive = Arc::new(dali2rust_platform::dali::WireActivity::new());
        state.rest_until = Instant::now() + Duration::from_secs(30);
        ask_a_due_button(&mut state, &t.deps);
        assert_eq!(state.buttons.asked_now(), None, "the background rests");
        assert_eq!(t.deps.counters.interactive_deferred.load(Ordering::Relaxed), 1);
        assert_eq!(t.deps.counters.duty_deferred.load(Ordering::Relaxed), 1);
        state.rest_until = Instant::now();
        ask_a_due_button(&mut state, &t.deps);
        assert!(state.buttons.asked_now().is_some(), "put off, not dropped");
    }

    #[test]
    fn a_question_that_reached_the_wire_buys_rest_however_it_ended() {
        let long_ago = Duration::from_secs(10);
        let rests = |end: fn(&mut PollerState, &PollerWiring, u64)| {
            let mut t = test_deps();
            let mut state = a_button_due(&mut t);
            ask_a_due_button(&mut state, &t.deps);
            let corr = state.buttons.asked_now().expect("on the wire");
            state.buttons.asked_earlier(long_ago);
            let before = Instant::now();
            end(&mut state, &t.deps, corr);
            state.rest_until >= before + long_ago * 2
        };
        assert!(rests(|state, deps, corr| hear_a_button(state, deps, corr, &silence_of_the_button())));
        assert!(!rests(|state, deps, corr| hear_a_button(state, deps, corr + 1, &silence_of_the_button())));
        assert!(rests(|state, deps, corr| {
            state.buttons.asked_earlier(OUTSTANDING_ABANDON_TTL);
            sweep_stale(state, deps);
            assert_eq!(state.buttons.asked_now(), None, "given up");
            hear_a_button(state, deps, corr, &silence_of_the_button());
        }));
    }

    #[test]
    fn a_question_that_ended_without_an_answer_frees_its_slot_through_the_inbox() {
        let mut t = test_deps();
        let mut state = a_button_due(&mut t);
        ask_a_due_button(&mut state, &t.deps);
        let corr = state.buttons.asked_now().expect("on the wire");
        let (_host, publisher, conf_rx) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_confirmations(8));
        let preempted = BusFrame::confirmation(ended(corr, ErrorCode::Preempted, "preempted"));
        assert_eq!(publisher.try_publish(BusChannel::Confirmations, preempted), PublishResult::Queued);
        let freed = try_wait_until(
            || {
                drain_confirmations(&mut state, &t.deps, &conf_rx);
                state.buttons.asked_now().is_none()
            },
            Duration::from_secs(3),
        );
        assert!(freed, "the operator took the wire, and the button is asked again soon");
        assert!(!state.buttons.is_due(Instant::now()));
        assert!(state.buttons.is_due(Instant::now() + t.deps.config.buttons.retry));
    }

    #[test]
    fn a_question_refused_before_the_wire_owes_no_rest() {
        for (code, reached_the_wire) in [(ErrorCode::Conflict, false), (ErrorCode::Preempted, true)] {
            let mut state = test_state();
            let before = Instant::now();
            charge_a_lost_question(&mut state, &ended(1, code, "cause"), before - Duration::from_secs(10));
            assert_eq!(state.rest_until >= before + Duration::from_secs(20), reached_the_wire, "{code:?}");
        }
    }

    #[test]
    fn a_probe_ending_without_a_verdict_counts_in_exactly_one_part() {
        let refused = (1, 0);
        let no_verdict = (0, 1);
        for (status, error, expected) in [
            (DeliveryStatus::DeliveryRejected, None, refused),
            (DeliveryStatus::ExecutionFailed, Some(ErrorCode::Conflict), refused),
            (DeliveryStatus::ExecutionFailed, Some(ErrorCode::OperationFailed), no_verdict),
            (DeliveryStatus::ExecutionFailed, Some(ErrorCode::Preempted), no_verdict),
        ] {
            let t = test_deps();
            let mut state = test_state();
            let probe = PendingProbe {
                correlation_id: 1,
                published_at: Instant::now(),
                deadline: Instant::now() + OUTSTANDING_ABANDON_TTL,
                watch_power_cycles: false,
            };
            let ended = dali2rust_contracts::bus::build_confirmation_envelope_with_product_error(
                1,
                status,
                0,
                SOURCE_ID_UNSPECIFIED,
                error.map(|code| (code, "cause")),
            );
            end_probe_without_verdict(&mut state, &t.deps, &ended, probe);
            let counters = &t.deps.counters;
            let parts = (
                counters.health_probes_refused.load(Ordering::Relaxed),
                counters.health_probes_no_verdict.load(Ordering::Relaxed),
            );
            assert_eq!(parts, expected, "{status:?} {error:?}");
        }
    }

    #[test]
    fn a_late_probe_verdict_charges_once_and_counts_nowhere_twice() {
        let t = test_deps();
        let mut state = test_state();
        state.probe_due.push_back(0);
        publish_health_probe(&mut state, &t.deps);
        let corr = state.pending_probe.expect("armed").correlation_id;
        {
            let p = state.pending_probe.as_mut().expect("armed");
            p.published_at = Instant::now() - Duration::from_secs(10);
            p.deadline = Instant::now() - Duration::from_millis(1);
        }
        sweep_stale_probe(&mut state, &t.deps);
        assert_eq!(t.deps.counters.health_probes_expired.load(Ordering::Relaxed), 1);

        let before = Instant::now();
        let body = DaliBusHealthProbedEvent {
            registry_adapter_id: 0,
            control_answered: true,
            lamp_failure: BusHealthVerdict::Clear,
            power_cycle_seen: false,
        };
        record_health_probe(&mut state, &t.deps, corr, &body);
        assert!(
            state.rest_until >= before + Duration::from_secs(20),
            "the two frames were real wire time"
        );
        assert_eq!(
            t.deps.counters.health_probes_clear.load(Ordering::Relaxed),
            0,
            "expired + clear for one probe would double-count it"
        );
    }

    #[test]
    fn a_cheaper_later_charge_extends_rest_it_never_shortens_it() {
        let mut state = test_state();
        charge_wire_time(&mut state, Duration::from_secs(1));
        let standing = state.rest_until;
        charge_wire_time(&mut state, Duration::from_millis(1));
        assert!(
            state.rest_until >= standing,
            "a later, cheaper charge must not erase standing rest"
        );
    }

    #[test]
    fn a_charge_is_capped_at_the_guard_window_not_the_queue_wait() {
        let mut state = test_state();
        let now = Instant::now();
        charge_wire_time(&mut state, Duration::from_secs(600));
        assert!(
            state.rest_until <= now + Duration::from_secs(95),
            "3x the 30 s chargeable ceiling, never 3x a ten-minute park"
        );
    }

    #[test]
    fn a_delisted_device_loses_its_bank_read_memo_too() {
        let mut state = test_state();
        state
            .bank_reads
            .insert((0, 7, MemoryBankReadPreset::LuminaireData as u8), Instant::now());
        state
            .bank_reads
            .insert((0, 9, MemoryBankReadPreset::Power as u8), Instant::now());
        let listed: std::collections::HashSet<(u8, u8)> = [(0u8, 9u8)].into_iter().collect();
        prune_delisted_device_state(&mut state, &listed);
        assert!(
            !state
                .bank_reads
                .contains_key(&(0, 7, MemoryBankReadPreset::LuminaireData as u8)),
            "delisted -> the one-shot bank 207 memo resets with the device"
        );
        assert!(state
            .bank_reads
            .contains_key(&(0, 9, MemoryBankReadPreset::Power as u8)));
    }

    #[test]
    fn a_settings_change_cannot_shrink_the_period_below_the_floor() {
        let mut state = test_state();
        let mut settings = state.settings;
        settings.interval_ms = 0;
        adopt_settings(&mut state, settings);
        assert!(
            state.next_cycle.duration_since(state.last_cycle) >= Duration::from_millis(200),
            "the REST floor (200 ms) holds even for a crafted registry view"
        );
    }

    const FAR: Duration = Duration::from_secs(60);
    const REST: Duration = Duration::from_millis(300);

    fn resting_state(queued: bool, rest_from_now: Option<Duration>) -> PollerState {
        let mut state = test_state();
        let now = Instant::now();
        state.next_cycle = now + FAR;
        state.rest_until = rest_from_now.map_or(now - Duration::from_millis(1), |rest| now + rest);
        if queued {
            state.queue.push_back(poll_target(1));
        }
        state
    }

    #[test]
    fn a_due_read_wakes_the_worker_when_its_rest_ends() {
        let wait = next_wait(&resting_state(true, Some(REST)), None);
        assert!(wait <= REST && wait > REST / 2, "the rest is the deadline, not the heartbeat: {wait:?}");
    }

    #[test]
    fn a_rest_with_nothing_due_sets_no_wake_up() {
        let wait = next_wait(&resting_state(false, Some(REST)), None);
        assert_eq!(wait, MAX_IDLE_WAIT, "nothing is held back, so the heartbeat paces the worker");
    }

    #[test]
    fn a_due_read_past_its_rest_waits_on_the_heartbeat_not_a_spin() {
        let wait = next_wait(&resting_state(true, None), None);
        assert_eq!(wait, MAX_IDLE_WAIT, "a rest already over is no deadline; a gate holds the read");
    }

    #[test]
    fn a_due_probe_alone_wakes_the_worker_when_its_rest_ends() {
        let mut state = resting_state(false, Some(REST));
        state.probe_due.push_back(0);
        let wait = next_wait(&state, None);
        assert!(wait <= REST && wait > REST / 2, "a probe is due work too: {wait:?}");
    }

    #[test]
    fn a_rest_with_its_slots_taken_sets_no_wake_up() {
        let mut state = resting_state(true, Some(REST));
        state.probe_due.push_back(0);
        let now = Instant::now();
        state.outstanding = Some(Outstanding { correlation_id: 1, target: poll_target(2), published_at: now, deadline: now + FAR });
        state.pending_probe = Some(PendingProbe {
            correlation_id: 2,
            published_at: now,
            deadline: now + FAR,
            watch_power_cycles: false,
        });
        assert_eq!(next_wait(&state, None), MAX_IDLE_WAIT, "a read and a probe in flight wake the worker by their outcomes");
    }

    #[test]
    fn a_deadline_already_passed_backs_off_instead_of_spinning() {
        let past = Instant::now() - Duration::from_millis(1);
        assert_eq!(next_wait(&resting_state(false, None), Some(past)), MIN_IDLE_WAIT);
    }
}
