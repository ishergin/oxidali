mod support;

use dali2rust_rules_model::{
    Action, ClusterChannelRef, ClusterInputRef, ClusterInputSelector, ClusterLampRef,
    ClusterLightAction, ClusterLightTarget, ClusterSceneAction, ClusterSceneRef, Cmp, Condition,
    CrossDirection, DimDirection, GroupAggregate, InputEventMatch, InputGroupSelector, InputRef,
    InputSelector, LevelSpec, LightAction, LightOp, LightTarget, OccupancyState, PowerTransition,
    ReadScope, Trigger, ValueExpr,
};
use support::{compile_err, compile_ok, the_rule, wrap_action, wrap_condition, wrap_trigger};

fn trigger_of(snippet: &str) -> Trigger {
    the_rule(&compile_ok(&wrap_trigger(snippet))).triggers[0].clone()
}

fn condition_of(snippet: &str) -> Condition {
    the_rule(&compile_ok(&wrap_condition(snippet))).conditions[0].clone()
}

fn action_of(snippet: &str) -> Action {
    the_rule(&compile_ok(&wrap_action(snippet))).actions[0].clone()
}

fn lamp(node: u8, adapter: u8, id: u8) -> ClusterLampRef {
    ClusterLampRef::new(node, adapter, id).expect("in range")
}

fn channel(n: u8) -> ClusterChannelRef {
    ClusterChannelRef::new(n).expect("in range")
}

fn input(node: u8, device: u8, instance: u8) -> ClusterInputRef {
    let at = InputRef { adapter_id: 0, device_short_address: device, instance_number: instance };
    ClusterInputRef::new(node, at).expect("in range")
}

fn selector(node: u8, source: InputSelector) -> ClusterInputSelector {
    ClusterInputSelector::new(node, source).expect("in range")
}

fn light(target: ClusterLightTarget, op: LightOp) -> Action {
    Action::ClusterLight(ClusterLightAction { op, target, hold_hcl: None })
}

const TRIGGER_FIRST_COLUMN: u32 = 8;
const ACTION_FIRST_COLUMN: u32 = 6;

fn column_in(snippet: &str, at: &str, first: u32) -> u32 {
    first + u32::try_from(snippet.find(at).expect("marker in snippet")).expect("short snippet")
}

fn trigger_column(snippet: &str, at: &str) -> u32 {
    column_in(snippet, at, TRIGGER_FIRST_COLUMN)
}

fn err_at(source: &str) -> (u32, u32, String) {
    let e = compile_err(source);
    (e.line, e.column, e.message)
}

#[test]
fn a_cluster_lamp_takes_the_triggers_of_a_local_lamp() {
    assert_eq!(
        trigger_of("cluster.lamp(1, 6) turns on"),
        Trigger::ClusterLampTurns { lamp: lamp(1, 0, 6), to: PowerTransition::On }
    );
    assert_eq!(
        trigger_of("cluster.lamp(7, 63, adapter=7).level crosses below 20"),
        Trigger::ClusterLampLevelCross { lamp: lamp(7, 7, 63), direction: CrossDirection::Below, threshold: 20 }
    );
}

#[test]
fn a_cluster_channel_becomes_any_on_or_all_off() {
    assert_eq!(
        trigger_of("cluster.channel(3) becomes any_on"),
        Trigger::ClusterChannelBecomes { channel: channel(3), becomes: GroupAggregate::AnyOn, reads: ReadScope::Cluster }
    );
    assert_eq!(
        trigger_of("cluster.channel(127) becomes all_off"),
        Trigger::ClusterChannelBecomes { channel: channel(127), becomes: GroupAggregate::AllOff, reads: ReadScope::Cluster }
    );
}

#[test]
fn a_cluster_scene_is_heard_recalled() {
    let scene = ClusterSceneRef::new(1).expect("in range");
    assert_eq!(trigger_of("cluster.scene(1) recalled"), Trigger::ClusterSceneRecalled { scene });
}

#[test]
fn a_cluster_input_takes_every_trigger_form_of_a_local_input() {
    let one = InputSelector::Instance(InputRef { adapter_id: 0, device_short_address: 3, instance_number: 0 });
    assert_eq!(
        trigger_of("cluster.input(0, 3, 0) is short_press"),
        Trigger::ClusterInputEvent { source: selector(0, one), event: InputEventMatch::ShortPress }
    );
    assert_eq!(
        trigger_of("cluster.input(0, dev=3, inst=0) is event(data=5)"),
        Trigger::ClusterInputEvent { source: selector(0, one), event: InputEventMatch::Raw { data: 5 } }
    );
    let group = InputSelector::Group(InputGroupSelector { adapter_id: 0, instance_group: 4, instance_type: Some(1) });
    assert_eq!(
        trigger_of("cluster.input(2, group=4, type=button) is any_event"),
        Trigger::ClusterInputEvent { source: selector(2, group), event: InputEventMatch::AnyEvent }
    );
    assert_eq!(
        trigger_of("cluster.input(5, 7, 31) becomes vacant"),
        Trigger::ClusterInputOccupancy { source: input(5, 7, 31), becomes: OccupancyState::Vacant }
    );
    assert_eq!(
        trigger_of("cluster.input(1, 6, 0).light crosses above 400"),
        Trigger::ClusterInputLightCross { source: input(1, 6, 0), direction: CrossDirection::Above, threshold: 400 }
    );
    assert_eq!(
        trigger_of("cluster.input(1, 63, 2).position changes"),
        Trigger::ClusterInputPositionChange { source: input(1, 63, 2) }
    );
}

#[test]
fn a_cluster_input_on_an_adapter_keeps_its_adapter() {
    let at = InputRef { adapter_id: 2, device_short_address: 3, instance_number: 1 };
    assert_eq!(
        trigger_of("cluster.input(4, 3, 1, adapter=2) becomes occupied"),
        Trigger::ClusterInputOccupancy {
            source: ClusterInputRef::new(4, at).expect("in range"),
            becomes: OccupancyState::Occupied,
        }
    );
}

#[test]
fn the_conditions_of_a_lamp_a_group_and_an_input_have_cluster_twins() {
    assert_eq!(condition_of("cluster.lamp(1, 6) is off"), Condition::ClusterLampIs { lamp: lamp(1, 0, 6), on: false });
    assert_eq!(
        condition_of("cluster.lamp(1, 6).level >= 100"),
        Condition::ClusterLampLevel { lamp: lamp(1, 0, 6), cmp: Cmp::Ge, value: ValueExpr::Literal(100) }
    );
    assert_eq!(
        condition_of("cluster.lamp(1, 6).cct < 4000"),
        Condition::ClusterLampCct { lamp: lamp(1, 0, 6), cmp: Cmp::Lt, value: ValueExpr::Literal(4000) }
    );
    assert_eq!(
        condition_of("cluster.channel(9) all_off"),
        Condition::ClusterChannelState { channel: channel(9), state: GroupAggregate::AllOff, reads: ReadScope::Cluster }
    );
    assert_eq!(
        condition_of("cluster.input(3, 5, 0) is occupied"),
        Condition::ClusterInputOccupied { input: input(3, 5, 0), occupied: true }
    );
    assert_eq!(
        condition_of("cluster.input(3, 6, 0).light below 300"),
        Condition::ClusterInputLight { input: input(3, 6, 0), above: false, threshold: ValueExpr::Literal(300) }
    );
}

#[test]
fn a_cluster_lamp_takes_every_light_verb_a_local_lamp_takes() {
    let at = ClusterLightTarget::Lamp(lamp(1, 0, 6));
    assert_eq!(action_of("cluster.lamp(1, 6).on(level=200)"), light(at, LightOp::On { level: Some(ValueExpr::Literal(200)) }));
    assert_eq!(action_of("cluster.lamp(1, 6).level(-8)"), light(at, LightOp::Level { level: LevelSpec::Relative { delta: -8 } }));
    assert_eq!(action_of("cluster.lamp(1, 6).dim(+8)"), light(at, LightOp::Dim { delta: 8 }));
    assert_eq!(action_of("cluster.lamp(1, 6).dim_down()"), light(at, LightOp::DimHold { direction: DimDirection::Down }));
    assert_eq!(action_of("cluster.lamp(1, 6).stop_fade()"), light(at, LightOp::StopFade));
    assert_eq!(action_of("cluster.lamp(1, 6).recall_max()"), light(at, LightOp::RecallMax));
    let held = action_of("cluster.lamp(1, 6).off(hold_hcl=false)");
    assert_eq!(held, Action::ClusterLight(ClusterLightAction { op: LightOp::Off, target: at, hold_hcl: Some(false) }));
}

#[test]
fn a_cluster_channel_takes_the_light_verbs_of_a_group() {
    let at = ClusterLightTarget::Channel(channel(3));
    assert_eq!(action_of("cluster.channel(3).toggle()"), light(at, LightOp::Toggle { level: None }));
    assert_eq!(action_of("cluster.channel(3).level(120)"), light(at, LightOp::Level { level: LevelSpec::Absolute(ValueExpr::Literal(120)) }));
    assert_eq!(action_of("cluster.channel(3).dim_up()"), light(at, LightOp::DimHold { direction: DimDirection::Up }));
    assert_eq!(action_of("cluster.channel(3).cct(2700)"), light(at, LightOp::Cct { cct: dali2rust_rules_model::CctSpec::Absolute(ValueExpr::Literal(2700)) }));
}

#[test]
fn a_cluster_scene_is_recalled_on_its_nodes_or_on_one_channel() {
    let scene = ClusterSceneRef::new(1).expect("in range");
    assert_eq!(action_of("cluster.scene(1).recall()"), Action::ClusterScene(ClusterSceneAction::Recall { scene, channel: None }));
    assert_eq!(
        action_of("cluster.scene(1).recall(cluster.channel(3))"),
        Action::ClusterScene(ClusterSceneAction::Recall { scene, channel: Some(channel(3)) })
    );
}

#[test]
fn every_number_out_of_range_is_refused_at_the_number() {
    let cases = [
        ("cluster.lamp(8, 6) turns on", "8", "node must be 0..=7, got 8"),
        ("cluster.lamp(1, 64) turns on", "64", "lamp must be 0..=63, got 64"),
        ("cluster.lamp(1, 6, adapter=8) turns on", "8)", "adapter must be 0..=7, got 8"),
        ("cluster.channel(128) becomes any_on", "128", "channel must be 0..=127, got 128"),
        ("cluster.scene(128) recalled", "128", "scene must be 0..=127, got 128"),
        ("cluster.input(0, 64, 0) is press", "64", "device must be 0..=63, got 64"),
        ("cluster.input(0, 3, 32) is press", "32", "instance must be 0..=31, got 32"),
        ("cluster.input(0, group=32) is press", "32", "group must be 0..=31, got 32"),
    ];
    for (snippet, at, message) in cases {
        let (line, col, text) = err_at(&wrap_trigger(snippet));
        assert_eq!((line, col), (4, trigger_column(snippet, at)), "{snippet}: {text}");
        assert!(text.contains(message), "{snippet}: {text}");
    }
}

#[test]
fn a_wrong_count_of_numbers_is_refused_with_the_form_to_write() {
    let extra = "cluster.lamp(1, 6, 2) turns on";
    let (_, col, text) = err_at(&wrap_trigger(extra));
    assert_eq!(col, trigger_column(extra, "2)"), "the extra number: {text}");
    assert!(text.contains("cluster.lamp takes 2 number(s); write cluster.lamp(node, lamp[, adapter=N])"), "{text}");
    let short = "cluster.lamp(1) turns on";
    let (_, col, text) = err_at(&wrap_trigger(short));
    assert_eq!(col, trigger_column(short, ")"), "the closing paren: {text}");
    assert!(text.contains("cluster.lamp needs its lamp"), "{text}");
    let (_, _, text) = err_at(&wrap_trigger("cluster.input(0, 3) is press"));
    assert!(text.contains("cluster.input needs its instance"), "{text}");
    let (_, _, text) = err_at(&wrap_trigger("cluster.channel() becomes any_on"));
    assert!(text.contains("cluster.channel needs its channel"), "{text}");
}

#[test]
fn a_dotted_address_is_refused_with_the_form_to_write_instead() {
    let dotted = "cluster.lamp(1.6).on()";
    let (line, col, text) = err_at(&wrap_action(dotted));
    assert_eq!((line, col), (5, column_in(dotted, "1.6", ACTION_FIRST_COLUMN)), "{text}");
    assert!(text.contains("write a cluster address as separate numbers, cluster.lamp(node, lamp"), "{text}");
    let (_, _, text) = err_at(&wrap_trigger("cluster.input(0, 3.0) is press"));
    assert!(text.contains("cluster.input(node, device, instance"), "{text}");
}

#[test]
fn a_name_where_a_number_belongs_is_refused() {
    let named = "cluster.lamp(1, \"kitchen\").on()";
    let (line, col, text) = err_at(&wrap_action(named));
    assert_eq!((line, col), (5, column_in(named, "\"", ACTION_FIRST_COLUMN)), "{text}");
    assert!(text.contains("cluster.lamp takes numbers, not names"), "{text}");
    let (_, _, text) = err_at(&wrap_trigger("cluster.channel(\"hall\") becomes any_on"));
    assert!(text.contains("cluster.channel takes numbers, not names"), "{text}");
}

#[test]
fn an_input_has_no_action() {
    for verb in ["feedback.on()", "cancel_hold()", "catch_movement()"] {
        let snippet = format!("cluster.input(0, 3, 0).{verb}");
        let (line, col, text) = err_at(&wrap_action(&snippet));
        assert_eq!((line, col), (5, column_in(&snippet, "input", ACTION_FIRST_COLUMN)), "{verb}: {text}");
        assert!(text.contains("cluster.input(…) has no actions"), "{verb}: {text}");
    }
}

#[test]
fn a_form_no_cluster_frame_carries_is_refused_where_it_is_written() {
    let cases = [
        (wrap_action("hcl.resume(cluster.lamp(1, 6))"), "a cluster target is not taken here"),
        (wrap_action("scene(2).recall(cluster.channel(3))"), "a cluster target is not taken here"),
        (wrap_trigger("hcl override starts for cluster.channel(3)"), "a cluster target is not taken here"),
        (wrap_condition("hcl is enabled for cluster.lamp(1, 6)"), "a cluster target is not taken here"),
        (wrap_action("cluster.scene(1).apply()"), "a cluster scene is recalled, never \"apply\""),
        (wrap_action("cluster.scene(1).recall(lamp(3))"), "write .recall() or .recall(cluster.channel(c))"),
        (wrap_trigger("cluster.input device(0, 3) power cycled"), "a device's own events"),
        (wrap_condition("cluster.scene(1) recalled"), "cluster.scene(…) is not a condition"),
        (wrap_action("lamp(1).on(level=cluster.lamp(1, 6).level)"), "a cluster target has no value to read"),
        (wrap_condition("lamp(1).level > cluster.lamp(1, 6).level"), "a cluster target has no value to read"),
        (wrap_action("cluster.channel(3).level(+8)"), "needs one lamp"),
        (wrap_action("cluster.lamp(1, 6).on(fade=2s)"), "fade is not settable per command"),
        (wrap_action("cluster.group(3).on()"), "unknown cluster target \"group\""),
        (wrap_action("cluster.lamp(1, 6, scope=2).on()"), "unknown cluster.lamp argument \"scope\""),
        (wrap_trigger("cluster.input(0, 3, 0, type=button) is press"), "type=… narrows group addressing only"),
        (wrap_trigger("cluster.input(0, 3, group=4) is press"), "group addressing excludes device and instance"),
        (wrap_trigger("cluster.input(0, group=4) becomes occupied"), "this form addresses one instance"),
        (wrap_trigger("cluster.input(0, 3, dev=3) is press"), "device given twice"),
        (wrap_trigger("cluster.lamp(1, 6, adapter=1, adapter=2) turns on"), "adapter given twice"),
    ];
    for (source, message) in cases {
        let (_, _, text) = err_at(&source);
        assert!(text.contains(message), "expected {message:?}, got {text:?}\n{source}");
    }
}

#[test]
fn no_other_node_is_asked_anything_at_compile_time() {
    let strict = dali2rust_rules_model::testing::StubResolver::strict();
    let source = "rule \"t\" {\n  when cluster.input(6, 9, 1) is press\n  if cluster.channel(100) any_on\n  do cluster.lamp(5, 40, adapter=3).toggle()\n     cluster.scene(99).recall(cluster.channel(100))\n}\n";
    let set = support::compile_with(source, &strict).expect("ranges are all a cluster address is checked for");
    assert_eq!(set.rules[0].actions.len(), 2);
}

#[test]
fn a_document_mixing_local_and_cluster_targets_compiles_its_local_rules_as_before() {
    let mixed = compile_ok(
        "rule \"local\" {\n  when lamp(1) turns on\n  do lamp(2).on()\n}\n\
         rule \"far\" {\n  when cluster.lamp(1, 6) turns on\n  do cluster.channel(3).on()\n     lamp(2).off()\n}\n",
    );
    let alone = compile_ok("rule \"local\" {\n  when lamp(1) turns on\n  do lamp(2).on()\n}\n");
    assert_eq!(mixed.rule("local"), alone.rule("local"));
    let far = mixed.rule("far").expect("compiled");
    assert_eq!(
        far.actions[1],
        Action::Light(LightAction { op: LightOp::Off, target: LightTarget::Lamp(dali2rust_rules_model::LampRef { adapter_id: 0, id: 2 }), hold_hcl: None })
    );
}

#[test]
fn the_numbers_of_a_cluster_address_come_before_its_named_arguments() {
    let late = "cluster.input(dev=2, inst=3, 5) is press";
    let (_, col, text) = err_at(&wrap_trigger(late));
    assert_eq!(col, trigger_column(late, "5)"), "{text}");
    assert!(text.contains("write the numbers before the named arguments"), "{text}");
    let between = "cluster.input(1, dev=3, 4) is press";
    let (_, col, text) = err_at(&wrap_trigger(between));
    assert_eq!(col, trigger_column(between, "4)"), "{text}");
    assert!(text.contains("write the numbers before the named arguments"), "{text}");
    let late_lamp = "cluster.lamp(adapter=1, 1, 6) turns on";
    let (_, _, text) = err_at(&wrap_trigger(late_lamp));
    assert!(text.contains("write the numbers before the named arguments"), "{text}");
}

#[test]
fn an_input_named_by_device_and_instance_still_needs_its_node_first() {
    let nodeless = "cluster.input(dev=2, inst=3) is press";
    let (_, col, text) = err_at(&wrap_trigger(nodeless));
    assert_eq!(col, trigger_column(nodeless, ")"), "{text}");
    assert!(text.contains("cluster.input needs its node"), "{text}");
}

#[test]
fn a_group_of_inputs_on_another_adapter_keeps_its_adapter() {
    let group = InputSelector::Group(InputGroupSelector { adapter_id: 1, instance_group: 4, instance_type: None });
    assert_eq!(
        trigger_of("cluster.input(2, group=4, adapter=1) is press"),
        Trigger::ClusterInputEvent { source: selector(2, group), event: InputEventMatch::Press }
    );
    let (_, _, text) = err_at(&wrap_trigger("cluster.input(2, group=4, inst=1) is press"));
    assert!(text.contains("cluster.input(node, group=G[, type=T][, adapter=N])"), "{text}");
}
