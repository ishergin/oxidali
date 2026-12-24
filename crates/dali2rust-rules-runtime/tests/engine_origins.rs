mod support;

use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass, RuntimeSource};
use dali2rust_rules_runtime::runtime::engine::MAX_CHAIN_DEPTH;
use dali2rust_rules_runtime::{ActivationOutcome, ChangeOrigin, Engine, EngineInput};
use dali2rust_views::ha::face::FaceTopics;
use dali2rust_views::ha::topics::HaTopics;
use support::cluster::{known_cluster, CHANNEL, FAR, SCENE};
use support::{engine, group_turned, is_cut, lamp_turned, made_by, scene_recalled, world};

const ECHO_MS: u64 = 60;
const TIMES: u32 = 40;
const PERSON_STRIDES_MS: [u64; 3] = [700, 1_500, 1_990];

fn ran(out: &[ActivationOutcome]) -> usize {
    out.iter().filter(|outcome| outcome.partial.is_none()).count()
}

fn person(change: EngineInput<'static>) -> EngineInput<'static> {
    made_by(ChangeOrigin::Outside, change)
}

#[test]
fn eight_lamps_lit_by_one_command_each_recall_their_own_scene() {
    let rules: String = (0..8)
        .map(|n| format!("rule \"r{n}\" {{ when lamp({n}) turns on do scene({n}).recall() }}\n"))
        .collect();
    let mut eng = engine(&rules);
    for lamp in 0..8 {
        let at = 1_000 + u64::from(lamp) * 40;
        assert_eq!(ran(&eng.handle(person(lamp_turned(lamp, true)), &world(at))), 1, "lamp {lamp}");
        eng.handle(scene_recalled(lamp as u8), &world(at + 20));
    }
}

fn answers_every_time(source: &str, said: impl Fn(bool) -> EngineInput<'static>, echo: impl Fn(bool) -> EngineInput<'static>) {
    for stride in PERSON_STRIDES_MS {
        let mut eng = engine(source);
        for turn in 0..TIMES {
            let (at, lit) = (1_000 + u64::from(turn) * stride, turn.is_multiple_of(2));
            let out = eng.handle(said(lit), &world(at));
            assert_eq!(ran(&out), 1, "turn {turn} every {stride} ms\n{source}\n{out:?}");
            eng.handle(echo(lit), &world(at + ECHO_MS));
        }
    }
}

#[test]
fn a_person_is_answered_however_often_they_act() {
    answers_every_time(
        "rule \"on\" cooldown 0ms { when lamp(0) turns on do scene(1).recall() }\n\
         rule \"off\" cooldown 0ms { when lamp(0) turns off do scene(2).recall() }",
        |lit| person(lamp_turned(0, lit)),
        |lit| scene_recalled(if lit { 1 } else { 2 }),
    );
    answers_every_time(
        "rule \"panel\" cooldown 0ms { when scene(1) recalled do scene(9).recall() }",
        |_| person(scene_recalled(1)),
        |_| scene_recalled(9),
    );
    answers_every_time(
        "rule \"on\" cooldown 0ms { when group(0) becomes any_on do lamp(1).on() }\n\
         rule \"off\" cooldown 0ms { when group(0) becomes all_off do lamp(1).off() }",
        |lit| person(group_turned(0, lit)),
        |lit| lamp_turned(1, lit),
    );
    answers_every_time(
        "rule \"on\" cooldown 0ms { when lamp(0) turns on do group(2).on() }\n\
         rule \"off\" cooldown 0ms { when lamp(0) turns off do group(2).off() }",
        |lit| person(lamp_turned(0, lit)),
        |lit| lamp_turned(3, lit),
    );
}

#[test]
fn a_person_in_home_assistant_is_answered_beside_a_rule_that_publishes_elsewhere() {
    for from in [ChangeOrigin::Broker, ChangeOrigin::Cluster] {
        answers_every_time(
            "rule \"tell\" cooldown 0ms { when lamp(0) turns on when lamp(0) turns off do scene(1).recall() \
             mqtt.publish(\"zigbee2mqtt/lamp/set\", \"ON\") mqtt.publish(\"dali/ctl1/a0/vl/7/set\", \"ON\") }",
            |lit| made_by(from, lamp_turned(0, lit)),
            |_| scene_recalled(1),
        );
    }
}

fn depths_of_a_loop(eng: &mut Engine, port: &support::cluster::FakePort, echo: impl Fn(bool) -> EngineInput<'static>) -> Vec<u32> {
    let mut depths = Vec::new();
    for turn in 0..=MAX_CHAIN_DEPTH + 1 {
        let lit = turn.is_multiple_of(2);
        let at = support::cluster::world(port, 1_000 + u64::from(turn) * ECHO_MS)
            .with_view(|view| view.lamps.push(support::lamp(1, lit, None)));
        let out = eng.handle(echo(lit), &at);
        let [outcome] = out.as_slice() else { panic!("{out:?}") };
        assert_eq!(is_cut(&out), turn > MAX_CHAIN_DEPTH, "{out:?}");
        depths.push(outcome.depth);
    }
    depths
}

const FLIP: &str = "rule \"dim\" cooldown 0ms { when lamp(1) turns on do {off} }\n\
                    rule \"lift\" cooldown 0ms { when lamp(1) turns off do {on} }";

fn flip(off: &str, on: &str) -> Engine {
    engine(&FLIP.replace("{off}", off).replace("{on}", on))
}

#[test]
fn a_loop_through_any_way_back_to_the_lamp_is_cut_at_the_depth() {
    let port = known_cluster();
    port.with(|c| {
        c.own_groups.push((0, 5));
        c.own_scenes.push((0, 3));
    });
    let publishes = |topic: &str| {
        let say = |state: &str| format!("mqtt.publish(\"{topic}\", \"{state}\")");
        flip(&say("OFF"), &say("ON"))
    };
    let ha = HaTopics::new("homeassistant", "dali", "ctl1");
    let face = FaceTopics::new("homeassistant", "dali", 7);
    for (mut eng, from) in [
        (flip("lamp(1).off()", "lamp(1).on()"), ChangeOrigin::Unproven),
        (flip("scene(1).recall()", "scene(2).recall()"), ChangeOrigin::Unproven),
        (flip("cluster.channel(3).off()", "cluster.channel(3).on()"), ChangeOrigin::Cluster),
        (flip("cluster.scene(1).recall()", "cluster.scene(1).recall()"), ChangeOrigin::Cluster),
        (publishes(&ha.lamp_command_topic(0, 1)), ChangeOrigin::Broker),
        (publishes(&ha.group_command_topic(0, 4)), ChangeOrigin::Broker),
        (publishes(&ha.scene_select_command_topic(0)), ChangeOrigin::Broker),
        (publishes(&face.channel_topic(3, "set")), ChangeOrigin::Cluster),
        (publishes(&face.scene_select_topic("set")), ChangeOrigin::Cluster),
    ] {
        let depths = depths_of_a_loop(&mut eng, &port, |lit| made_by(from, lamp_turned(1, lit)));
        assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>(), "{from:?}");
    }
}

#[test]
fn a_loop_half_on_the_wire_and_half_through_the_broker_is_cut_at_the_depth() {
    let mut eng = flip("mqtt.publish(\"dali/ctl1/a0/vl/1/set\", \"OFF\")", "lamp(1).on()");
    let depths = depths_of_a_loop(&mut eng, &known_cluster(), |lit| {
        made_by(if lit { ChangeOrigin::Unproven } else { ChangeOrigin::Broker }, lamp_turned(1, lit))
    });
    assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>());
}

#[test]
fn a_neighbour_s_rule_that_answers_this_one_s_lamp_deepens_the_chain() {
    let port = known_cluster();
    port.with(|c| c.own_groups.push((0, 5)));
    let mut eng = engine("rule \"dim\" cooldown 0ms { when lamp(1) turns on do lamp(1).off() }");
    let mut depth = 0;
    for turn in 0..=u64::from(MAX_CHAIN_DEPTH) {
        let at = |ms: u64| support::cluster::world(&port, 1_000 + turn * 200 + ms);
        let out = eng.handle(made_by(ChangeOrigin::Cluster, lamp_turned(1, true)), &at(0));
        assert_eq!(out[0].depth, depth, "{out:?}");
        assert_eq!(is_cut(&out), depth > MAX_CHAIN_DEPTH);
        let answer = EngineInput::ClusterCommandSeen {
            node: FAR,
            outgoing: false,
            source: ClusterSourceClass::Rules,
            depth: depth as u8 + 1,
            target: ClusterHintTarget::Channel(CHANNEL),
        };
        eng.handle(answer, &at(100));
        depth += 2;
        if is_cut(&out) {
            return;
        }
    }
    panic!("two rules on two nodes went round without a cut");
}

#[test]
fn a_person_s_cluster_scene_is_answered_every_time_and_a_rule_s_is_a_link() {
    let port = known_cluster();
    let told = |source, depth| EngineInput::ClusterCommandSeen {
        node: FAR,
        outgoing: false,
        source,
        depth,
        target: ClusterHintTarget::Scene { scene: SCENE, channel: None },
    };
    let source = "rule \"again\" cooldown 0ms { when cluster.scene(1) recalled do cluster.scene(1).recall() }";
    for person in [ClusterSourceClass::Operator, ClusterSourceClass::HomeAssistant, ClusterSourceClass::ForeignMaster] {
        let mut eng = engine(source);
        for turn in 0..u64::from(TIMES) {
            let out = eng.handle(told(person, 0), &support::cluster::world(&port, 1_000 + turn * 700));
            assert_eq!((ran(&out), out[0].depth), (1, 0), "{person:?} {out:?}");
        }
        let rule = eng.handle(told(ClusterSourceClass::Rules, 2), &support::cluster::world(&port, 1_000 + u64::from(TIMES) * 700));
        assert_eq!(rule[0].depth, 3);
    }
}

#[test]
fn every_source_of_a_commit_says_whether_a_rule_may_have_caused_it() {
    for (source, origin) in [
        (RuntimeSource::Api, ChangeOrigin::Outside),
        (RuntimeSource::Sniffer, ChangeOrigin::Outside),
        (RuntimeSource::Hcl, ChangeOrigin::Outside),
        (RuntimeSource::ClusterHcl, ChangeOrigin::Outside),
        (RuntimeSource::Mqtt, ChangeOrigin::Broker),
        (RuntimeSource::Cluster, ChangeOrigin::Cluster),
        (RuntimeSource::Rules, ChangeOrigin::Unproven),
        (RuntimeSource::Readback, ChangeOrigin::Unproven),
        (RuntimeSource::Poller, ChangeOrigin::Unproven),
        (RuntimeSource::AdapterProxy, ChangeOrigin::Unproven),
    ] {
        assert_eq!(ChangeOrigin::from(source), origin, "{source:?}");
    }
}

#[test]
fn a_person_who_keeps_failing_a_rule_is_told_of_every_failure() {
    let mut eng = engine(
        "rule \"bad\" cooldown 0ms { when lamp(0) turns on do lamp(1).level(var(\"none\")) }\n\
         rule \"watch\" cooldown 0ms { when rule(\"bad\") fails do scene(1).recall() }",
    );
    for turn in 0..u64::from(TIMES) {
        let at = 1_000 + turn * 1_500;
        let failed = eng.handle(person(lamp_turned(0, true)), &world(at));
        assert_eq!((ran(&failed), failed[0].depth), (0, 0), "{failed:?}");
        let told = eng.handle(EngineInput::RuleFailed { name: "bad", depth: failed[0].depth }, &world(at));
        assert_eq!((ran(&told), told[0].rule.as_str()), (1, "watch"), "turn {turn}: {told:?}");
        eng.handle(scene_recalled(1), &world(at + ECHO_MS));
    }
}
