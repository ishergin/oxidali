use std::cell::{Cell, RefCell};
use std::sync::Arc;

use dali2rust_bus::{publish_or_drop, BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{DaliLampPowerReadCommand, DeliveryStatus, Origin, RuleRunCommand};
use dali2rust_contracts::{rules_chain_correlation, SOURCE_ID_UNSPECIFIED};
use dali2rust_rules_model::{is_reserved_name, LightTarget};

use super::RulesWorker;
use crate::runtime::cluster_pending::Sent;
use crate::runtime::engine::{ActivationOutcome, EngineInput, LinkedCache, NightHere, ViewCache, WorldSnapshot};
use crate::runtime::executor::{scope_of, EffectExecutor, ExecutionReport};
use crate::runtime::rule_runtime::{classify, Firing};

impl RulesWorker {
    pub(super) fn take_state_baselines(&mut self) {
        let edges = self.funnel.group_edges(self.world.as_ref(), &[]);
        self.feed_batch(edges);
        self.feed_cluster_edges();
    }

    pub(super) fn feed_batch(&mut self, inputs: Vec<EngineInput<'_>>) {
        self.engine.open_batch();
        for input in inputs {
            self.feed(input, None);
        }
        self.engine.close_batch();
    }

    pub(super) fn feed_cluster_edges(&mut self) {
        let port = self.cluster.clone();
        let edges = self.funnel.cluster_edges(port.as_ref().map(|reader| &*reader.0));
        self.feed_batch(edges);
    }

    pub(super) fn drain_confirmations(&mut self) {
        let Some(rx) = self.confirmations.as_ref() else {
            return;
        };
        let mut late = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            if let BusFrame::Confirmation(confirmation) = frame {
                late.extend(self.pending.answer(&confirmation));
                let is_done = confirmation.status == DeliveryStatus::Ok;
                self.indicators.concluded(confirmation.meta.correlation_id, is_done, self.world.now_ms());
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

    pub(super) fn on_run(&mut self, correlation_id: u64, cmd: &RuleRunCommand) {
        let name = cmd.name.as_str();
        let Some(enabled) = self.engine.document_rule_enabled(name) else {
            self.signal(correlation_id, Some("rule_not_found"));
            return;
        };
        self.feed(EngineInput::RunRule { name, dry: cmd.dry }, Some(correlation_id));
        self.signal(correlation_id, (!cmd.dry && !enabled).then_some("rule_disabled"));
    }

    pub(super) fn feed(&mut self, input: EngineInput<'_>, run_corr: Option<u64>) {
        let runs_rules = self.engine.reads_the_world(&input);
        if !runs_rules && self.indicators.is_empty() {
            return;
        }
        let from_failure = matches!(input, EngineInput::RuleFailed { .. });
        let started = self.world.now_ms();
        let snapshot = self.snapshot(started, &input);
        let mut outcomes = self.indicators.hear(&input, &snapshot);
        self.engine.note(&outcomes, &snapshot);
        if runs_rules {
            outcomes.extend(self.engine.handle(input, &snapshot));
        }
        let asks = self.engine.take_asks();
        let mut failed_rules: Vec<usize> = Vec::new();
        for (index, outcome) in outcomes.iter().enumerate() {
            let corr = run_corr.unwrap_or_else(|| self.chain_correlation(outcome.depth));
            if self.execute_outcome(outcome, &snapshot, corr, started) {
                failed_rules.push(index);
            }
        }
        for target in &asks {
            self.ask_about(target);
        }
        self.store_engine_cells();
        if !from_failure {
            self.feed_failures(&outcomes, failed_rules);
        }
    }

    pub(super) fn ask_about(&self, target: &LightTarget) -> Option<u64> {
        let (scope, virtual_lamp_id, group_id, registry_adapter_id) = scope_of(target)?;
        let read = DaliLampPowerReadCommand { registry_adapter_id, scope, virtual_lamp_id, group_id };
        let correlation_id = self.chain_correlation(0);
        let command = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.bus_id.0, Some(Origin::Rules), read);
        let published = publish_or_drop(&self.publisher, BusChannel::Commands, BusFrame::command(command), "rules-ask");
        (published == PublishResult::Queued).then_some(correlation_id)
    }

    pub(super) fn feed_failures(&mut self, outcomes: &[ActivationOutcome], failed: Vec<usize>) {
        for index in failed {
            let ActivationOutcome { rule, depth, .. } = &outcomes[index];
            self.feed(EngineInput::RuleFailed { name: rule, depth: *depth }, None);
        }
    }

    pub(super) fn chain_correlation(&self, depth: u32) -> u64 {
        let sequence = self.chain_sequence.get().wrapping_add(1);
        self.chain_sequence.set(sequence);
        rules_chain_correlation(chain_depth_byte(depth), sequence)
    }

    pub(super) fn executor<'a>(&'a self, rule: &'a str, depth: u8) -> EffectExecutor<'a> {
        EffectExecutor {
            publisher: &self.publisher,
            bus_id: self.bus_id,
            counters: &self.counters,
            rule,
            correlation: &self.correlation,
            liveness: &self.liveness,
            depth,
            sequence: &self.chain_sequence,
            issued: RefCell::new(Vec::new()),
            ingress_full: Cell::new(false),
        }
    }

    pub(super) fn execute_outcome(
        &mut self,
        outcome: &ActivationOutcome,
        snapshot: &WorldSnapshot,
        corr: u64,
        started: u64,
    ) -> bool {
        let executor = self.executor(&outcome.rule, chain_depth_byte(outcome.depth));
        let report = if outcome.dry || self.left_to_others {
            ExecutionReport::default()
        } else {
            executor.execute(&outcome.effects, snapshot, corr)
        };
        let issued = executor.issued.take();
        self.engine.published(outcome, &report.refused, snapshot);
        self.recentring.sent(outcome, &report.refused, corr, started);
        let only_cluster = report.failed == 0 && usize::from(report.executed) == issued.len();
        let sent = Sent { activation: corr, of: if only_cluster { issued.len() } else { 0 } };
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
    pub(super) fn snapshot(&self, now_ms: u64, input: &EngineInput<'_>) -> WorldSnapshot {
        let snapshot = WorldSnapshot {
            now_ms,
            wall: self.world.wall(),
            sun: self.world.sun(),
            controller_active: !self.left_to_others && self.world.controller_active(),
            cluster: self.cluster.clone(),
            linked: LinkedCache::default(),
            night: NightHere::read(self.rooms.as_ref(), self.night.as_ref()),
            view: ViewCache::reading(Arc::clone(&self.world)),
        };
        if self.engine.reads_the_view(input, &snapshot) {
            snapshot.load_view();
        }
        snapshot
    }
}

fn chain_depth_byte(depth: u32) -> u8 {
    u8::try_from(depth).unwrap_or(u8::MAX)
}
