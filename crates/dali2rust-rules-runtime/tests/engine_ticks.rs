mod support;

use dali2rust_rules_model::Rule;
use dali2rust_rules_runtime::runtime::engine::{DOCUMENT_ABSENCE_MIN, MAX_PENDING_CONTINUATIONS, MAX_TIMERS, MAX_VARS};
use dali2rust_rules_runtime::{Effect, Engine, EngineInput, PartialReason, SunTimes, WallTime, WorldSnapshot};
use support::{compile, dry_run, effects_of, engine, fired, lamp_turned, run, world};

fn at_clock(now_ms: u64, minutes_of_day: u16, weekday: u8) -> WorldSnapshot {
    WorldSnapshot { wall: Some(WallTime { minutes_of_day, weekday }), ..world(now_ms) }
}

fn tick(eng: &mut Engine, at: &WorldSnapshot) -> Vec<String> {
    eng.handle(EngineInput::Tick, at).into_iter().map(|outcome| outcome.rule).collect()
}

#[test]
fn a_rule_switched_off_by_a_continuation_loses_its_own_due_in_the_same_tick() {
    let mut eng = engine(
        "rule \"off\" { when http trigger do after 1s do { rule(\"late\").disable() } }\n\
         rule \"late\" { when http trigger do after 1s do { broadcast.off() } }",
    );
    eng.handle(run("off"), &world(0));
    eng.handle(run("late"), &world(0));
    assert_eq!(tick(&mut eng, &world(1_000)), ["off"]);
    let counted = eng.counters();
    assert_eq!((counted.continuations_fired, counted.continuations_dropped, counted.continuations_pending), (1, 1, 0));
}

#[test]
fn a_continuation_due_before_the_one_that_switches_its_rule_off_still_runs() {
    let mut eng = engine(
        "rule \"off\" { when http trigger do after 1s do { rule(\"late\").disable() } }\n\
         rule \"late\" { when http trigger do after 1s do { broadcast.off() } }",
    );
    eng.handle(run("late"), &world(0));
    eng.handle(run("off"), &world(0));
    assert_eq!(tick(&mut eng, &world(1_000)), ["late", "off"]);
}

#[test]
fn a_timer_cancelled_by_one_due_in_the_same_tick_does_not_fire() {
    let source = |act: &str| {
        format!(
            "rule \"arm\" {{ when http trigger do timer(\"a\").start(1s) timer(\"b\").start(1s) }}\n\
             rule \"first\" {{ when timer(\"a\") fires do {act} }}\n\
             rule \"second\" {{ when timer(\"b\") fires do broadcast.off() }}"
        )
    };
    let fires = |act: &str| {
        let mut eng = engine(&source(act));
        eng.handle(run("arm"), &world(0));
        (tick(&mut eng, &world(1_000)), eng.counters().timers_active)
    };
    assert_eq!(fires("log(\"x\")"), (vec!["first".to_owned(), "second".to_owned()], 0));
    assert_eq!(fires("timer(\"b\").cancel()"), (vec!["first".to_owned()], 0));
    assert_eq!(fires("timer(\"b\").restart(5s)"), (vec!["first".to_owned()], 1));
}

#[test]
fn what_a_tick_arms_for_the_same_moment_waits_for_the_next_tick() {
    let mut eng = engine(
        "rule \"spin\" cooldown 0ms { when timer(\"t\") fires do timer(\"t\").start(0ms) }\n\
         rule \"arm\" { when http trigger do timer(\"t\").start(0ms) }",
    );
    eng.handle(run("arm"), &world(0));
    assert_eq!(tick(&mut eng, &world(0)), ["spin"]);
    assert_eq!(tick(&mut eng, &world(0)), ["spin"]);
}

#[test]
fn due_continuations_run_in_the_order_of_their_deadlines() {
    let mut eng = engine(
        "rule \"slow\" { when http trigger do after 2s do { log(\"s\") } }\n\
         rule \"quick\" { when http trigger do after 1s do { log(\"q\") } }",
    );
    eng.handle(run("slow"), &world(0));
    eng.handle(run("quick"), &world(0));
    assert_eq!(tick(&mut eng, &world(5_000)), ["quick", "slow"]);
}

const EVENING: &str = "rule \"evening\" { when at 12:30 do log(\"x\") }";

#[test]
fn a_document_that_comes_back_after_hours_without_one_replays_no_schedule() {
    let mut eng = engine(EVENING);
    assert!(tick(&mut eng, &at_clock(0, 600, 0)).is_empty());
    eng.set_rules(None, 1_000);
    assert!(tick(&mut eng, &at_clock(2_000, 700, 0)).is_empty());
    eng.set_rules(Some(compile(EVENING)), 3_000);
    assert!(tick(&mut eng, &at_clock(4_000, 770, 0)).is_empty(), "12:30 passed while no document was loaded");
    assert!(tick(&mut eng, &at_clock(5_000, 771, 0)).is_empty());
}

fn evening_after_an_absence(left_at: u16, back_at: u16) -> Vec<String> {
    let clock = |minute: u16, ms: u64| at_clock(u64::from(minute) * 60_000 + ms, minute, 0);
    let mut eng = engine(EVENING);
    assert!(tick(&mut eng, &clock(740, 0)).is_empty());
    tick(&mut eng, &clock(left_at, 0));
    eng.set_rules(None, clock(left_at, 1_000).now_ms);
    assert!(tick(&mut eng, &clock(left_at, 2_000)).is_empty());
    eng.set_rules(Some(compile(EVENING)), clock(back_at, 1_000).now_ms);
    let mut fired = tick(&mut eng, &clock(back_at, 2_000));
    fired.extend(tick(&mut eng, &clock(back_at + 1, 0)));
    fired
}

#[test]
fn a_short_absence_of_the_document_loses_no_schedule() {
    let farthest = 749 + DOCUMENT_ABSENCE_MIN as u16;
    for back_at in [749, 750, farthest] {
        assert_eq!(evening_after_an_absence(749, back_at), ["evening"], "back at minute {back_at}");
    }
    assert!(evening_after_an_absence(749, farthest + 1).is_empty());
    assert!(evening_after_an_absence(750, 750).is_empty(), "it had fired at 12:30");
}

fn a_key_rule() -> Vec<Rule> {
    let mut keys = compile("rule \"key\" { when http trigger do log(\"k\") }").rules;
    keys[0].name = "\"a0/s3/i0 press\"".to_owned();
    keys
}

#[test]
fn a_document_that_comes_hours_after_the_keys_replays_no_schedule() {
    let mut eng = Engine::new(0);
    eng.set_key_rules(a_key_rule(), 0);
    assert!(tick(&mut eng, &at_clock(1_000, 749, 0)).is_empty());
    eng.set_rules(Some(compile(EVENING)), 1_800_000);
    assert!(tick(&mut eng, &at_clock(1_801_000, 779, 0)).is_empty());
}

#[test]
fn a_key_rule_that_stays_does_not_walk_the_clock_past_an_absent_document() {
    let mut eng = engine(EVENING);
    eng.set_key_rules(a_key_rule(), 0);
    assert!(tick(&mut eng, &at_clock(1_000, 749, 0)).is_empty());
    eng.set_rules(None, 2_000);
    assert!(tick(&mut eng, &at_clock(60_000, 750, 0)).is_empty());
    eng.set_rules(Some(compile(EVENING)), 61_000);
    assert_eq!(tick(&mut eng, &at_clock(62_000, 750, 0)), ["evening"]);
}

#[test]
fn a_document_replaced_by_another_keeps_the_minute_the_clock_stood_at() {
    let mut eng = engine(EVENING);
    assert!(tick(&mut eng, &at_clock(0, 749, 0)).is_empty());
    eng.set_rules(Some(compile(EVENING)), 1_000);
    assert_eq!(tick(&mut eng, &at_clock(2_000, 750, 0)), ["evening"]);
}

#[test]
fn the_first_clock_a_controller_gets_fires_nothing_it_missed() {
    let mut eng = engine(EVENING);
    assert!(tick(&mut eng, &world(0)).is_empty());
    assert!(tick(&mut eng, &world(1_000)).is_empty());
    assert_eq!(eng.counters().ticks_time_unsynced, 2);
    assert!(tick(&mut eng, &at_clock(2_000, 751, 0)).is_empty());
    assert_eq!(eng.counters().ticks_time_unsynced, 2);
}

#[test]
fn a_clock_that_is_lost_and_found_starts_from_the_minute_it_shows() {
    let mut eng = engine(EVENING);
    tick(&mut eng, &at_clock(0, 740, 0));
    tick(&mut eng, &world(1_000));
    assert!(tick(&mut eng, &at_clock(2_000, 760, 0)).is_empty());
}

#[test]
fn a_summer_time_step_catches_the_skipped_hour_and_a_winter_step_walks_it_twice() {
    const NIGHT: &str = "rule \"night\" { when at 02:30 do log(\"x\") }";
    let mut eng = engine(NIGHT);
    assert!(tick(&mut eng, &at_clock(0, 119, 6)).is_empty());
    assert_eq!(tick(&mut eng, &at_clock(60_000, 180, 6)), ["night"], "02:00 became 03:00");

    let mut eng = engine("rule \"first\" { when at 02:00 do log(\"x\") }");
    tick(&mut eng, &at_clock(0, 119, 6));
    assert_eq!(tick(&mut eng, &at_clock(60_000, 180, 6)), ["first"], "the first skipped minute too");

    let mut eng = engine(NIGHT);
    tick(&mut eng, &at_clock(0, 149, 6));
    assert_eq!(tick(&mut eng, &at_clock(60_000, 150, 6)), ["night"]);
    assert!(tick(&mut eng, &at_clock(120_000, 120, 6)).is_empty(), "03:00 became 02:00");
    assert_eq!(tick(&mut eng, &at_clock(180_000, 150, 6)), ["night"], "the hour is walked again");
}

#[test]
fn sunset_waits_for_the_sun_and_counts_the_wait() {
    let mut eng = engine("rule \"dusk\" { when at sunset+30m do log(\"x\") }");
    tick(&mut eng, &at_clock(0, 1_169, 2));
    assert!(tick(&mut eng, &at_clock(60_000, 1_170, 2)).is_empty());
    assert_eq!(eng.counters().ticks_time_unsynced, 1);
    let sun = Some(SunTimes { sunrise_min: 300, sunset_min: 1_141 });
    assert_eq!(tick(&mut eng, &WorldSnapshot { sun, ..at_clock(120_000, 1_171, 2) }), ["dusk"]);
}


#[test]
fn the_thirty_third_pending_continuation_is_dropped_by_name_and_count() {
    let mut eng = engine("rule \"r\" { when http trigger do after 1h do { log(\"x\") } }");
    for turn in 0..MAX_PENDING_CONTINUATIONS as u64 {
        assert_eq!(eng.handle(run("r"), &world(turn))[0].partial, None);
    }
    let previewed = eng.handle(dry_run("r"), &world(98)).remove(0);
    assert_eq!((previewed.partial, previewed.effects.len()), (Some(PartialReason::EffectBudget), 0), "a dry run says so first");
    assert_eq!(eng.handle(run("r"), &world(99))[0].partial, Some(PartialReason::EffectBudget));
    let counted = eng.counters();
    assert_eq!((counted.continuations_pending, counted.continuations_dropped), (MAX_PENDING_CONTINUATIONS as u32, 1));
    assert_eq!(counted.continuations_scheduled, MAX_PENDING_CONTINUATIONS as u32);
}

#[test]
fn a_continuation_due_now_leaves_its_room_to_what_it_schedules() {
    let mut eng = engine("rule \"r\" { when http trigger do wait 1s after 1h do { log(\"a\") } after 1h do { log(\"b\") } }");
    let all = MAX_PENDING_CONTINUATIONS as u32;
    for _ in 0..all {
        assert_eq!(eng.handle(run("r"), &world(0))[0].partial, None);
    }
    let woken = eng.handle(EngineInput::Tick, &world(1_000));
    let whole = woken.iter().filter(|outcome| outcome.partial.is_none()).count();
    assert_eq!((woken.len(), whole), (MAX_PENDING_CONTINUATIONS, MAX_PENDING_CONTINUATIONS / 2));
    let counted = eng.counters();
    assert_eq!((counted.continuations_pending, counted.continuations_scheduled, counted.continuations_dropped), (all, 2 * all, all));
    assert_eq!(eng.handle(run("r"), &world(1_001))[0].partial, Some(PartialReason::EffectBudget), "the wheel is full again");
}

fn many(count: usize, act: impl Fn(usize) -> String) -> String {
    let bodies: Vec<String> = (0..count).map(act).collect();
    let lists: String = bodies
        .chunks(8)
        .enumerate()
        .map(|(n, acts)| format!("rule \"fill{n}\" {{ when http trigger do {} }}\n", acts.join(" ")))
        .collect();
    lists + "rule \"r\" { when http trigger do timer(\"one more\").start(1h) }\n\
             rule \"v\" { when http trigger do var(\"one more\").set(1) }\n\
             rule \"again\" { when http trigger do timer(\"t0\").restart(1h) var(\"v0\").set(2) }"
}

fn filled(source: &str) -> Engine {
    let mut eng = engine(source);
    for name in ["fill0", "fill1"] {
        assert_eq!(eng.handle(run(name), &world(0))[0].partial, None, "{name}");
    }
    eng
}

#[test]
fn the_seventeenth_timer_is_refused_and_a_dry_run_says_so_first() {
    let mut eng = filled(&many(MAX_TIMERS, |n| format!("timer(\"t{n}\").start(1h)")));
    for input in [dry_run("r"), run("r")] {
        assert_eq!(eng.handle(input, &world(1))[0].partial, Some(PartialReason::ConditionUnevaluable));
    }
    for input in [dry_run("again"), run("again")] {
        assert_eq!(eng.handle(input, &world(2))[0].partial, None, "a running timer is restarted in its place");
    }
    assert_eq!(eng.counters().timers_active, MAX_TIMERS as u32);
}

#[test]
fn the_seventeenth_variable_is_refused_and_a_dry_run_says_so_first() {
    let mut eng = filled(&many(MAX_VARS, |n| format!("var(\"v{n}\").set(1)")));
    for input in [dry_run("v"), run("v")] {
        assert_eq!(eng.handle(input, &world(1))[0].partial, Some(PartialReason::ConditionUnevaluable));
    }
    for input in [dry_run("again"), run("again")] {
        assert_eq!(eng.handle(input, &world(2))[0].partial, None, "a variable that is held is written in its place");
    }
    assert_eq!(eng.counters().vars_in_use, MAX_VARS as u32);
}

#[test]
fn a_rule_reaches_its_cooldown_to_the_millisecond() {
    let mut eng = engine("rule \"r\" cooldown 300ms { when lamp(1) turns on do log(\"x\") }");
    assert_eq!(fired(&eng.handle(lamp_turned(1, true), &world(1_000))), ["r"]);
    assert!(eng.handle(lamp_turned(1, true), &world(1_299)).is_empty());
    assert_eq!(eng.counters().suppressed_cooldown, 1);
    assert_eq!(fired(&eng.handle(lamp_turned(1, true), &world(1_300))), ["r"]);
}

#[test]
fn a_dry_run_stops_at_the_pause_there_is_no_room_for() {
    let mut eng = engine(
        "rule \"fill\" { when http trigger do after 1h do { log(\"x\") } }\n\
         rule \"r\" { when http trigger do log(\"before\") wait 1s log(\"after\") }",
    );
    let effects = |eng: &mut Engine| eng.handle(dry_run("r"), &world(99))[0].effects.len();
    assert_eq!(effects(&mut eng), 2);
    for turn in 0..MAX_PENDING_CONTINUATIONS as u64 {
        eng.handle(run("fill"), &world(turn));
    }
    assert_eq!(effects(&mut eng), 1);
}

#[test]
fn a_rule_that_switches_itself_off_finishes_what_it_has_begun_and_loses_what_was_waiting() {
    let mut eng = engine(
        r#"rule "once" { when http trigger do after 1s do { log("before") } rule("once").disable() after 1s do { log("after") } }"#,
    );
    eng.handle(run("once"), &world(0));
    assert_eq!(eng.counters().continuations_dropped, 1);
    let texts = effects_of(&eng.handle(EngineInput::Tick, &world(1_000)));
    assert_eq!(texts, [Effect::Log { text: "after".into() }]);
    assert!(eng.handle(run("once"), &world(2_000)).is_empty());
}

#[test]
fn a_period_starts_the_rule_it_belongs_to_and_no_other() {
    let mut eng = engine(
        "rule \"minute\" { when every 60s do log(\"m\") }\n\
         rule \"second\" { when every 1s do log(\"s\") }",
    );
    assert_eq!(tick(&mut eng, &world(1_000)), ["second"]);
    let mut eng = engine("rule \"both\" { when http trigger when every 1s do log(\"b\") }");
    let kinds: Vec<_> = eng.handle(EngineInput::Tick, &world(1_000)).iter().map(|outcome| outcome.trigger_kind).collect();
    assert_eq!(kinds, ["every"]);
}

#[test]
fn only_an_enabled_rule_of_the_sun_misses_the_sun() {
    let missed = |source: &str, sun: Option<SunTimes>| {
        let mut eng = engine(source);
        for (now_ms, minute) in [(0, 600), (60_000, 601)] {
            tick(&mut eng, &WorldSnapshot { sun, ..at_clock(now_ms, minute, 1) });
        }
        eng.counters().ticks_time_unsynced
    };
    let solar = "rule \"sun\" { when at sunset do log(\"x\") }";
    let clock = "rule \"clock\" { when at 07:00 do log(\"x\") }";
    assert_eq!(missed(solar, None), 1);
    assert_eq!(missed(solar, Some(SunTimes { sunrise_min: 300, sunset_min: 1_141 })), 0);
    assert_eq!(missed(clock, None), 0);
    assert_eq!(missed(&format!("rule \"off\" enabled false {{ when at sunset do log(\"x\") }}\n{clock}"), None), 0);
}

#[test]
fn a_rule_switched_on_again_keeps_what_it_waits_for() {
    let mut eng = engine(
        "rule \"on\" { when http trigger do rule(\"late\").enable() }\n\
         rule \"late\" { when http trigger do after 1s do { broadcast.off() } }",
    );
    eng.handle(run("late"), &world(0));
    eng.handle(run("on"), &world(0));
    assert_eq!(tick(&mut eng, &world(1_000)), ["late"]);
}

#[test]
fn a_replaced_document_keeps_the_period_of_the_same_trigger_and_winds_any_other_anew() {
    let next_after = |replacement: &str| {
        let mut eng = engine("rule \"a\" { when every 10s do log(\"x\") }");
        eng.set_rules(Some(compile(replacement)), 4_000);
        eng.next_deadline_ms()
    };
    assert_eq!(next_after("rule \"a\" { when every 10s do log(\"y\") }"), Some(10_000));
    assert_eq!(next_after("rule \"a\" { when every 20s do log(\"x\") }"), Some(24_000));
    assert_eq!(next_after("rule \"b\" { when every 10s do log(\"x\") }"), Some(14_000));
    assert_eq!(next_after("rule \"a\" { when http trigger when every 10s do log(\"x\") }"), Some(14_000));
}
