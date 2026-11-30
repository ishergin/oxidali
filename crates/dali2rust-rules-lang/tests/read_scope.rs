mod support;

use dali2rust_rules_model::{
    ClusterChannelRef, Condition, GroupAggregate, GroupRef, ReadScope, Reading, Trigger, ValueExpr,
};
use support::{compile_err, compile_ok, the_rule, wrap_action, wrap_condition, wrap_trigger};

fn trigger_of(snippet: &str) -> Trigger {
    the_rule(&compile_ok(&wrap_trigger(snippet))).triggers[0].clone()
}

fn condition_of(snippet: &str) -> Condition {
    the_rule(&compile_ok(&wrap_condition(snippet))).conditions[0].clone()
}

fn message_of(source: &str) -> String {
    compile_err(source).message
}

const fn group(adapter_id: u8, id: u16) -> GroupRef {
    GroupRef { adapter_id, id }
}

fn channel(n: u8) -> ClusterChannelRef {
    ClusterChannelRef::new(n).expect("in range")
}

fn becomes(reads: ReadScope) -> Trigger {
    Trigger::GroupBecomes { group: group(0, 2), becomes: GroupAggregate::AllOff, reads }
}

#[test]
fn a_group_without_the_argument_reads_as_cluster() {
    assert_eq!(trigger_of("group(2) becomes all_off"), becomes(ReadScope::Cluster));
    assert_eq!(trigger_of("group(2, cluster) becomes all_off"), becomes(ReadScope::Cluster));
}

#[test]
fn a_group_names_local_or_reachable_after_its_id() {
    assert_eq!(trigger_of("group(2, local) becomes all_off"), becomes(ReadScope::Local));
    assert_eq!(trigger_of("group(2, reachable) becomes all_off"), becomes(ReadScope::Reachable));
    assert_eq!(
        condition_of("group(2, reachable) any_on"),
        Condition::GroupState { group: group(0, 2), state: GroupAggregate::AnyOn, reads: ReadScope::Reachable }
    );
}

#[test]
fn the_argument_and_the_adapter_go_in_either_order() {
    let expected = Trigger::GroupBecomes { group: group(1, 2), becomes: GroupAggregate::AnyOn, reads: ReadScope::Local };
    assert_eq!(trigger_of("group(2, local, adapter=1) becomes any_on"), expected);
    assert_eq!(trigger_of("group(2, adapter=1, local) becomes any_on"), expected);
}

#[test]
fn a_named_group_takes_the_argument_too() {
    let Trigger::GroupBecomes { reads, .. } = trigger_of("group(\"кухня\", reachable) becomes any_on") else {
        panic!("a group trigger");
    };
    assert_eq!(reads, ReadScope::Reachable);
}

#[test]
fn a_group_reading_follows_the_same_argument() {
    let set = compile_ok(&wrap_condition("var(\"g\") == group(2, local).any_on"));
    let Condition::VarCompare { value, .. } = &the_rule(&set).conditions[0] else {
        panic!("a var comparison");
    };
    assert_eq!(
        *value,
        dali2rust_rules_model::VarOperand::Value(ValueExpr::Reading(Reading::GroupAnyOn {
            group: group(0, 2),
            reads: ReadScope::Local
        }))
    );
    let set = compile_ok(&wrap_condition("var(\"g\") == group(2).all_off"));
    let Condition::VarCompare { value, .. } = &the_rule(&set).conditions[0] else {
        panic!("a var comparison");
    };
    assert_eq!(
        *value,
        dali2rust_rules_model::VarOperand::Value(ValueExpr::Reading(Reading::GroupAllOff {
            group: group(0, 2),
            reads: ReadScope::Cluster
        }))
    );
}

#[test]
fn a_cluster_channel_takes_cluster_or_reachable() {
    assert_eq!(
        trigger_of("cluster.channel(3, reachable) becomes all_off"),
        Trigger::ClusterChannelBecomes { channel: channel(3), becomes: GroupAggregate::AllOff, reads: ReadScope::Reachable }
    );
    assert_eq!(
        trigger_of("cluster.channel(3) becomes any_on"),
        Trigger::ClusterChannelBecomes { channel: channel(3), becomes: GroupAggregate::AnyOn, reads: ReadScope::Cluster }
    );
    assert_eq!(
        condition_of("cluster.channel(3, cluster) all_off"),
        Condition::ClusterChannelState { channel: channel(3), state: GroupAggregate::AllOff, reads: ReadScope::Cluster }
    );
}

#[test]
fn an_unknown_word_names_the_three_scopes() {
    let message = message_of(&wrap_trigger("group(2, nearby) becomes any_on"));
    assert!(message.contains("cluster, local or reachable"), "{message}");
    let message = message_of(&wrap_trigger("cluster.channel(3, nearby) becomes any_on"));
    assert!(message.contains("cluster or reachable"), "{message}");
}

#[test]
fn the_reading_follows_the_channel_number_and_a_bare_adapter_asks_for_its_value() {
    let message = message_of(&wrap_trigger("cluster.channel(reachable, 3) becomes any_on"));
    assert!(message.contains("write the number before the reading"), "{message}");
    let message = message_of(&wrap_trigger("group(2, adapter) becomes any_on"));
    assert!(message.contains("`=` after adapter"), "{message}");
}

#[test]
fn the_argument_is_given_once() {
    let message = message_of(&wrap_trigger("group(2, local, reachable) becomes any_on"));
    assert!(message.contains("given twice"), "{message}");
    let message = message_of(&wrap_trigger("cluster.channel(3, reachable, cluster) becomes any_on"));
    assert!(message.contains("given twice"), "{message}");
}

#[test]
fn a_channel_has_no_local_reading() {
    let message = message_of(&wrap_condition("cluster.channel(3, local) any_on"));
    assert!(message.contains("local"), "{message}");
    assert!(message.contains("group("), "{message}");
}

#[test]
fn an_action_target_refuses_the_argument() {
    for snippet in [
        "group(2, local).off()",
        "group(2, reachable).on()",
        "scene(3).recall(group(2, local))",
        "cluster.channel(3, reachable).off()",
        "cluster.scene(1).recall(cluster.channel(3, reachable))",
    ] {
        let message = message_of(&wrap_action(snippet));
        assert!(message.contains("only where a rule reads"), "{snippet}: {message}");
    }
}

#[test]
fn an_hcl_target_and_a_member_count_refuse_the_argument() {
    let message = message_of(&wrap_condition("hcl is enabled for group(2, local)"));
    assert!(message.contains("only where a rule reads"), "{message}");
    let message = message_of(&wrap_condition("var(\"n\") >= group(2, local).member_count"));
    assert!(message.contains("member_count"), "{message}");
}
