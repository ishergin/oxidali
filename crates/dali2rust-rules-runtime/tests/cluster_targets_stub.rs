use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{LampRef, LightTarget, RuleCompiler};
use dali2rust_rules_runtime::{
    ActivationOutcome, Effect, Engine, EngineInput, InputEventKind, LightVerb, PartialReason,
    WorldSnapshot,
};

const LOCAL_LAMP: u8 = 6;
const LOCAL_GROUP: u16 = 3;
const LOCAL_SCENE: u8 = 1;
const BUTTON: u8 = 3;

fn engine(source: &str) -> Engine {
    let set = RulesLangV1.compile(source, &StubResolver::permissive()).expect("fixture compiles");
    let mut engine = Engine::new(0);
    engine.set_rules(Some(set), 0);
    engine
}

fn run(name: &str, dry: bool) -> EngineInput<'_> {
    EngineInput::RunRule { name, dry }
}

fn only(out: &[ActivationOutcome]) -> &ActivationOutcome {
    assert_eq!(out.len(), 1, "{out:?}");
    &out[0]
}

fn local_off(id: u16) -> Effect {
    Effect::Light {
        target: LightTarget::Lamp(LampRef { adapter_id: 0, id }),
        verb: LightVerb::Off,
        hold_hcl: true,
    }
}

fn button(kind: InputEventKind, instance_type: u8) -> EngineInput<'static> {
    EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(BUTTON),
        instance_number: Some(0),
        instance_type: Some(instance_type),
        instance_groups: [Some(4), None, None],
        kind,
        value: 400,
    }
}

fn local_edges() -> Vec<EngineInput<'static>> {
    vec![
        EngineInput::LampChanged {
            adapter_id: 0,
            lamp_id: u16::from(LOCAL_LAMP),
            is_on: true,
            level: Some(200),
            was_on: false,
            previous_level: Some(0),
        },
        EngineInput::GroupChanged { adapter_id: 0, group_id: LOCAL_GROUP, any_on: true, was_any_on: false },
        EngineInput::SceneRecalled { adapter_id: 0, scene_id: LOCAL_SCENE },
        button(InputEventKind::ShortPress, 1),
        button(InputEventKind::BecameOccupied, 3),
        button(InputEventKind::LightCrossedAbove, 4),
        button(InputEventKind::PositionChanged, 1),
    ]
}

#[test]
fn a_cluster_action_is_refused_by_name_and_the_local_actions_beside_it_still_run() {
    let mut eng = engine("rule \"far\" { when http trigger do cluster.lamp(1, 6).on() lamp(2).off() cluster.scene(1).recall() }");
    let out = eng.handle(run("far", false), &WorldSnapshot::empty(0));
    let outcome = only(&out);
    assert_eq!(outcome.effects, vec![local_off(2)]);
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetNotExecuted));
    assert_eq!(eng.counters().actions_failed, 0, "not executed is not a failed action");
}

#[test]
fn a_rule_of_cluster_actions_only_emits_nothing_and_names_the_cause() {
    let mut eng = engine("rule \"far\" { when http trigger do cluster.channel(3).off() }");
    let outcome = only(&eng.handle(run("far", false), &WorldSnapshot::empty(0))).clone();
    assert!(outcome.effects.is_empty());
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetNotExecuted));
    assert_eq!(eng.counters().partial_outcomes, 1);
}

#[test]
fn a_cluster_condition_refuses_the_activation_with_the_cluster_cause() {
    let mut eng = engine("rule \"far\" { when http trigger if cluster.lamp(1, 6) is on do lamp(2).off() }");
    let outcome = only(&eng.handle(run("far", false), &WorldSnapshot::empty(0))).clone();
    assert!(outcome.effects.is_empty());
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetNotExecuted));
    assert_eq!(eng.counters().conditions_rejected, 0, "not executed is not false");
}

#[test]
fn a_cluster_condition_inside_do_names_the_cluster_cause_and_skips_both_branches() {
    let mut eng = engine(
        "rule \"far\" { when http trigger do lamp(1).off() if cluster.channel(3) any_on { lamp(2).off() } else { lamp(4).off() } }",
    );
    let outcome = only(&eng.handle(run("far", false), &WorldSnapshot::empty(0))).clone();
    assert_eq!(outcome.effects, vec![local_off(1)]);
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetNotExecuted));
    assert_eq!(eng.counters().actions_failed, 0, "not executed is not a failed action");
}

#[test]
fn a_dry_run_shows_the_same_refusal_without_counting_it() {
    let mut eng = engine("rule \"far\" { when http trigger do cluster.lamp(1, 6).on() }");
    let outcome = only(&eng.handle(run("far", true), &WorldSnapshot::empty(0))).clone();
    assert!(outcome.dry);
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetNotExecuted));
    assert_eq!(eng.counters().partial_outcomes, 0);
}

#[test]
fn a_cluster_trigger_never_fires_even_on_the_edges_its_local_twin_fires_on() {
    let twins = "\
rule \"far lamp\" { when cluster.lamp(0, 6) turns on do log(\"far\") }
rule \"far channel\" { when cluster.channel(3) becomes any_on do log(\"far\") }
rule \"far scene\" { when cluster.scene(1) recalled do log(\"far\") }
rule \"far input\" {
  when cluster.input(0, 3, 0) is short_press
  when cluster.input(0, 3, 0) becomes occupied
  when cluster.input(0, 3, 0).light crosses above 300
  when cluster.input(0, 3, 0).position changes
  do log(\"far\")
}
rule \"near lamp\" { when lamp(6) turns on do log(\"near\") }
rule \"near group\" { when group(3) becomes any_on do log(\"near\") }
rule \"near scene\" { when scene(1) recalled do log(\"near\") }
rule \"near input\" {
  when input(dev=3, inst=0) is short_press
  when input(dev=3, inst=0) becomes occupied
  when input(dev=3, inst=0).light crosses above 300
  when input(dev=3, inst=0).position changes
  do log(\"near\")
}
";
    let mut eng = engine(twins);
    let mut fired: Vec<String> = Vec::new();
    for (i, edge) in local_edges().into_iter().enumerate() {
        let at = WorldSnapshot::empty(10_000 * (i as u64 + 1));
        fired.extend(eng.handle(edge, &at).into_iter().map(|o| o.rule));
    }
    assert!(fired.iter().all(|rule| rule.starts_with("near")), "{fired:?}");
    let near = ["near lamp", "near group", "near scene", "near input"];
    for rule in near {
        assert!(fired.iter().any(|f| f == rule), "positive control {rule} never fired: {fired:?}");
    }
}
