use std::collections::BTreeMap;

use dali2rust_rules_model::{DimDirection, LightTarget, VarValue};

use super::chain::Chain;
use super::hearing::LightSeen;
use super::own_light::OwnLight;
use super::wheel::Wheel;

pub const MAX_VARS: usize = 16;

#[derive(Debug, Default)]
pub(crate) struct Volatile {
    pub last_activation_ms: BTreeMap<String, u64>,
    pub cycle_pos: BTreeMap<String, usize>,
    pub dimmed: BTreeMap<String, DimDirection>,
    pub vars: BTreeMap<String, VarValue>,
    pub stats: BTreeMap<String, u32>,
    pub light_seen: LightSeen,
    pub chain: Chain,
    pub own_light: OwnLight,
    pub wheel: Wheel,
    pub asks: Vec<LightTarget>,
}

impl Volatile {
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
