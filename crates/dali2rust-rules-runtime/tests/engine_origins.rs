mod support;

use dali2rust_contracts::msg::{ClusterHintTarget, ClusterSourceClass, RuntimeSource};
use dali2rust_contracts::CORRELATION_NONE;
use dali2rust_rules_runtime::runtime::engine::{CHAIN_WINDOW_MS, MAX_CHAIN_DEPTH, MAX_KEY_ROUNDS};
use dali2rust_rules_runtime::{ActivationOutcome, ChangeOrigin, Engine, EngineInput, WorldSnapshot};
use dali2rust_views::ha::face::FaceTopics;
use dali2rust_views::ha::topics::HaTopics;
use support::cluster::{known_cluster, CHANNEL, FAR, LAMP, OWN, SCENE};
use support::{engine, group, group_turned, is_cut, lamp_turned, made_by, night_turned, scene_recalled, world};

const ECHO_MS: u64 = 60;
const TIMES: u32 = MAX_KEY_ROUNDS + 1;
const ROUNDS: usize = TIMES as usize;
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
        (publishes(&ha.master_switch_command_topic(3)), RuntimeSource::Rooms.into()),
        (publishes(&ha.master_switch_command_topic(3)), ChangeOrigin::Cluster),
    ] {
        let depths = depths_of_a_loop(&mut eng, &port, |lit| made_by(from, lamp_turned(1, lit)));
        assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>(), "{from:?}");
    }
}

#[test]
fn a_loop_of_the_night_through_any_way_back_is_cut_at_the_depth() {
    let ha = HaTopics::new("homeassistant", "dali", "ctl1");
    let (topic, master) = (ha.night_command_topic(), ha.master_switch_command_topic(1));
    let published = |payload: &str| format!("mqtt.publish(\"{topic}\", \"{payload}\")");
    let port = known_cluster();
    for (end, start, from) in [
        ("night.end()".to_owned(), "night.start()".to_owned(), ChangeOrigin::Unproven),
        ("night.end(room(1))".to_owned(), "night.start(room(1))".to_owned(), ChangeOrigin::Unproven),
        (published("OFF"), published("ON"), ChangeOrigin::Broker),
        (published("OFF"), format!("mqtt.publish(\"{master}\", \"OFF\")"), ChangeOrigin::Broker),
    ] {
        let mut eng = engine(&format!(
            "rule \"end\" cooldown 0ms {{ when night starts do {end} }}\nrule \"start\" cooldown 0ms {{ when night ends do {start} }}"
        ));
        let depths = depths_of_a_loop(&mut eng, &port, |is_night| made_by(from, night_turned(is_night)));
        assert_eq!(depths, (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>(), "{end}");
    }
}

#[test]
fn a_key_of_a_room_is_no_answer_to_a_lamp_a_rule_told_through_the_broker() {
    let ha = HaTopics::new("homeassistant", "dali", "ctl1");
    let port = known_cluster();
    let topics = [ha.lamp_command_topic(0, 1), "dali/ctl1/house/master_x/set".to_owned(), "dali/ctl1/house/other/set".to_owned()];
    for topic in topics {
        let mut eng = flip(&format!("mqtt.publish(\"{topic}\", \"OFF\")"), &format!("mqtt.publish(\"{topic}\", \"ON\")"));
        for (turn, lit) in [true, false, true].into_iter().enumerate() {
            let at = support::cluster::world(&port, 1_000 + turn as u64 * ECHO_MS).with_view(|view| view.lamps.push(support::lamp(1, lit, None)));
            let out = eng.handle(made_by(ChangeOrigin::Rooms, lamp_turned(1, lit)), &at);
            assert_eq!(out[0].depth, 0, "{topic}: {out:?}");
        }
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

const ANSWER_MS: u64 = 200;
const BLINK: &str = "rule \"dark\" cooldown 0ms { when lamp(1) turns on do lamp(1).off() }";

fn undone(eng: &mut Engine, from: ChangeOrigin, start_ms: u64, stride_ms: u64, times: usize) -> usize {
    let mut answered = 0;
    for turn in 0..times {
        let at = start_ms + turn as u64 * stride_ms;
        let out = eng.handle(made_by(from, lamp_turned(1, true)), &world(at));
        assert_eq!(out.len(), 1, "{out:?}");
        if is_cut(&out) {
            break;
        }
        answered += 1;
        eng.handle(lamp_turned(1, false), &world(at + ECHO_MS));
    }
    answered
}

#[test]
fn a_light_another_system_puts_back_each_time_is_left_alone_in_the_end() {
    for source in [RuntimeSource::Sniffer, RuntimeSource::Mqtt, RuntimeSource::Cluster, RuntimeSource::Api] {
        let answered = undone(&mut engine(BLINK), source.into(), 1_000, 2 * ANSWER_MS, 1_000);
        assert_eq!(answered, ROUNDS, "{source:?}");
    }
}

#[test]
fn a_person_who_puts_the_light_back_fifteen_times_loses_nothing() {
    assert_eq!(undone(&mut engine(BLINK), ChangeOrigin::Outside, 1_000, 400, 15), 15);
}

#[test]
fn a_rule_cut_against_another_system_works_again_after_a_pause() {
    let mut eng = engine(BLINK);
    let stride = 2 * ANSWER_MS;
    for start in [1_000, 100_000] {
        assert_eq!(undone(&mut eng, ChangeOrigin::Outside, start, stride, 1_000), ROUNDS);
    }
    let after_the_cut = 100_000 + ROUNDS as u64 * stride + CHAIN_WINDOW_MS;
    assert_eq!(undone(&mut eng, ChangeOrigin::Outside, after_the_cut, stride, 1), 1, "two seconds after the cut");
}

#[test]
fn a_house_that_undoes_a_group_is_left_alone_in_the_end() {
    let mut eng = engine("rule \"dark\" cooldown 0ms { when group(0) becomes any_on do group(0).off() }");
    let cut = (0..1_000u64).position(|turn| {
        let at = 1_000 + turn * 400;
        let out = eng.handle(person(group_turned(0, true)), &world(at));
        eng.handle(group_turned(0, false), &world(at + ECHO_MS));
        is_cut(&out)
    });
    assert_eq!(cut, Some(ROUNDS));
}

#[test]
fn the_rounds_of_one_lamp_are_not_those_of_the_next() {
    let rules: String = (0..8)
        .map(|n| format!("rule \"r{n}\" cooldown 0ms {{ when lamp({n}) turns on do scene({n}).recall() }}\n"))
        .collect();
    let mut eng = engine(&rules);
    for turn in 0..10 {
        for lamp in 0..8 {
            let at = 1_000 + turn * 700 + u64::from(lamp) * 40;
            assert_eq!(ran(&eng.handle(person(lamp_turned(lamp, true)), &world(at))), 1, "lamp {lamp}, turn {turn}");
        }
    }
}

#[test]
fn a_loop_through_the_cluster_s_topics_and_a_neighbour_s_lamp_is_cut_at_the_depth() {
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let face = FaceTopics::new("homeassistant", "dali", 7);
    for topic in [face.channel_topic(3, "set"), face.scene_select_topic("set")] {
        let mut eng = engine(&format!(
            "rule \"dim\" cooldown 0ms {{ when cluster.lamp(2, 6) turns on do mqtt.publish(\"{topic}\", \"OFF\") }}\n\
             rule \"lift\" cooldown 0ms {{ when cluster.lamp(2, 6) turns off do mqtt.publish(\"{topic}\", \"ON\") }}"
        ));
        assert_eq!(depths_of_a_loop(&mut eng, &port, |lit| far_lamp(LAMP, lit)), (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>(), "{topic}");
    }
}

#[test]
fn a_rule_that_selects_the_cluster_scene_it_hears_is_cut_at_the_depth() {
    let topic = FaceTopics::new("homeassistant", "dali", 7).scene_select_topic("set");
    let mut eng = engine(&format!(
        "rule \"again\" cooldown 0ms {{ when cluster.scene(1) recalled do mqtt.publish(\"{topic}\", \"Scene 1\") }}"
    ));
    let selected = |_| EngineInput::ClusterCommandSeen {
        node: OWN,
        outgoing: true,
        source: ClusterSourceClass::HomeAssistant,
        depth: 0,
        target: ClusterHintTarget::Scene { scene: SCENE, channel: None },
    };
    assert_eq!(depths_of_a_loop(&mut eng, &known_cluster(), selected), (0..=MAX_CHAIN_DEPTH + 1).collect::<Vec<_>>());
}

#[test]
fn siblings_of_one_cause_run_at_its_depth_and_one() {
    let answers = |n: u8| if n.is_multiple_of(2) { format!("scene({n}).recall()") } else { format!("group({n}).on()") };
    let rules: String =
        (0..8).map(|n| format!("rule \"r{n}\" cooldown 0ms {{ when lamp({n}) turns on do {} }}\n", answers(n))).collect();
    for depth in 0..u8::try_from(MAX_CHAIN_DEPTH).expect("a small depth") {
        let mut eng = engine(&rules);
        for lamp in 0..8 {
            let caused = made_by(ChangeOrigin::Rule { depth }, lamp_turned(lamp, true));
            let out = eng.handle(caused, &world(1_000 + u64::from(lamp) * 15));
            let depths: Vec<u32> = out.iter().map(|outcome| outcome.depth).collect();
            assert_eq!((ran(&out), depths), (1, vec![u32::from(depth) + 1]), "lamp {lamp}");
        }
    }
}

#[test]
fn a_ring_of_wide_effects_is_cut_at_the_depth_however_slow_it_is() {
    for echo_ms in [ECHO_MS, 2 * CHAIN_WINDOW_MS] {
        let mut eng = flip("broadcast.off()", "broadcast.on()");
        let mut origin = ChangeOrigin::Outside;
        for turn in 0..=MAX_CHAIN_DEPTH + 1 {
            let lit = turn.is_multiple_of(2);
            let out = eng.handle(made_by(origin, lamp_turned(1, lit)), &world(1_000 + u64::from(turn) * echo_ms));
            let [outcome] = out.as_slice() else { panic!("{out:?}") };
            assert_eq!((outcome.depth, is_cut(&out)), (turn, turn > MAX_CHAIN_DEPTH), "every {echo_ms} ms");
            origin = ChangeOrigin::Rule { depth: outcome.depth as u8 };
        }
    }
}

#[test]
fn a_chain_that_branches_starts_from_one_lamp_only_so_often_in_a_window() {
    let mut eng = engine("rule \"dim\" cooldown 0ms { when lamp(1) turns on when lamp(2) turns on do scene(1).recall() scene(2).recall() }");
    let mut flips = |lamp: u16, start: u64| {
        let flip = |turn: u64| made_by(ChangeOrigin::Rule { depth: 2 }, lamp_turned(lamp, turn.is_multiple_of(2)));
        (0..200).map(|turn| ran(&eng.handle(flip(turn), &world(start + turn * 5)))).sum::<usize>()
    };
    let most = MAX_KEY_ROUNDS as usize;
    assert_eq!([flips(1, 1_000), flips(2, 1_000), flips(1, 1_001 + CHAIN_WINDOW_MS)], [most; 3]);
}

fn far_lamp(lamp: u8, lit: bool) -> EngineInput<'static> {
    let (level, previous_level) = (None, None);
    EngineInput::ClusterLampChanged { node: FAR, adapter_id: 0, lamp, is_on: lit, level, was_on: !lit, previous_level }
}

#[test]
fn what_one_message_told_at_once_is_not_the_answer_to_its_own_rules() {
    let port = known_cluster();
    port.with(|c| c.part_nodes = 1 << FAR);
    let rules: String = (0..8)
        .map(|n| format!("rule \"r{n}\" cooldown 0ms {{ when cluster.lamp({FAR}, {n}) turns on do cluster.channel(3).on() }}\n"))
        .collect();
    let mut eng = engine(&rules);
    let mut told_at_once = |at: u64| -> Vec<(u32, usize)> {
        eng.open_batch();
        let at = support::cluster::world(&port, at);
        let told = (0..8).map(|lamp| eng.handle(far_lamp(lamp, true), &at)).map(|out| (out[0].depth, ran(&out))).collect();
        eng.close_batch();
        told
    };
    for depth in 0..=MAX_CHAIN_DEPTH {
        assert_eq!(told_at_once(1_000 + u64::from(depth) * 100), [(depth, 1); 8]);
    }
    assert_eq!(told_at_once(1_900), [(MAX_CHAIN_DEPTH + 1, 0); 8], "the next message is");
    assert_eq!(told_at_once(10_000), [(0, 1); 8]);
    let alone = eng.handle(far_lamp(0, true), &support::cluster::world(&port, 10_000));
    assert_eq!(alone[0].depth, 1, "said after the message");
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
        let run = if source == RuntimeSource::Rules { ChangeOrigin::Rule { depth: 0 } } else { origin };
        assert_eq!([ChangeOrigin::of(source, CORRELATION_NONE), ChangeOrigin::of(source, 41)], [origin, run], "{source:?}");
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

const READ_LAMPS: u16 = 16;
const READ_STRIDES_MS: [u64; 4] = [50, 300, 1_000, 1_900];

fn one_rule_a_lamp(does: impl Fn(u16) -> String) -> Engine {
    let rule = |n: u16| format!("rule \"r{n}\" cooldown 0ms {{ when lamp({n}) turns on do {} }}\n", does(n));
    engine(&(0..READ_LAMPS).map(rule).collect::<String>())
}

fn a_hall(at: u64) -> WorldSnapshot {
    world(at).with_view(|view| view.groups = (0..READ_LAMPS).map(|id| group(id, true, 0xFFFF)).collect())
}

fn depths_of_the_lamps(eng: &mut Engine, from: ChangeOrigin, stride: u64) -> Vec<u32> {
    let mut heard = |lamp: u16| {
        let at = 1_000 + u64::from(lamp) * stride;
        let mut out = eng.handle(made_by(from, lamp_turned(lamp, true)), &a_hall(at));
        out.extend(eng.handle(EngineInput::Tick, &a_hall(at + stride - 1)));
        out
    };
    (0..READ_LAMPS).flat_map(|lamp| heard(lamp).into_iter().map(|outcome| outcome.depth)).collect()
}

#[test]
fn lamps_whose_light_is_read_one_after_another_are_all_answered() {
    let scene = |n: u16| format!("scene({n}).recall()");
    let group = |n: u16| format!("group({n}).on()");
    let mixed = |n: u16| if n.is_multiple_of(2) { scene(n) } else { group(n) };
    for stride in READ_STRIDES_MS {
        for does in [&scene as &dyn Fn(u16) -> String, &group, &mixed] {
            let depths = depths_of_the_lamps(&mut one_rule_a_lamp(does), ChangeOrigin::Unproven, stride);
            assert_eq!(depths, [0; READ_LAMPS as usize], "{} every {stride} ms", does(0));
        }
        let later = |n: u16| format!("wait 20ms scene({n}).recall()");
        let depths = depths_of_the_lamps(&mut one_rule_a_lamp(later), ChangeOrigin::Unproven, stride);
        assert_eq!(depths, [0; 2 * READ_LAMPS as usize], "a scene after a wait every {stride} ms");
        let publish = |n: u16| format!("mqtt.publish(\"dali/ctl1/a0/group/{n}/set\", \"ON\")");
        let depths = depths_of_the_lamps(&mut one_rule_a_lamp(publish), ChangeOrigin::Broker, stride);
        assert_eq!(depths, [0; READ_LAMPS as usize], "a topic every {stride} ms");
    }
}

#[test]
fn two_lamps_that_light_each_other_s_groups_are_left_alone_in_the_end() {
    let mut eng = engine(
        "rule \"there\" cooldown 0ms { when lamp(1) turns on do group(2).on() }\n\
         rule \"back\" cooldown 0ms { when lamp(2) turns on do group(1).on() }",
    );
    let cut = (0..1_000u64).position(|turn| {
        let at = world(1_000 + turn * 200)
            .with_view(|view| view.groups.extend([group(1, true, 1 << 1), group(2, true, 1 << 2)]));
        is_cut(&eng.handle(lamp_turned(1 + (turn % 2) as u16, true), &at))
    });
    assert_eq!(cut, Some(2 * MAX_KEY_ROUNDS as usize + 1));
}

fn starts(source: &str, change: impl Fn() -> EngineInput<'static>, times: u64, stride: u64) -> usize {
    let mut eng = engine(source);
    let caused = || made_by(ChangeOrigin::Rule { depth: 0 }, change());
    (0..times).map(|turn| ran(&eng.handle(caused(), &world(1_000 + turn * stride)))).sum()
}

#[test]
fn a_scene_sixty_lamps_recall_is_answered_each_time() {
    let source = |cooldown: &str| format!("rule \"hall\" {cooldown} {{ when scene(5) recalled do lamp(63).on() }}");
    assert_eq!(starts(&source("cooldown 0ms"), || scene_recalled(5), 60, 25), 60);
    assert_eq!(starts(&source(""), || scene_recalled(5), 60, 25), 8);
}

#[test]
fn a_change_the_cooldown_swallowed_is_no_start() {
    let source = "rule \"r\" { when lamp(1) turns on do lamp(63).on() }";
    assert_eq!(starts(source, || lamp_turned(1, true), 80, 20), 8);
}

fn flashes_answered(source: &str, members: u64) -> usize {
    let port = known_cluster();
    port.with(|c| c.own_groups.push((0, 5)));
    let mut eng = engine(source);
    let answered = (0..200u64).take_while(|turn| {
        let at = support::cluster::world(&port, 1_000 + turn * 500)
            .with_view(|view| view.groups.extend([group(2, true, members), group(5, true, members)]));
        let flash = made_by(ChangeOrigin::Broker, lamp_turned(1, turn.is_multiple_of(2)));
        ran(&eng.handle(flash, &at)) == 1
    });
    answered.count()
}

#[test]
fn a_lamp_that_flashes_beside_the_group_that_mirrors_it_is_answered_every_time() {
    for mirror in ["group(2)", "cluster.channel(3)"] {
        let source = FLIP.replace("{off}", &format!("{mirror}.on()")).replace("{on}", &format!("{mirror}.off()"));
        assert_eq!(flashes_answered(&source, 0b1100), 200, "{mirror} without the lamp");
        assert_eq!(flashes_answered(&source, 0b1110), ROUNDS, "{mirror} with the lamp");
    }
}

#[test]
fn a_neighbour_s_command_is_not_taken_for_the_work_of_the_last_rule() {
    let port = known_cluster();
    port.with(|c| c.own_groups.push((0, 5)));
    let mut eng = engine(
        "rule \"there\" cooldown 0ms { when lamp(3) turns on do lamp(4).on() }\n\
         rule \"dim\" cooldown 0ms { when lamp(1) turns on do lamp(1).off() }",
    );
    eng.handle(person(lamp_turned(3, true)), &support::cluster::world(&port, 1_000));
    let command = EngineInput::ClusterCommandSeen {
        node: FAR,
        outgoing: false,
        source: ClusterSourceClass::Rules,
        depth: 2,
        target: ClusterHintTarget::Channel(CHANNEL),
    };
    eng.handle(command, &support::cluster::world(&port, 1_100));
    let out = eng.handle(made_by(ChangeOrigin::Cluster, lamp_turned(1, true)), &support::cluster::world(&port, 1_200));
    assert_eq!(out[0].depth, 3);
}
