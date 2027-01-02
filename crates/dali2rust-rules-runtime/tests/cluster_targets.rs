mod support;

use dali2rust_contracts::msg::{ClusterHintTarget, ClusterLampAddress, ClusterRecallScope, ClusterSourceClass, ClusterTarget, StepKind};
use dali2rust_domain::registry::LevelLimits;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_rules_lang::RulesLangV1;
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_model::{GroupRef, LampRef, LightTarget, ReadScope, RuleCompiler};
use dali2rust_rules_runtime::runtime::engine::Commander;
use dali2rust_rules_runtime::{
    ActivationOutcome, ClusterInputReading, ClusterLampReading, Effect, Engine, EngineInput, GroupState,
    InputEventKind, LampState, LightVerb, PartialReason, WorldSnapshot, MAX_CHAIN_DEPTH,
};
use support::answered;
use support::cluster::{known_cluster, record, world, FakePort, CHANNEL, FAR, LAMP, OWN, SCENE};

fn engine(source: &str) -> Engine {
    let set = RulesLangV1.compile(source, &StubResolver::permissive()).expect("fixture compiles");
    let mut engine = Engine::new(0);
    engine.set_rules(Some(set), 0);
    engine
}

fn only(out: &[ActivationOutcome]) -> &ActivationOutcome {
    assert_eq!(out.len(), 1, "{out:?}");
    &out[0]
}

fn act(action: &str, port: &FakePort) -> ActivationOutcome {
    act_in(action, &world(port, 0))
}

fn act_in(action: &str, at: &WorldSnapshot) -> ActivationOutcome {
    let mut eng = engine(&format!("rule \"far\" {{ when http trigger do {action} }}"));
    only(&eng.handle(EngineInput::RunRule { name: "far", dry: false }, at)).clone()
}

fn far_lamp() -> ClusterTarget {
    ClusterTarget::Lamp(ClusterLampAddress { node: FAR, adapter: 0, lamp: LAMP })
}

fn sent(action: &str, port: &FakePort) -> Effect {
    let outcome = act(action, port);
    assert_eq!(outcome.partial, None, "{action}: {outcome:?}");
    assert_eq!(outcome.effects.len(), 1, "{action}: {outcome:?}");
    outcome.effects[0].clone()
}

fn lamp_verb(action: &str, port: &FakePort) -> LightVerb {
    match sent(&format!("cluster.lamp(2, 6).{action}"), port) {
        Effect::ClusterLight { target, verb, .. } if target == far_lamp() => verb,
        other => panic!("{action}: {other:?}"),
    }
}

fn channel_verb(action: &str, port: &FakePort) -> LightVerb {
    match sent(&format!("cluster.channel(3).{action}"), port) {
        Effect::ClusterLight { target: ClusterTarget::Channel(at), verb, .. } if at == record(CHANNEL) => verb,
        other => panic!("{action}: {other:?}"),
    }
}

fn refused(action: &str, port: &FakePort) -> Option<PartialReason> {
    let outcome = act(action, port);
    assert!(outcome.effects.is_empty(), "{action}: {outcome:?}");
    outcome.partial
}

#[test]
fn every_absolute_verb_on_a_cluster_lamp_maps_to_the_verb_the_cluster_carries() {
    let port = known_cluster();
    let cases = [
        ("on()", LightVerb::On { level: None }),
        ("on(level=200)", LightVerb::On { level: Some(200) }),
        ("off()", LightVerb::Off),
        ("level(120)", LightVerb::Level { level: 120 }),
        ("cct(2700)", LightVerb::Cct { kelvin: 2700 }),
        ("xy(0.3, 0.32)", LightVerb::Xy { x_1e4: 3000, y_1e4: 3200 }),
        ("rgb(1, 2, 3)", LightVerb::Rgb { r: 1, g: 2, b: 3 }),
        ("last_active()", LightVerb::LastActive),
        ("recall_max()", LightVerb::RecallMax),
        ("recall_min()", LightVerb::RecallMin),
    ];
    for (action, verb) in cases {
        assert_eq!(lamp_verb(action, &port), verb, "{action}");
    }
}

#[test]
fn a_relative_verb_on_a_cluster_lamp_resolves_against_its_cached_reading() {
    let port = known_cluster();
    assert_eq!(lamp_verb("level(-8)", &port), LightVerb::Level { level: 92 });
    assert_eq!(lamp_verb("dim(+20)", &port), LightVerb::Level { level: 120 });
    assert_eq!(lamp_verb("cct(+500)", &port), LightVerb::Cct { kelvin: 3500 });
    assert_eq!(lamp_verb("toggle()", &port), LightVerb::Off);
    port.with(|c| {
        c.lamps.insert((FAR, 0, LAMP), Some(ClusterLampReading { is_on: false, level: Some(0), kelvin: None }));
    });
    assert_eq!(lamp_verb("toggle(level=50)", &port), LightVerb::On { level: Some(50) });
    let dark = act("cluster.lamp(2, 6).dim(+20)", &port);
    assert_eq!((dark.effects.len(), dark.partial), (0, None), "dimming a dark lamp sends nothing, like a local one");
}

#[test]
fn a_verb_that_needs_the_state_of_a_lamp_the_cache_does_not_know_is_refused_by_name() {
    let port = known_cluster();
    port.with(|c| {
        c.lamps.insert((FAR, 0, LAMP), None);
    });
    for action in ["toggle()", "level(-8)", "dim(+20)", "cct(+500)"] {
        let cause = refused(&format!("cluster.lamp(2, 6).{action}"), &port);
        assert_eq!(cause, Some(PartialReason::ClusterStateUnknown), "{action}");
    }
    assert_eq!(lamp_verb("on()", &port), LightVerb::On { level: None }, "an absolute verb needs no reading");
}

#[test]
fn a_lamp_refuses_the_verbs_the_cluster_does_not_carry_to_a_lamp() {
    let port = known_cluster();
    for action in ["dim_up()", "dim_down()", "stop_fade()", "step_up()", "step_down_and_off()", "dim_alternate()"] {
        let cause = refused(&format!("cluster.lamp(2, 6).{action}"), &port);
        assert_eq!(cause, Some(PartialReason::ClusterCommandUnsupported), "{action}");
    }
}

#[test]
fn a_channel_takes_the_group_verbs_and_toggles_by_its_lit_members() {
    let port = known_cluster();
    assert_eq!(channel_verb("dim_up()", &port), LightVerb::DimUp);
    assert_eq!(channel_verb("dim_down()", &port), LightVerb::DimDown);
    assert_eq!(channel_verb("stop_fade()", &port), LightVerb::StopFade);
    assert_eq!(channel_verb("cct(2700)", &port), LightVerb::Cct { kelvin: 2700 });
    assert_eq!(channel_verb("toggle()", &port), LightVerb::Off);
    port.with(|c| {
        c.channels.insert(CHANNEL, Some(false));
    });
    assert_eq!(channel_verb("toggle()", &port), LightVerb::On { level: None });
    port.with(|c| {
        c.channels.insert(CHANNEL, None);
    });
    assert_eq!(refused("cluster.channel(3).toggle()", &port), Some(PartialReason::ClusterStateUnknown));
}

const OURS: u16 = 5;

fn with_our_part(port: &FakePort, group: GroupState) -> WorldSnapshot {
    port.with(|c| {
        c.channels.insert(CHANNEL, None);
        c.linked = vec![(0, OURS as u8)];
    });
    world(port, 0).with_view(|view| view.groups.push(group))
}

fn our_part(any_on: bool, members: u64, power_known: bool) -> GroupState {
    GroupState { adapter_id: 0, id: OURS, any_on, all_off: !any_on, members, power_known }
}

fn channel_done(action: &str, at: &WorldSnapshot) -> Result<LightVerb, Option<PartialReason>> {
    let outcome = act_in(&format!("cluster.channel(3).{action}"), at);
    match outcome.effects.first() {
        Some(Effect::ClusterLight { verb, .. }) => Ok(*verb),
        _ => Err(outcome.partial),
    }
}

#[test]
fn while_nobody_knows_the_channel_our_own_part_answers_for_it() {
    let port = known_cluster();
    let unknown = Err(Some(PartialReason::ClusterStateUnknown));
    let dark = with_our_part(&port, our_part(false, 0b11, true));
    assert_eq!(channel_done("toggle()", &dark), Ok(LightVerb::On { level: None }), "our dark lamps turn on");
    assert_eq!(channel_done("toggle()", &with_our_part(&port, our_part(true, 0b11, true))), Ok(LightVerb::Off));
    assert_eq!(channel_done("toggle()", &with_our_part(&port, our_part(true, 0b11, false))), Ok(LightVerb::Off), "one lit lamp is enough");
    assert_eq!(channel_done("toggle()", &with_our_part(&port, our_part(false, 0, true))), unknown, "no lamp of ours");
    port.with(|c| c.linked.clear());
    let elsewhere = world(&port, 0).with_view(|view| view.groups.push(our_part(false, 0b11, true)));
    assert_eq!(channel_done("toggle()", &elsewhere), unknown, "a group of ours outside the channel says nothing about it");
    let _ = with_our_part(&port, our_part(true, 0b11, true));
    port.with(|c| {
        c.channels.insert(CHANNEL, Some(false));
    });
    let known = world(&port, 0).with_view(|view| view.groups.push(our_part(true, 0b11, true)));
    assert_eq!(channel_done("toggle()", &known), Ok(LightVerb::On { level: None }), "a known channel answers for itself");
}

#[test]
fn while_nobody_knows_the_channel_nor_our_own_lamps_the_lamps_are_asked() {
    let port = known_cluster();
    let unread = with_our_part(&port, our_part(false, 0b11, false));
    let ours = LightTarget::Group(GroupRef { adapter_id: 0, id: OURS });
    let toggle = "rule \"far\" { when http trigger do cluster.channel(3).toggle() }";
    let several = "rule \"far\" { when http trigger do if first_known(cluster.channel(3)) is on { cluster.channel(3).off() } else { cluster.channel(3).on() } }";
    let run = EngineInput::RunRule { name: "far", dry: false };
    for (source, nobody) in [(toggle, PartialReason::ClusterStateUnknown), (several, PartialReason::ConditionUnevaluable)] {
        let on = LightVerb::On { level: None };
        for (lit, done) in [(Some(true), Ok(LightVerb::Off)), (Some(false), Ok(on)), (None, Err(Some(nobody)))] {
            let mut eng = engine(source);
            assert_eq!((eng.handle(run.clone(), &unread), eng.take_asks()), (vec![], vec![ours]));
            let out = answered(&mut eng, ours, lit, &unread);
            let acted = match only(&out).effects.first() {
                Some(Effect::ClusterLight { verb, .. }) => Ok(*verb),
                _ => Err(only(&out).partial),
            };
            assert_eq!(acted, done, "{source}: {lit:?}");
        }
        port.with(|c| c.refusal = Some(PartialReason::ClusterOff));
        let mut eng = engine(source);
        eng.handle(run.clone(), &unread);
        assert_eq!(eng.take_asks(), [], "a cluster that takes no command is not worth a question");
        port.with(|c| {
            c.refusal = None;
            c.channels.insert(CHANNEL, Some(true));
        });
        let known = world(&port, 0).with_view(|view| view.groups.push(our_part(false, 0b11, false)));
        assert_eq!((eng.handle(run.clone(), &known).len(), eng.take_asks()), (1, vec![]), "a known channel needs no question");
        port.with(|c| {
            c.channels.insert(CHANNEL, None);
        });
    }
}

const fn our_lamp_commanded(by: Commander) -> EngineInput<'static> {
    EngineInput::LampCommanded { adapter_id: 0, lamp_id: 1, by }
}

#[test]
fn the_second_press_on_a_channel_outlives_the_command_of_the_first() {
    let port = known_cluster();
    let line = with_our_part(&port, our_part(false, 0b11, false));
    let at = |now_ms| WorldSnapshot { now_ms, ..line.clone() };
    let ours = LightTarget::Group(GroupRef { adapter_id: 0, id: OURS });
    let press = EngineInput::RunRule { name: "far", dry: false };
    for (by, waiting) in [(Commander::PerhapsThisRule, 1), (Commander::SomebodyElse, 0)] {
        let mut eng = engine("rule \"far\" cooldown 0ms { when http trigger do cluster.channel(3).toggle() }");
        assert_eq!((eng.handle(press.clone(), &at(0)), eng.handle(press.clone(), &at(100))), (vec![], vec![]));
        let first = answered(&mut eng, ours, Some(false), &at(120));
        assert!(matches!(only(&first).effects[..], [Effect::ClusterLight { verb: LightVerb::On { level: None }, .. }]), "{first:?}");
        assert_eq!(eng.counters().continuations_pending, 1, "the second press waits");
        eng.handle(our_lamp_commanded(by), &at(250));
        assert_eq!(eng.counters().continuations_pending, waiting, "{by:?}");
    }
}

#[test]
fn a_scene_the_rule_recalled_itself_ends_no_question_of_its_own() {
    let port = known_cluster();
    let line = with_our_part(&port, our_part(false, 0b11, false));
    for (recall, after_ours) in [("cluster.scene(1).recall()", 1), ("scene(1).recall()", 1), ("scene(1).apply()", 0)] {
        for (by, waiting) in [(Commander::PerhapsThisRule, after_ours), (Commander::SomebodyElse, 0)] {
            let mut eng = engine(&format!("rule \"far\" {{ when http trigger do {recall} group({OURS}).toggle() }}"));
            let out = eng.handle(EngineInput::RunRule { name: "far", dry: false }, &line);
            assert_eq!((only(&out).effects.len(), eng.counters().continuations_pending), (1, 1), "{recall}");
            eng.handle(our_lamp_commanded(by), &line);
            assert_eq!(eng.counters().continuations_pending, waiting, "{recall}: {by:?}");
        }
    }
}

#[test]
fn every_own_group_of_a_channel_is_asked_until_one_is_lit() {
    let toggle = "rule \"far\" { when http trigger do cluster.channel(3).toggle() }";
    let run = EngineInput::RunRule { name: "far", dry: false };
    let whole = |id| LightTarget::Group(GroupRef { adapter_id: 0, id });
    let on = LightVerb::On { level: None };
    for (first, second, verb) in [
        (Some(false), Some(true), LightVerb::Off),
        (None, Some(true), LightVerb::Off),
        (Some(false), Some(false), on),
        (Some(false), None, on),
        (None, Some(false), on),
    ] {
        let port = known_cluster();
        let both = with_our_part(&port, our_part(false, 0b11, false)).with_view(|view| view.groups.push(GroupState { id: OURS + 1, ..our_part(false, 0b100, false) }));
        port.with(|c| c.linked = vec![(0, OURS as u8), (0, OURS as u8 + 1)]);
        let mut eng = engine(toggle);
        assert_eq!((eng.handle(run.clone(), &both), eng.take_asks()), (vec![], vec![whole(OURS)]));
        assert_eq!((answered(&mut eng, whole(OURS), first, &both), eng.take_asks()), (vec![], vec![whole(OURS + 1)]), "{first:?}");
        let out = answered(&mut eng, whole(OURS + 1), second, &both);
        let Some(Effect::ClusterLight { verb: done, .. }) = only(&out).effects.first() else { panic!("{first:?} {second:?}: {out:?}") };
        assert_eq!(*done, verb, "{first:?} {second:?}");
    }
}

#[test]
fn a_channel_of_many_own_groups_asks_eight_of_them_at_most() {
    let port = known_cluster();
    let own = |id| GroupState { id, ..our_part(false, 1 << id, false) };
    let line = with_our_part(&port, own(0)).with_view(|view| view.groups.extend((1..12).map(own)));
    port.with(|c| c.linked = (0..12).map(|id| (0, id)).collect());
    let mut eng = engine("rule \"far\" { when http trigger do cluster.channel(3).toggle() }");
    let mut out = eng.handle(EngineInput::RunRule { name: "far", dry: false }, &line);
    let mut asked = 0;
    while let Some(target) = eng.take_asks().pop() {
        asked += 1;
        out = answered(&mut eng, target, Some(false), &line);
    }
    assert_eq!((asked, only(&out).effects.len()), (8, 1));
}

#[test]
fn a_lit_group_of_ours_needs_no_second_question_and_a_silent_one_leaves_the_known_dark_one() {
    let toggle = "rule \"far\" { when http trigger do cluster.channel(3).toggle() }";
    let run = EngineInput::RunRule { name: "far", dry: false };
    let whole = |id| LightTarget::Group(GroupRef { adapter_id: 0, id });
    let at = |port: &FakePort, first_is_known| {
        let both = with_our_part(port, our_part(false, 0b11, first_is_known)).with_view(|view| view.groups.push(GroupState { id: OURS + 1, ..our_part(false, 0b100, false) }));
        port.with(|c| c.linked = vec![(0, OURS as u8), (0, OURS as u8 + 1)]);
        both
    };
    for (first_is_known, asked, said, done) in [(false, OURS, Some(true), LightVerb::Off), (true, OURS + 1, None, LightVerb::On { level: None })] {
        let port = known_cluster();
        let world = at(&port, first_is_known);
        let mut eng = engine(toggle);
        assert_eq!((eng.handle(run.clone(), &world), eng.take_asks()), (vec![], vec![whole(asked)]));
        let out = answered(&mut eng, whole(asked), said, &world);
        assert_eq!(eng.take_asks(), []);
        let Some(Effect::ClusterLight { verb, .. }) = only(&out).effects.first() else { panic!("{out:?}") };
        assert_eq!(*verb, done);
    }
}

#[test]
fn a_condition_on_the_channel_never_takes_our_own_part_for_the_whole() {
    let port = known_cluster();
    let dark = with_our_part(&port, our_part(false, 0b11, true));
    let mut eng = engine(
        "rule \"channel\" { when http trigger if cluster.channel(3) all_off do log(\"x\") }\n\
         rule \"group\" { when http trigger if group(5) all_off do log(\"x\") }\n\
         rule \"asked\" { when http trigger if first_known(cluster.channel(3)) is off do log(\"x\") }",
    );
    let mut ran = |rule| {
        let out = eng.handle(EngineInput::RunRule { name: rule, dry: false }, &dark);
        out.iter().any(|outcome| !outcome.effects.is_empty())
    };
    assert_eq!((ran("channel"), ran("group")), (false, false));
    assert!(ran("asked"), "a toggle's question is answered by our part");
}

#[test]
fn a_target_whose_whole_state_is_known_answers_before_a_part_of_a_channel() {
    let port = known_cluster();
    let lit = LampState { adapter_id: 0, id: 6, is_on: true, level: None, cct_kelvin: None, last_level: None, bound: true, power_known: true, limits: LevelLimits::default() };
    let at = with_our_part(&port, our_part(false, 0b11, true)).with_view(|view| view.lamps.push(lit));
    let mut eng = engine("rule \"a\" { when http trigger if first_known(cluster.channel(3), lamp(6)) is on do log(\"x\") }");
    assert_eq!(eng.handle(EngineInput::RunRule { name: "a", dry: false }, &at).len(), 1);
}

#[test]
fn a_channel_of_unknown_state_leaves_the_way_of_a_hold_to_the_lamp_after_it() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"hold\" { when input(dev=3, inst=0) is long_press_start do cluster.channel(3).dim_alternate() lamp(2).dim_alternate() }",
    );
    let mut hold = |channel, lit| {
        port.with(|c| {
            c.channels.insert(CHANNEL, channel);
        });
        let lamp = LampState { adapter_id: 0, id: 2, is_on: lit, level: None, cct_kelvin: None, last_level: None, bound: true, power_known: true, limits: LevelLimits::default() };
        let start = EngineInput::InputEvent {
            adapter_id: 0,
            short_address: Some(3),
            instance_number: Some(0),
            instance_type: Some(1),
            instance_groups: [None; 3],
            kind: InputEventKind::LongPressStart,
            value: ButtonEvent::LongPressStart.code(),
        };
        let out = eng.handle(start, &world(&port, 0).with_view(|view| view.lamps.push(lamp)));
        let verbs = only(&out).effects.iter().map(|effect| match effect {
            Effect::ClusterLight { verb, .. } | Effect::Light { verb, .. } => *verb,
            other => panic!("{other:?}"),
        });
        verbs.collect::<Vec<_>>()
    };
    let raised = LightVerb::Step(StepKind::OnAndUp);
    assert_eq!(hold(None, false), [raised; 2], "the lamp is dark");
    assert_eq!(hold(None, true), [LightVerb::DimDown; 2], "the lamp is lit");
    assert_eq!(hold(Some(false), true), [raised; 2], "a channel that is known decides");
}

#[test]
fn our_own_lamps_say_how_a_hold_dims_a_channel_nobody_knows() {
    let port = known_cluster();
    let raised = LightVerb::Step(StepKind::OnAndUp);
    assert_eq!(channel_done("dim_alternate()", &with_our_part(&port, our_part(true, 0b11, true))), Ok(LightVerb::DimUp));
    assert_eq!(channel_done("dim_alternate()", &with_our_part(&port, our_part(false, 0b11, true))), Ok(raised));
}

#[test]
fn a_cluster_scene_recall_names_its_record_and_scope() {
    let port = known_cluster();
    assert_eq!(
        sent("cluster.scene(1).recall()", &port),
        Effect::ClusterScene { scene: record(SCENE), scope: ClusterRecallScope::Node, hold_hcl: true }
    );
    assert_eq!(
        sent("cluster.scene(1).recall(cluster.channel(3))", &port),
        Effect::ClusterScene { scene: record(SCENE), scope: ClusterRecallScope::Channel(record(CHANNEL)), hold_hcl: true }
    );
    assert_eq!(refused("cluster.scene(9).recall()", &port), Some(PartialReason::ClusterTargetUnknown));
}

#[test]
fn the_own_node_number_runs_as_the_local_lamp() {
    let port = known_cluster();
    let outcome = act("cluster.lamp(1, 6).off()", &port);
    assert_eq!(
        outcome.effects,
        vec![Effect::Light { target: LightTarget::Lamp(LampRef { adapter_id: 0, id: 6 }), verb: LightVerb::Off, hold_hcl: true }]
    );
}

#[test]
fn every_cluster_refusal_is_named_and_the_local_actions_beside_it_still_run() {
    let port = known_cluster();
    let outcome = act("cluster.lamp(5, 6).on() lamp(2).off()", &port);
    assert_eq!(outcome.partial, Some(PartialReason::ClusterTargetUnknown));
    assert_eq!(outcome.effects.len(), 1, "the local action ran: {outcome:?}");
    port.with(|c| c.silent.push(FAR));
    assert_eq!(refused("cluster.lamp(2, 6).on()", &port), Some(PartialReason::ClusterNodeSilent));
    assert_eq!(refused("cluster.channel(9).on()", &port), Some(PartialReason::ClusterTargetUnknown));
    for cause in [PartialReason::ClusterOff, PartialReason::ClusterNoAddress, PartialReason::ClusterNotRunning] {
        port.with(|c| c.refusal = Some(cause));
        assert_eq!(refused("cluster.channel(3).on()", &port), Some(cause));
    }
    let mut eng = engine("rule \"far\" { when http trigger do cluster.channel(3).on() }");
    let alone = WorldSnapshot::empty(0);
    let out = eng.handle(EngineInput::RunRule { name: "far", dry: false }, &alone);
    assert_eq!(only(&out).partial, Some(PartialReason::ClusterOff), "no cluster composed");
}

#[test]
fn a_switch_is_turned_where_the_lamps_of_the_cluster_are_refused() {
    let port = known_cluster();
    port.with(|c| {
        c.refusal = Some(PartialReason::ClusterNoAddress);
        c.switches.push(CHANNEL);
    });
    assert_eq!(
        sent("cluster.channel(3).toggle()", &port),
        Effect::ClusterLight { target: ClusterTarget::Channel(record(CHANNEL)), verb: LightVerb::Off, hold_hcl: true }
    );
    assert_eq!(refused("cluster.scene(1).recall()", &port), Some(PartialReason::ClusterNoAddress));
    port.with(|c| c.switches.clear());
    assert_eq!(refused("cluster.channel(3).toggle()", &port), Some(PartialReason::ClusterNoAddress));
}

#[test]
fn the_standby_sends_no_cluster_action_and_fires_no_cluster_trigger() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"far\" { when http trigger do cluster.channel(3).on() }\n\
         rule \"heard\" { when cluster.scene(1) recalled do log(\"x\") }",
    );
    let standby = WorldSnapshot { controller_active: false, ..world(&port, 0) };
    let out = eng.handle(EngineInput::RunRule { name: "far", dry: false }, &standby);
    assert_eq!(only(&out).partial, Some(PartialReason::ControllerPassive));
    assert!(eng.handle(scene_seen(FAR, ClusterSourceClass::Operator, 0), &standby).is_empty());
    assert_eq!(only(&eng.handle(scene_seen(FAR, ClusterSourceClass::Operator, 0), &world(&port, 1))).rule, "heard");
}

#[test]
fn a_condition_on_an_unknown_value_is_false_and_the_dry_run_names_why() {
    let port = known_cluster();
    port.with(|c| {
        c.channels.insert(CHANNEL, None);
    });
    let mut eng = engine("rule \"lit\" { when http trigger if cluster.channel(3) any_on do log(\"x\") }");
    let wet = eng.handle(EngineInput::RunRule { name: "lit", dry: false }, &world(&port, 0));
    assert!(wet.is_empty(), "a false condition activates nothing: {wet:?}");
    let dry = eng.handle(EngineInput::RunRule { name: "lit", dry: true }, &world(&port, 0));
    assert_eq!(only(&dry).partial, Some(PartialReason::ClusterStateUnknown));
    port.with(|c| {
        c.channels.insert(CHANNEL, Some(true));
    });
    let known = eng.handle(EngineInput::RunRule { name: "lit", dry: false }, &world(&port, 0));
    assert_eq!(only(&known).partial, None, "positive control");
}

#[test]
fn a_lamp_and_an_input_condition_read_the_cache_and_the_own_node_reads_local_state() {
    let port = known_cluster();
    port.with(|c| {
        c.inputs.insert((FAR, 3, 0), ClusterInputReading { occupied: Some(true), light: Some(400) });
    });
    let source = "rule \"a\" { when http trigger if cluster.lamp(2, 6).level >= 100 do log(\"x\") }\n\
                  rule \"b\" { when http trigger if cluster.input(2, 3, 0) is occupied do log(\"x\") }\n\
                  rule \"c\" { when http trigger if cluster.input(2, 3, 0).light above 300 do log(\"x\") }\n\
                  rule \"d\" { when http trigger if cluster.lamp(1, 6) is on do log(\"x\") }";
    let mut eng = engine(source);
    let lit = LampState { adapter_id: 0, id: 6, is_on: true, level: Some(1), cct_kelvin: None, last_level: None, bound: true, power_known: true, limits: LevelLimits::default() };
    let at = world(&port, 0).with_view(|view| view.lamps.push(lit));
    for rule in ["a", "b", "c", "d"] {
        assert_eq!(eng.handle(EngineInput::RunRule { name: rule, dry: false }, &at).len(), 1, "{rule}");
    }
    port.with(|c| {
        c.inputs.insert((FAR, 3, 0), ClusterInputReading { occupied: None, light: Some(0x3FF) });
        c.lamps.insert((FAR, 0, LAMP), None);
    });
    let at = at.with_view(|view| view.lamps.clear());
    for rule in ["a", "b", "c", "d"] {
        let dry = eng.handle(EngineInput::RunRule { name: rule, dry: true }, &at);
        assert!(only(&dry).partial.is_some_and(PartialReason::names_the_cluster), "{rule}: {dry:?}");
    }
}

#[test]
fn the_first_target_of_the_house_whose_state_is_known_answers_for_the_others() {
    let port = known_cluster();
    let holds = |condition: &str, dark_lamp: bool| {
        let source = format!("rule \"a\" {{ when http trigger if {condition} do lamp(7).off() }}");
        let lamp = LampState { adapter_id: 0, id: 6, is_on: !dark_lamp, level: None, cct_kelvin: None, last_level: None, bound: true, power_known: true, limits: LevelLimits::default() };
        let at = world(&port, 0).with_view(|view| view.lamps.push(lamp));
        let ran = engine(&source).handle(EngineInput::RunRule { name: "a", dry: false }, &at);
        ran.iter().map(|outcome| outcome.effects.len()).sum::<usize>()
    };
    let known = format!("first_known(cluster.channel({CHANNEL}), lamp(6)) is on");
    assert_eq!(holds(&known, true), 1, "the channel is lit");
    port.with(|c| {
        c.channels.insert(CHANNEL, None);
    });
    assert_eq!((holds(&known, true), holds(&known, false)), (0, 1), "nobody knows the channel, the lamp decides");
    let nobody = |state: &str| holds(&format!("first_known(cluster.channel({CHANNEL}), cluster.lamp(2, 40)) {state}"), true);
    assert_eq!((nobody("is on"), nobody("is off")), (0, 0), "neither on nor off");
}

#[test]
fn a_neighbour_s_lamp_that_is_not_a_cluster_lamp_refuses_a_rule_s_command_and_still_answers_its_condition() {
    let port = known_cluster();
    assert_eq!(lamp_verb("level(40)", &port), LightVerb::Level { level: 40 }, "positive control");
    port.with(|c| c.not_shared.push((FAR, 0, LAMP)));
    for action in ["cluster.lamp(2, 6).level(40)", "cluster.lamp(2, 6).off()", "cluster.lamp(2, 6).toggle()"] {
        assert_eq!(refused(action, &port), Some(PartialReason::LampNotShared), "{action}");
    }
    let mut eng = engine("rule \"lit\" { when http trigger if cluster.lamp(2, 6) is on do log(\"x\") }");
    let read = eng.handle(EngineInput::RunRule { name: "lit", dry: false }, &world(&port, 0));
    assert_eq!(only(&read).partial, None, "a condition reads a lamp that is not a cluster lamp: {read:?}");
}

fn lamp_edge(node: u8, was_on: bool, is_on: bool) -> EngineInput<'static> {
    EngineInput::ClusterLampChanged {
        node,
        adapter_id: 0,
        lamp: LAMP,
        is_on,
        level: Some(if is_on { 200 } else { 0 }),
        was_on,
        previous_level: Some(if was_on { 200 } else { 0 }),
    }
}

#[test]
fn a_neighbour_s_lamp_turning_on_fires_its_trigger_and_no_other() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"far on\" { when cluster.lamp(2, 6) turns on do log(\"x\") }\n\
         rule \"far crosses\" { when cluster.lamp(2, 6).level crosses above 100 do log(\"x\") }\n\
         rule \"other node\" { when cluster.lamp(5, 6) turns on do log(\"x\") }",
    );
    let fired: Vec<String> = eng.handle(lamp_edge(FAR, false, true), &world(&port, 0)).into_iter().map(|o| o.rule).collect();
    assert_eq!(fired, ["far crosses", "far on"]);
    assert!(eng.handle(lamp_edge(FAR, true, false), &world(&port, 10_000)).is_empty());
}

#[test]
fn a_trigger_on_the_own_node_binds_to_the_local_facts() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"own lamp\" { when cluster.lamp(1, 6) turns on do log(\"x\") }\n\
         rule \"own press\" { when cluster.input(1, 3, 0) is short_press do log(\"x\") }",
    );
    let local = support::lamp_turned(6, true);
    assert_eq!(only(&eng.handle(local, &world(&port, 0))).rule, "own lamp");
    let press = EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(3),
        instance_number: Some(0),
        instance_type: Some(1),
        instance_groups: [None; 3],
        kind: InputEventKind::ShortPress,
        value: 2,
    };
    assert_eq!(only(&eng.handle(press, &world(&port, 10_000))).rule, "own press");
    assert!(eng.handle(lamp_edge(OWN, false, true), &world(&port, 20_000)).is_empty(), "the own node is not a neighbour");
}

fn far_input(kind: InputEventKind, value: u16) -> EngineInput<'static> {
    EngineInput::ClusterInputEvent {
        node: FAR,
        adapter_id: 0,
        short_address: 3,
        instance_number: Some(0),
        instance_type: Some(1),
        instance_groups: [Some(4), None, None],
        kind,
        value,
    }
}

#[test]
fn a_neighbour_s_input_fires_every_local_form_and_a_local_input_fires_none() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"press\" { when cluster.input(2, 3, 0) is short_press do log(\"x\") }\n\
         rule \"grouped\" { when cluster.input(2, group=4) is short_press do log(\"x\") }\n\
         rule \"occupied\" { when cluster.input(2, 3, 0) becomes occupied do log(\"x\") }\n\
         rule \"light\" { when cluster.input(2, 3, 0).light crosses above 300 do log(\"x\") }\n\
         rule \"moved\" { when cluster.input(2, 3, 0).position changes do log(\"x\") }",
    );
    let mut at = 0;
    let mut fire = |input| {
        at += 10_000;
        eng.handle(input, &world(&port, at)).into_iter().map(|o| o.rule).collect::<Vec<_>>()
    };
    assert_eq!(fire(far_input(InputEventKind::ShortPress, 2)), ["grouped", "press"]);
    assert_eq!(fire(far_input(InputEventKind::BecameOccupied, 2)), ["occupied"]);
    assert!(fire(far_input(InputEventKind::LightCrossedAbove, 200)).is_empty(), "the first report is the baseline");
    assert_eq!(fire(far_input(InputEventKind::LightCrossedAbove, 400)), ["light"]);
    assert_eq!(fire(far_input(InputEventKind::PositionChanged, 1)), ["moved"]);
    let local = EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(3),
        instance_number: Some(0),
        instance_type: Some(1),
        instance_groups: [Some(4), None, None],
        kind: InputEventKind::ShortPress,
        value: 2,
    };
    assert!(fire(local).is_empty(), "a local press is not the neighbour's");
}

#[test]
fn a_neighbour_that_falls_silent_forgets_its_light_so_its_return_is_a_new_baseline() {
    let port = known_cluster();
    port.with(|c| {
        c.inputs.insert((FAR, 3, 0), ClusterInputReading { occupied: None, light: Some(200) });
    });
    let mut eng = engine("rule \"light\" { when cluster.input(2, 3, 0).light crosses above 300 do log(\"x\") }");
    let mut at = 0;
    let mut fire = |input| {
        at += 10_000;
        eng.handle(input, &world(&port, at)).into_iter().map(|o| o.rule).collect::<Vec<_>>()
    };
    assert!(fire(far_input(InputEventKind::LightCrossedAbove, 200)).is_empty(), "the first report is the baseline");
    port.with(|c| c.silent.push(FAR));
    fire(EngineInput::Tick);
    port.with(|c| c.silent.clear());
    fire(EngineInput::Tick);
    assert!(fire(far_input(InputEventKind::LightCrossedAbove, 400)).is_empty(), "the silence forgot the old value");
    assert_eq!(fire(far_input(InputEventKind::LightCrossedAbove, 200)), Vec::<String>::new());
    assert_eq!(fire(far_input(InputEventKind::LightCrossedAbove, 400)), ["light"]);
}

fn scene_seen(node: u8, source: ClusterSourceClass, depth: u8) -> EngineInput<'static> {
    EngineInput::ClusterCommandSeen {
        node,
        outgoing: false,
        source,
        depth,
        target: ClusterHintTarget::Scene { scene: SCENE, channel: None },
    }
}

#[test]
fn with_no_rules_loaded_only_a_rules_hint_needs_a_view_of_the_world() {
    let empty = Engine::new(0);
    assert!(!empty.reads_the_world(&EngineInput::Tick));
    assert!(!empty.reads_the_world(&scene_seen(FAR, ClusterSourceClass::Operator, 1)));
    assert!(empty.reads_the_world(&scene_seen(FAR, ClusterSourceClass::Rules, 1)));
    let alone = WorldSnapshot::empty(0);
    assert!(empty.reads_the_view(&scene_seen(FAR, ClusterSourceClass::Rules, 1), &alone));
    assert!(!empty.reads_the_view(&scene_seen(FAR, ClusterSourceClass::Operator, 1), &alone));
    let loaded = engine("rule \"x\" { when group(5) becomes any_on do log(\"x\") }");
    assert!(loaded.reads_the_world(&EngineInput::Tick));
}

#[test]
fn a_received_rules_depth_seeds_the_chain_so_the_fifth_activation_is_cut() {
    let port = known_cluster();
    let source = "rule \"answer\" { when cluster.scene(1) recalled do cluster.channel(3).on() }";
    let mut eng = engine(source);
    let below = eng.handle(scene_seen(FAR, ClusterSourceClass::Rules, MAX_CHAIN_DEPTH as u8 - 1), &world(&port, 0));
    assert_eq!((only(&below).partial, only(&below).depth), (None, MAX_CHAIN_DEPTH));
    let mut eng = engine(source);
    let cut = eng.handle(scene_seen(FAR, ClusterSourceClass::Rules, MAX_CHAIN_DEPTH as u8), &world(&port, 0));
    assert_eq!(only(&cut).partial, Some(PartialReason::ChainDepth));
    assert_eq!(eng.counters().chain_depth_exceeded, 1);
    let mut eng = engine(source);
    let operator = eng.handle(scene_seen(FAR, ClusterSourceClass::Operator, MAX_CHAIN_DEPTH as u8), &world(&port, 0));
    assert_eq!(only(&operator).depth, 0, "only a rule's command carries a depth");
}

#[test]
fn a_rules_command_received_for_a_channel_chains_the_local_group_it_moves() {
    let port = known_cluster();
    port.with(|c| c.own_groups.push((0, 5)));
    let mut eng = engine("rule \"group\" { when group(5) becomes any_on do log(\"x\") }");
    let hint = EngineInput::ClusterCommandSeen {
        node: FAR,
        outgoing: false,
        source: ClusterSourceClass::Rules,
        depth: 2,
        target: ClusterHintTarget::Channel(CHANNEL),
    };
    assert!(eng.handle(hint, &world(&port, 0)).is_empty());
    let edge = support::group_turned(5, true);
    assert_eq!(only(&eng.handle(edge, &world(&port, 100))).depth, 3);
}

#[test]
fn a_rule_that_recalls_its_own_part_of_the_cluster_scene_it_hears_is_cut_at_the_depth() {
    let port = known_cluster();
    port.with(|c| c.own_scenes.push((0, 3)));
    let mut eng = engine("rule \"echo\" cooldown 0ms { when cluster.scene(1) recalled do scene(3).recall() }");
    let forwarded = |source, depth| EngineInput::ClusterCommandSeen {
        node: OWN,
        outgoing: true,
        source,
        depth,
        target: ClusterHintTarget::Scene { scene: SCENE, channel: None },
    };
    let mut hint = forwarded(ClusterSourceClass::Operator, 0);
    let mut depths = Vec::new();
    for step in 0..=MAX_CHAIN_DEPTH + 1 {
        let depth = only(&eng.handle(hint, &world(&port, u64::from(step) * 100))).depth;
        depths.push(depth);
        hint = forwarded(ClusterSourceClass::Rules, u8::try_from(depth).expect("a small depth"));
    }
    assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>());
    assert_eq!(eng.counters().chain_depth_exceeded, 1, "the echo through its own forwarded scene is cut");
}

#[test]
fn a_rule_that_flips_a_channel_on_its_member_lamp_s_announced_state_is_cut_at_the_depth() {
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let mut eng = engine(
        "rule \"dim\" cooldown 0ms { when cluster.lamp(2, 6) turns on do cluster.channel(3).off() }\n\
         rule \"lift\" cooldown 0ms { when cluster.lamp(2, 6) turns off do cluster.channel(3).on() }",
    );
    let depths: Vec<_> = (0..=MAX_CHAIN_DEPTH + 1)
        .map(|step| {
            let edge = lamp_edge(FAR, step % 2 == 1, step % 2 == 0);
            only(&eng.handle(edge, &world(&port, u64::from(step) * 100))).depth
        })
        .collect();
    assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>());
    assert_eq!(eng.counters().chain_depth_exceeded, 1, "the channel's member node answers through its lamp state");
}

#[test]
fn a_rule_s_forwarded_local_command_chains_the_answering_state_of_the_nodes_holding_its_channel() {
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let mut eng = engine("rule \"answer\" { when cluster.lamp(2, 6) turns on do log(\"x\") }");
    let forwarded = EngineInput::ClusterCommandSeen {
        node: OWN,
        outgoing: true,
        source: ClusterSourceClass::Rules,
        depth: 2,
        target: ClusterHintTarget::Channel(CHANNEL),
    };
    assert!(eng.handle(forwarded, &world(&port, 0)).is_empty());
    assert_eq!(only(&eng.handle(lamp_edge(FAR, false, true), &world(&port, 100))).depth, 3);
}

#[test]
fn a_rule_that_answers_a_channel_s_state_with_its_member_lamp_is_cut_at_the_depth() {
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let mut eng = engine(
        "rule \"dim\" cooldown 0ms { when cluster.channel(3) becomes any_on do cluster.lamp(2, 6).off() }\n\
         rule \"lift\" cooldown 0ms { when cluster.channel(3) becomes all_off do cluster.lamp(2, 6).on() }",
    );
    let depths: Vec<_> = (0..=MAX_CHAIN_DEPTH + 1)
        .map(|step| {
            let any_on = step % 2 == 0;
            let edge = EngineInput::ClusterChannelChanged { channel: CHANNEL, reads: ReadScope::Cluster, any_on, was_any_on: !any_on };
            only(&eng.handle(edge, &world(&port, u64::from(step) * 100))).depth
        })
        .collect();
    assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>());
    assert_eq!(eng.counters().chain_depth_exceeded, 1, "the lamp's node answers through the channel's state");
}

#[test]
fn a_neighbour_instance_missing_from_its_inventory_keeps_its_light_baseline() {
    let port = known_cluster();
    let mut eng = engine("rule \"light\" { when cluster.input(2, 3, 0).light crosses above 300 do log(\"x\") }");
    let mut at = 0;
    let mut fire = |input| {
        at += 10_000;
        eng.handle(input, &world(&port, at)).into_iter().map(|o| o.rule).collect::<Vec<_>>()
    };
    assert!(fire(far_input(InputEventKind::LightCrossedAbove, 200)).is_empty(), "the first report is the baseline");
    fire(EngineInput::Tick);
    assert_eq!(fire(far_input(InputEventKind::LightCrossedAbove, 400)), ["light"]);
}

#[test]
fn a_rule_s_own_cluster_effect_chains_the_neighbour_s_answering_state() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"send\" { when http trigger do cluster.lamp(2, 6).on() }\n\
         rule \"answer\" { when cluster.lamp(2, 6) turns on do log(\"x\") }",
    );
    eng.handle(EngineInput::RunRule { name: "send", dry: false }, &world(&port, 0));
    assert_eq!(only(&eng.handle(lamp_edge(FAR, false, true), &world(&port, 100))).depth, 1);
}

#[test]
fn a_standby_hears_the_local_trigger_of_a_rule_whose_first_trigger_names_the_cluster() {
    let port = known_cluster();
    let mut eng = engine(
        "rule \"both\" { when cluster.input(1, 3, 0) is press when input(dev=3, inst=0) is press do log(\"x\") }",
    );
    let press = EngineInput::InputEvent {
        adapter_id: 0,
        short_address: Some(3),
        instance_number: Some(0),
        instance_type: None,
        instance_groups: [None; 3],
        kind: InputEventKind::Press,
        value: 1,
    };
    let standby = WorldSnapshot { controller_active: false, ..world(&port, 0) };
    assert_eq!(only(&eng.handle(press.clone(), &standby)).trigger_kind, "input_event");
    assert_eq!(only(&eng.handle(press, &world(&port, 1))).trigger_kind, "cluster_input_event");
}

#[test]
fn a_channel_s_edge_answers_a_command_to_a_lamp_of_its_own_part() {
    let port = known_cluster();
    port.with(|c| c.own_groups = vec![(0, 2)]);
    let mut eng = engine("rule \"loop\" { when cluster.channel(3) becomes any_on do lamp(1).off() }");
    let mut depth_at = |now: u64, members: u64| {
        let group = GroupState { adapter_id: 0, id: 2, any_on: true, all_off: false, members, power_known: true };
        let at = world(&port, now).with_view(|view| view.groups = vec![group]);
        let lit = EngineInput::ClusterChannelChanged { channel: CHANNEL, reads: ReadScope::Cluster, any_on: true, was_any_on: false };
        only(&eng.handle(lit, &at)).depth
    };
    assert_eq!((depth_at(1_000, 0b10), depth_at(2_000, 0b10), depth_at(3_000, 0b01)), (0, 1, 0));
}

#[test]
fn a_command_to_a_channel_is_a_link_to_the_nodes_that_hold_it_and_to_no_other() {
    const ELSEWHERE: u8 = 3;
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let mut eng = engine(
        "rule \"start\" { when http trigger do cluster.channel(3).on() }\n\
         rule \"far\" cooldown 0ms { when cluster.lamp(2, 6) turns on do log(\"x\") }\n\
         rule \"elsewhere\" cooldown 0ms { when cluster.lamp(3, 6) turns on do log(\"x\") }",
    );
    eng.handle(EngineInput::RunRule { name: "start", dry: false }, &world(&port, 0));
    assert_eq!(only(&eng.handle(lamp_edge(FAR, false, true), &world(&port, 100))).depth, 1);
    assert_eq!(only(&eng.handle(lamp_edge(ELSEWHERE, false, true), &world(&port, 100))).depth, 0);
}

#[test]
fn a_rules_command_received_for_the_whole_cluster_chains_every_lamp_of_this_node() {
    let port = known_cluster();
    let lit = |now_ms| world(&port, now_ms).with_view(|view| view.lamps.push(support::lamp(1, true, Some(200))));
    let mut eng = engine("rule \"lamp\" { when lamp(1) turns on do log(\"x\") }");
    let hint = EngineInput::ClusterCommandSeen {
        node: FAR,
        outgoing: false,
        source: ClusterSourceClass::Rules,
        depth: 2,
        target: ClusterHintTarget::All,
    };
    assert!(eng.handle(hint, &lit(0)).is_empty());
    assert_eq!(only(&eng.handle(support::lamp_turned(1, true), &lit(100))).depth, 3);
}

#[test]
fn the_same_lamp_and_input_of_another_neighbour_start_nothing() {
    const ELSEWHERE: u8 = 3;
    let port = known_cluster();
    let wakes = |trigger: &str, input: EngineInput<'static>| {
        let mut eng = engine(&format!("rule \"r\" {{ when {trigger} do log(\"x\") }}"));
        !eng.handle(input, &world(&port, 0)).is_empty()
    };
    let press_at = |from: u8| match far_input(InputEventKind::Press, 1) {
        EngineInput::ClusterInputEvent {
            adapter_id, short_address, instance_number, instance_type, instance_groups, kind, value, ..
        } => EngineInput::ClusterInputEvent {
            node: from, adapter_id, short_address, instance_number, instance_type, instance_groups, kind, value,
        },
        other => other,
    };
    for (node, heard) in [(FAR, true), (ELSEWHERE, false)] {
        assert_eq!(wakes("cluster.lamp(2, 6) turns on", lamp_edge(node, false, true)), heard, "lamp of node {node}");
        assert_eq!(wakes("cluster.input(2, 3, 0) is press", press_at(node)), heard, "input of node {node}");
    }
}

#[test]
fn a_neighbour_s_light_equal_to_the_bound_is_neither_above_nor_below_it() {
    let port = known_cluster();
    let holds = |light: u16, side: &str| {
        port.with(|c| {
            c.inputs.insert((FAR, 3, 0), ClusterInputReading { occupied: None, light: Some(light) });
        });
        let mut eng = engine(&format!(
            "rule \"l\" {{ when http trigger if cluster.input(2, 3, 0).light {side} 300 do log(\"x\") }}"
        ));
        !eng.handle(EngineInput::RunRule { name: "l", dry: false }, &world(&port, 0)).is_empty()
    };
    for (light, above, below) in [(299, false, true), (300, false, false), (301, true, false)] {
        assert_eq!((holds(light, "above"), holds(light, "below")), (above, below), "{light}");
    }
}
