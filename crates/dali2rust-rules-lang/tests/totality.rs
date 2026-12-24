mod support;

use dali2rust_rules_lang::{
    PARSED_ACTION_KINDS, PARSED_CLUSTER_ACTION_KINDS, PARSED_CLUSTER_CONDITION_KINDS,
    PARSED_CLUSTER_TRIGGER_KINDS, PARSED_CONDITION_KINDS, PARSED_TRIGGER_KINDS, PARSED_VALUE_KINDS,
};
use dali2rust_rules_model::coverage::KindCoverage;
use dali2rust_rules_model::{ActionKind, ConditionKind, TriggerKind, ValueKind};
use std::collections::BTreeSet;
use support::compile_ok;

const KITCHEN_SINK: &str = include_str!("stored/every_kind.rules");

fn names<T: Copy>(kinds: &[T], name: fn(T) -> &'static str) -> BTreeSet<&'static str> {
    kinds.iter().map(|k| name(*k)).collect()
}

fn parsed<T: Copy>(local: &[T], cluster: &[T], name: fn(T) -> &'static str) -> BTreeSet<&'static str> {
    let both = names(local, name);
    let cluster = names(cluster, name);
    assert!(both.is_disjoint(&cluster), "a kind is parsed as local and as cluster");
    both.union(&cluster).copied().collect()
}

#[test]
fn parser_coverage_consts_equal_the_registries() {
    assert_eq!(
        parsed(PARSED_TRIGGER_KINDS, PARSED_CLUSTER_TRIGGER_KINDS, TriggerKind::name),
        names(&TriggerKind::ALL, TriggerKind::name),
        "trigger kinds without a parser arm (or stale coverage const)"
    );
    assert_eq!(
        parsed(PARSED_CONDITION_KINDS, PARSED_CLUSTER_CONDITION_KINDS, ConditionKind::name),
        names(&ConditionKind::ALL, ConditionKind::name),
        "condition kinds without a parser arm (or stale coverage const)"
    );
    assert_eq!(
        parsed(PARSED_ACTION_KINDS, PARSED_CLUSTER_ACTION_KINDS, ActionKind::name),
        names(&ActionKind::ALL, ActionKind::name),
        "action kinds without a parser arm (or stale coverage const)"
    );
    assert_eq!(
        names(PARSED_VALUE_KINDS, ValueKind::name),
        names(&ValueKind::ALL, ValueKind::name),
        "value kinds without a parser arm (or stale coverage const)"
    );
}

#[test]
fn the_kitchen_sink_exercises_every_kind() {
    let set = compile_ok(KITCHEN_SINK);
    let mut coverage = KindCoverage::default();
    coverage.add(&set);
    assert_eq!(
        coverage.triggers,
        names(&TriggerKind::ALL, TriggerKind::name),
        "trigger kinds the kitchen sink never produced"
    );
    assert_eq!(
        coverage.conditions,
        names(&ConditionKind::ALL, ConditionKind::name),
        "condition kinds the kitchen sink never produced"
    );
    assert_eq!(
        coverage.actions,
        names(&ActionKind::ALL, ActionKind::name),
        "action kinds the kitchen sink never produced"
    );
    assert_eq!(
        coverage.values,
        names(&ValueKind::ALL, ValueKind::name),
        "value kinds the kitchen sink never produced"
    );
}
