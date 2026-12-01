use dali2rust_rules_model::limits::{
    validate, MAX_ACTIONS_PER_RULE, MAX_CLUSTER_NODE, MAX_CLUSTER_RECORD_NUMBER,
    MAX_CONDITIONS_PER_RULE, MAX_RULES, MAX_TRIGGERS_PER_RULE,
};
use dali2rust_rules_model::rule::{default_cooldown_ms, DEFAULT_COOLDOWN_INPUT_MS};
use dali2rust_rules_model::{
    Action, ActionKind, ClusterChannelRef, ClusterInputRef, ClusterInputSelector, ClusterLampRef,
    ClusterLightAction, ClusterLightTarget, ClusterSceneAction, ClusterSceneRef, Cmp, Condition,
    ConditionKind, CrossDirection, GroupAggregate, GroupRef, InputEventMatch, InputRef, InputSelector,
    LightOp, OccupancyState, PowerTransition, ReadScope, Rule, RuleSet, Trigger, TriggerKind, ValueExpr,
};
use serde_json::json;

const HOST_TRIGGER_BYTES: usize = 48;
const HOST_CONDITION_BYTES: usize = 64;
const HOST_ACTION_BYTES: usize = 112;

fn lamp() -> ClusterLampRef {
    ClusterLampRef::new(1, 0, 6).expect("in range")
}

fn channel() -> ClusterChannelRef {
    ClusterChannelRef::new(MAX_CLUSTER_RECORD_NUMBER).expect("in range")
}

fn input() -> ClusterInputRef {
    let at = InputRef { adapter_id: 0, device_short_address: 3, instance_number: 0 };
    ClusterInputRef::new(MAX_CLUSTER_NODE, at).expect("in range")
}

fn cluster_triggers() -> Vec<Trigger> {
    let source = ClusterInputSelector::new(2, InputSelector::Instance(input().input())).expect("in range");
    vec![
        Trigger::ClusterLampTurns { lamp: lamp(), to: PowerTransition::On },
        Trigger::ClusterChannelBecomes { channel: channel(), becomes: GroupAggregate::AllOff, reads: ReadScope::Reachable },
        Trigger::ClusterInputEvent { source, event: InputEventMatch::ShortPress },
        Trigger::ClusterInputLightCross { source: input(), direction: CrossDirection::Above, threshold: 1023 },
    ]
}

fn cluster_conditions() -> Vec<Condition> {
    vec![
        Condition::ClusterLampLevel { lamp: lamp(), cmp: Cmp::Ge, value: ValueExpr::Literal(100) },
        Condition::ClusterChannelState { channel: channel(), state: GroupAggregate::AnyOn, reads: ReadScope::Reachable },
        Condition::ClusterInputOccupied { input: input(), occupied: true },
        Condition::ClusterLampIs { lamp: lamp(), on: false },
    ]
}

fn cluster_actions() -> Vec<Action> {
    let light = |target| {
        Action::ClusterLight(ClusterLightAction { op: LightOp::Off, target, hold_hcl: Some(false) })
    };
    let recall = Action::ClusterScene(ClusterSceneAction::Recall {
        scene: ClusterSceneRef::new(MAX_CLUSTER_RECORD_NUMBER).expect("in range"),
        channel: Some(channel()),
    });
    let mut actions = vec![recall];
    while actions.len() < MAX_ACTIONS_PER_RULE {
        actions.push(light(ClusterLightTarget::Lamp(lamp())));
        actions.push(light(ClusterLightTarget::Channel(channel())));
    }
    actions.truncate(MAX_ACTIONS_PER_RULE);
    actions
}

fn widest_cluster_set() -> RuleSet {
    let rule = |i: usize| Rule {
        name: format!("r{i}"),
        enabled: true,
        cooldown_ms: 0,
        hold_hcl: true,
        triggers: cluster_triggers(),
        conditions: cluster_conditions(),
        actions: cluster_actions(),
    };
    RuleSet { lang_id: 1, blocks: Vec::new(), rules: (0..MAX_RULES).map(rule).collect() }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn a_cluster_target_leaves_every_graph_node_its_former_size() {
    assert_eq!(core::mem::size_of::<Trigger>(), HOST_TRIGGER_BYTES);
    assert_eq!(core::mem::size_of::<Condition>(), HOST_CONDITION_BYTES);
    assert_eq!(core::mem::size_of::<Action>(), HOST_ACTION_BYTES);
}

#[test]
fn the_widest_document_of_cluster_targets_holds_every_document_limit() {
    let set = widest_cluster_set();
    let rule = &set.rules[0];
    assert_eq!(rule.triggers.len(), MAX_TRIGGERS_PER_RULE);
    assert_eq!(rule.conditions.len(), MAX_CONDITIONS_PER_RULE);
    assert_eq!(rule.actions.len(), MAX_ACTIONS_PER_RULE);
    assert_eq!(validate(&set), Ok(()));
}

#[test]
fn a_cluster_input_trigger_is_input_class_and_waits_no_cooldown() {
    let source = ClusterInputSelector::new(0, InputSelector::Instance(input().input())).expect("in range");
    let press = Trigger::ClusterInputEvent { source, event: InputEventMatch::LongPressRepeat };
    assert_eq!(default_cooldown_ms(&[press]), DEFAULT_COOLDOWN_INPUT_MS);
    for kind in [
        TriggerKind::ClusterInputEvent,
        TriggerKind::ClusterInputOccupancy,
        TriggerKind::ClusterInputLightCross,
        TriggerKind::ClusterInputPositionChange,
    ] {
        assert!(kind.is_input_class(), "{}", kind.name());
    }
    let lamp_turns = Trigger::ClusterLampTurns { lamp: lamp(), to: PowerTransition::Off };
    assert!(!lamp_turns.kind().is_input_class());
}

#[test]
fn the_cluster_kinds_are_exactly_the_kinds_named_cluster() {
    for kind in ConditionKind::ALL {
        assert_eq!(kind.is_cluster(), kind.name().starts_with("cluster_"), "{}", kind.name());
    }
    let cluster_actions: Vec<&str> =
        ActionKind::ALL.into_iter().map(ActionKind::name).filter(|n| n.starts_with("cluster_")).collect();
    assert_eq!(cluster_actions, ["cluster_scene_recall"]);
}

#[test]
fn a_cluster_light_action_keeps_the_local_verb_and_names_its_cluster_scope() {
    let action = Action::ClusterLight(ClusterLightAction {
        op: LightOp::On { level: Some(ValueExpr::Literal(200)) },
        target: ClusterLightTarget::Lamp(lamp()),
        hold_hcl: None,
    });
    assert_eq!(action.kind(), ActionKind::LightOn);
    assert_eq!(
        serde_json::to_value(&action).expect("serialises"),
        json!({"kind": "light_on", "level": 200, "target": {"scope": "cluster_lamp", "node": 1, "adapter_id": 0, "id": 6}})
    );
}

#[test]
fn the_projection_of_a_cluster_target_carries_its_whole_address_and_no_name() {
    let channel_off = Action::ClusterLight(ClusterLightAction {
        op: LightOp::Off,
        target: ClusterLightTarget::Channel(channel()),
        hold_hcl: Some(false),
    });
    assert_eq!(
        serde_json::to_value(&channel_off).expect("serialises"),
        json!({"kind": "light_off", "target": {"scope": "cluster_channel", "channel": 127}, "hold_hcl": false})
    );
    let recall = Action::ClusterScene(ClusterSceneAction::Recall {
        scene: ClusterSceneRef::new(1).expect("in range"),
        channel: None,
    });
    assert_eq!(serde_json::to_value(&recall).expect("serialises"), json!({"kind": "cluster_scene_recall", "scene": {"scene": 1}}));
    let occupied = Trigger::ClusterInputOccupancy { source: input(), becomes: OccupancyState::Occupied };
    assert_eq!(
        serde_json::to_value(&occupied).expect("serialises"),
        json!({"kind": "cluster_input_occupancy", "node": 7, "adapter_id": 0, "device_short_address": 3, "instance_number": 0, "becomes": "occupied"})
    );
}

#[test]
fn a_read_scope_is_projected_only_when_the_rule_names_one() {
    let group = GroupRef { adapter_id: 0, id: 2 };
    let plain = Trigger::GroupBecomes { group, becomes: GroupAggregate::AllOff, reads: ReadScope::Cluster };
    assert_eq!(
        serde_json::to_value(&plain).expect("serialises"),
        json!({"kind": "group_becomes", "group": {"adapter_id": 0, "id": 2}, "becomes": "all_off"}),
        "a saved rule without the argument projects as before"
    );
    let local = Condition::GroupState { group, state: GroupAggregate::AnyOn, reads: ReadScope::Local };
    assert_eq!(serde_json::to_value(&local).expect("serialises")["reads"], json!("local"));
    let reachable = Condition::ClusterChannelState { channel: channel(), state: GroupAggregate::AllOff, reads: ReadScope::Reachable };
    assert_eq!(serde_json::to_value(&reachable).expect("serialises")["reads"], json!("reachable"));
    let names: Vec<&str> = ReadScope::ALL.into_iter().map(ReadScope::name).collect();
    assert_eq!(names, ["cluster", "local", "reachable"]);
    assert_eq!(ReadScope::default(), ReadScope::Cluster);
}
