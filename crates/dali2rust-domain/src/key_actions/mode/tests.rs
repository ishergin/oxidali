use dali2rust_button_record::{Condition, PortMode, SettingsWriter, Step, Target};

use super::super::standin::{with_standin, Standin};
use super::*;
use crate::dali::dev103::ButtonEvent;

const GROUP: Option<u8> = Some(31);

fn record(group: Option<u8>, acts: bool) -> Settings {
    let empty = SettingsWriter::new(PortMode::FourKeys).controllers_group(group).finish().expect("a record");
    let off = Standin { repeats: false, condition: Condition::Always, lit: vec![Step::Off(Target::Group(3))], dark: Vec::new() };
    with_standin(&empty, group, (0, ButtonEvent::ShortPress), acts.then_some(&off)).expect("room")
}

#[test]
fn a_button_acts_itself_only_with_actions_no_group_and_its_controller_on() {
    let of = |acts, group, own| ButtonMode::of(Some(acts), &record(group, own));
    assert_eq!(of(true, None, true), Some(ButtonMode::Autonomous));
    assert_eq!(of(true, GROUP, true), Some(ButtonMode::Spare));
    assert_eq!(of(true, None, false), Some(ButtonMode::Spare), "a factory button");
    assert_eq!(of(false, None, true), Some(ButtonMode::EventsOnly));
    assert_eq!(ButtonMode::of(None, &record(None, true)), None);
}

#[test]
fn a_button_nobody_read_the_status_of_may_act_itself() {
    let alone = record(None, true);
    assert_eq!([None, Some(true), Some(false)].map(|acts| may_act_itself(acts, &alone)), [true, true, false]);
    assert!(!may_act_itself(None, &record(GROUP, true)) && !may_act_itself(None, &record(None, false)));
}

#[test]
fn a_write_keeps_the_group_as_the_mode_has_it_and_only_a_choice_moves_it() {
    let (alone, spare, factory) = (record(None, true), record(GROUP, true), record(None, false));
    for asked in [None, Some(ButtonMode::EventsOnly)] {
        assert_eq!(group_to_write(&alone, asked, GROUP), None);
        assert_eq!(group_to_write(&spare, asked, GROUP), GROUP);
        assert_eq!(group_to_write(&factory, asked, GROUP), GROUP);
    }
    assert_eq!(group_to_write(&alone, Some(ButtonMode::Spare), GROUP), GROUP);
    assert_eq!(group_to_write(&spare, Some(ButtonMode::Autonomous), GROUP), None);
}

#[test]
fn a_spare_button_needs_a_group_and_an_autonomous_one_an_action() {
    let (alone, spare, factory) = (record(None, true), record(GROUP, true), record(None, false));
    let missing = Err(NoMode::NoControllersGroup);
    let check_mode = |held: &Settings, asked, wanted: &Settings| check_mode((Some(true), held), asked, wanted);
    assert_eq!(check_mode(&alone, Some(ButtonMode::Spare), &alone), missing);
    assert_eq!(check_mode(&alone, Some(ButtonMode::Spare), &spare), Ok(()));
    assert_eq!(check_mode(&factory, None, &alone), missing, "its first action would make it act itself");
    assert_eq!(check_mode(&factory, None, &factory), Ok(()));
    assert_eq!(check_mode(&alone, None, &alone), Ok(()), "it acted itself before");
    assert_eq!(check_mode(&spare, Some(ButtonMode::Autonomous), &alone), Ok(()));
    assert_eq!(check_mode(&spare, Some(ButtonMode::Autonomous), &factory), Err(NoMode::NoOwnAction));
}

#[test]
fn a_button_that_acts_itself_loses_its_last_action_only_with_another_mode_chosen() {
    let (alone, spare, factory) = (record(None, true), record(GROUP, true), record(None, false));
    let lost = Err(NoMode::NoOwnAction);
    assert_eq!([Some(true), None].map(|acts| check_mode((acts, &alone), None, &factory)), [lost; 2]);
    let chosen = [ButtonMode::EventsOnly, ButtonMode::Spare].map(|mode| check_mode((Some(true), &alone), Some(mode), &record(GROUP, false)));
    assert_eq!(chosen, [Ok(()); 2]);
    assert_eq!(check_mode((Some(false), &alone), None, &factory), Ok(()), "it only sends events");
    assert_eq!(check_mode((Some(true), &spare), None, &record(GROUP, false)), Ok(()));
}
