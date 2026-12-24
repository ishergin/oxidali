use dali2rust_rules_model::limits::{
    validate, MAX_ACTIONS_EXPANDED, MAX_ACTIONS_PER_RULE, MAX_ASKED_TARGETS, MAX_BLOCKS, MAX_CONDITIONS_PER_RULE,
    MAX_NAME_BYTES, MAX_REPEAT, MAX_RULES, MAX_SCENE, MAX_SCENE_CYCLE_ENTRIES, MAX_TRIGGERS_PER_RULE,
    MAX_VAR_TEXT_BYTES, MIN_EVERY_PERIOD_MS,
};
use dali2rust_rules_model::{
    Action, AskedTarget, Cmp, Condition, DefBlock, DurationMs, FlowAction, LightTarget, ModelError, Rule, RuleSet,
    SceneAction, StateAction, Trigger, ValueExpr, VarOperand, VarValue,
};

fn log() -> Action {
    Action::State(StateAction::Log { text: "x".into() })
}

fn rule(name: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        cooldown_ms: 0,
        hold_hcl: true,
        triggers: vec![Trigger::HttpTrigger],
        conditions: Vec::new(),
        actions: vec![log()],
    }
}

fn block(name: &str, actions: Vec<Action>) -> DefBlock {
    DefBlock { name: name.into(), actions }
}

fn judged(blocks: Vec<DefBlock>, rules: Vec<Rule>) -> Result<(), ModelError> {
    validate(&RuleSet { lang_id: 1, blocks, rules })
}

fn triggered(triggers: Vec<Trigger>) -> Result<(), ModelError> {
    judged(Vec::new(), vec![Rule { triggers, ..rule("r") }])
}

fn conditioned(conditions: Vec<Condition>) -> Result<(), ModelError> {
    judged(Vec::new(), vec![Rule { conditions, ..rule("r") }])
}

fn acting(actions: Vec<Action>) -> Result<(), ModelError> {
    judged(Vec::new(), vec![Rule { actions, ..rule("r") }])
}

fn r() -> String {
    "r".into()
}

#[test]
fn a_document_holds_so_many_rules_and_blocks_of_different_names() {
    let rules = |count: usize| (0..count).map(|n| rule(&format!("r{n}"))).collect::<Vec<_>>();
    let blocks = |count: usize| (0..count).map(|n| block(&format!("b{n}"), vec![log()])).collect::<Vec<_>>();
    assert_eq!(judged(blocks(MAX_BLOCKS), rules(MAX_RULES)), Ok(()));
    assert_eq!(judged(Vec::new(), rules(MAX_RULES + 1)), Err(ModelError::TooManyRules { count: MAX_RULES + 1 }));
    assert_eq!(judged(blocks(MAX_BLOCKS + 1), Vec::new()), Err(ModelError::TooManyBlocks { count: MAX_BLOCKS + 1 }));
    let twice = vec![block("same", vec![log()]), block("same", vec![log()])];
    assert_eq!(judged(twice, Vec::new()), Err(ModelError::DuplicateBlockName { name: "same".into() }));
    assert_eq!(judged(vec![block("same", vec![log()])], vec![rule("same")]), Ok(()), "a rule and a block may share");
}

#[test]
fn a_name_of_a_rule_and_of_a_block_is_bounded_in_bytes() {
    let longest = "n".repeat(MAX_NAME_BYTES);
    let longer = format!("{longest}n");
    assert_eq!(judged(vec![block(&longest, vec![log()])], vec![rule(&longest)]), Ok(()));
    let too_long = Err(ModelError::NameTooLong { name: longer.clone() });
    assert_eq!(judged(Vec::new(), vec![rule(&longer)]), too_long);
    assert_eq!(judged(vec![block(&longer, vec![log()])], Vec::new()), too_long);
}

#[test]
fn a_rule_has_one_trigger_to_four() {
    assert_eq!(triggered(Vec::new()), Err(ModelError::NoTriggers { rule: r() }));
    assert_eq!(triggered(vec![Trigger::HttpTrigger; MAX_TRIGGERS_PER_RULE]), Ok(()));
    let count = MAX_TRIGGERS_PER_RULE + 1;
    assert_eq!(triggered(vec![Trigger::HttpTrigger; count]), Err(ModelError::TooManyTriggers { rule: r(), count }));
}

#[test]
fn a_rule_has_no_condition_to_four() {
    assert_eq!(conditioned(vec![Condition::ControllerActive; MAX_CONDITIONS_PER_RULE]), Ok(()));
    let count = MAX_CONDITIONS_PER_RULE + 1;
    let refused = Err(ModelError::TooManyConditions { rule: r(), count });
    assert_eq!(conditioned(vec![Condition::ControllerActive; count]), refused);
}

#[test]
fn a_rule_has_one_action_to_eight_and_a_block_as_many_as_an_activation() {
    assert_eq!(acting(Vec::new()), Err(ModelError::NoActions { owner: r() }));
    assert_eq!(acting(vec![log(); MAX_ACTIONS_PER_RULE]), Ok(()));
    let count = MAX_ACTIONS_PER_RULE + 1;
    assert_eq!(acting(vec![log(); count]), Err(ModelError::TooManyActions { rule: r(), count }));

    let of = |count: usize| judged(vec![block("b", vec![log(); count])], Vec::new());
    assert_eq!(of(0), Err(ModelError::NoActions { owner: "b".into() }));
    assert_eq!(of(MAX_ACTIONS_EXPANDED), Ok(()));
    let count = MAX_ACTIONS_EXPANDED + 1;
    assert_eq!(of(count), Err(ModelError::TooManyBlockActions { block: "b".into(), count }));
}

fn repeated(count: u8) -> Action {
    Action::Flow(FlowAction::Repeat { count, actions: vec![log()] })
}

fn after(actions: Vec<Action>) -> Action {
    Action::Flow(FlowAction::After { delay_ms: DurationMs(1), actions })
}

fn branched(then_actions: Vec<Action>, else_actions: Vec<Action>) -> Action {
    Action::Flow(FlowAction::Conditional { condition: Condition::ControllerActive, then_actions, else_actions })
}

#[test]
fn a_repeat_counts_one_to_eight() {
    assert_eq!(acting(vec![repeated(1)]), Ok(()));
    assert_eq!(acting(vec![repeated(MAX_REPEAT)]), Ok(()));
    for count in [0, MAX_REPEAT + 1] {
        assert_eq!(acting(vec![repeated(count)]), Err(ModelError::RepeatCountOutOfRange { rule: r(), count }));
    }
}

#[test]
fn a_structure_does_not_hold_another_of_its_kind_in_either_branch() {
    assert_eq!(acting(vec![after(vec![after(vec![log()])])]), Err(ModelError::NestedAfter { rule: r() }));
    let inner = || branched(vec![log()], Vec::new());
    let nested = Err(ModelError::NestedConditional { rule: r() });
    assert_eq!(acting(vec![branched(vec![inner()], Vec::new())]), nested);
    assert_eq!(acting(vec![branched(vec![log()], vec![inner()])]), nested);
    let mixed = Action::Flow(FlowAction::Repeat { count: 2, actions: vec![branched(vec![after(vec![log()])], vec![log()])] });
    assert_eq!(acting(vec![mixed]), Ok(()), "different kinds may stand in each other");
    assert_eq!(acting(vec![inner(), inner()]), Ok(()), "side by side is not inside");
}

#[test]
fn a_period_is_a_second_or_longer() {
    let every = |period: u32| triggered(vec![Trigger::Every { period_ms: DurationMs(period) }]);
    assert_eq!(every(MIN_EVERY_PERIOD_MS), Ok(()));
    let period_ms = MIN_EVERY_PERIOD_MS - 1;
    assert_eq!(every(period_ms), Err(ModelError::EveryPeriodTooShort { rule: r(), period_ms }));
}

#[test]
fn a_text_of_a_variable_is_bounded_where_it_is_set_and_where_it_is_compared() {
    let set = |text: String| Action::State(StateAction::VarSet { name: "v".into(), value: VarValue::Text(text) });
    let compared = |text: String| Condition::VarCompare { name: "v".into(), cmp: Cmp::Eq, value: VarOperand::Text(text) };
    let longest = "t".repeat(MAX_VAR_TEXT_BYTES);
    let longer = format!("{longest}t");
    assert_eq!(acting(vec![set(longest.clone())]), Ok(()));
    assert_eq!(conditioned(vec![compared(longest)]), Ok(()));
    let refused = Err(ModelError::VarTextTooLong { rule: r(), text: longer.clone() });
    assert_eq!(acting(vec![set(longer.clone())]), refused);
    assert_eq!(conditioned(vec![compared(longer.clone())]), refused);
    let inside = Action::Flow(FlowAction::Conditional {
        condition: compared(longer),
        then_actions: vec![log()],
        else_actions: Vec::new(),
    });
    assert_eq!(acting(vec![inside]), refused, "the condition of a branch too");
}

#[test]
fn first_known_asks_up_to_eight_targets() {
    let asked = AskedTarget::Local(LightTarget::Broadcast { adapter_id: 0 });
    let asking = |count: usize| conditioned(vec![Condition::FirstKnownIs { targets: vec![asked; count], on: true }]);
    assert_eq!(asking(MAX_ASKED_TARGETS), Ok(()));
    let count = MAX_ASKED_TARGETS + 1;
    assert_eq!(asking(count), Err(ModelError::TooManyAskedTargets { rule: r(), count }));
}

#[test]
fn a_literal_scene_and_a_cycle_stay_within_the_scenes_there_are() {
    let recall = |scene: i64| SceneAction::Recall { scene: ValueExpr::Literal(scene), target: None };
    let apply = |scene: i64| SceneAction::Apply { scene: ValueExpr::Literal(scene) };
    let last = i64::from(MAX_SCENE);
    let done = |action: SceneAction| acting(vec![Action::Scene(action)]);
    assert_eq!(done(recall(0)), Ok(()));
    assert_eq!(done(recall(last)), Ok(()));
    assert_eq!(done(apply(last)), Ok(()));
    for (scene, told) in [(last + 1, MAX_SCENE + 1), (-1, 0), (1_000, 255)] {
        let refused = Err(ModelError::SceneOutOfRange { rule: r(), scene: told });
        assert_eq!(done(recall(scene)), refused);
        assert_eq!(done(apply(scene)), refused);
    }
    let cycle = |scenes: Vec<u8>| done(SceneAction::Cycle { scenes, target: None });
    assert_eq!(cycle(vec![MAX_SCENE; MAX_SCENE_CYCLE_ENTRIES]), Ok(()));
    let count = MAX_SCENE_CYCLE_ENTRIES + 1;
    assert_eq!(cycle(vec![1; count]), Err(ModelError::SceneCycleTooLong { rule: r(), count }));
    assert_eq!(cycle(vec![1, MAX_SCENE + 1]), Err(ModelError::SceneOutOfRange { rule: r(), scene: MAX_SCENE + 1 }));
}

#[test]
fn a_payload_is_judged_at_any_depth_of_the_structure() {
    let bad = || Action::Scene(SceneAction::Apply { scene: ValueExpr::Literal(16) });
    let refused = Err(ModelError::SceneOutOfRange { rule: r(), scene: 16 });
    let repeat = |inner| Action::Flow(FlowAction::Repeat { count: 1, actions: vec![inner] });
    for action in [after(vec![bad()]), repeat(bad()), branched(vec![bad()], Vec::new()), branched(vec![log()], vec![bad()])] {
        assert_eq!(acting(vec![action]), refused);
    }
    let in_a_block = Err(ModelError::SceneOutOfRange { rule: "b".into(), scene: 16 });
    assert_eq!(judged(vec![block("b", vec![bad()])], Vec::new()), in_a_block);
}

#[test]
fn a_reference_to_a_rule_is_checked_wherever_it_is_written() {
    let ghost = || String::from("ghost");
    let missing = |owner: &str| Err(ModelError::UnknownRuleReference { rule: ghost(), referenced_by: owner.into() });
    let enable = || Action::State(StateAction::RuleEnable { rule: ghost() });
    let disable = || Action::State(StateAction::RuleDisable { rule: ghost() });
    assert_eq!(triggered(vec![Trigger::RuleFails { rule: ghost() }]), missing("r"));
    assert_eq!(conditioned(vec![Condition::RuleEnabled { rule: ghost() }]), missing("r"));
    let older = Condition::LastFiredOlderThan { rule: ghost(), than_ms: DurationMs(1) };
    assert_eq!(conditioned(vec![older]), missing("r"));
    let repeat = Action::Flow(FlowAction::Repeat { count: 1, actions: vec![enable()] });
    for action in [enable(), disable(), after(vec![enable()]), repeat, branched(vec![disable()], Vec::new()), branched(vec![log()], vec![disable()])] {
        assert_eq!(acting(vec![action]), missing("r"));
    }
    assert_eq!(judged(vec![block("b", vec![disable()])], Vec::new()), missing("b"));
}

fn every_error() -> Vec<(ModelError, Option<&'static str>, &'static str)> {
    let r = || String::from("r");
    vec![
        (ModelError::TooManyRules { count: 65 }, None, "too many rules: 65"),
        (ModelError::TooManyBlocks { count: 17 }, None, "too many def blocks: 17"),
        (ModelError::DuplicateRuleName { name: r() }, Some("r"), "duplicate rule name \"r\""),
        (ModelError::DuplicateBlockName { name: r() }, Some("r"), "duplicate block name \"r\""),
        (ModelError::NameTooLong { name: r() }, Some("r"), "name too long: \"r\""),
        (ModelError::NoTriggers { rule: r() }, Some("r"), "rule \"r\" has no `when` trigger"),
        (ModelError::TooManyTriggers { rule: r(), count: 5 }, Some("r"), "rule \"r\" has 5 triggers"),
        (ModelError::TooManyConditions { rule: r(), count: 5 }, Some("r"), "rule \"r\" has 5 conditions"),
        (ModelError::TooManyAskedTargets { rule: r(), count: 9 }, Some("r"), "rule \"r\" asks 9 targets in first_known(…)"),
        (ModelError::NoActions { owner: r() }, Some("r"), "\"r\" has no actions"),
        (ModelError::TooManyActions { rule: r(), count: 9 }, Some("r"), "rule \"r\" has 9 actions"),
        (ModelError::TooManyBlockActions { block: r(), count: 33 }, Some("r"), "block \"r\" has 33 actions"),
        (
            ModelError::UnresolvedBlock { block: "b".into(), referenced_by: vec![r(), "s".into()] },
            Some("r"),
            "unknown block \"b\" referenced by rules: \"r\", \"s\"",
        ),
        (
            ModelError::UnknownRuleReference { rule: "g".into(), referenced_by: r() },
            Some("r"),
            "unknown rule \"g\" referenced by rule \"r\"",
        ),
        (
            ModelError::CallDepthExceeded { rule: r(), block: "b".into() },
            Some("r"),
            "rule \"r\": call of block \"b\" exceeds call depth",
        ),
        (ModelError::NestedRepeat { rule: r() }, Some("r"), "rule \"r\": nested repeat"),
        (ModelError::NestedConditional { rule: r() }, Some("r"), "rule \"r\": nested if/else"),
        (ModelError::NestedAfter { rule: r() }, Some("r"), "rule \"r\": nested after block"),
        (ModelError::ExpandedActionsExceeded { rule: r(), count: 33 }, Some("r"), "rule \"r\" expands to 33 actions"),
        (ModelError::RepeatCountOutOfRange { rule: r(), count: 9 }, Some("r"), "rule \"r\": repeat count 9 out of range"),
        (ModelError::EveryPeriodTooShort { rule: r(), period_ms: 9 }, Some("r"), "rule \"r\": every period 9 ms below 1 s"),
        (ModelError::VarTextTooLong { rule: r(), text: "t".into() }, Some("r"), "rule \"r\": var text too long: \"t\""),
        (ModelError::MqttTopicTooLong { rule: r(), bytes: 49 }, Some("r"), "rule \"r\": mqtt topic is 49 bytes"),
        (ModelError::MqttPayloadTooLong { rule: r(), bytes: 49 }, Some("r"), "rule \"r\": mqtt payload is 49 bytes"),
        (
            ModelError::MqttTopicNotExact { rule: r(), topic: "#".into() },
            Some("r"),
            "rule \"r\": mqtt topic \"#\" is not one exact topic",
        ),
        (
            ModelError::TooManyMqttTopics { rule: r(), count: 9 },
            Some("r"),
            "rule \"r\": the document names 9 mqtt trigger topics",
        ),
        (
            ModelError::ScheduleIdTooLong { rule: r(), bytes: 33 },
            Some("r"),
            "rule \"r\": schedule id is 33 bytes, at most 32",
        ),
        (ModelError::SceneCycleTooLong { rule: r(), count: 17 }, Some("r"), "rule \"r\": scene.cycle lists 17 scenes"),
        (ModelError::SceneOutOfRange { rule: r(), scene: 16 }, Some("r"), "rule \"r\": scene 16 out of range"),
        (
            ModelError::TooManyStatNames { owner: r(), count: 17 },
            Some("r"),
            "\"r\" names a stat counter past the limit: the document names 17, at most 16",
        ),
        (
            ModelError::StatNameNotPrintable { owner: r(), name: "\u{7}".into() },
            Some("r"),
            "\"r\" names a stat counter with a control character: \"\\u{7}\"",
        ),
        (
            ModelError::StatNameTooLong { owner: r(), bytes: 49 },
            Some("r"),
            "\"r\" names a stat counter of 49 bytes, at most 48",
        ),
    ]
}

#[test]
fn every_error_names_who_broke_the_limit_and_says_which() {
    for (error, anchor, text) in every_error() {
        assert_eq!(error.anchor(), anchor, "{error:?}");
        assert_eq!(error.to_string(), text);
    }
}
