mod button;
mod cases;
mod controller;

use std::ops::Range;
use std::thread;

use dali2rust_button_record::Settings;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyEffect, KeyGesture};
use dali2rust_gear_model::{ColorMode, Gear};

use button::{Alone, Button};
use cases::{every_kind, lists_of_chance, lists_with_a_catch, two_keys, Case, DARK, STARTS};
use controller::{device_of, Controller, LAMPS};

const AT_ONCE: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colour {
    None,
    White(u16),
    At(u16, u16),
    Channels([u8; 6]),
}

fn shown(lamps: &[Gear]) -> Vec<(u8, Colour)> {
    let colour = |lamp: &Gear| match lamp.color_mode {
        ColorMode::None => Colour::None,
        ColorMode::Cct => Colour::White(lamp.color_ct),
        ColorMode::Xy => Colour::At(lamp.color_x, lamp.color_y),
        ColorMode::Rgb => Colour::Channels(lamp.rgbwaf.levels),
    };
    lamps.iter().take(LAMPS).map(|lamp| (lamp.level, colour(lamp))).collect()
}

fn starts_the_action(case: &Case, info: u8) -> bool {
    let KeyGesture::Button(event) = case.gesture else { return true };
    let code = u16::from(info);
    let repeated = case.action.repeats() && code == ButtonEvent::LongPressRepeat.code();
    let in_its_place = match event {
        ButtonEvent::Press => code == ButtonEvent::DoublePress.code(),
        ButtonEvent::Release => [ButtonEvent::LongPressStop.code(), ButtonEvent::ButtonFree.code()].contains(&code),
        _ => false,
    };
    code == event.code() || repeated || in_its_place
}

fn pressed_from(controller: &mut Controller, button: &mut Button, case: &Case, start: usize) -> Option<String> {
    let (levels, before) = STARTS[start];
    controller.light(&levels, &before);
    let lamps = controller.lamps();
    let sent_before = controller.sent().len();
    let Alone { lamps: alone, told, sent } = button.acts_alone(&lamps, &case.contacts);
    assert!(told.iter().any(|told| starts_the_action(case, told.info)), "{}: {told:?}", case.name);
    let last = told.iter().rposition(|told| starts_the_action(case, told.info));
    for (at, told) in told.iter().enumerate() {
        controller.told(device_of(case.gesture), told, starts_the_action(case, told.info), Some(at) == last);
    }
    let led = controller.lamps();
    let (alone, led) = (shown(&alone), shown(&led));
    let from_the_controller = &controller.sent()[sent_before..];
    (alone != led).then(|| {
        format!(
            "{} from {levels:?}\n  before     {:?}\n  controller {led:?}\n  button     {alone:?}\n  controller sent {from_the_controller:?}\n  button sent     {sent:?}\n  {told:?}",
            case.name, shown(&lamps)
        )
    })
}

fn from_each(controller: &mut Controller, case: &Case, settings: &Settings, starts: Range<usize>) -> Vec<String> {
    let from = |start| {
        let mut button = Button::at_the_wall(settings, case.double_time);
        let first = (case.action.effect == KeyEffect::Dim).then(|| pressed_from(controller, &mut button, case, DARK));
        first.flatten().or_else(|| pressed_from(controller, &mut button, case, start))
    };
    starts.filter_map(from).collect()
}

fn unlike(controller: &mut Controller, case: &Case, starts: Range<usize>) -> Vec<String> {
    let key = (0, case.gesture);
    let (settings, kept) = controller.save(key, &case.action);
    assert_eq!(kept["without_controller"]["simpler"], false, "{case:?}: {kept}");
    let unlike = from_each(controller, case, &settings, starts);
    controller.forget(key);
    unlike
}

fn the_same_from_both(cases: &[(Case, Range<usize>)]) {
    let shares = cases.chunks(cases.len().div_ceil(AT_ONCE));
    let work = |share: &[(Case, Range<usize>)]| -> Vec<String> {
        let mut controller = Controller::commissioned();
        share.iter().flat_map(|(case, starts)| unlike(&mut controller, case, starts.clone())).collect()
    };
    let unlike: Vec<String> = thread::scope(|scope| {
        let workers: Vec<_> = shares.map(|share| scope.spawn(move || work(share))).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("a share of the cases")).collect()
    });
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}

#[test]
fn every_kind_of_action_gives_the_same_light_from_the_controller_and_from_the_button() {
    let cases: Vec<_> = every_kind().into_iter().map(|case| (case, 0..STARTS.len())).collect();
    the_same_from_both(&cases);
}

#[test]
fn a_list_of_commands_made_by_chance_gives_the_same_light_from_both() {
    let starts = (0..STARTS.len()).cycle().map(|start| start..start + 1);
    let cases: Vec<_> = lists_of_chance().into_iter().zip(starts).collect();
    the_same_from_both(&cases);
}

#[test]
fn a_list_whose_steps_share_lamps_or_whose_pause_is_cut_gives_the_same_light_from_both() {
    let cases: Vec<_> = lists_with_a_catch().into_iter().map(|case| (case, 0..STARTS.len())).collect();
    the_same_from_both(&cases);
}

#[test]
fn two_keys_pressed_at_once_give_the_same_light_from_both() {
    let mut controller = Controller::commissioned();
    let [first, second] = two_keys();
    controller.save((0, first.gesture), &first.action);
    let (settings, _) = controller.save((1, second.gesture), &second.action);
    let together = Case { name: "two keys at once".into(), contacts: vec![(0b11, 200), (0, 100)], ..first };
    let unlike = from_each(&mut controller, &together, &settings, 0..STARTS.len());
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}
