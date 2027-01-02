mod activate;
mod ask;
mod broker_chain;
mod cause;
mod chain;
mod cluster;
mod cluster_chain;
mod counters;
mod eval;
mod exec;
mod group_read;
mod hearing;
mod indicator;
mod input;
mod job;
mod knob;
mod moves;
mod night;
mod outcome;
mod own_light;
mod relative;
mod rulebook;
mod state;
mod steps;
mod tick;
mod verbs;
mod watch;
mod wheel;
mod world;

use dali2rust_rules_model::{is_reserved_name, stat_names, var_names, InputRef, LightTarget, Rule, RuleSet, Trigger, TriggerKind};

use activate::{activate, wake};
use cause::{Cause, EventCtx, Mode};
pub use chain::{CHAIN_WINDOW_MS, MAX_CHAIN_DEPTH, MAX_KEY_ROUNDS};
use counters::{bump, EngineCounters, EngineGauges};
pub use counters::EngineCountersSnapshot;
use exec::{note_outcome, switch_rule, ExecEnv};
pub(crate) use hearing::hears;
use hearing::{heard, Occasion};
use input::EngineInput as In;
pub use input::{ChangeOrigin, Commander, EngineInput, InputEventKind};
use knob::Knobs;
pub use knob::KnobAction;
pub use indicator::IndicatorPlan;
pub(crate) use indicator::{Glance, IndicatorRow, Indicators, Sent};
pub(crate) use knob::RECENTRE_LANDS_WITHIN_MS;
pub use night::{NightHere, NightSeen, NightTurned};
pub(crate) use night::{master_id, room_id};
pub use outcome::{ActivationOutcome, Effect, LightVerb, PartialReason};
use rulebook::Rulebook;
pub use state::MAX_VARS;
use state::Volatile;
pub use watch::ClusterWatch;
pub use wheel::{DOCUMENT_ABSENCE_MIN, MAX_PENDING_CONTINUATIONS, MAX_TIMERS};
pub use world::{
    hcl_per_target, DeviceState, GroupState, HclTargetKey, HclTargetState, InputState, LampState, LinkedCache,
    SunTimes, ViewCache, WallTime, WorldSnapshot, WorldView,
};

pub struct Engine {
    book: Rulebook,
    vol: Volatile,
    counters: EngineCounters,
    knobs: Knobs,
    now_ms: u64,
}

impl Engine {
    #[must_use]
    pub fn new(now_ms: u64) -> Engine {
        Engine {
            book: Rulebook::default(),
            vol: Volatile::default(),
            counters: EngineCounters::default(),
            knobs: Knobs::default(),
            now_ms,
        }
    }

    pub fn set_rules(&mut self, set: Option<RuleSet>, now_ms: u64) {
        self.counters.note_dropped(self.vol.wheel.keep_continuations(&is_reserved_name));
        self.vol.keep_stats(&set.as_ref().map(stat_names).unwrap_or_default());
        if let Some(set) = &set {
            self.vol.keep_vars(&var_names(set));
        }
        self.book.put_document(set);
        self.settle(now_ms);
    }

    pub fn set_key_rules(&mut self, keys: Vec<Rule>, now_ms: u64) {
        let before = self.book.of_the_keys();
        let unchanged = |name: &str| keys.iter().any(|rule| rule.name == name && before.contains(rule));
        let stays = |name: &str| !is_reserved_name(name) || unchanged(name);
        self.counters.note_dropped(self.vol.wheel.keep_continuations(&stays));
        self.vol.wheel.keep_timers(&stays);
        self.book.put_keys(keys);
        self.settle(now_ms);
    }

    pub fn set_knobs(&mut self, actions: Vec<KnobAction>) {
        self.knobs.set(actions);
    }

    fn settle(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        self.vol.retain_rule_names(&|name| self.book.rule(name).is_some());
        self.vol.wheel.follow_the_document(self.book.has_a_document());
        self.vol.wheel.wind_periods(self.book.rules(), now_ms);
    }

    pub fn set_rule_enabled(&mut self, name: &str, on: bool) -> bool {
        switch_rule((&mut self.book, &mut self.vol, &mut self.counters), name, on)
    }

    #[must_use]
    pub fn document_rule_enabled(&self, name: &str) -> Option<bool> {
        self.book.of_the_document().iter().find(|rule| rule.name == name).map(|rule| rule.enabled)
    }

    pub fn handle(&mut self, input: EngineInput<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        self.now_ms = world.now_ms;
        self.vol.chain.forget_old(world.now_ms);
        cluster_chain::seed(&mut self.vol.chain, world, &input);
        let mut out = self.turn_the_knobs(&input, world);
        if self.book.is_loaded() {
            let (book, vol, counters) = (&mut self.book, &mut self.vol, &mut self.counters);
            dispatch(&mut ExecEnv { world, book, vol, counters }, &input, &mut out);
        }
        out
    }

    pub fn open_batch(&mut self) {
        self.vol.chain.open_batch();
    }

    pub fn close_batch(&mut self) {
        self.vol.chain.close_batch();
    }

    #[inline(never)]
    fn turn_the_knobs(&mut self, input: &EngineInput<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        let out = self.knobs.handle(input, world);
        self.note(&out, world);
        out
    }

    pub(crate) fn note(&mut self, outcomes: &[ActivationOutcome], world: &WorldSnapshot) {
        for outcome in outcomes {
            bump(&mut self.counters.activations_total);
            note_outcome(&mut self.vol, &mut self.counters, world, outcome);
        }
    }

    pub fn published(&mut self, outcome: &ActivationOutcome, refused: &[usize], world: &WorldSnapshot) {
        self.knobs.published(outcome, refused, world);
    }

    pub fn recentre_refused(&mut self, knob: InputRef, now_ms: u64) {
        self.knobs.recentre_refused(knob, now_ms);
    }

    pub fn recentre_taken(&mut self, knob: InputRef, now_ms: u64) {
        self.knobs.recentre_taken(knob, now_ms);
    }

    pub fn take_asks(&mut self) -> Vec<LightTarget> {
        std::mem::take(&mut self.vol.asks)
    }

    #[must_use]
    pub fn reads_the_world(&self, input: &EngineInput<'_>) -> bool {
        if matches!(input, In::LitAnswered { .. } | In::LampCommanded { .. }) {
            return self.vol.wheel.waits_for_an_answer();
        }
        self.book.is_loaded() || !self.knobs.is_empty() || cluster_chain::seeds_a_hint(input)
    }

    #[must_use]
    pub fn reads_the_view(&self, input: &EngineInput<'_>, world: &WorldSnapshot) -> bool {
        if cluster_chain::seeds_a_hint(input) || self.knobs.act_on(input, world.now_ms) {
            return true;
        }
        if !self.book.is_loaded() {
            return false;
        }
        let rules = self.book.rules();
        match input {
            In::LitAnswered { .. } | In::LampCommanded { .. } => self.vol.wheel.waits_for_an_answer(),
            In::Tick => self.vol.wheel.has_something_due(rules, world),
            In::RunRule { .. } => true,
            other => rules.iter().any(|rule| heard(rule, &Occasion::Input(other), &self.vol.light_seen, world).is_some()),
        }
    }

    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let of_the_rules = self.book.is_loaded().then(|| self.vol.wheel.next_deadline_ms(self.book.rules(), self.now_ms)).flatten();
        [of_the_rules, self.knobs.next_deadline_ms()].into_iter().flatten().min()
    }

    #[must_use]
    pub fn watches_groups(&self) -> bool {
        let mut triggers = self.book.rules().iter().flat_map(|rule| &rule.triggers);
        triggers.any(|trigger| matches!(trigger, Trigger::GroupBecomes { .. }))
    }

    #[must_use]
    pub fn cluster_watch(&self) -> ClusterWatch {
        ClusterWatch::of(self.book.rules())
    }

    pub fn stat_counts(&self) -> impl Iterator<Item = (&str, u32)> + Clone {
        self.vol.stats.iter().map(|(name, count)| (name.as_str(), *count))
    }

    #[must_use]
    pub fn counters(&self) -> EngineCountersSnapshot {
        self.counters.snapshot(EngineGauges {
            continuations_pending: self.vol.wheel.continuations() as u32,
            timers_active: self.vol.wheel.timers() as u32,
            rules_loaded: self.book.of_the_document().len() as u32,
            vars_in_use: self.vol.vars.len() as u32,
        })
    }
}

fn dispatch(env: &mut ExecEnv<'_>, input: &In<'_>, out: &mut Vec<ActivationOutcome>) {
    match input {
        In::Tick => tick::service(env, out),
        In::LitAnswered { target, lit } => {
            env.vol.wheel.answered(target, *lit, env.world.now_ms);
        }
        In::LampCommanded { adapter_id, lamp_id, by } => {
            let own = &env.vol.own_light;
            let is_own = |rule: &str| *by == Commander::PerhapsThisRule && own.commanded(env.world, rule, (*adapter_id, *lamp_id));
            let touched = |rule: &str, target: &LightTarget| ask::touches(env.world, target, *adapter_id, *lamp_id) && !is_own(rule);
            env.vol.wheel.done_by_others(&touched, env.world.now_ms);
            tick::resume_continuations(env, out);
        }
        In::RunRule { name, dry } => out.extend(run_rule(env, name, *dry)),
        other => {
            wake(env, &Occasion::Input(other), out);
            env.vol.light_seen.note(other);
        }
    }
}

#[inline(never)]
fn run_rule(env: &mut ExecEnv<'_>, name: &str, dry: bool) -> Option<ActivationOutcome> {
    let idx = env.book.rules().iter().position(|rule| rule.name == name)?;
    if !dry && !env.book.rules()[idx].enabled {
        bump(&mut env.counters.suppressed_disabled);
        return None;
    }
    let mode = if dry { Mode::Dry } else { Mode::Manual };
    activate(env, idx, Cause { kind: TriggerKind::HttpTrigger, ctx: EventCtx::default(), depth: 0, mode, starter: None })
}
