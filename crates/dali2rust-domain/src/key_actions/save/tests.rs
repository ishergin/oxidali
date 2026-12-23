use dali2rust_button_record::{Condition, PortMode, SettingsWriter, Step, Target};

use super::super::{KeyCommands, KeyEffect, KeyTarget};
use super::*;

const KEY: (u8, ButtonEvent) = (1, ButtonEvent::ShortPress);
const HOLD: (u8, ButtonEvent) = (1, ButtonEvent::LongPressStart);
const GENERATION: u16 = 7;
const SHORT_ONLY: u8 = button_filter::SHORT_PRESS;

fn toggle() -> KeyAction {
    KeyAction { targets: vec![KeyTarget::Lamp { adapter_id: 0, id: 3 }], effect: KeyEffect::Toggle { level: None } }
}

fn standin(step: Step, repeats: bool) -> Standin {
    Standin { repeats, condition: Condition::Always, lit: vec![step], dark: Vec::new() }
}

fn events(scheme: u8, filter: u8, double_timer: u8) -> KeyEvents {
    KeyEvents { scheme: Some(scheme), filter: Some(filter), double_timer: Some(double_timer) }
}

fn button(standin: Option<Standin>, follower: Option<Standin>) -> KeyNow {
    let empty = SettingsWriter::new(PortMode::FourKeys).controllers_group(Some(31)).finish().expect("a record");
    let settings = with_standin(&empty, Some(31), KEY, standin.as_ref()).expect("room");
    let button = ButtonNow {
        generation: GENERATION,
        settings,
        controllers_group: Some(31),
        standin,
        follower,
        loses_targets: false,
        names_an_unknown_lamp: false,
    };
    KeyNow { action: Some(toggle()), own_standin: false, events: events(2, SHORT_ONLY, 0), button: Some(button) }
}

#[test]
fn the_button_is_written_only_when_its_part_changes() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let now = button(Some(off.clone()), Some(off.clone()));
    assert_eq!(now.plan(KEY, Some(&toggle()), Some(&off)), Ok(KeyPlan::default()));
    let max = standin(Step::Max(Target::Short(3)), false);
    let plan = now.plan(KEY, Some(&toggle()), Some(&max)).expect("room");
    let (generation, settings) = plan.record.expect("a record");
    assert_eq!((generation, plan.opens, plan.needs_the_button()), (GENERATION, 0, true));
    let written: Vec<Standin> = settings.actions().map(|(_, action)| Standin::from(&action)).collect();
    assert_eq!(written, [max]);
}

#[test]
fn an_event_is_opened_when_somebody_waits_for_it_and_it_is_closed() {
    let of = |events: KeyEvents| KeyNow { events, ..KeyNow::default() };
    let opens = |events, key, action: Option<&KeyAction>| of(events).plan(key, action, None).expect("a plan").opens;
    let action = toggle();
    assert_eq!(opens(events(2, SHORT_ONLY, 0), KEY, Some(&action)), 0);
    assert_eq!(opens(events(0, SHORT_ONLY, 0), KEY, Some(&action)), SHORT_ONLY);
    assert_eq!(opens(events(2, 0, 0), KEY, Some(&action)), SHORT_ONLY);
    assert_eq!(opens(KeyEvents::default(), KEY, None), 0);
    let double = (1, ButtonEvent::DoublePress);
    assert_eq!(opens(events(2, u8::MAX, 0), double, Some(&action)), button_filter::DOUBLE_PRESS);
    assert_eq!(opens(events(2, u8::MAX, 20), double, Some(&action)), 0);
}

#[test]
fn a_restart_forgets_the_time_of_a_double_press_and_a_saved_action_vouches_for_it() {
    let after_a_restart = KeyEvents { double_timer: None, ..events(2, u8::MAX, 0) };
    let saved = KeyNow { action: Some(toggle()), events: after_a_restart, ..KeyNow::default() };
    assert!(saved.events_are_ready(ButtonEvent::DoublePress));
    assert!(!KeyNow { action: None, ..saved.clone() }.events_are_ready(ButtonEvent::DoublePress));
    assert!(!KeyNow { events: events(2, u8::MAX, 0), ..saved.clone() }.events_are_ready(ButtonEvent::DoublePress));
    let plan = saved.plan((1, ButtonEvent::DoublePress), Some(&toggle()), None).expect("a plan");
    assert_eq!(plan.opens, button_filter::DOUBLE_PRESS, "a save proves it again");
}

#[test]
fn a_repeated_action_needs_the_event_of_the_repeat_too() {
    let repeats = KeyCommands { depends_on: None, lit: Vec::new(), dark: Vec::new(), repeats: true };
    let action = KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(repeats) };
    let started = events(2, button_filter::LONG_PRESS_START, 0);
    let now = KeyNow { action: Some(action.clone()), events: started, ..KeyNow::default() };
    let both = button_filter::LONG_PRESS_START | button_filter::LONG_PRESS_REPEAT;
    assert_eq!(now.plan(HOLD, Some(&action), None).expect("a plan").opens, both);
    assert!(!now.events_are_ready(HOLD.1));
    let step = standin(Step::StepUp(Target::Broadcast), true);
    assert_eq!(now.plan(HOLD, None, Some(&step)).expect("a plan").opens, both);
    assert!(KeyNow { events: events(2, both, 0), ..now }.events_are_ready(HOLD.1));
}

#[test]
fn only_a_follower_of_another_deed_is_simpler() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let action = KeyAction { effect: KeyEffect::OnThenOff { level: None, seconds: 9 }, ..toggle() };
    let simpler = |own_standin, action| {
        KeyNow { action: Some(action), own_standin, ..button(Some(off.clone()), Some(off.clone())) }.standin_is_simpler()
    };
    assert!(simpler(false, action.clone()));
    assert!(!simpler(true, action));
    assert!(!simpler(false, toggle()));
    assert!(button(None, None).standin_is_simpler(), "nothing stands in for the action");
    let mut elsewhere = button(Some(off.clone()), Some(off.clone()));
    elsewhere.button.as_mut().expect("a button").loses_targets = true;
    assert!(elsewhere.standin_is_simpler(), "a lamp of another line is out of reach");
}

#[test]
fn a_follower_of_an_older_binding_is_outdated_and_an_own_one_never_is() {
    let (here, before) = (standin(Step::Off(Target::Short(5)), false), standin(Step::Off(Target::Short(3)), false));
    let rebound = button(Some(before.clone()), Some(here.clone()));
    assert!(rebound.standin_follows() && rebound.standin_is_outdated());
    let own = KeyNow { own_standin: true, ..rebound.clone() };
    assert!(!own.standin_follows() && !own.standin_is_outdated());
    let fresh = button(Some(here.clone()), Some(here));
    assert!(fresh.standin_follows() && !fresh.standin_is_outdated());
    let nothing_to_follow = KeyNow { action: None, ..button(Some(before), None) };
    assert!(!nothing_to_follow.standin_follows() && !nothing_to_follow.standin_is_outdated());
}

#[test]
fn a_button_without_a_controllers_group_takes_no_action_of_its_own_but_gives_one_up() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let alone = |held: Option<Standin>| {
        let mut now = button(held, None);
        now.button.as_mut().expect("a button").controllers_group = None;
        now
    };
    let refused = alone(None).plan(KEY, Some(&toggle()), Some(&off));
    assert_eq!(refused, Err(NoPlan::NoControllersGroup));
    assert!(alone(Some(off)).plan(KEY, None, None).is_ok(), "an empty record leaves nobody to act twice");
}

#[test]
fn the_events_of_a_record_are_asked_for_once_per_key() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let dim = standin(Step::DimAlternate(Target::Short(3)), true);
    let empty = SettingsWriter::new(PortMode::FourKeys).controllers_group(Some(31)).finish().expect("a record");
    let double = with_standin(&empty, Some(31), (1, ButtonEvent::DoublePress), Some(&off)).expect("room");
    let both = with_standin(&double, Some(31), HOLD, Some(&dim)).expect("room");
    let all = with_standin(&both, Some(31), (2, ButtonEvent::ShortPress), Some(&off)).expect("room");
    let held = button_filter::DOUBLE_PRESS | button_filter::LONG_PRESS_START | button_filter::LONG_PRESS_REPEAT;
    assert_eq!(events_of_the_record(&all), [(1, held), (2, SHORT_ONLY)]);
    assert_eq!(events_of_the_record(&empty), []);
}
