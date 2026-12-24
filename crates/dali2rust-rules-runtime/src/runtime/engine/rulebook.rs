use dali2rust_platform::small_sort::insertion_sort_by;
use dali2rust_rules_model::{Rule, RuleSet};

pub(crate) struct Rulebook {
    set: RuleSet,
    document: Option<usize>,
}

impl Default for Rulebook {
    fn default() -> Self {
        Self { set: RuleSet::empty(0), document: None }
    }
}

impl Rulebook {
    pub fn is_loaded(&self) -> bool {
        self.document.is_some() || !self.set.rules.is_empty()
    }

    pub fn has_a_document(&self) -> bool {
        self.document.is_some()
    }

    pub fn set(&self) -> &RuleSet {
        &self.set
    }

    pub fn rules(&self) -> &[Rule] {
        &self.set.rules
    }

    pub fn of_the_document(&self) -> &[Rule] {
        &self.set.rules[..self.document.unwrap_or(0)]
    }

    pub fn of_the_keys(&self) -> &[Rule] {
        &self.set.rules[self.document.unwrap_or(0)..]
    }

    pub fn rule(&self, name: &str) -> Option<&Rule> {
        self.set.rule(name)
    }

    pub fn switch(&mut self, name: &str, on: bool) -> bool {
        let held = self.set.rules.iter_mut().find(|rule| rule.name == name);
        held.map(|rule| rule.enabled = on).is_some()
    }

    pub fn put_document(&mut self, document: Option<RuleSet>) {
        let keys = self.set.rules.split_off(self.document.unwrap_or(0));
        self.document = document.as_ref().map(|set| set.rules.len());
        self.set = document.unwrap_or_else(|| RuleSet::empty(0));
        self.set.rules.extend(keys);
    }

    pub fn put_keys(&mut self, keys: Vec<Rule>) {
        self.set.rules.truncate(self.document.unwrap_or(0));
        self.set.rules.extend(keys);
    }

    pub fn in_turn(&self) -> Vec<usize> {
        let rules = &self.set.rules;
        let document = self.document.unwrap_or(0);
        let mut order: Vec<usize> = (0..document).collect();
        insertion_sort_by(&mut order, |a, b| rules[*a].name > rules[*b].name);
        (document..rules.len()).chain(order).collect()
    }
}
