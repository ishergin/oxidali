use dali2rust_button_record::{PortMode, SettingsWriter, Step, Target};

use super::super::{KeyCommands, KeyEffect, KeyTarget};
use super::*;
use crate::dali::dev103::ButtonEvent;
use dali2rust_contracts::msg::{KeyIndicatorShows, RoomVerb};

const KEY: (u8, KeyGesture) = (1, KeyGesture::Button(ButtonEvent::ShortPress));
const HOLD: (u8, KeyGesture) = (1, KeyGesture::Button(ButtonEvent::LongPressStart));
const GENERATION: u16 = 7;
const SHORT_ONLY: u8 = button_filter::SHORT_PRESS;

fn toggle() -> KeyAction {
    KeyAction { targets: vec![KeyTarget::Lamp { adapter_id: 0, id: 3 }], effect: KeyEffect::Toggle { level: None } }
}

fn standin(step: Step, repeats: bool) -> Standin {
    Standin { repeats, ..Standin::always(vec![step]) }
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
        application_controller: Some(true),
        standin,
        follower,
        loses_targets: false,
        names_an_unknown_lamp: false,
    };
    KeyNow { action: Some(toggle()), events: events(2, SHORT_ONLY, 0), button: Some(button), ..KeyNow::default() }
}

#[test]
fn a_room_takes_over_a_key_with_work_of_its_own_or_of_another_room() {
    const HALL: KeyRoom = KeyRoom { room_id: 1, verb: RoomVerb::Toggle };
    const BATH: KeyRoom = KeyRoom { room_id: 2, verb: RoomVerb::Toggle };
    let held = |action, room| KeyNow { action, room, ..KeyNow::default() };
    assert!(!held(None, None).is_taken_from(&HALL));
    assert!(held(Some(toggle()), None).is_taken_from(&HALL));
    assert!(held(Some(toggle()), Some(BATH)).is_taken_from(&HALL));
    let only_on = KeyRoom { verb: RoomVerb::On, ..HALL };
    assert!(!held(Some(toggle()), Some(only_on)).is_taken_from(&HALL), "the room changes a key of its own");
    let by_itself = |standin| KeyNow { action: None, ..button(standin, None) };
    assert!(by_itself(Some(standin(Step::Off(Target::Short(3)), false))).is_taken_from(&HALL));
    assert!(!by_itself(None).is_taken_from(&HALL));
}

#[test]
fn the_button_is_written_only_when_its_part_changes() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let now = button(Some(off.clone()), Some(off.clone()));
    let seen = Some(SeenButton { generation: GENERATION, application_controller: Some(true) });
    let unchanged = now.plan(KEY, Some(&toggle()), Some(&off)).expect("a plan");
    assert_eq!(unchanged, KeyPlan { seen, ..KeyPlan::default() });
    assert!(unchanged.needs_the_button(), "it may have changed since it was read");
    let max = standin(Step::Max(Target::Short(3)), false);
    let plan = now.plan(KEY, Some(&toggle()), Some(&max)).expect("room");
    let settings = plan.record.expect("a record");
    assert_eq!((plan.seen, plan.opens), (seen, 0));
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
    let double = (1, KeyGesture::Button(ButtonEvent::DoublePress));
    assert_eq!(opens(events(2, u8::MAX, 0), double, Some(&action)), button_filter::DOUBLE_PRESS);
    assert_eq!(opens(events(2, u8::MAX, 20), double, Some(&action)), 0);
}

#[test]
fn a_restart_forgets_the_time_of_a_double_press_and_a_saved_action_vouches_for_it() {
    let after_a_restart = KeyEvents { double_timer: None, ..events(2, u8::MAX, 0) };
    let saved = KeyNow { action: Some(toggle()), events: after_a_restart, ..KeyNow::default() };
    assert!(saved.events_are_ready(KeyGesture::Button(ButtonEvent::DoublePress)));
    assert!(!KeyNow { action: None, ..saved.clone() }.events_are_ready(KeyGesture::Button(ButtonEvent::DoublePress)));
    assert!(!KeyNow { events: events(2, u8::MAX, 0), ..saved.clone() }.events_are_ready(KeyGesture::Button(ButtonEvent::DoublePress)));
    let plan = saved.plan((1, KeyGesture::Button(ButtonEvent::DoublePress)), Some(&toggle()), None).expect("a plan");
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
fn a_copy_in_the_button_is_told_only_of_a_key_that_follows_its_action() {
    let (here, before) = (standin(Step::Off(Target::Short(5)), false), standin(Step::Off(Target::Short(3)), false));
    let copy = |held: &Option<Standin>, follower: &Option<Standin>| button(held.clone(), follower.clone()).copy_in_the_button();
    let (here, before) = (Some(here), Some(before));
    assert_eq!(copy(&here, &here), Some(ButtonCopy::Current));
    assert_eq!(copy(&before, &here), Some(ButtonCopy::Older));
    assert_eq!(copy(&before, &None), Some(ButtonCopy::Older));
    assert_eq!(copy(&None, &here), Some(ButtonCopy::Missing));
    assert_eq!(copy(&None, &None), None);
    let older = button(before, here);
    assert_eq!(KeyNow { own_standin: true, ..older.clone() }.copy_in_the_button(), None);
    assert_eq!(KeyNow { action: None, ..older.clone() }.copy_in_the_button(), None);
    assert_eq!(KeyNow { button: None, ..older.clone() }.copy_in_the_button(), None);
    let (alone, _) = autonomous(Some(toggle()));
    assert!(alone.acts_itself());
    assert_eq!(alone.copy_in_the_button(), None);
}

#[test]
fn an_action_that_goes_away_stays_in_a_button_that_took_it_from_the_controller() {
    let off = Some(standin(Step::Off(Target::Short(3)), false));
    let held = button(off, None);
    assert!(held.is_left_in_the_button());
    assert!(autonomous(Some(toggle())).0.is_left_in_the_button(), "also in one that acts itself");
    assert!(!button(None, None).is_left_in_the_button());
    assert!(!KeyNow { own_standin: true, ..held.clone() }.is_left_in_the_button());
    assert!(!KeyNow { action: None, ..held.clone() }.is_left_in_the_button());
    assert!(!KeyNow { button: None, ..held }.is_left_in_the_button());
}

fn with_the_record(now: KeyNow, record: Settings, controllers_group: Option<u8>) -> KeyNow {
    let button = now.button.map(|button| ButtonNow { settings: record, controllers_group, ..button });
    KeyNow { button, ..now }
}

fn autonomous(action: Option<KeyAction>) -> (KeyNow, Standin) {
    let off = standin(Step::Off(Target::Short(3)), false);
    let empty = SettingsWriter::new(PortMode::FourKeys).finish().expect("a record");
    let one = with_standin(&empty, None, KEY, Some(&off)).expect("room");
    let both = with_standin(&one, None, (2, KeyGesture::Button(ButtonEvent::ShortPress)), Some(&off)).expect("room");
    let now = KeyNow { action, ..button(Some(off.clone()), None) };
    (with_the_record(now, both, Some(31)), off)
}

#[test]
fn a_button_that_acts_itself_takes_no_new_action_of_the_controller() {
    let (now, off) = autonomous(None);
    assert_eq!(now.plan(KEY, Some(&toggle()), Some(&off)), Err(NoPlan::ButtonActsItself));
    let (held, off) = autonomous(Some(toggle()));
    let same = held.plan(KEY, Some(&toggle()), Some(&off)).expect("the held one stays as it was");
    assert_eq!((same.record, same.opens), (None, 0));
    let other = KeyAction { effect: KeyEffect::Off, ..toggle() };
    assert_eq!(held.plan(KEY, Some(&other), Some(&off)), Err(NoPlan::ButtonActsItself));
}

#[test]
fn the_own_part_of_a_button_that_acts_itself_is_saved_without_a_group() {
    let (now, _) = autonomous(None);
    let max = standin(Step::Max(Target::Short(3)), false);
    for (part, keys) in [(Some(&max), vec![1, 2]), (None, vec![2])] {
        let written = now.plan(KEY, None, part).expect("a plan").record.expect("a record");
        let left: Vec<u8> = written.actions().map(|(_, action)| action.instance).collect();
        assert_eq!((written.controllers_group(), left), (None, keys));
    }
}

#[test]
fn the_last_own_action_leaves_a_button_that_acts_itself_only_for_another_one() {
    let (now, off) = autonomous(None);
    let one = with_standin(&SettingsWriter::new(PortMode::FourKeys).finish().expect("a record"), None, KEY, Some(&off)).expect("room");
    let last = with_the_record(now, one, Some(31));
    assert_eq!(last.plan(KEY, None, None), Err(NoPlan::Mode(NoMode::NoOwnAction)));
    let max = standin(Step::Max(Target::Short(3)), false);
    let changed = last.plan(KEY, None, Some(&max)).expect("a plan").record.expect("a record");
    assert_eq!((changed.controllers_group(), changed.actions().count()), (None, 1));
    let button = last.button.clone().map(|button| ButtonNow { application_controller: Some(false), ..button });
    let events_only = KeyNow { button, ..last };
    let cleared = events_only.plan(KEY, None, None).expect("a plan").record.expect("a record");
    assert_eq!(cleared.actions().count(), 0);
}

#[test]
fn the_first_action_of_a_factory_button_brings_the_group_and_waits_for_one() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let empty = SettingsWriter::new(PortMode::FourKeys).finish().expect("a record");
    let factory = |group| with_the_record(KeyNow { action: None, ..button(None, None) }, empty, group);
    let written = factory(Some(31)).plan(KEY, Some(&toggle()), Some(&off)).expect("a plan").record.expect("a record");
    assert_eq!(written.controllers_group(), Some(31));
    let refused = factory(None).plan(KEY, Some(&toggle()), Some(&off));
    assert_eq!(refused, Err(NoPlan::Mode(NoMode::NoControllersGroup)));
    let silent = factory(Some(31)).plan(KEY, Some(&toggle()), None).expect("a plan");
    assert_eq!(silent.record, None, "a button that does nothing itself is left as it is");
}

#[test]
fn a_spare_button_that_asks_another_group_is_written_into_the_controllers_one_by_any_save() {
    let (now, off) = autonomous(None);
    let elsewhere = with_standin(&now.button.as_ref().expect("a button").settings, Some(5), KEY, Some(&off)).expect("room");
    let written = with_the_record(now, elsewhere, Some(31)).plan(KEY, Some(&toggle()), Some(&off)).expect("a plan").record.expect("a record");
    assert_eq!((written.controllers_group(), written.actions().count()), (Some(31), 2));
}

#[test]
fn the_events_of_a_record_are_asked_for_once_per_key() {
    let off = standin(Step::Off(Target::Short(3)), false);
    let dim = standin(Step::DimAlternate(Target::Short(3)), true);
    let empty = SettingsWriter::new(PortMode::FourKeys).controllers_group(Some(31)).finish().expect("a record");
    let double = with_standin(&empty, Some(31), (1, KeyGesture::Button(ButtonEvent::DoublePress)), Some(&off)).expect("room");
    let both = with_standin(&double, Some(31), HOLD, Some(&dim)).expect("room");
    let all = with_standin(&both, Some(31), (2, KeyGesture::Button(ButtonEvent::ShortPress)), Some(&off)).expect("room");
    let held = button_filter::DOUBLE_PRESS | button_filter::LONG_PRESS_START | button_filter::LONG_PRESS_REPEAT;
    assert_eq!(events_of_the_record(&all), [(1, held), (2, SHORT_ONLY)]);
    assert_eq!(events_of_the_record(&empty), []);
}

const TURN: (u8, KeyGesture) = (0, KeyGesture::Turn);
const PUSHED: (u8, KeyGesture) = (0, KeyGesture::PushAndTurn);
const POSITION: u8 = magnitude_filter::POSITION;
const EDGES: u8 = button_filter::PRESS | button_filter::RELEASE;

fn knob(mode: PortMode, own: u8, push: u8) -> KeyNow {
    let settings = SettingsWriter::new(mode).controllers_group(Some(31)).finish().expect("a record");
    let now = with_the_record(button(None, None), settings, Some(31));
    KeyNow { action: Some(dim()), events: events(2, own, 0), push_events: events(2, push, 0), ..now }
}

fn dim() -> KeyAction {
    KeyAction { effect: KeyEffect::TurnBrightness, ..toggle() }
}

#[test]
fn a_knob_with_a_push_is_heard_together_with_its_push() {
    let (plain, pushed) = (PortMode::EncoderAndTwoKeys, PortMode::EncoderWithPushAndKey);
    let ready = |now: KeyNow, gesture| (now.events_are_ready(gesture), now.plan((0, gesture), Some(&dim()), None).expect("a plan").opens == 0);
    assert_eq!(ready(knob(plain, POSITION, 0), TURN.1), (true, true));
    assert_eq!(ready(knob(plain, 0, EDGES), TURN.1), (false, false));
    for gesture in KeyGesture::TURNS {
        assert_eq!(ready(knob(pushed, POSITION, EDGES), gesture), (true, true));
        for (own, push) in [(POSITION, 0), (POSITION, button_filter::PRESS), (POSITION, button_filter::RELEASE), (0, EDGES)] {
            assert_eq!(ready(knob(pushed, own, push), gesture), (false, false), "{own} {push}");
        }
    }
    let opens = knob(pushed, POSITION, 0).plan(TURN, Some(&dim()), None).expect("a plan").opens;
    assert_eq!(opened_at(TURN, opens), [(0, POSITION), (1, EDGES)]);
    let opens = knob(plain, 0, 0).plan(TURN, Some(&dim()), None).expect("a plan").opens;
    assert_eq!(opened_at(TURN, opens), [(0, POSITION)]);
    assert_eq!(opened_at(TURN, 0), []);
    assert_eq!(opened_at(KEY, SHORT_ONLY), [(1, SHORT_ONLY)]);
}

#[test]
fn a_push_and_turn_needs_a_knob_whose_push_is_known() {
    let brightness = dim();
    let plan = |now: &KeyNow, action| now.plan(PUSHED, action, None);
    let without = knob(PortMode::EncoderAndTwoKeys, 0, 0);
    let foreign = KeyNow { button: None, ..without.clone() };
    for now in [&without, &foreign] {
        assert_eq!(plan(now, Some(&brightness)), Err(NoPlan::NoPush));
        assert!(plan(now, None).is_ok(), "what is no longer possible can still be removed");
        assert!(now.plan(TURN, Some(&dim()), None).is_ok());
    }
    assert!(plan(&knob(PortMode::EncoderWithPushAndKey, 0, 0), Some(&brightness)).is_ok());
}

#[test]
fn the_events_of_a_knob_in_a_record_are_asked_for_at_the_knob_and_at_its_push() {
    let hue = Standin { back: Some(Box::new(standin(Step::HueBack(Target::Broadcast), false))), ..standin(Step::HueForward(Target::Broadcast), false) };
    let of = |mode| {
        let empty = SettingsWriter::new(mode).controllers_group(Some(31)).finish().expect("a record");
        events_of_the_record(&with_standin(&empty, Some(31), TURN, Some(&hue)).expect("room"))
    };
    assert_eq!(of(PortMode::EncoderWithPushAndKey), [(0, POSITION), (1, EDGES)]);
    assert_eq!(of(PortMode::EncoderAndTwoKeys), [(0, POSITION)]);
}

#[test]
fn an_indicator_opens_the_event_only_when_it_counts_presses_the_controller_does_not_hear() {
    let indicator = |shows| KeyIndicator::of(KEY.1, shows).expect("an indicator");
    let own = indicator(KeyIndicatorShows::Own { channel: None });
    let light = indicator(KeyIndicatorShows::Light);
    let hears = button(None, None);
    assert_eq!(hears.plan_to_show(&own), Ok(KeyPlan::default()));
    let deaf = KeyNow { events: events(2, 0, 0), ..hears };
    assert_eq!(deaf.plan_to_show(&light), Ok(KeyPlan::default()));
    let seen = Some(SeenButton { generation: GENERATION, application_controller: Some(true) });
    assert_eq!(deaf.plan_to_show(&own), Ok(KeyPlan { seen, record: None, opens: SHORT_ONLY }));
    let (alone, _) = autonomous(None);
    assert_eq!(alone.plan_to_show(&light), Err(NoPlan::ButtonActsItself));
}
