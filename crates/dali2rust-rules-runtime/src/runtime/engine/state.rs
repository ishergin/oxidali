use std::collections::BTreeMap;

use dali2rust_rules_model::{is_reserved_name, DimDirection, LightTarget, VarValue};

use super::exec::FlatStep;
use super::world::{HclTargetKey, WorldSnapshot};

pub const MAX_CHAIN_DEPTH: u32 = 4;
pub const CHAIN_WINDOW_MS: u64 = 2_000;
pub const MAX_PENDING_CONTINUATIONS: usize = 32;
pub const MAX_TIMERS: usize = 16;
pub const MAX_VARS: usize = 16;
pub const INPUT_VALUE_MASK_10BIT: u16 = 0x3FF;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct EventCtx {
    pub value: Option<i64>,
    pub device: Option<i64>,
    pub instance: Option<i64>,
    pub option: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChainKey {
    Lamp(u8, u16),
    Group(u8, u16),
    AdapterWide(u8),
    Scene(u8),
    Hcl(HclTargetKey),
    BrokerTopic(String),
    CutRule(String),
    ClusterLamp(u8, u8, u8),
    ClusterChannel(u8),
    ClusterScene(u8),
    ClusterNode(u8),
}

#[derive(Debug, Clone)]
pub(crate) struct ChainEntry {
    pub key: ChainKey,
    pub depth: u32,
    pub at_ms: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct NamedTimer {
    pub name: String,
    pub due_ms: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct Continuation {
    pub seq: u64,
    pub due_ms: u64,
    pub rule: String,
    pub trigger_kind: &'static str,
    pub depth: u32,
    pub budget_left: u32,
    pub ctx: EventCtx,
    pub steps: Vec<FlatStep>,
}

#[derive(Debug, Clone)]
pub(crate) struct EverySlot {
    pub rule: String,
    pub trigger_idx: usize,
    pub period_ms: u32,
    pub due_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Volatile {
    pub last_activation_ms: BTreeMap<String, u64>,
    pub cycle_pos: BTreeMap<String, usize>,
    pub dimmed: BTreeMap<String, DimDirection>,
    pub vars: BTreeMap<String, VarValue>,
    pub timers: Vec<NamedTimer>,
    pub continuations: Vec<Continuation>,
    pub every: Vec<EverySlot>,
    pub chain: Vec<ChainEntry>,
    pub light_edge: BTreeMap<(u8, u8, u8), u16>,
    pub cluster_light_edge: BTreeMap<(u8, u8, u8, u8), u16>,
    pub stats: BTreeMap<String, u32>,
    pub prev_week_min: Option<u32>,
    pub seq: u64,
}

impl Volatile {
    pub fn next_seq(&mut self) -> u64 {
        self.seq = self.seq.wrapping_add(1);
        self.seq
    }

    pub fn prune_chain(&mut self, now_ms: u64) {
        self.chain
            .retain(|e| now_ms.saturating_sub(e.at_ms) <= CHAIN_WINDOW_MS);
    }

    pub fn chain_depth_for(&self, keys: &[ChainKey], now_ms: u64) -> u32 {
        let parent = self
            .chain
            .iter()
            .filter(|e| now_ms.saturating_sub(e.at_ms) <= CHAIN_WINDOW_MS)
            .filter(|e| keys.contains(&e.key))
            .map(|e| e.depth)
            .max();
        parent.map_or(0, |d| d.saturating_add(1))
    }

    pub fn record_chain(&mut self, key: ChainKey, depth: u32, now_ms: u64) {
        self.chain.push(ChainEntry {
            key,
            depth,
            at_ms: now_ms,
        });
    }

    pub fn timer(&self, name: &str) -> Option<&NamedTimer> {
        self.timers.iter().find(|t| t.name == name)
    }

    pub fn take_due_timer(&mut self, name: &str, now_ms: u64) -> bool {
        let due = self.timers.iter().position(|timer| timer.name == name && timer.due_ms <= now_ms);
        due.map(|at| self.timers.remove(at)).is_some()
    }

    pub fn take_due_continuation(&mut self, now_ms: u64, armed_before: u64) -> Option<Continuation> {
        let due = self.continuations.iter().enumerate();
        let (at, _) = due
            .filter(|(_, held)| held.due_ms <= now_ms && held.seq <= armed_before)
            .min_by_key(|(_, held)| (held.due_ms, held.seq))?;
        Some(self.continuations.remove(at))
    }

    pub fn cancel_timer(&mut self, name: &str) {
        self.timers.retain(|t| t.name != name);
    }

    pub fn retain_rule_names(&mut self, survives: &dyn Fn(&str) -> bool) {
        self.last_activation_ms.retain(|name, _| survives(name));
        self.cycle_pos.retain(|name, _| survives(name));
        self.dimmed.retain(|name, _| survives(name));
    }

    pub fn next_dim(&mut self, rule: &str, starts_lit: Option<Option<bool>>, dry: bool) -> DimDirection {
        let next = match (self.dimmed.get(rule), starts_lit) {
            (None, _) | (_, Some(Some(false))) => DimDirection::Up,
            (Some(last), None) => *last,
            (Some(DimDirection::Up), _) => DimDirection::Down,
            (Some(DimDirection::Down), _) => DimDirection::Up,
        };
        if !dry {
            self.dimmed.insert(rule.to_owned(), next);
        }
        next
    }

    pub fn keep_continuations(&mut self, stays: &dyn Fn(&Continuation) -> bool) -> usize {
        let before = self.continuations.len();
        self.continuations.retain(stays);
        before - self.continuations.len()
    }

    pub fn has_room_for_continuation(&self, rule: &str) -> bool {
        let of_a_kind = |held: &&Continuation| is_reserved_name(&held.rule) == is_reserved_name(rule);
        self.continuations.iter().filter(of_a_kind).count() < MAX_PENDING_CONTINUATIONS
    }

    pub fn has_room_for_timer(&self, name: &str) -> bool {
        let of_the_document = self.timers.iter().filter(|timer| !is_reserved_name(&timer.name)).count();
        is_reserved_name(name) || self.timer(name).is_some() || of_the_document < MAX_TIMERS
    }

    pub fn has_room_for_var(&self, name: &str) -> bool {
        self.vars.contains_key(name) || self.vars.len() < MAX_VARS
    }

    pub fn keep_vars(&mut self, names: &[&str]) {
        self.vars.retain(|name, _| names.contains(&name.as_str()));
    }

    pub fn keep_stats(&mut self, names: &[&str]) {
        let kept = std::mem::take(&mut self.stats);
        for name in names {
            let count = kept.get(*name).copied().unwrap_or(0);
            self.stats.insert((*name).to_owned(), count);
        }
    }

    pub fn count_stat(&mut self, name: &str) {
        if let Some(count) = self.stats.get_mut(name) {
            *count = count.wrapping_add(1);
        }
    }
}

pub(crate) fn lamp_chain_keys(adapter_id: u8, lamp_id: u16) -> [ChainKey; 2] {
    [
        ChainKey::Lamp(adapter_id, lamp_id),
        ChainKey::AdapterWide(adapter_id),
    ]
}

pub(crate) fn group_chain_keys(world: &WorldSnapshot, adapter_id: u8, group_id: u16) -> Vec<ChainKey> {
    let members = world.group(adapter_id, group_id).map_or(0, |group| group.members);
    let lamps = (0..u64::BITS).filter(|lamp| members & (1 << lamp) != 0);
    let mut keys = vec![ChainKey::Group(adapter_id, group_id), ChainKey::AdapterWide(adapter_id)];
    keys.extend(lamps.map(|lamp| ChainKey::Lamp(adapter_id, lamp as u16)));
    keys
}

pub(crate) fn target_chain_keys(target: &LightTarget) -> [Option<ChainKey>; 2] {
    match target {
        LightTarget::Lamp(l) => [Some(ChainKey::Lamp(l.adapter_id, l.id)), None],
        LightTarget::Group(g) => [
            Some(ChainKey::Group(g.adapter_id, g.id)),
            Some(ChainKey::AdapterWide(g.adapter_id)),
        ],
        LightTarget::Broadcast { adapter_id } => {
            [Some(ChainKey::AdapterWide(*adapter_id)), None]
        }
    }
}
