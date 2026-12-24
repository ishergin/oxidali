mod activate;
mod cluster;
mod cluster_chain;
mod cluster_match;
mod counters;
mod eval;
mod exec;
mod group_read;
mod input;
mod knob;
mod matching;
mod outcome;
mod state;
mod watch;
mod wheel;
mod world;

pub(crate) use cluster_match::hears;
pub use counters::EngineCountersSnapshot;
pub use input::{EngineInput, InputEventKind};
pub use knob::KnobAction;
pub use outcome::{ActivationOutcome, Effect, LightVerb, PartialReason};
pub use watch::ClusterWatch;
pub use state::{CHAIN_WINDOW_MS, MAX_CHAIN_DEPTH, MAX_PENDING_CONTINUATIONS, MAX_TIMERS, MAX_VARS};
pub use world::{
    hcl_per_target, DeviceState, GroupState, HclTargetKey, HclTargetState, InputState, LampState, LinkedCache,
    SunTimes, ViewCache, WallTime, WorldSnapshot, WorldView,
};

use dali2rust_rules_model::{is_reserved_name, InputRef, Rule, RuleSet, TriggerKind};

use activate::{activate, note_effects, Mode};
use counters::{bump, EngineCounters, EngineGauges};
use exec::ExecEnv;
use input::EngineInput as In;
use knob::Knobs;
pub(crate) use knob::RECENTRE_LANDS_WITHIN_MS;
use state::{ChainKey, EventCtx, Volatile};

pub struct Engine {
    rules: Option<RuleSet>,
    document: Option<usize>,
    enabled: Vec<bool>,
    vol: Volatile,
    counters: EngineCounters,
    knobs: Knobs,
    now_ms: u64,
}

impl Engine {
    #[must_use]
    pub fn new(now_ms: u64) -> Engine {
        Engine {
            rules: None,
            document: None,
            enabled: Vec::new(),
            vol: Volatile::default(),
            counters: EngineCounters::default(),
            knobs: Knobs::default(),
            now_ms,
        }
    }

    pub fn set_rules(&mut self, set: Option<RuleSet>, now_ms: u64) {
        let (_, keys) = self.take_parts();
        self.counters.note_dropped(self.vol.keep_continuations(&|held| is_reserved_name(&held.rule)));
        let empty = RuleSet::empty(0);
        self.vol.keep_stats(&dali2rust_rules_model::stat_names(set.as_ref().unwrap_or(&empty)));
        if let Some(set) = &set {
            self.vol.keep_vars(&dali2rust_rules_model::var_names(set));
        }
        self.enabled = set.iter().flat_map(|set| &set.rules).map(|rule| rule.enabled).collect();
        self.install(set, keys, now_ms);
    }

    pub fn set_key_rules(&mut self, keys: Vec<Rule>, now_ms: u64) {
        let (set, before) = self.take_parts();
        let unchanged = |name: &str| {
            let named = |rules: &[Rule]| rules.iter().find(|rule| rule.name == name).cloned();
            named(&keys).is_some_and(|rule| named(&before).as_ref() == Some(&rule))
        };
        let stays = |name: &str| !is_reserved_name(name) || unchanged(name);
        self.counters.note_dropped(self.vol.keep_continuations(&|held| stays(&held.rule)));
        self.vol.timers.retain(|timer| stays(&timer.name));
        self.enabled.truncate(self.document.unwrap_or(0));
        self.install(set, keys, now_ms);
    }

    pub fn set_knobs(&mut self, actions: Vec<KnobAction>) {
        self.knobs.set(actions);
    }

    fn take_parts(&mut self) -> (Option<RuleSet>, Vec<Rule>) {
        let mut set = self.rules.take().unwrap_or_else(|| RuleSet::empty(0));
        let keys = set.rules.split_off(self.document.unwrap_or(0));
        (self.document.map(|_| set), keys)
    }

    fn install(&mut self, set: Option<RuleSet>, keys: Vec<Rule>, now_ms: u64) {
        self.now_ms = now_ms;
        self.document = set.as_ref().map(|set| set.rules.len());
        let works = set.is_some() || !keys.is_empty();
        let mut whole = set.unwrap_or_else(|| RuleSet::empty(0));
        self.enabled.extend(keys.iter().map(|rule| rule.enabled));
        whole.rules.extend(keys);
        self.vol.retain_rule_names(&|name| whole.rules.iter().any(|rule| rule.name == name));
        if !works {
            self.vol.prev_week_min = None;
        }
        wheel::rebuild_every(&mut self.vol, &whole, now_ms);
        self.rules = works.then_some(whole);
    }

    pub fn set_rule_enabled(&mut self, name: &str, on: bool) -> bool {
        let Some(idx) = self
            .rules
            .as_ref()
            .and_then(|set| set.rules.iter().position(|r| r.name == name))
        else {
            return false;
        };
        exec::flip_rule_bit(&mut self.enabled, &mut self.vol, &mut self.counters, idx, name, on);
        true
    }

    #[must_use]
    pub fn document_rule_enabled(&self, name: &str) -> Option<bool> {
        let document = self.document?;
        let held = self.rules.as_ref()?.rules.iter().take(document).position(|rule| rule.name == name)?;
        self.enabled.get(held).copied()
    }

    pub fn handle(&mut self, input: EngineInput<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        self.now_ms = world.now_ms;
        self.vol.prune_chain(world.now_ms);
        cluster_chain::seed_from_hint(&mut self.vol, world, &input);
        let mut out = self.turn_the_knobs(&input, world);
        let Some(rules) = self.rules.take() else {
            return out;
        };
        let mut env = ExecEnv {
            world,
            rules: &rules,
            document: self.document.unwrap_or(0),
            enabled: &mut self.enabled,
            vol: &mut self.vol,
            counters: &mut self.counters,
        };
        dispatch(&mut env, &input, &mut out);
        self.rules = Some(rules);
        out
    }

    fn turn_the_knobs(&mut self, input: &EngineInput<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        let out = self.knobs.handle(input, world);
        for outcome in &out {
            bump(&mut self.counters.activations_total);
            let done = (outcome.effects.as_slice(), outcome.partial);
            note_effects((&mut self.vol, &mut self.counters), world, done, outcome.depth);
        }
        out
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

    #[must_use]
    pub fn reads_the_world(&self, input: &EngineInput<'_>) -> bool {
        self.rules.is_some() || !self.knobs.is_empty() || cluster_chain::seeds_a_hint(input)
    }

    #[must_use]
    pub fn reads_the_view(&self, input: &EngineInput<'_>, world: &WorldSnapshot) -> bool {
        if cluster_chain::seeds_a_hint(input) || self.knobs.act_on(input, world.now_ms) {
            return true;
        }
        let Some(rules) = self.rules.as_ref() else {
            return false;
        };
        match input {
            In::Tick => wheel::due(&self.vol, rules, &self.enabled, world),
            In::RunRule { .. } => true,
            other => rules.rules.iter().any(|rule| matching::rule_matches(rule, other, &self.vol, world).is_some()),
        }
    }

    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let of_the_rules = wheel::next_deadline(&self.vol, self.rules.as_ref(), &self.enabled, self.now_ms);
        [of_the_rules, self.knobs.next_deadline_ms()].into_iter().flatten().min()
    }

    #[must_use]
    pub fn watches_groups(&self) -> bool {
        self.rules.as_ref().is_some_and(|set| {
            set.rules.iter().any(|rule| {
                rule.triggers
                    .iter()
                    .any(|t| matches!(t, dali2rust_rules_model::Trigger::GroupBecomes { .. }))
            })
        })
    }

    #[must_use]
    pub fn cluster_watch(&self) -> ClusterWatch {
        ClusterWatch::of(self.rules.as_ref())
    }

    pub fn stat_counts(&self) -> impl Iterator<Item = (&str, u32)> + Clone {
        self.vol.stats.iter().map(|(name, count)| (name.as_str(), *count))
    }

    #[must_use]
    pub fn counters(&self) -> EngineCountersSnapshot {
        self.counters.snapshot(EngineGauges {
            continuations_pending: self.vol.continuations.len() as u32,
            timers_active: self.vol.timers.len() as u32,
            rules_loaded: self.document.unwrap_or(0) as u32,
            vars_in_use: self.vol.vars.len() as u32,
        })
    }
}

fn dispatch(env: &mut ExecEnv<'_>, input: &In<'_>, out: &mut Vec<ActivationOutcome>) {
    match input {
        In::Tick => {
            forget_unheard_light(env);
            wheel::service_tick(env, out);
        }
        In::RunRule { name, dry } => run_rule(env, name, *dry, out),
        other => on_external(env, other, out),
    }
}

fn run_rule(env: &mut ExecEnv<'_>, name: &str, dry: bool, out: &mut Vec<ActivationOutcome>) {
    let Some(idx) = env.rules.rules.iter().position(|r| r.name == name) else {
        return;
    };
    let enabled = env.enabled.get(idx).copied().unwrap_or(false);
    if !dry && !enabled {
        bump(&mut env.counters.suppressed_disabled);
        return;
    }
    let mode = if dry { Mode::Dry } else { Mode::Manual };
    activate(env, idx, TriggerKind::HttpTrigger, EventCtx::default(), 0, mode, out);
}

fn on_external(env: &mut ExecEnv<'_>, input: &In<'_>, out: &mut Vec<ActivationOutcome>) {
    let mut depth: Option<u32> = None;
    let ctx = event_ctx(input);
    for idx in wheel::name_order(env.rules, env.document) {
        let hit = matching::rule_matches(&env.rules.rules[idx], input, env.vol, env.world);
        let Some(kind) = hit else { continue };
        if !env.enabled.get(idx).copied().unwrap_or(false) {
            bump(&mut env.counters.suppressed_disabled);
            continue;
        }
        let depth = *depth.get_or_insert_with(|| input_chain_depth(env, input));
        activate(env, idx, kind, ctx, depth, Mode::Auto, out);
    }
    maintain_edge_cache(env, input);
}

fn maintain_edge_cache(env: &mut ExecEnv<'_>, input: &In<'_>) {
    if let In::ClusterInputEvent { node, short_address, instance_number: Some(inst), adapter_id, kind, value, .. } = input {
        if light_kind(*kind) {
            let key = (*node, *adapter_id, *short_address, *inst);
            note_light(&mut env.vol.cluster_light_edge, key, *value);
        }
        return;
    }
    let In::InputEvent {
        adapter_id,
        short_address: Some(sa),
        instance_number: Some(inst),
        kind,
        value,
        ..
    } = input
    else {
        return;
    };
    if !light_kind(*kind) {
        return;
    }
    note_light(&mut env.vol.light_edge, (*adapter_id, *sa, *inst), *value);
}

fn forget_unheard_light(env: &mut ExecEnv<'_>) {
    let port = env.world.cluster();
    env.vol.cluster_light_edge.retain(|&(node, adapter_id, device_short_address, instance_number), _| {
        let input = InputRef { adapter_id, device_short_address, instance_number };
        port.is_some_and(|port| !crate::runtime::funnel::unheard(port.input(node, input)))
    });
}

const fn light_kind(kind: InputEventKind) -> bool {
    matches!(kind, InputEventKind::LightCrossedAbove | InputEventKind::LightCrossedBelow)
}

fn note_light<K: Ord>(edges: &mut std::collections::BTreeMap<K, u16>, key: K, value: u16) {
    if value == state::INPUT_VALUE_MASK_10BIT {
        edges.remove(&key);
    } else {
        edges.insert(key, value);
    }
}

fn failure_depth(vol: &mut Volatile, name: &str, depth: u32, now_ms: u64) -> u32 {
    if depth <= MAX_CHAIN_DEPTH {
        return depth;
    }
    let key = ChainKey::CutRule(name.to_owned());
    let told = vol.chain_depth_for(std::slice::from_ref(&key), now_ms) > 0;
    vol.record_chain(key, depth, now_ms);
    if told { depth } else { MAX_CHAIN_DEPTH }
}

fn input_chain_depth(env: &mut ExecEnv<'_>, input: &In<'_>) -> u32 {
    let now = env.world.now_ms;
    match input {
        In::LampChanged {
            adapter_id, lamp_id, ..
        } => env
            .vol
            .chain_depth_for(&state::lamp_chain_keys(*adapter_id, *lamp_id), now),
        In::GroupChanged {
            adapter_id, group_id, ..
        } => env
            .vol
            .chain_depth_for(&state::group_chain_keys(env.world, *adapter_id, *group_id), now),
        In::SceneRecalled {
            adapter_id, scene_id,
        } => env.vol.chain_depth_for(
            &[
                ChainKey::Scene(*scene_id),
                ChainKey::AdapterWide(*adapter_id),
            ],
            now,
        ),
        In::RuleFailed { name, depth } => failure_depth(env.vol, name, *depth, now),
        In::HclOverride { target, .. } => {
            env.vol.chain_depth_for(&[ChainKey::Hcl(*target)], now)
        }
        In::MqttMessage { topic, .. } => env
            .vol
            .chain_depth_for(&[ChainKey::BrokerTopic((*topic).to_owned())], now),
        other if other.comes_from_the_cluster() => {
            env.vol.chain_depth_for(&cluster_chain::input_keys(env.world, other), now)
        }
        _ => 0,
    }
}

fn event_ctx(input: &In<'_>) -> EventCtx {
    match input {
        In::ClusterInputEvent { .. } => event_ctx(&cluster_match::local_input(input)),
        In::ClusterLampChanged { level, .. } => EventCtx { value: level.map(i64::from), ..EventCtx::default() },
        In::ClusterChannelChanged { any_on, .. } | In::LinkedGroupChanged { any_on, .. } => {
            EventCtx { value: Some(i64::from(*any_on)), ..EventCtx::default() }
        }
        In::ClusterCommandSeen { target: dali2rust_contracts::msg::ClusterHintTarget::Scene { scene, .. }, .. } => {
            EventCtx { value: Some(i64::from(*scene)), ..EventCtx::default() }
        }
        In::InputEvent {
            short_address,
            instance_number,
            instance_groups,
            value,
            ..
        } => EventCtx {
            value: Some(i64::from(*value)),
            device: short_address.map(i64::from),
            instance: instance_number.map(i64::from),
            option: instance_groups[0].map(i64::from),
        },
        In::LampChanged { level, .. } => EventCtx {
            value: level.map(i64::from),
            ..EventCtx::default()
        },
        In::GroupChanged { any_on, .. } => EventCtx {
            value: Some(i64::from(*any_on)),
            ..EventCtx::default()
        },
        In::SceneRecalled { scene_id, .. } => EventCtx {
            value: Some(i64::from(*scene_id)),
            ..EventCtx::default()
        },
        In::MqttMessage { payload, truncated, .. } => EventCtx {
            value: mqtt_value(payload, *truncated),
            ..EventCtx::default()
        },
        _ => EventCtx::default(),
    }
}

fn mqtt_value(payload: &[u8], truncated: bool) -> Option<i64> {
    if truncated {
        return None;
    }
    let number: i32 = core::str::from_utf8(payload).ok()?.parse().ok()?;
    Some(i64::from(number))
}
