use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::RwLock;

use dali2rust_domain::key_actions::indicator::KeyIndicator;
use dali2rust_domain::key_actions::KeyGesture;
use dali2rust_rules_model::{InputRef, RuleSet};

use super::engine::IndicatorRow;
use super::keys::{rules_started_by, KeySource};
use super::persistence::{record_enabled, RuleManifestEntry};
use super::rule_runtime::{record, retain_for, Firing, RuleRuntime};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RulesDocument {
    pub source: String,
    pub lang_id: u8,
    pub revision: u32,
    pub compiled: Option<RuleSet>,
    pub diagnostic: Option<String>,
    pub enable_table: Vec<RuleManifestEntry>,
}

#[derive(Debug, Default)]
pub struct RulesStore {
    inner: RwLock<RulesDocument>,
    runtime: RwLock<Vec<RuleRuntime>>,
    indicators: RwLock<Vec<IndicatorRow>>,
    generation: AtomicU32,
}

impl RulesStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn document(&self) -> RulesDocument {
        self.inner.read().expect("rules store poisoned").clone()
    }

    pub fn revision(&self) -> u32 {
        self.inner.read().expect("rules store poisoned").revision
    }

    pub fn has_rule(&self, name: &str) -> bool {
        let held = self.inner.read().expect("rules store poisoned");
        held.compiled.as_ref().is_some_and(|set| set.rule(name).is_some())
    }

    pub fn does_not_compile(&self) -> bool {
        let held = self.inner.read().expect("rules store poisoned");
        held.compiled.is_none() && held.diagnostic.is_some()
    }

    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn mqtt_topics(&self) -> Vec<String> {
        let held = self.inner.read().expect("rules store poisoned");
        held.compiled.as_ref().map_or_else(Vec::new, |set| {
            set.mqtt_topics().into_iter().map(str::to_owned).collect()
        })
    }

    pub fn rules_started_by(&self, source: &KeySource, gesture: KeyGesture) -> Vec<String> {
        let held = self.inner.read().expect("rules store poisoned");
        held.compiled.as_ref().map_or_else(Vec::new, |set| rules_started_by(set, source, gesture))
    }

    pub fn rule_runtime(&self) -> Vec<RuleRuntime> {
        self.runtime.read().expect("rules runtime poisoned").clone()
    }

    pub fn indicator_lit(&self, key: &InputRef, set: &KeyIndicator) -> Option<bool> {
        let held = self.indicators.read().expect("key indicators poisoned");
        held.iter().find(|row| row.key == *key && row.set == *set)?.lit
    }

    pub fn own_state_of(&self, key: &InputRef) -> Option<bool> {
        let held = self.indicators.read().expect("key indicators poisoned");
        let is_own = |set: &KeyIndicator| set.counts_presses() && set.channel().is_none();
        held.iter().find(|row| row.key == *key && is_own(&row.set))?.lit
    }

    pub(crate) fn hold_indicators(&self, table: Vec<IndicatorRow>) {
        *self.indicators.write().expect("key indicators poisoned") = table;
    }

    pub(crate) fn record_firing(&self, name: &str, firing: Firing) {
        record(&mut self.runtime.write().expect("rules runtime poisoned"), name, firing);
    }

    pub(crate) fn note_late_refusal(&self, name: &str, cause: super::engine::PartialReason, sole: bool) {
        let mut table = self.runtime.write().expect("rules runtime poisoned");
        super::rule_runtime::note_late_refusal(&mut table, name, cause, sole);
    }

    pub(crate) fn retain_runtime(&self, set: Option<&RuleSet>) {
        retain_for(&mut self.runtime.write().expect("rules runtime poisoned"), set);
    }

    pub(crate) fn replace(&self, doc: RulesDocument) -> bool {
        let mut held = self.inner.write().expect("rules store poisoned");
        let is_another = *held != doc;
        *held = doc;
        self.generation.fetch_add(1, Ordering::Release);
        is_another
    }

    pub(crate) fn toggled(&self, name: &str, enabled: bool) -> Option<RulesDocument> {
        let mut doc = self.document();
        doc.compiled.as_mut()?.set_rule_enabled(name, enabled)?;
        record_enabled(&mut doc.enable_table, name, enabled);
        doc.revision = doc.revision.wrapping_add(1);
        Some(doc)
    }
}
