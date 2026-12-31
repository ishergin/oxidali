mod documents;
mod feeding;
mod indicators;
mod keys;
mod reports;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dali2rust_bus::{BusFrame, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_contracts::msg::{BusEventPayload, EventEnvelope};
use dali2rust_domain::key_actions::choice::HushedKeys;
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::rooms::night::NightReadPort;
use dali2rust_domain::rooms::RoomsReadPort;
use dali2rust_platform::liveness::{monotonic_ms, LivenessBeat};
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_rules_model::{InputDeviceRef, NameResolver, RuleCompiler};

use super::cluster_pending::PendingCluster;
use super::cluster_port::ClusterReader;
use super::engine::{Engine, EngineInput, Indicators};
use super::funnel::{news_for_a_question, FunnelState};
use super::recentring::Recentring;
use super::stats::{LatencyWindow, RulesEngineCells};
use super::store::RulesStore;
use super::world_port::RulesWorldPort;
use documents::Staging;
pub(crate) use reports::publish_signal;

pub const RULES_WORKER_REQUIRED_EVENTS: &[&str] = &["OperationWorkerSignalEvent", "KeyIndicatorChangedEvent"];

pub const RULES_WORKER_HANDLED_EVENTS: &[&str] = &[
    "DaliInputEventObservedEvent",
    "RuntimeStateChangedEvent",
    "DaliSceneRecalledEvent",
    "DaliInputDeviceLifecycleEvent",
    "DaliSettingsChangedEvent",
    "VirtualLampChangedEvent",
    "PhysicalDeviceChangedEvent",
    "GroupChangedEvent",
    "SceneChangedEvent",
    "InputDeviceChangedEvent",
    "RedundancyTransitionEvent",
    "DaliInputManualConfigEvent",
    "RegistrySliceReloadedEvent",
    "MqttRuleMessageEvent",
    "ClusterCommandHintEvent",
    "ClusterInputEventObservedEvent",
    "ClusterStateChangedEvent",
    "ButtonPortModeChangedEvent",
    "Dali103ButtonSettingsReadEvent",
    "DaliLampPowerReadEvent",
    "GroupMatrixChangedEvent",
    "ButtonPresenceChangedEvent",
    "Dali103ButtonStatusReadEvent",
    "KeyActionsChangedEvent",
    "NightChangedEvent",
];

#[derive(Debug, Default)]
pub struct RulesWorkerCounters {
    pub commits_applied: AtomicU32,
    pub commits_rejected: AtomicU32,
    pub enable_toggles: AtomicU32,
    pub hydrate_failed: AtomicU32,
    pub persist_failed: AtomicU32,
    pub ignored_commands: AtomicU32,
    pub effects_published: AtomicU32,
    pub effects_ingress_rejected: AtomicU32,
    pub effects_skipped_dark: AtomicU32,
    pub effects_unbound: AtomicU32,
    pub log_lines: AtomicU32,
    pub activations_published: AtomicU32,
    pub cluster_commands_published: AtomicU32,
}

struct RulesWorker {
    publisher: BusPublisher,
    bus_id: BusId,
    store: Arc<RulesStore>,
    compiler: Arc<dyn RuleCompiler>,
    resolver: Arc<dyn NameResolver>,
    slices: Option<Arc<dyn SliceStore>>,
    counters: Arc<RulesWorkerCounters>,
    liveness: Arc<LivenessBeat>,
    staging: Staging,
    world: Arc<dyn RulesWorldPort>,
    correlation: Arc<CorrelationIdAllocator>,
    engine: Engine,
    engine_cells: Arc<RulesEngineCells>,
    engine_revision: u32,
    keys: Arc<dyn KeyActionsReadPort>,
    rooms: Arc<dyn RoomsReadPort>,
    night: Arc<dyn NightReadPort>,
    keys_loaded: Option<keys::KeysLoaded>,
    clock_is_set: bool,
    funnel: FunnelState,
    latency: LatencyWindow,
    names_dirty: bool,
    keys_listed_anew: Vec<InputDeviceRef>,
    cluster: Option<ClusterReader>,
    confirmations: Option<BusSubscriberRx>,
    pending: PendingCluster,
    recentring: Recentring,
    indicators: Indicators,
    chain_sequence: std::cell::Cell<u32>,
    left_to_others: bool,
    hushed: HushedKeys,
}

const TICK_CAP_MS: u64 = 1_000;

dali2rust_contracts::dispatch_bus_commands! {
    pub const RULES_WORKER_HANDLED_COMMANDS;
    fn dispatch_rules_command(
        payload: &dali2rust_contracts::msg::BusCommandPayload,
        worker: &mut RulesWorker,
        correlation_id: u64,
    );
    payload = payload;
    ignored = { worker.counters.ignored_commands.fetch_add(1, Ordering::Relaxed); };
    RuleStageCommand(chunk) => worker.on_stage(correlation_id, chunk),
    RuleCommitCommand(commit) => worker.on_commit(correlation_id, commit),
    RuleEnableCommand(toggle) => worker.on_enable(correlation_id, toggle),
    RuleRunCommand(run) => worker.on_run(correlation_id, run),
    KeyOwnStateSetCommand(set) => worker.on_own_state(correlation_id, set),
}

pub struct RulesWorkerSeams {
    pub store: Arc<RulesStore>,
    pub compiler: Arc<dyn RuleCompiler>,
    pub resolver: Arc<dyn NameResolver>,
    pub slices: Option<Arc<dyn SliceStore>>,
    pub world: Arc<dyn RulesWorldPort>,
    pub keys: Arc<dyn KeyActionsReadPort>,
    pub rooms: Arc<dyn RoomsReadPort>,
    pub night: Arc<dyn NightReadPort>,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub cluster: Option<ClusterReader>,
    pub confirmations: Option<BusSubscriberRx>,
}

pub fn spawn_rules_worker(
    rx: BusSubscriberRx,
    publisher: BusPublisher,
    bus_id: BusId,
    seams: RulesWorkerSeams,
    counters: Arc<RulesWorkerCounters>,
    engine_cells: Arc<RulesEngineCells>,
    liveness: Arc<LivenessBeat>,
) -> std::thread::JoinHandle<()> {
    dali2rust_bsp::esp_thread::spawn_named_stack_in(
        c"rules-worker",
        dali2rust_bsp::std_thread_stack::COMMAND_WORKER_STACK,
        dali2rust_bsp::esp_thread::StackHome::ExternalOnXip,
        move || {
            let mut worker = RulesWorker::assemble(publisher, bus_id, seams, counters, engine_cells, liveness);
            worker.hydrate();
            worker.reload_engine_if_moved();
            worker.reload_keys_on_a_tick();
            worker.feed(EngineInput::ControllerStarts, None);
            let active = worker.world.controller_active();
            if active {
                worker.feed(
                    EngineInput::ControllerActive { active: true },
                    None,
                );
            }
            worker.funnel.seed_active(active);
            worker.serve(&rx);
        },
    )
}

impl RulesWorker {
    fn assemble(
        publisher: BusPublisher,
        bus_id: BusId,
        seams: RulesWorkerSeams,
        counters: Arc<RulesWorkerCounters>,
        engine_cells: Arc<RulesEngineCells>,
        liveness: Arc<LivenessBeat>,
    ) -> Self {
        let now = seams.world.now_ms();
        Self {
            publisher,
            bus_id,
            store: seams.store,
            compiler: seams.compiler,
            resolver: seams.resolver,
            slices: seams.slices,
            counters,
            liveness,
            staging: Staging::default(),
            world: seams.world,
            correlation: seams.correlation,
            engine: Engine::new(now),
            engine_cells,
            engine_revision: u32::MAX,
            keys: seams.keys,
            rooms: seams.rooms,
            night: seams.night,
            keys_loaded: None,
            clock_is_set: false,
            funnel: FunnelState::default(),
            latency: LatencyWindow::default(),
            names_dirty: false,
            keys_listed_anew: Vec::new(),
            cluster: seams.cluster,
            confirmations: seams.confirmations,
            pending: PendingCluster::default(),
            recentring: Recentring::default(),
            indicators: Indicators::default(),
            chain_sequence: std::cell::Cell::new(0),
            left_to_others: false,
            hushed: HushedKeys::default(),
        }
    }

    fn serve(&mut self, rx: &BusSubscriberRx) {
        let mut last_tick_ms = self.world.now_ms();
        loop {
            self.liveness.beat(monotonic_ms());
            let now = self.world.now_ms();
            let due = self.tick_due_ms(last_tick_ms);
            let wait_ms = self.recentring.wait_ms(self.pending.wait_ms(due.saturating_sub(now)));
            let wait_ms = self.indicators.wait_ms(now, wait_ms);
            let wait = std::time::Duration::from_millis(wait_ms.max(1));
            match self.liveness.while_turning(|| rx.recv_timeout(wait)) {
                Ok(frame) => self.on_frame(frame),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            }
            self.drain_confirmations();
            let now = self.world.now_ms();
            if now >= self.tick_due_ms(last_tick_ms) {
                self.on_tick();
                last_tick_ms = now;
            }
            self.light_the_keys();
        }
    }

    fn tick_due_ms(&self, last_tick_ms: u64) -> u64 {
        let cap = last_tick_ms.saturating_add(TICK_CAP_MS);
        self.engine.next_deadline_ms().map_or(cap, |deadline| deadline.min(cap))
    }

    fn on_frame(&mut self, frame: BusFrame) {
        self.reload_engine_if_moved();
        self.reload_keys_if_moved();
        match frame {
            BusFrame::Command(ce) => {
                let correlation_id = ce.meta.correlation_id;
                dispatch_rules_command(&ce.payload, self, correlation_id);
            }
            BusFrame::Event(event) => self.on_event(&event),
            BusFrame::Confirmation(_) => {}
        }
    }

    fn on_event(&mut self, ev: &EventEnvelope) {
        if self.is_hushed(&ev.payload) {
            return;
        }
        if matches!(ev.payload, BusEventPayload::RegistrySliceReloadedEvent(_)) {
            self.rehydrate_from_slices();
        }
        if let BusEventPayload::ButtonPortModeChangedEvent(button) = &ev.payload {
            self.switch_off_rules_of(button);
        }
        if names_may_have_moved(&ev.payload) {
            self.names_dirty = true;
        }
        let inputs = self.inputs_of(ev);
        self.left_to_others = is_a_press_left_to_others(&ev.payload);
        self.feed_batch(inputs);
        self.left_to_others = false;
        for news in news_for_a_question(&ev.payload) {
            self.feed(news, None);
        }
        if moves_cluster_state(&ev.payload) {
            self.feed_cluster_edges();
        }
        self.follow_the_lights(&ev.payload);
    }

    fn inputs_of<'a>(&mut self, ev: &'a EventEnvelope) -> Vec<EngineInput<'a>> {
        if let BusEventPayload::NightChangedEvent(news) = &ev.payload {
            let turned = self.funnel.night.turned(news, (ev.meta.origin, ev.meta.correlation_id));
            return turned.into_iter().collect();
        }
        self.funnel.map(&ev.payload, ev.meta.correlation_id, self.world.as_ref())
    }

    fn is_hushed(&mut self, payload: &BusEventPayload) -> bool {
        let BusEventPayload::DaliInputEventObservedEvent(event) = payload else { return false };
        self.hushed.takes(self.rooms.is_choosing_a_key(), event, self.world.now_ms())
    }

    fn on_tick(&mut self) {
        if std::mem::take(&mut self.names_dirty) {
            self.recompile_in_place();
        }
        self.reload_engine_if_moved();
        self.reload_keys_on_a_tick();
        let edges = self.funnel.tick_edges(self.world.as_ref());
        self.feed_batch(edges);
        self.feed_cluster_edges();
        let now = self.world.now_ms();
        self.pending.expire(now);
        for knob in self.recentring.unanswered(now) {
            self.engine.recentre_refused(knob, now);
        }
        self.indicators.send_the_lost_again(now);
        self.feed(EngineInput::Tick, None);
    }
}

fn is_a_press_left_to_others(payload: &BusEventPayload) -> bool {
    matches!(payload, BusEventPayload::DaliInputEventObservedEvent(ev) if ev.is_left_to_others())
}

fn moves_cluster_state(payload: &BusEventPayload) -> bool {
    matches!(
        payload,
        BusEventPayload::ClusterStateChangedEvent(_)
            | BusEventPayload::RuntimeStateChangedEvent(_)
    )
}

fn names_may_have_moved(payload: &BusEventPayload) -> bool {
    matches!(
        payload,
        BusEventPayload::VirtualLampChangedEvent(_)
            | BusEventPayload::PhysicalDeviceChangedEvent(_)
            | BusEventPayload::GroupChangedEvent(_)
            | BusEventPayload::SceneChangedEvent(_)
            | BusEventPayload::InputDeviceChangedEvent(_)
    )
}
