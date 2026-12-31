mod support;

use dali2rust_contracts::msg::NightScope;
use dali2rust_domain::rooms::night::NightCause;
use dali2rust_rules_model::{GroupRef, LightTarget};
use dali2rust_rules_runtime::{
    DeviceState, Effect, Engine, HclTargetState, InputState, LampState, PartialReason, SunTimes, WallTime, WorldSnapshot,
    WorldView,
};
use dali2rust_rules_runtime::runtime::engine::NightHere;
use dali2rust_test_support::night::ELEVEN_IN_THE_EVENING;
use dali2rust_test_support::HeldNight;
use support::{answered, engine, group, lamp, run, world};

const FALSE: Option<bool> = Some(false);
const TRUE: Option<bool> = Some(true);
const UNKNOWN: Option<bool> = None;

const HELPERS: &str = "rule \"on\" { when http trigger do var(\"n\").set(5) var(\"word\").set(\"night\") timer(\"t\").start(1h) }\n\
                       rule \"off\" enabled false { when http trigger do log(\"x\") }\n";

fn gate(condition: &str, at: &WorldSnapshot) -> Option<bool> {
    let mut eng = prepared(&format!("{HELPERS}rule \"r\" {{ when http trigger if {condition} do log(\"x\") }}"));
    let rejected = eng.counters().conditions_rejected;
    let out = eng.handle(run("r"), at);
    let verdict = match out.first() {
        None => FALSE,
        Some(outcome) if outcome.partial == Some(PartialReason::ConditionUnevaluable) => UNKNOWN,
        Some(_) => TRUE,
    };
    assert_eq!(eng.counters().conditions_rejected - rejected, u32::from(verdict == FALSE), "{condition}");
    verdict
}

fn branch(condition: &str, at: &WorldSnapshot) -> Option<bool> {
    let mut eng = prepared(&format!(
        "{HELPERS}rule \"r\" {{ when http trigger do if {condition} {{ log(\"yes\") }} else {{ log(\"no\") }} log(\"after\") }}"
    ));
    let mut out = eng.handle(run("r"), at);
    while let Some(target) = eng.take_asks().pop() {
        out.extend(answered(&mut eng, target, None, at));
    }
    let outcome = out.remove(0);
    let said = |text: &str| outcome.effects.contains(&Effect::Log { text: text.into() });
    assert!(said("after"), "{condition}: the steps after a branch run whatever it decided");
    match (said("yes"), said("no")) {
        (true, false) => TRUE,
        (false, true) => FALSE,
        (false, false) => {
            assert_eq!(outcome.partial, Some(PartialReason::ConditionUnevaluable), "{condition}");
            UNKNOWN
        }
        both => panic!("{condition}: {both:?}"),
    }
}

fn prepared(source: &str) -> Engine {
    let mut eng = engine(source);
    assert_eq!(eng.handle(run("on"), &world(0))[0].partial, None);
    eng
}

fn all(at: &WorldSnapshot, cases: &[(&str, Option<bool>)]) {
    for (condition, verdict) in cases {
        assert_eq!(gate(condition, at), *verdict, "gate: {condition}");
        assert_eq!(branch(condition, at), *verdict, "branch: {condition}");
    }
}

fn seen(edit: impl FnOnce(&mut WorldView)) -> WorldSnapshot {
    world(1_000).with_view(edit)
}

fn clock(minutes_of_day: u16, weekday: u8) -> WorldSnapshot {
    WorldSnapshot {
        wall: Some(WallTime { minutes_of_day, weekday }),
        sun: Some(SunTimes { sunrise_min: 360, sunset_min: 1_200 }),
        ..world(1_000)
    }
}

#[test]
fn every_comparison_is_true_and_false_on_its_own_side_of_the_value() {
    let at = seen(|view| view.lamps = vec![LampState { cct_kelvin: Some(3_000), ..lamp(1, true, Some(100)) }]);
    for (cmp, below, equal, above) in [
        ("==", false, true, false),
        ("!=", true, false, true),
        (">=", false, true, true),
        ("<=", true, true, false),
        (">", false, false, true),
        ("<", true, false, false),
    ] {
        all(
            &at,
            &[
                (&format!("lamp(1).level {cmp} 101"), Some(below)),
                (&format!("lamp(1).level {cmp} 100"), Some(equal)),
                (&format!("lamp(1).level {cmp} 99"), Some(above)),
                (&format!("lamp(1).cct {cmp} 3001"), Some(below)),
                (&format!("lamp(1).cct {cmp} 3000"), Some(equal)),
                (&format!("lamp(1).cct {cmp} 2999"), Some(above)),
                (&format!("var(\"n\") {cmp} 6"), Some(below)),
                (&format!("var(\"n\") {cmp} 5"), Some(equal)),
                (&format!("var(\"n\") {cmp} 4"), Some(above)),
            ],
        );
    }
}

#[test]
fn a_lamp_is_judged_by_what_is_known_of_it() {
    let nobody_read = LampState { power_known: false, ..lamp(3, false, None) };
    let at = seen(|view| view.lamps = vec![lamp(1, true, Some(100)), lamp(2, false, Some(0)), nobody_read]);
    all(
        &at,
        &[
            ("lamp(1) is on", TRUE),
            ("lamp(1) is off", FALSE),
            ("lamp(2) is on", FALSE),
            ("lamp(2) is off", TRUE),
            ("lamp(2).level == 0", TRUE),
            ("lamp(3) is on", FALSE),
            ("lamp(3) is off", TRUE),
            ("lamp(3).level < 50", FALSE),
            ("lamp(3).level != 50", FALSE),
            ("lamp(1).level == lamp(3).level", UNKNOWN),
            ("lamp(1).cct > 0", UNKNOWN),
            ("lamp(9) is off", UNKNOWN),
            ("lamp(9).level < 50", UNKNOWN),
        ],
    );
}

fn at_night(night: &HeldNight) -> WorldSnapshot {
    WorldSnapshot { night: NightHere::read(night, night), ..world(1_000) }
}

#[test]
fn the_night_is_judged_in_the_whole_house_and_in_one_room() {
    let night = HeldNight::just_started(&["Hall", "Bedroom"]);
    all(&at_night(&night), &[("night is on", UNKNOWN), ("night is off", UNKNOWN), ("night is off in room(1)", UNKNOWN)]);
    night.clock_says(ELEVEN_IN_THE_EVENING);
    all(&at_night(&night), &[("night is on", FALSE), ("night is off", TRUE), ("night is off in room(\"Bedroom\")", TRUE)]);
    night.turned(true, NightScope::RoomAndItsOwn(2), NightCause::Screen);
    all(
        &at_night(&night),
        &[
            ("night is on", FALSE),
            ("night is off", TRUE),
            ("night is on in room(\"Bedroom\")", TRUE),
            ("night is off in room(2)", FALSE),
            ("night is on in room(1)", FALSE),
            ("night is on in room(\"Attic\")", UNKNOWN),
            ("night is off in room(9)", UNKNOWN),
        ],
    );
    night.turned(true, NightScope::House, NightCause::Screen);
    all(&at_night(&night), &[("night is on", TRUE), ("night is off", FALSE), ("night is on in room(1)", TRUE)]);
}

#[test]
fn a_group_and_a_line_are_lit_by_any_lamp() {
    let far = LampState { adapter_id: 1, ..lamp(1, true, Some(9)) };
    let at = seen(|view| {
        view.lamps = vec![lamp(1, false, Some(0)), far];
        view.groups = vec![group(1, true, 0b11), group(2, false, 0b1)];
    });
    all(
        &at,
        &[
            ("group(1) any_on", TRUE),
            ("group(1) all_off", FALSE),
            ("group(2) any_on", FALSE),
            ("group(2) all_off", TRUE),
            ("group(3) any_on", UNKNOWN),
            ("group(3) all_off", UNKNOWN),
            ("broadcast any_on", FALSE),
            ("broadcast all_off", TRUE),
        ],
    );
}

#[test]
fn a_time_range_holds_from_its_first_minute_to_its_last_and_through_midnight() {
    for (minute, day, night) in [
        (419, FALSE, FALSE),
        (420, TRUE, FALSE),
        (1_380, TRUE, TRUE),
        (1_381, FALSE, TRUE),
        (0, FALSE, TRUE),
        (300, FALSE, TRUE),
        (301, FALSE, FALSE),
    ] {
        let at = clock(minute, 0);
        all(&at, &[("time in 07:00 .. 23:00", day), ("time in 23:00 .. 05:00", night)]);
    }
    all(
        &clock(1_170, 0),
        &[
            ("time in sunset-30m .. sunrise+15m", TRUE),
            ("time in sunset-29m .. sunrise+15m", FALSE),
            ("time in sunrise .. sunset", TRUE),
        ],
    );
}

#[test]
fn a_day_and_the_sun_are_read_from_the_clock() {
    all(
        &clock(360, 5),
        &[
            ("day in sat,sun", TRUE),
            ("day in mon..fri", FALSE),
            ("day in fri..mon", TRUE),
            ("sun is up", TRUE),
            ("sun is down", FALSE),
        ],
    );
    all(&clock(359, 5), &[("sun is up", FALSE), ("sun is down", TRUE)]);
    all(&clock(1_199, 5), &[("sun is up", TRUE)]);
    all(&clock(1_200, 5), &[("sun is up", FALSE)]);
}

#[test]
fn without_a_clock_or_a_sun_nothing_about_them_can_be_judged() {
    let blind = world(1_000);
    let no_sun = WorldSnapshot { sun: None, ..clock(600, 0) };
    all(&blind, &[("time in 07:00 .. 23:00", UNKNOWN), ("day in mon", UNKNOWN), ("sun is up", UNKNOWN), ("sun is down", UNKNOWN)]);
    all(&no_sun, &[("time in 07:00 .. 23:00", TRUE), ("day in mon", TRUE), ("sun is up", UNKNOWN), ("time in 07:00 .. sunset", UNKNOWN)]);
}

fn sensor(occupied: Option<bool>, light: Option<u16>) -> InputState {
    InputState {
        adapter_id: 0,
        short_address: 5,
        instance_number: 0,
        instance_type: None,
        occupied,
        light,
        position: None,
        last_event_age_ms: None,
        counts_detents: false,
        has_push: false,
        is_absent: false,
        acts_itself: false,
    }
}

#[test]
fn a_sensor_that_said_nothing_yet_can_not_be_judged() {
    let read = |state: InputState| seen(|view| view.inputs = vec![state]);
    all(
        &read(sensor(Some(true), Some(300))),
        &[
            ("input(dev=5, inst=0) is occupied", TRUE),
            ("input(dev=5, inst=0) is vacant", FALSE),
            ("input(dev=5, inst=0).light above 299", TRUE),
            ("input(dev=5, inst=0).light above 300", FALSE),
            ("input(dev=5, inst=0).light below 301", TRUE),
            ("input(dev=5, inst=0).light below 300", FALSE),
            ("input(dev=5, inst=1) is occupied", UNKNOWN),
        ],
    );
    all(&read(sensor(Some(false), Some(0x3FF))), &[
        ("input(dev=5, inst=0) is occupied", FALSE),
        ("input(dev=5, inst=0) is vacant", TRUE),
        ("input(dev=5, inst=0).light above 5", UNKNOWN),
        ("input(dev=5, inst=0).light below 5", UNKNOWN),
    ]);
    all(&read(sensor(None, None)), &[
        ("input(dev=5, inst=0) is occupied", UNKNOWN),
        ("input(dev=5, inst=0) is vacant", UNKNOWN),
        ("input(dev=5, inst=0).light above 5", UNKNOWN),
    ]);
}

#[test]
fn a_target_no_schedule_drives_is_neither_scheduled_nor_overridden() {
    let on = |id| LightTarget::Group(GroupRef { adapter_id: 0, id });
    let row = |id, enabled, overridden| HclTargetState { target: on(id), enabled, overridden };
    let at = seen(|view| view.hcl = vec![row(1, true, false), row(2, false, true)]);
    all(
        &at,
        &[
            ("hcl is enabled for group(1)", TRUE),
            ("hcl is overridden for group(1)", FALSE),
            ("hcl is enabled for group(2)", FALSE),
            ("hcl is overridden for group(2)", TRUE),
            ("hcl is enabled for group(3)", FALSE),
            ("hcl is overridden for group(3)", FALSE),
        ],
    );
}

#[test]
fn a_device_a_rule_a_timer_and_the_role_are_what_they_are_now() {
    let online = |short_address, online| DeviceState { adapter_id: 0, short_address, online };
    let at = seen(|view| view.devices = vec![online(3, true), online(4, false)]);
    all(
        &at,
        &[
            ("device(3) is online", TRUE),
            ("device(4) is online", FALSE),
            ("device(5) is online", FALSE),
            ("rule(\"on\") is enabled", TRUE),
            ("rule(\"off\") is enabled", FALSE),
            ("timer(\"t\") is running", TRUE),
            ("timer(\"u\") is running", FALSE),
            ("controller is active", TRUE),
            ("last_fired(\"on\") older than 999ms", TRUE),
            ("last_fired(\"on\") older than 1s", FALSE),
            ("last_fired(\"off\") older than 1h", TRUE),
        ],
    );
    let passive = WorldSnapshot { controller_active: false, ..world(1_000) };
    all(&passive, &[("controller is active", FALSE)]);
}

#[test]
fn a_variable_that_is_absent_or_of_another_type_equals_nothing() {
    let at = world(1_000);
    all(
        &at,
        &[
            ("var(\"word\") == \"night\"", TRUE),
            ("var(\"word\") != \"night\"", FALSE),
            ("var(\"word\") == \"day\"", FALSE),
            ("var(\"word\") != \"day\"", TRUE),
            ("var(\"word\") == 5", FALSE),
            ("var(\"word\") != 5", TRUE),
            ("var(\"n\") == \"5\"", FALSE),
            ("var(\"n\") != \"5\"", TRUE),
            ("var(\"n\") >= \"5\"", FALSE),
            ("var(\"none\") == 0", FALSE),
            ("var(\"none\") != 0", TRUE),
            ("var(\"none\") <= 0", FALSE),
            ("var(\"n\") == event.value", UNKNOWN),
        ],
    );
}

#[test]
fn the_first_target_whose_state_is_known_answers() {
    let nobody_read = |id| LampState { power_known: false, ..lamp(id, false, None) };
    let at = seen(|view| view.lamps = vec![nobody_read(1), lamp(2, true, Some(9)), lamp(3, false, Some(0)), nobody_read(4)]);
    all(
        &at,
        &[
            ("first_known(lamp(1), lamp(2), lamp(3)) is on", TRUE),
            ("first_known(lamp(1), lamp(3), lamp(2)) is on", FALSE),
            ("first_known(lamp(1), lamp(3), lamp(2)) is off", TRUE),
            ("first_known(lamp(1), lamp(4)) is on", FALSE),
            ("first_known(lamp(1), lamp(4)) is off", TRUE),
        ],
    );
}

#[test]
fn every_reading_is_the_value_the_world_holds() {
    let at = WorldSnapshot {
        view: clock(0, 0).view,
        ..clock(1_177, 3)
    }
    .with_view(|view| {
        view.lamps = vec![LampState { cct_kelvin: Some(3_000), last_level: Some(77), ..lamp(1, true, Some(100)) }];
        view.groups = vec![group(1, true, 0b101), group(2, false, 0)];
        view.inputs = vec![InputState { position: Some(512), last_event_age_ms: Some(40), ..sensor(Some(true), Some(300)) }];
    });
    for (reading, value) in [
        ("lamp(1).level", 100),
        ("lamp(1).cct", 3_000),
        ("lamp(1).is_on", 1),
        ("lamp(1).last_level", 77),
        ("group(1).any_on", 1),
        ("group(1).all_off", 0),
        ("group(1).member_count", 2),
        ("group(2).any_on", 0),
        ("group(2).all_off", 1),
        ("group(2).member_count", 0),
        ("input(dev=5, inst=0).occupied", 1),
        ("input(dev=5, inst=0).light", 300),
        ("input(dev=5, inst=0).position", 512),
        ("input(dev=5, inst=0).last_event_age", 40),
        ("time.now", 1_177),
        ("time.hour", 19),
        ("time.minute", 37),
        ("time.weekday", 3),
        ("sun.rise", 360),
        ("sun.set", 1_200),
        ("sun.is_up", 1),
        ("var(\"n\")", 5),
        ("lamp(1).level + 10", 110),
        ("lamp(1).level - 10", 90),
    ] {
        let mut eng = prepared(&format!("{HELPERS}rule \"r\" {{ when http trigger do var(\"got\").add({reading}) if var(\"got\") == {value} {{ log(\"x\") }} }}"));
        let out = eng.handle(run("r"), &at).remove(0);
        assert_eq!((out.effects.len(), out.partial), (1, None), "{reading}");
    }
}

#[test]
fn a_reading_nobody_can_give_fails_its_own_step_and_no_other() {
    let silent = seen(|view| {
        view.lamps = vec![LampState { power_known: false, ..lamp(1, false, None) }];
        view.inputs = vec![sensor(None, Some(0x3FF))];
    });
    for reading in [
        "lamp(1).level",
        "lamp(1).cct",
        "lamp(1).last_level",
        "lamp(9).is_on",
        "group(9).any_on",
        "group(9).member_count",
        "input(dev=5, inst=0).occupied",
        "input(dev=5, inst=0).light",
        "input(dev=5, inst=0).position",
        "input(dev=5, inst=0).last_event_age",
        "input(dev=6, inst=0).light",
        "time.now",
        "time.weekday",
        "sun.rise",
        "sun.is_up",
        "var(\"word\")",
        "var(\"none\")",
        "event.value",
        "event.device",
        "event.instance",
        "event.option",
    ] {
        let mut eng = prepared(&format!("{HELPERS}rule \"r\" {{ when http trigger do broadcast.level({reading}) log(\"after\") }}"));
        let failed = eng.counters().actions_failed;
        let out = eng.handle(run("r"), &silent).remove(0);
        assert_eq!(out.partial, Some(PartialReason::ConditionUnevaluable), "{reading}");
        assert_eq!(out.effects, [Effect::Log { text: "after".into() }], "{reading}");
        assert_eq!(eng.counters().actions_failed, failed + 1, "{reading}");
    }
}

#[test]
fn a_rule_runs_only_when_every_condition_holds() {
    let at = seen(|view| view.lamps = vec![lamp(1, true, Some(100))]);
    let (yes, no) = ("lamp(1) is on", "lamp(1) is off");
    assert_eq!(gate(&[yes; 4].join(" and "), &at), TRUE);
    for (first, second, verdict) in [(yes, yes, TRUE), (yes, no, FALSE), (no, yes, FALSE), (no, no, FALSE)] {
        assert_eq!(gate(&format!("{first} and {second}"), &at), verdict, "{first} and {second}");
    }
    assert_eq!(gate(&format!("{no} and lamp(9) is on"), &at), FALSE, "the first false condition decides");
    assert_eq!(gate(&format!("lamp(9) is on and {no}"), &at), UNKNOWN);
}

#[test]
fn a_line_is_known_by_the_bound_lamps_of_its_own_adapter() {
    let nobody_read = LampState { power_known: false, ..lamp(3, false, None) };
    for stranger in [LampState { adapter_id: 1, ..nobody_read }, LampState { bound: false, ..nobody_read }] {
        let at = seen(|view| {
            view.lamps = vec![lamp(1, false, Some(0)), stranger];
            view.groups = vec![group(1, true, 0b1)];
        });
        all(&at, &[("first_known(broadcast, group(1)) is on", FALSE), ("first_known(group(1), broadcast) is on", TRUE)]);
    }
}
