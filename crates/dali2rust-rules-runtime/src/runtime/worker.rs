use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use dali2rust_bus::{
    publish_required, BusChannel, BusFrame, BusId, BusPublisher, REQUIRED_PUBLISH_BACKOFF_MS,
    REQUIRED_PUBLISH_UNCAPPED,
};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{
    ButtonPortModeChangedEvent, ErrorCode, Origin, RuleCommitCommand, RuleEnableCommand, RuleStageCommand, RulesChangedEvent,
    MAX_RULES_SOURCE_BYTES,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::registry::MAX_ADAPTERS;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};
use dali2rust_rules_model::{is_reserved_name, InputDeviceRef, NameResolver, RuleCompiler};

use super::persistence::{
    apply_enable_table, enable_table_of, fnv1a32, reassemble, text_banks, RulesManifest,
    RULES_MANIFEST_KEY, RULES_MANIFEST_VERSION, RULES_TEXT_BANKS,
};
use super::rule_runtime::{classify, Firing};
use super::store::{RulesDocument, RulesStore};

pub const RULES_WORKER_REQUIRED_EVENTS: &[&str] = &["OperationWorkerSignalEvent"];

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

#[derive(Default)]
struct Staging {
    correlation_id: u64,
    chunks: Vec<Option<Vec<u8>>>,
}

struct RulesWorker {
    publisher: BusPublisher,
    bus_id: BusId,
    store: Arc<RulesStore>,
    compiler: Arc<dyn RuleCompiler>,
    resolver: Arc<dyn NameResolver>,
    slices: Option<Arc<dyn SliceStore>>,
    counters: Arc<RulesWorkerCounters>,
    liveness: Arc<dali2rust_platform::liveness::LivenessBeat>,
    staging: Staging,
    world: Arc<dyn crate::runtime::world_port::RulesWorldPort>,
    correlation: Arc<dali2rust_bus::CorrelationIdAllocator>,
    engine: crate::runtime::engine::Engine,
    engine_cells: Arc<crate::runtime::stats::RulesEngineCells>,
    engine_revision: u32,
    keys: Arc<dyn KeyActionsReadPort>,
    keys_loaded: Option<(u32, bool)>,
    clock_is_set: bool,
    funnel: super::funnel::FunnelState,
    latency: crate::runtime::stats::LatencyWindow,
    names_dirty: bool,
    keys_listed_anew: Vec<InputDeviceRef>,
    cluster: Option<crate::runtime::cluster_port::ClusterReader>,
    confirmations: Option<dali2rust_bus::BusSubscriberRx>,
    pending: super::cluster_pending::PendingCluster,
    recentring: super::recentring::Recentring,
    chain_sequence: std::cell::Cell<u32>,
}

const TICK_CAP_MS: u64 = 1_000;
const BANK_WRITE_ATTEMPTS: u32 = 10;
const BANK_WRITE_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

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
}

pub struct RulesWorkerSeams {
    pub store: Arc<RulesStore>,
    pub compiler: Arc<dyn RuleCompiler>,
    pub resolver: Arc<dyn NameResolver>,
    pub slices: Option<Arc<dyn SliceStore>>,
    pub world: Arc<dyn crate::runtime::world_port::RulesWorldPort>,
    pub keys: Arc<dyn KeyActionsReadPort>,
    pub correlation: Arc<dali2rust_bus::CorrelationIdAllocator>,
    pub cluster: Option<crate::runtime::cluster_port::ClusterReader>,
    pub confirmations: Option<dali2rust_bus::BusSubscriberRx>,
}

pub fn spawn_rules_worker(
    rx: dali2rust_bus::BusSubscriberRx,
    publisher: BusPublisher,
    bus_id: BusId,
    seams: RulesWorkerSeams,
    counters: Arc<RulesWorkerCounters>,
    engine_cells: Arc<crate::runtime::stats::RulesEngineCells>,
    liveness: Arc<dali2rust_platform::liveness::LivenessBeat>,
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
            worker.feed(crate::runtime::engine::EngineInput::ControllerStarts, None);
            let active = worker.world.controller_active();
            if active {
                worker.feed(
                    crate::runtime::engine::EngineInput::ControllerActive { active: true },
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
        engine_cells: Arc<crate::runtime::stats::RulesEngineCells>,
        liveness: Arc<dali2rust_platform::liveness::LivenessBeat>,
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
            engine: crate::runtime::engine::Engine::new(now),
            engine_cells,
            engine_revision: u32::MAX,
            keys: seams.keys,
            keys_loaded: None,
            clock_is_set: false,
            funnel: super::funnel::FunnelState::default(),
            latency: crate::runtime::stats::LatencyWindow::default(),
            names_dirty: false,
            keys_listed_anew: Vec::new(),
            cluster: seams.cluster,
            confirmations: seams.confirmations,
            pending: super::cluster_pending::PendingCluster::default(),
            recentring: super::recentring::Recentring::default(),
            chain_sequence: std::cell::Cell::new(0),
        }
    }

    fn on_stage(&mut self, correlation_id: u64, chunk: &RuleStageCommand) {
        if self.staging.correlation_id != correlation_id {
            self.staging = Staging {
                correlation_id,
                chunks: vec![None; usize::from(chunk.chunk_count)],
            };
        }
        let slot = usize::from(chunk.chunk_index);
        if slot < self.staging.chunks.len() {
            self.staging.chunks[slot] = Some(chunk.bytes.as_slice().to_vec());
        }
    }

    fn on_commit(&mut self, correlation_id: u64, commit: &RuleCommitCommand) {
        let staged = std::mem::take(&mut self.staging);
        match self.try_commit(correlation_id, commit, staged) {
            Ok(()) => {
                self.counters.commits_applied.fetch_add(1, Ordering::Relaxed);
                self.reload_engine_if_moved();
                self.signal(correlation_id, None);
                self.publish_changed();
            }
            Err(message) => {
                self.counters.commits_rejected.fetch_add(1, Ordering::Relaxed);
                self.signal(correlation_id, Some(message));
            }
        }
    }

    fn try_commit(
        &mut self,
        correlation_id: u64,
        commit: &RuleCommitCommand,
        staged: Staging,
    ) -> Result<(), &'static str> {
        if staged.correlation_id != correlation_id
            || staged.chunks.len() != usize::from(commit.chunk_count)
        {
            return Err("rule_write_chunk_count_mismatch");
        }
        let mut source = Vec::with_capacity(usize::from(commit.total_len));
        for chunk in &staged.chunks {
            source.extend_from_slice(chunk.as_deref().ok_or("rule_write_chunk_missing")?);
        }
        if source.len() != usize::from(commit.total_len)
            || source.len() > MAX_RULES_SOURCE_BYTES
            || fnv1a32(&source) != commit.source_hash
        {
            return Err("rule_write_integrity");
        }
        if commit.base_revision != self.store.revision() {
            return Err("rule_set_conflict");
        }
        if commit.lang_id != self.compiler.lang_id() {
            return Err("rule_lang_unknown");
        }
        let text = String::from_utf8(source).map_err(|_| "rule_write_not_utf8")?;
        let compiled = self
            .compiler
            .compile(&text, self.resolver.as_ref())
            .map_err(|_| "rule_compile_failed")?;
        let doc = RulesDocument {
            source: text,
            lang_id: commit.lang_id,
            revision: self.store.revision().wrapping_add(1),
            enable_table: enable_table_of(&compiled),
            compiled: Some(compiled),
            diagnostic: None,
        };
        self.persist_or_restore(&doc)?;
        self.store.replace(doc);
        Ok(())
    }

    fn serve(&mut self, rx: &dali2rust_bus::BusSubscriberRx) {
        let mut last_tick_ms = self.world.now_ms();
        loop {
            self.liveness.beat(dali2rust_platform::liveness::monotonic_ms());
            let now = self.world.now_ms();
            let due = self.tick_due_ms(last_tick_ms);
            let wait_ms = self.recentring.wait_ms(self.pending.wait_ms(due.saturating_sub(now)));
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
            BusFrame::Event(ev) => {
                if matches!(
                    ev.payload,
                    dali2rust_contracts::msg::BusEventPayload::RegistrySliceReloadedEvent(_)
                ) {
                    self.rehydrate_from_slices();
                }
                if let dali2rust_contracts::msg::BusEventPayload::ButtonPortModeChangedEvent(button) = &ev.payload {
                    self.switch_off_rules_of(button);
                }
                if names_may_have_moved(&ev.payload) {
                    self.names_dirty = true;
                }
                let inputs = self.funnel.map(&ev.payload, self.world.as_ref());
                for input in inputs {
                    self.feed(input, None);
                }
                if moves_cluster_state(&ev.payload) {
                    self.feed_cluster_edges();
                }
            }
            BusFrame::Confirmation(_) => {}
        }
    }

    fn on_tick(&mut self) {
        if std::mem::take(&mut self.names_dirty) {
            self.recompile_in_place();
        }
        self.reload_engine_if_moved();
        self.reload_keys_on_a_tick();
        let edges = self.funnel.tick_edges(self.world.as_ref());
        for input in edges {
            self.feed(input, None);
        }
        self.feed_cluster_edges();
        let now = self.world.now_ms();
        self.pending.expire(now);
        for knob in self.recentring.unanswered(now) {
            self.engine.recentre_refused(knob, now);
        }
        self.feed(crate::runtime::engine::EngineInput::Tick, None);
    }

    fn take_state_baselines(&mut self) {
        let edges = self.funnel.group_edges(self.world.as_ref());
        for input in edges {
            self.feed(input, None);
        }
        self.feed_cluster_edges();
    }

    fn feed_cluster_edges(&mut self) {
        let port = self.cluster.clone();
        let edges = self.funnel.cluster_edges(port.as_ref().map(|reader| &*reader.0));
        for input in edges {
            self.feed(input, None);
        }
    }

    fn drain_confirmations(&mut self) {
        let Some(rx) = self.confirmations.as_ref() else {
            return;
        };
        let mut late = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let BusFrame::Confirmation(confirmation) = frame {
                late.extend(self.pending.answer(&confirmation));
                match self.recentring.answered(&confirmation) {
                    Some((knob, true)) => self.engine.recentre_taken(knob, self.world.now_ms()),
                    Some((knob, false)) => self.engine.recentre_refused(knob, self.world.now_ms()),
                    None => {}
                }
            }
        }
        for refusal in late {
            self.store.note_late_refusal(&refusal.rule, refusal.cause, refusal.sole);
            self.publish_activation_code(&refusal.rule, false, 0, refusal.cause.code(), 0);
        }
    }

    fn on_run(&mut self, correlation_id: u64, cmd: &dali2rust_contracts::msg::RuleRunCommand) {
        let enabled = self
            .store
            .document()
            .compiled
            .as_ref()
            .and_then(|set| set.rule(cmd.name.as_str()).map(|r| r.enabled));
        match enabled {
            None => {
                self.signal(correlation_id, Some("rule_not_found"));
                return;
            }
            Some(false) if !cmd.dry => {
                self.signal(correlation_id, Some("rule_disabled"));
                return;
            }
            Some(_) => {}
        }
        self.feed(
            crate::runtime::engine::EngineInput::RunRule {
                name: cmd.name.as_str(),
                dry: cmd.dry,
            },
            Some(correlation_id),
        );
        self.signal(correlation_id, None);
    }

    fn feed(&mut self, input: crate::runtime::engine::EngineInput<'_>, run_corr: Option<u64>) {
        if !self.engine.reads_the_world(&input) {
            return;
        }
        let from_failure = matches!(input, crate::runtime::engine::EngineInput::RuleFailed { .. });
        let started = self.world.now_ms();
        let snapshot = self.snapshot(started, &input);
        let outcomes = self.engine.handle(input, &snapshot);
        let mut failed_rules: Vec<usize> = Vec::new();
        for (index, outcome) in outcomes.iter().enumerate() {
            let corr = run_corr.unwrap_or_else(|| self.chain_correlation(outcome.depth));
            if self.execute_outcome(outcome, &snapshot, corr, started) {
                failed_rules.push(index);
            }
        }
        self.store_engine_cells();
        if !from_failure {
            self.feed_failures(&outcomes, failed_rules);
        }
    }

    fn feed_failures(&mut self, outcomes: &[crate::runtime::engine::ActivationOutcome], failed: Vec<usize>) {
        for index in failed {
            let name = outcomes[index].rule.clone();
            self.feed(crate::runtime::engine::EngineInput::RuleFailed { name: &name }, None);
        }
    }

    fn chain_correlation(&self, depth: u32) -> u64 {
        let sequence = self.chain_sequence.get().wrapping_add(1);
        self.chain_sequence.set(sequence);
        dali2rust_contracts::rules_chain_correlation(chain_depth_byte(depth), sequence)
    }

    fn execute_outcome(
        &mut self,
        outcome: &crate::runtime::engine::ActivationOutcome,
        snapshot: &crate::runtime::engine::WorldSnapshot,
        corr: u64,
        started: u64,
    ) -> bool {
        let executor = crate::runtime::executor::EffectExecutor {
            publisher: &self.publisher,
            bus_id: self.bus_id,
            counters: &self.counters,
            rule: &outcome.rule,
            correlation: &self.correlation,
            liveness: &self.liveness,
            depth: chain_depth_byte(outcome.depth),
            sequence: &self.chain_sequence,
            issued: std::cell::RefCell::new(Vec::new()),
            ingress_full: std::cell::Cell::new(false),
        };
        let report = if outcome.dry {
            crate::runtime::executor::ExecutionReport::default()
        } else {
            executor.execute(&outcome.effects, snapshot, corr)
        };
        let issued = executor.issued.take();
        self.engine.published(outcome, &report.refused, snapshot);
        self.recentring.sent(outcome, &report.refused, corr, started);
        let only_cluster = report.failed == 0 && usize::from(report.executed) == issued.len();
        let sent = super::cluster_pending::Sent { activation: corr, of: if only_cluster { issued.len() } else { 0 } };
        for command in issued {
            self.pending.sent(command, &outcome.rule, sent, started);
        }
        let latency = u16::try_from(self.world.now_ms().saturating_sub(started)).unwrap_or(u16::MAX);
        self.latency.note(latency, &self.engine_cells);
        self.publish_activation(outcome, report.executed, latency);
        if outcome.dry {
            return false;
        }
        let (result, error) = classify(outcome.partial, report.executed, report.failed);
        let firing = Firing { at_ms: self.world.unix_ms(), latency_ms: latency, outcome: result, error };
        if !is_reserved_name(&outcome.rule) {
            self.store.record_firing(&outcome.rule, firing);
        }
        report.failed > 0 || outcome.partial.is_some()
    }

    #[inline(never)]
    fn snapshot(&self, now_ms: u64, input: &crate::runtime::engine::EngineInput<'_>) -> crate::runtime::engine::WorldSnapshot {
        let snapshot = crate::runtime::engine::WorldSnapshot {
            now_ms,
            wall: self.world.wall(),
            sun: self.world.sun(),
            controller_active: self.world.controller_active(),
            cluster: self.cluster.clone(),
            linked: crate::runtime::engine::LinkedCache::default(),
            view: crate::runtime::engine::ViewCache::reading(Arc::clone(&self.world)),
        };
        if self.engine.reads_the_view(input, &snapshot) {
            snapshot.load_view();
        }
        snapshot
    }

    fn publish_activation(
        &self,
        outcome: &crate::runtime::engine::ActivationOutcome,
        executed: u8,
        latency: u16,
    ) {
        let partial = outcome.partial.map_or(0, crate::runtime::engine::PartialReason::code);
        self.publish_activation_code(&outcome.rule, outcome.dry, executed, partial, latency);
    }

    fn publish_activation_code(&self, rule: &str, dry: bool, executed: u8, partial: u8, latency: u16) {
        let ev = event_envelope(
            SOURCE_ID_UNSPECIFIED,
            CORRELATION_NONE,
            self.bus_id.0,
            Some(Origin::Rules),
            dali2rust_contracts::msg::RulesActivationEvent {
                rule_name: dali2rust_contracts::msg::fixed_text_64(rule),
                dry,
                effects: executed,
                partial,
                trigger_to_publish_ms: latency,
            },
        );
        if self
            .publisher
            .try_publish(BusChannel::Events, BusFrame::event(ev))
            == dali2rust_bus::PublishResult::Queued
        {
            self.counters.activations_published.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn recompile_in_place(&mut self) {
        let doc = self.store.document();
        if doc.lang_id != self.compiler.lang_id() {
            return;
        }
        let (next, diagnostic) = self.recompiled(&doc);
        let graph_moved = next != doc.compiled;
        if !graph_moved && same_failure(doc.diagnostic.as_deref(), diagnostic.as_deref()) {
            return;
        }
        if graph_moved && next.is_none() {
            self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
        }
        let revision = if graph_moved { doc.revision.wrapping_add(1) } else { doc.revision };
        self.store.replace(RulesDocument { revision, compiled: next, diagnostic, ..doc });
    }

    fn recompiled(
        &self,
        doc: &RulesDocument,
    ) -> (Option<dali2rust_rules_model::RuleSet>, Option<String>) {
        match self.compiler.compile(&doc.source, self.resolver.as_ref()) {
            Ok(mut set) => {
                apply_enable_table(&mut set, &doc.enable_table);
                (Some(set), None)
            }
            Err(error) => (None, Some(format!("rules_names_unresolved: {error}"))),
        }
    }

    fn rehydrate_from_slices(&mut self) {
        if self.slices.is_none() {
            return;
        }
        self.hydrate();
        self.switch_off_rules_on_new_keys();
        let doc = self.store.document();
        self.engine_revision = doc.revision;
        self.store.retain_runtime(doc.compiled.as_ref());
        self.engine.set_rules(doc.compiled, self.world.now_ms());
        self.follow_engine_watches();
        self.take_state_baselines();
        self.store_engine_cells();
    }

    fn follow_engine_watches(&mut self) {
        self.funnel.set_watch_groups(self.engine.watches_groups());
        self.funnel.set_cluster_watch(self.engine.cluster_watch());
    }

    fn reload_engine_if_moved(&mut self) {
        if self.store.revision() == self.engine_revision {
            return;
        }
        self.switch_off_rules_on_new_keys();
        let doc = self.store.document();
        self.engine_revision = doc.revision;
        self.store.retain_runtime(doc.compiled.as_ref());
        self.engine.set_rules(doc.compiled, self.world.now_ms());
        self.follow_engine_watches();
        self.take_state_baselines();
        self.store_engine_cells();
    }

    fn reload_keys_on_a_tick(&mut self) {
        self.clock_is_set = self.world.wall().is_some();
        self.reload_keys_if_moved();
    }

    fn reload_keys_if_moved(&mut self) {
        let wanted = (self.keys.key_actions_revision(), self.clock_is_set);
        if self.keys_loaded == Some(wanted) {
            return;
        }
        self.keys_loaded = Some(wanted);
        let adapters: Vec<u8> = (0..MAX_ADAPTERS).filter(|id| self.resolver.adapter_exists(*id)).collect();
        let actions = self.keys.key_actions();
        let rules = super::keys::rules_of(&actions, &adapters, self.clock_is_set);
        self.engine.set_key_rules(rules, self.world.now_ms());
        self.engine.set_knobs(super::keys::knobs_of(&actions));
        self.store_engine_cells();
    }

    fn on_enable(&mut self, correlation_id: u64, toggle: &RuleEnableCommand) {
        let switched = self.switch(toggle.name.as_str(), toggle.enabled);
        if switched.is_ok() {
            self.publish_changed();
        }
        self.confirm(correlation_id, switched);
    }

    fn switch(&mut self, name: &str, enabled: bool) -> Result<(), (ErrorCode, &'static str)> {
        let Some(next) = self.store.toggled(name, enabled) else {
            self.counters.ignored_commands.fetch_add(1, Ordering::Relaxed);
            return Err((ErrorCode::NotFound, "rule_not_found"));
        };
        if self.persist(&next, write_manifest).is_err() {
            return Err((ErrorCode::OperationFailed, RULE_STORE_FAILED));
        }
        let revision = next.revision;
        self.store.replace(next);
        self.counters.enable_toggles.fetch_add(1, Ordering::Relaxed);
        self.flip_engine_bit(name, enabled, revision);
        Ok(())
    }

    fn switch_off_rules_of(&mut self, button: &ButtonPortModeChangedEvent) {
        let device = InputDeviceRef {
            adapter_id: button.registry_adapter_id,
            device_short_address: button.short_address,
        };
        let doc = self.store.document();
        if doc.compiled.is_none() && doc.source.is_empty() && doc.diagnostic.is_none() {
            return;
        }
        if !self.keys_listed_anew.contains(&device) {
            self.keys_listed_anew.push(device);
        }
        self.switch_off_rules_on_new_keys();
    }

    fn switch_off_rules_on_new_keys(&mut self) {
        if self.keys_listed_anew.is_empty() {
            return;
        }
        let Some(rules) = self.store.document().compiled else {
            log::warn!("rules: the document does not compile, the rules on keys listed anew are switched off when it does");
            return;
        };
        for device in std::mem::take(&mut self.keys_listed_anew) {
            self.switch_off(device, &rules.enabled_on_keys_of(device));
        }
    }

    fn switch_off(&mut self, device: InputDeviceRef, names: &[String]) {
        for name in names {
            match self.switch(name, false) {
                Ok(()) => log::warn!("rules: \"{name}\" is off: the keys of s{} were listed anew", device.device_short_address),
                Err((_, cause)) => log::error!("rules: \"{name}\" stays on: {cause}"),
            }
        }
        if !names.is_empty() {
            self.publish_changed();
        }
    }

    fn confirm(&self, correlation_id: u64, outcome: Result<(), (ErrorCode, &'static str)>) {
        if correlation_id == CORRELATION_NONE {
            return;
        }
        let envelope = match outcome {
            Ok(()) => dali2rust_contracts::bus::build_confirmation_envelope(
                correlation_id,
                dali2rust_contracts::msg::DeliveryStatus::Ok,
                0,
                SOURCE_ID_UNSPECIFIED,
            ),
            Err(error) => dali2rust_contracts::bus::build_confirmation_envelope_with_product_error(
                correlation_id,
                dali2rust_contracts::msg::DeliveryStatus::ExecutionFailed,
                0,
                SOURCE_ID_UNSPECIFIED,
                Some(error),
            ),
        };
        dali2rust_bus::publish_or_drop(
            &self.publisher,
            BusChannel::Confirmations,
            BusFrame::confirmation(envelope),
            "rules-confirm",
        );
    }

    fn store_engine_cells(&self) {
        self.engine_cells.store(&self.engine.counters());
        self.engine_cells.store_stats(self.engine.stat_counts());
    }

    fn flip_engine_bit(&mut self, name: &str, enabled: bool, revision: u32) {
        let in_step = self.engine_revision == revision.wrapping_sub(1);
        if in_step && self.engine.set_rule_enabled(name, enabled) {
            self.engine_revision = revision;
            self.store_engine_cells();
        }
    }

    fn publish_changed(&self) {
        let doc = self.store.document();
        let ev = event_envelope(
            SOURCE_ID_UNSPECIFIED,
            CORRELATION_NONE,
            self.bus_id.0,
            Some(Origin::Api),
            RulesChangedEvent {
                revision: doc.revision,
                rule_count: doc
                    .compiled
                    .as_ref()
                    .map(|set| u8::try_from(set.rules.len()).unwrap_or(u8::MAX))
                    .unwrap_or(0),
                lang_id: doc.lang_id,
            },
        );
        let _ = self.publisher.try_publish(
            dali2rust_bus::BusChannel::Events,
            BusFrame::event(ev),
        );
    }

    fn signal(&self, correlation_id: u64, error: Option<&'static str>) {
        let signal = match error {
            None => dali2rust_contracts::msg::OperationWorkerSignalEvent::succeeded(correlation_id),
            Some(message) => dali2rust_contracts::msg::OperationWorkerSignalEvent::failed(
                correlation_id,
                error_code(message),
                message,
            ),
        };
        publish_signal(&self.publisher, self.bus_id, &self.liveness, Origin::Api, signal);
    }

    fn persist(&self, doc: &RulesDocument, write: BankWriter) -> Result<(), usize> {
        let Some(slices) = &self.slices else { return Ok(()) };
        write(slices.as_ref(), doc).inspect_err(|_| {
            self.counters.persist_failed.fetch_add(1, Ordering::Relaxed);
        })
    }

    fn persist_or_restore(&self, doc: &RulesDocument) -> Result<(), &'static str> {
        let Err(written) = self.persist(doc, write_banks) else {
            return Ok(());
        };
        if written > 0 && self.store.revision() != 0 {
            let _ = self.persist(&self.store.document(), write_banks);
        }
        Err(RULE_STORE_FAILED)
    }

    fn hydrate(&mut self) {
        let Some(slices) = self.slices.clone() else { return };
        match load_document(slices.as_ref(), self.compiler.as_ref(), self.resolver.as_ref()) {
            Ok(Some(doc)) => {
                if doc.compiled.is_none() {
                    self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
                }
                self.store.replace(doc);
            }
            Ok(None) => {}
            Err(diagnostic) => {
                self.counters.hydrate_failed.fetch_add(1, Ordering::Relaxed);
                self.store.replace(RulesDocument {
                    diagnostic: Some(diagnostic.to_string()),
                    ..RulesDocument::default()
                });
            }
        }
    }
}

fn chain_depth_byte(depth: u32) -> u8 {
    u8::try_from(depth).unwrap_or(u8::MAX)
}

fn moves_cluster_state(payload: &dali2rust_contracts::msg::BusEventPayload) -> bool {
    matches!(
        payload,
        dali2rust_contracts::msg::BusEventPayload::ClusterStateChangedEvent(_)
            | dali2rust_contracts::msg::BusEventPayload::RuntimeStateChangedEvent(_)
    )
}

fn error_code(message: &str) -> ErrorCode {
    match message {
        "rule_set_conflict" => ErrorCode::Conflict,
        _ => ErrorCode::OperationFailed,
    }
}

pub(crate) fn publish_signal(
    publisher: &BusPublisher,
    bus_id: BusId,
    liveness: &dali2rust_platform::liveness::LivenessBeat,
    origin: Origin,
    signal: dali2rust_contracts::msg::OperationWorkerSignalEvent,
) {
    let ev = event_envelope(
        SOURCE_ID_UNSPECIFIED,
        signal.workflow_correlation_id,
        bus_id.0,
        Some(origin),
        signal,
    );
    let _ = liveness.while_turning(|| {
        publish_required(
            publisher,
            BusChannel::Events,
            BusFrame::event(ev),
            &REQUIRED_PUBLISH_BACKOFF_MS,
            REQUIRED_PUBLISH_UNCAPPED,
            "rules-worker-signal",
        )
    });
}

const RULE_STORE_FAILED: &str = "rule_store_failed";

type BankWriter = fn(&dyn SliceStore, &RulesDocument) -> Result<(), usize>;

fn write_banks(slices: &dyn SliceStore, doc: &RulesDocument) -> Result<(), usize> {
    let mut written = 0;
    for (key, bytes) in text_banks(doc.source.as_bytes()) {
        if bytes.is_empty() && slices.load(key).map_or(true, |held| held.is_empty()) {
            continue;
        }
        write_one(slices, key, &bytes).map_err(|()| written)?;
        written += 1;
    }
    write_manifest(slices, doc).map_err(|_| written)
}

fn write_manifest(slices: &dyn SliceStore, doc: &RulesDocument) -> Result<(), usize> {
    let entries = doc.enable_table.clone();
    let manifest = RulesManifest {
        version: RULES_MANIFEST_VERSION,
        lang_id: doc.lang_id,
        total_len: u16::try_from(doc.source.len()).unwrap_or(u16::MAX),
        source_hash: fnv1a32(doc.source.as_bytes()),
        revision: doc.revision,
        entries,
    };
    let bytes = postcard::to_allocvec(&manifest).map_err(|_| 0_usize)?;
    write_one(slices, RULES_MANIFEST_KEY, &bytes).map_err(|()| 0)
}

fn write_one(slices: &dyn SliceStore, key: SliceKey, bytes: &[u8]) -> Result<(), ()> {
    let mut session = begin_write_when_free(slices, key)?;
    session.append(bytes).map_err(|_| ())?;
    session.commit().map_err(|_| ())
}

fn begin_write_when_free(
    slices: &dyn SliceStore,
    key: SliceKey,
) -> Result<Box<dyn SliceWriteSession + '_>, ()> {
    for _ in 1..BANK_WRITE_ATTEMPTS {
        match slices.begin_write(key) {
            // sleep-ok: bounded back-off while another writer holds the bank's slot
            Err(StoreError::Deferred) => std::thread::sleep(BANK_WRITE_RETRY),
            other => return other.map_err(|_| ()),
        }
    }
    slices.begin_write(key).map_err(|_| ())
}

fn load_document(
    slices: &dyn SliceStore,
    compiler: &dyn RuleCompiler,
    resolver: &dyn NameResolver,
) -> Result<Option<RulesDocument>, &'static str> {
    let manifest_bytes = match slices.load(RULES_MANIFEST_KEY) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(None),
    };
    let manifest: RulesManifest =
        postcard::from_bytes(&manifest_bytes).map_err(|_| "rules_manifest_undecodable")?;
    if manifest.version != RULES_MANIFEST_VERSION {
        return Err("rules_manifest_version");
    }
    let mut banks = Vec::new();
    for bank in 0..RULES_TEXT_BANKS {
        banks.push(slices.load(SliceKey::Rules { bank }).ok());
    }
    let source = reassemble(&manifest, &banks).ok_or("rules_banks_torn")?;
    let text = String::from_utf8(source).map_err(|_| "rules_source_not_utf8")?;
    if manifest.lang_id != compiler.lang_id() {
        return Err("rules_lang_unknown");
    }
    let mut compiled = match compiler.compile(&text, resolver) {
        Ok(set) => set,
        Err(e) => return Ok(Some(uncompiled_document(text, &manifest, &e))),
    };
    apply_enable_table(&mut compiled, &manifest.entries);
    Ok(Some(RulesDocument {
        source: text,
        lang_id: manifest.lang_id,
        revision: manifest.revision,
        compiled: Some(compiled),
        diagnostic: None,
        enable_table: manifest.entries,
    }))
}

fn same_failure(was: Option<&str>, now: Option<&str>) -> bool {
    let error = |diagnostic: &str| {
        diagnostic.split_once(": ").map_or(diagnostic, |(_, e)| e).to_owned()
    };
    was.map(error) == now.map(error)
}

fn uncompiled_document(
    text: String,
    manifest: &RulesManifest,
    error: &dali2rust_rules_model::CompileError,
) -> RulesDocument {
    RulesDocument {
        source: text,
        lang_id: manifest.lang_id,
        revision: manifest.revision,
        compiled: None,
        diagnostic: Some(format!("rules_compile_failed: {error}")),
        enable_table: manifest.entries.clone(),
    }
}

fn names_may_have_moved(payload: &dali2rust_contracts::msg::BusEventPayload) -> bool {
    matches!(
        payload,
        dali2rust_contracts::msg::BusEventPayload::VirtualLampChangedEvent(_)
            | dali2rust_contracts::msg::BusEventPayload::PhysicalDeviceChangedEvent(_)
            | dali2rust_contracts::msg::BusEventPayload::GroupChangedEvent(_)
            | dali2rust_contracts::msg::BusEventPayload::SceneChangedEvent(_)
            | dali2rust_contracts::msg::BusEventPayload::InputDeviceChangedEvent(_)
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use dali2rust_bsp::slice_store_files::InMemorySliceStore;
    use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};

    use super::{write_one, BANK_WRITE_ATTEMPTS};

    struct BusyFor {
        inner: InMemorySliceStore,
        refusals: AtomicU32,
    }

    impl SliceStore for BusyFor {
        fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
            self.inner.load(key)
        }

        fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
            let left = self.refusals.load(Ordering::Relaxed);
            if left > 0 {
                self.refusals.store(left - 1, Ordering::Relaxed);
                return Err(StoreError::Deferred);
            }
            self.inner.begin_write(key)
        }
    }

    #[test]
    fn a_bank_write_waits_out_another_writer_of_its_slot() {
        let busy = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(2) };
        assert_eq!(write_one(&busy, SliceKey::Rules { bank: 0 }, b"rule"), Ok(()));
        assert_eq!(busy.load(SliceKey::Rules { bank: 0 }).expect("written"), b"rule");

        let stuck = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(BANK_WRITE_ATTEMPTS) };
        assert_eq!(write_one(&stuck, SliceKey::Rules { bank: 0 }, b"rule"), Err(()));
    }
}
