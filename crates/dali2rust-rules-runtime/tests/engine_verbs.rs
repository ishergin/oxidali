mod support;

use std::collections::BTreeSet;

use dali2rust_contracts::msg::{ClusterLampAddress, ClusterRecallScope, ClusterTarget, StepKind};
use dali2rust_rules_model::{Action, ActionKind, GroupRef, InputRef, LampRef, LightTarget, NightVerb, RoomRef, RoomSwitch};
use dali2rust_rules_runtime::{Effect, Engine, EngineInput, LampState, LightVerb as V, PartialReason, WorldSnapshot};
use support::cluster::{known_cluster, record, world as in_a_cluster, CHANNEL, FAR, LAMP, SCENE};
use support::{compile, effects_of, engine, group, lamp, run, world, LINE};

const LIT: u16 = 1;
const DARK: u16 = 2;
const NO_LEVEL: u16 = 3;
const NEVER_SEEN: u16 = 9;
const LIT_GROUP: u16 = 4;
const DARK_GROUP: u16 = 5;

fn house(now_ms: u64) -> WorldSnapshot {
    let port = known_cluster();
    port.with(|held| held.part_nodes = 0b110);
    in_a_cluster(&port, now_ms).with_view(|view| {
        let lit = LampState { cct_kelvin: Some(3000), ..lamp(LIT, true, Some(100)) };
        view.lamps = vec![lit, lamp(DARK, false, Some(0)), lamp(NO_LEVEL, true, None)];
        view.groups = vec![group(LIT_GROUP, true, 0b010), group(DARK_GROUP, false, 0b100)];
    })
}

fn document(verb: &str) -> String {
    format!("rule \"other\" enabled false {{ when http trigger do log(\"o\") }}\nrule \"r\" {{ when http trigger do {verb} }}")
}

fn ran(verb: &str) -> (Vec<Effect>, Option<PartialReason>) {
    let mut eng = engine(&document(verb));
    let mut out = eng.handle(run("r"), &house(0));
    assert_eq!(out.len(), 1, "{verb}");
    let outcome = out.remove(0);
    (outcome.effects, outcome.partial)
}

fn local(id: u16) -> LightTarget {
    LightTarget::Lamp(LampRef { adapter_id: 0, id })
}

fn of_group(id: u16) -> LightTarget {
    LightTarget::Group(GroupRef { adapter_id: 0, id })
}

fn button() -> InputRef {
    InputRef { adapter_id: 0, device_short_address: 3, instance_number: 0 }
}

fn light(target: LightTarget, verb: V) -> Effect {
    Effect::Light { target, verb, hold_hcl: true }
}

fn light_verbs() -> Vec<(&'static str, Effect)> {
    vec![
        ("lamp(1).on()", light(local(1), V::On { level: None })),
        ("lamp(1).on(level=200)", light(local(1), V::On { level: Some(200) })),
        ("lamp(1).off()", light(local(1), V::Off)),
        ("lamp(1).toggle()", light(local(1), V::Off)),
        ("lamp(2).toggle(level=90)", light(local(2), V::On { level: Some(90) })),
        ("group(4).toggle()", light(of_group(4), V::Off)),
        ("group(5).toggle()", light(of_group(5), V::On { level: None })),
        ("broadcast.toggle()", light(LINE, V::Off)),
        ("lamp(1).level(0)", light(local(1), V::Level { level: 0 })),
        ("lamp(1).level(254)", light(local(1), V::Level { level: 254 })),
        ("lamp(1).level(+20)", light(local(1), V::Level { level: 120 })),
        ("lamp(1).level(+200)", light(local(1), V::Level { level: 254 })),
        ("lamp(1).level(-200)", light(local(1), V::Level { level: 0 })),
        ("lamp(2).level(lamp(1).level + 200)", light(local(2), V::Level { level: 254 })),
        ("lamp(2).level(lamp(1).level - 200)", light(local(2), V::Level { level: 0 })),
        ("lamp(1).dim(+20)", light(local(1), V::Dim { delta: 20 })),
        ("lamp(1).dim(-20)", light(local(1), V::Dim { delta: -20 })),
        ("lamp(1).dim_up()", light(local(1), V::DimUp)),
        ("lamp(1).dim_down()", light(local(1), V::DimDown)),
        ("lamp(1).dim_alternate()", light(local(1), V::DimUp)),
        ("lamp(2).dim_alternate()", light(local(2), V::Step(StepKind::OnAndUp))),
        ("lamp(1).cct(2700)", light(local(1), V::Cct { kelvin: 2700 })),
        ("lamp(1).cct(+500)", light(local(1), V::Cct { kelvin: 3500 })),
        ("lamp(1).cct(-9000)", light(local(1), V::Cct { kelvin: 0 })),
        ("lamp(2).cct(+500)", light(local(2), V::CctRelative { delta_k: 500 })),
        ("lamp(1).xy(0.313, 0.329)", light(local(1), V::Xy { x_1e4: 3130, y_1e4: 3290 })),
        ("lamp(1).rgb(255, 180, 40)", light(local(1), V::Rgb { r: 255, g: 180, b: 40 })),
        ("lamp(1).last_active()", light(local(1), V::LastActive)),
        ("lamp(1).stop_fade()", light(local(1), V::StopFade)),
        ("lamp(1).recall_max()", light(local(1), V::RecallMax)),
        ("lamp(1).recall_min()", light(local(1), V::RecallMin)),
        ("lamp(1).step_up()", light(local(1), V::Step(StepKind::Up))),
        ("lamp(1).step_down()", light(local(1), V::Step(StepKind::Down))),
        ("lamp(1).on_and_step_up()", light(local(1), V::Step(StepKind::OnAndUp))),
        ("lamp(1).step_down_and_off()", light(local(1), V::Step(StepKind::DownAndOff))),
        ("lamp(1).on(hold_hcl=false)", Effect::Light { target: local(1), verb: V::On { level: None }, hold_hcl: false }),
    ]
}

fn scene_and_hcl_verbs() -> Vec<(&'static str, Effect)> {
    let recall = |scene, target| Effect::SceneRecall { scene, target, hold_hcl: true };
    let schedule = |enabled| Effect::HclSchedule { schedule: "evening".into(), enabled };
    vec![
        ("scene(15).recall()", recall(15, None)),
        ("scene(3).recall(group(4))", recall(3, Some(of_group(4)))),
        ("scene(3).apply()", Effect::SceneApply { scene: 3, hold_hcl: true }),
        ("scene.cycle(7, 8)", recall(7, None)),
        ("scene.cycle(7, 8, lamp(1))", recall(7, Some(local(1)))),
        ("hcl.resume(group(4))", Effect::HclResume { target: of_group(4) }),
        ("hcl.hold(broadcast)", Effect::HclHold { target: LINE }),
        ("hcl.enable(\"evening\")", schedule(true)),
        ("hcl.disable(\"evening\")", schedule(false)),
    ]
}

fn input_and_state_verbs() -> Vec<(&'static str, Effect)> {
    let mqtt = |retain| Effect::MqttPublish { topic: "t".into(), payload: "p".into(), retain };
    vec![
        ("input(3, 0).feedback.on()", Effect::InputFeedback { input: button(), on: true }),
        ("input(3, 0).feedback.off()", Effect::InputFeedback { input: button(), on: false }),
        ("panel_select(group=4, selected=31)", Effect::PanelSelect { adapter_id: 0, group: 4, selected: 31 }),
        ("input(3, 0).cancel_hold()", Effect::CancelHold { input: button() }),
        ("input(3, 0).catch_movement()", Effect::CatchMovement { input: button() }),
        ("mqtt.publish(\"t\", \"p\")", mqtt(false)),
        ("mqtt.publish(\"t\", \"p\", retain=true)", mqtt(true)),
        ("log(\"x\")", Effect::Log { text: "x".into() }),
    ]
}

fn cluster_verbs() -> Vec<(&'static str, Effect)> {
    let far = ClusterTarget::Lamp(ClusterLampAddress { node: FAR, adapter: 0, lamp: LAMP });
    let sent = |target, verb| Effect::ClusterLight { target, verb, hold_hcl: true };
    let recall = |scope| Effect::ClusterScene { scene: record(SCENE), scope, hold_hcl: true };
    vec![
        ("cluster.lamp(2, 6).off()", sent(far, V::Off)),
        ("cluster.channel(3).dim_down()", sent(ClusterTarget::Channel(record(CHANNEL)), V::DimDown)),
        ("cluster.scene(1).recall()", recall(ClusterRecallScope::Node)),
        ("cluster.scene(1).recall(cluster.channel(3))", recall(ClusterRecallScope::Channel(record(CHANNEL)))),
    ]
}

fn room_verbs() -> Vec<(&'static str, Effect)> {
    let named = |verb| Effect::RoomLight { room: RoomRef::Name("Hall".into()), verb };
    vec![
        ("room(\"Hall\").on()", named(RoomSwitch::On)),
        ("room(\"Hall\").off()", named(RoomSwitch::Off)),
        ("room(32).toggle()", Effect::RoomLight { room: RoomRef::Number(32), verb: RoomSwitch::Toggle }),
        ("master(\"House\").off()", Effect::MasterSwitch { master: RoomRef::Name("House".into()), verb: RoomSwitch::Off }),
        ("master(8).toggle()", Effect::MasterSwitch { master: RoomRef::Number(8), verb: RoomSwitch::Toggle }),
        ("night.start()", Effect::NightTurn { verb: NightVerb::Start, room: None }),
        ("night.end(room(\"Hall\"))", Effect::NightTurn { verb: NightVerb::End, room: Some(RoomRef::Name("Hall".into())) }),
    ]
}

fn every_effect() -> Vec<(&'static str, Effect)> {
    [light_verbs(), scene_and_hcl_verbs(), input_and_state_verbs(), cluster_verbs(), room_verbs()].concat()
}

#[test]
fn every_verb_that_reaches_the_bus_states_its_own_effect() {
    for (verb, effect) in every_effect() {
        assert_eq!(ran(verb), (vec![effect], None), "{verb}");
    }
}

const KEPT_INSIDE: &[&str] = &[
    "after", "call", "conditional", "repeat", "rule_disable", "rule_enable", "stat_count", "timer_cancel", "timer_restart",
    "timer_start", "var_add", "var_set", "wait",
];

fn kinds_of(verb: &str) -> Vec<&'static str> {
    let set = compile(&document(verb));
    let rule = set.rules.iter().find(|rule| rule.name == "r").expect("the rule");
    rule.actions.iter().map(Action::kind).map(ActionKind::name).collect()
}

#[test]
fn no_verb_is_missing_from_the_effects_and_the_ones_kept_inside() {
    let stated: BTreeSet<&str> = every_effect().iter().flat_map(|(verb, _)| kinds_of(verb)).collect();
    let all: BTreeSet<&str> = ActionKind::ALL.into_iter().map(ActionKind::name).collect();
    let kept: BTreeSet<&str> = KEPT_INSIDE.iter().copied().collect();
    assert_eq!(all.difference(&stated).copied().collect::<BTreeSet<_>>(), kept);
}

const NOT_KNOWN: &[&str] = &[
    "lamp(9).toggle()",
    "group(9).toggle()",
    "lamp(9).level(+5)",
    "lamp(3).level(+5)",
    "lamp(1).level(var(\"none\"))",
    "lamp(1).on(level=lamp(9).level)",
    "lamp(2).toggle(level=lamp(9).level)",
    "lamp(1).cct(lamp(9).cct)",
    "scene(event.value).recall()",
    "scene(lamp(1).level).recall()",
    "scene(lamp(1).level).apply()",
    "panel_select(group=4, selected=event.option)",
    "panel_select(group=4, selected=lamp(1).level)",
];

#[test]
fn a_verb_whose_value_is_not_known_or_out_of_range_does_nothing_and_the_next_one_runs() {
    assert_eq!((LIT, DARK, NO_LEVEL, NEVER_SEEN, LIT_GROUP, DARK_GROUP), (1, 2, 3, 9, 4, 5));
    for verb in NOT_KNOWN {
        let (effects, partial) = ran(&format!("{verb} log(\"next\")"));
        assert_eq!(effects, [Effect::Log { text: "next".into() }], "{verb}");
        assert_eq!(partial, Some(PartialReason::ConditionUnevaluable), "{verb}");
    }
}

#[test]
fn a_rule_that_holds_no_schedule_says_so_in_every_verb_that_carries_it() {
    let source = "rule \"r\" hold_hcl false { when http trigger do lamp(1).on() lamp(1).off(hold_hcl=true) \
                  scene(1).recall() scene(1).apply() cluster.lamp(2, 6).off() cluster.scene(1).recall() }";
    let mut eng = engine(source);
    let held: Vec<bool> = effects_of(&eng.handle(run("r"), &house(0)))
        .iter()
        .map(|effect| match effect {
            Effect::Light { hold_hcl, .. }
            | Effect::SceneRecall { hold_hcl, .. }
            | Effect::SceneApply { hold_hcl, .. }
            | Effect::ClusterLight { hold_hcl, .. }
            | Effect::ClusterScene { hold_hcl, .. } => *hold_hcl,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(held, [false, true, false, false, false, false]);
}

fn texts(eng: &mut Engine, what: EngineInput<'_>, now_ms: u64) -> Vec<String> {
    let logged = |effect| match effect {
        Effect::Log { text } => Some(text),
        _ => None,
    };
    effects_of(&eng.handle(what, &world(now_ms))).into_iter().filter_map(logged).collect()
}

#[test]
fn an_after_runs_beside_the_rest_and_a_wait_holds_the_rest_back() {
    let mut eng = engine("rule \"r\" { when http trigger do after 2s do { log(\"later\") } log(\"now\") wait 1s log(\"held\") }");
    assert_eq!(texts(&mut eng, run("r"), 0), ["now"]);
    assert_eq!(texts(&mut eng, EngineInput::Tick, 999), [""; 0]);
    assert_eq!(texts(&mut eng, EngineInput::Tick, 1_000), ["held"]);
    assert_eq!(texts(&mut eng, EngineInput::Tick, 1_999), [""; 0]);
    assert_eq!(texts(&mut eng, EngineInput::Tick, 2_000), ["later"]);
}

#[test]
fn an_else_runs_where_the_condition_is_false_and_neither_half_where_it_is_not_known() {
    let doc = |gate: &str| format!("rule \"r\" {{ when http trigger do if {gate} {{ log(\"then\") }} else {{ log(\"else\") }} log(\"rest\") }}");
    let cases = [
        ("controller is active", ["then", "rest"].as_slice()),
        ("sun is up", &["rest"]),
        ("var(\"unset\") == 1", &["else", "rest"]),
        ("var(\"unset\") != 1", &["then", "rest"]),
    ];
    for (gate, said) in cases {
        assert_eq!(texts(&mut engine(&doc(gate)), run("r"), 0), said, "{gate}");
    }
    let off = "rule(\"other\") is enabled";
    let source = format!("{}\nrule \"other\" enabled false {{ when http trigger do log(\"o\") }}", doc(off));
    assert_eq!(texts(&mut engine(&source), run("r"), 0), ["else", "rest"]);
}

#[test]
fn a_block_a_repeat_and_their_nesting_run_in_the_written_order() {
    let source = "def \"inner\" { log(\"i\") }\ndef \"outer\" { log(\"a\") repeat 2 { call(\"inner\") } log(\"b\") }\n\
                  rule \"r\" { when http trigger do call(\"outer\") log(\"end\") }";
    assert_eq!(texts(&mut engine(source), run("r"), 0), ["a", "i", "i", "b", "end"]);
}

#[test]
fn a_rule_switched_on_by_another_is_heard_from_then_on() {
    let source = "rule \"key\" { when http trigger do rule(\"other\").enable() }\n\
                  rule \"other\" enabled false { when http trigger do log(\"o\") }";
    let mut eng = engine(source);
    assert_eq!(texts(&mut eng, run("other"), 0), [""; 0]);
    eng.handle(run("key"), &world(0));
    assert_eq!(texts(&mut eng, run("other"), 0), ["o"]);
}

#[test]
fn a_variable_takes_text_and_numbers_and_an_addition_to_text_is_refused() {
    let source = "rule \"r\" { when http trigger do var(\"v\").set(5) var(\"v\").add(-7) \
                  if var(\"v\") == -2 { log(\"sum\") } var(\"v\").set(\"day\") if var(\"v\") == \"day\" { log(\"text\") } var(\"v\").add(1) }";
    let mut eng = engine(source);
    let out = eng.handle(run("r"), &world(0));
    let texts: Vec<Effect> = ["sum", "text"].map(|text| Effect::Log { text: text.into() }).into();
    assert_eq!((effects_of(&out), out[0].partial), (texts, Some(PartialReason::ConditionUnevaluable)));
}

#[test]
fn a_counted_stat_and_a_started_timer_leave_a_trace_and_no_effect() {
    let mut eng = engine(
        "rule \"r\" { when http trigger do stat(\"n\").count() stat(\"n\").count() timer(\"t\").start(1s) }\n\
         rule \"t\" { when timer(\"t\") fires do log(\"rang\") }",
    );
    assert!(effects_of(&eng.handle(run("r"), &world(0))).is_empty());
    assert_eq!(eng.stat_counts().map(|(name, count)| (name.to_owned(), count)).collect::<Vec<_>>(), [("n".to_owned(), 2)]);
    assert_eq!(texts(&mut eng, EngineInput::Tick, 1_000), ["rang"]);
}
