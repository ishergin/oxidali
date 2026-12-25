mod button;
mod cases;
mod controller;

use std::thread;

use dali2rust_button_record::Settings;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::{KeyEffect, KeyGesture};
use dali2rust_gear_model::{ColorMode, Gear, GearFleet};

use button::{Alone, Button, Told};
use cases::{after_a_restart, every_kind, lists_of_chance, lists_with_a_catch, two_keys, Case, Start, DARK};
use controller::{device_of, Controller, LAMPS};

const AT_ONCE: usize = 8;
const KNOB: u8 = 0;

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

fn faded(lamps: &[Gear]) -> Vec<Gear> {
    let mut fleet = GearFleet::new(lamps.iter().map(|lamp| lamp.spec.clone()).collect(), 0, 1);
    fleet.gears_mut().clone_from_slice(lamps);
    fleet.advance_to_ms(u64::MAX);
    fleet.gears().to_vec()
}

fn starts_the_action(case: &Case, told: &Told) -> bool {
    let KeyGesture::Button(event) = case.gesture else { return told.instance() == KNOB };
    let code = u16::from(told.info);
    let repeated = case.action.repeats() && code == ButtonEvent::LongPressRepeat.code();
    let in_its_place = match event {
        ButtonEvent::Press => code == ButtonEvent::DoublePress.code(),
        ButtonEvent::Release => [ButtonEvent::LongPressStop.code(), ButtonEvent::ButtonFree.code()].contains(&code),
        _ => false,
    };
    code == event.code() || repeated || in_its_place
}

fn pressed_from(controller: &mut Controller, button: &mut Button, case: &Case, start: &Start) -> Option<String> {
    controller.light(start);
    pressed(controller, button, case, start)
}

fn pressed(controller: &mut Controller, button: &mut Button, case: &Case, start: &Start) -> Option<String> {
    let lamps = controller.lamps();
    let sent_before = controller.sent().len();
    let Alone { lamps: alone, told, sent } = button.acts_alone(&lamps, &case.contacts);
    let alone = shown(&faded(&alone));
    let last = told.iter().rposition(|told| starts_the_action(case, told));
    assert!(last.is_some(), "{}: {told:?}", case.name);
    if case.gesture.is_a_turn() {
        controller.turned(&told, |lamps| shown(&faded(lamps)) == alone);
    } else {
        for (at, told) in told.iter().enumerate() {
            controller.told(device_of(case.gesture), told, starts_the_action(case, told), Some(at) == last);
        }
    }
    let led = shown(&faded(&controller.lamps()));
    let from_the_controller = &controller.sent()[sent_before..];
    (alone != led).then(|| {
        format!(
            "{} from {start:?}\n  before     {:?}\n  controller {led:?}\n  button     {alone:?}\n  controller sent {from_the_controller:?}\n  button sent     {sent:?}\n  {told:?}",
            case.name, shown(&lamps)
        )
    })
}

fn from_each_start(controller: &mut Controller, case: &Case, settings: &Settings) -> Vec<String> {
    let from = |start| {
        let mut button = Button::at_the_wall(settings, case.double_time);
        let first = (case.action.effect == KeyEffect::Dim).then(|| pressed_from(controller, &mut button, case, &DARK));
        if case.gesture.is_a_turn() {
            controller.forget((KNOB, case.gesture));
            controller.save((KNOB, case.gesture), &case.action);
        }
        first.flatten().or_else(|| pressed_from(controller, &mut button, case, start))
    };
    case.starts.iter().filter_map(from).inspect(|unlike| eprintln!("{unlike}")).collect()
}

fn unlike(controller: &mut Controller, case: &Case) -> Vec<String> {
    let key = (0, case.gesture);
    case.unbound.iter().for_each(|lamp| controller.unbind(*lamp));
    let (settings, kept) = controller.save(key, &case.action);
    assert_eq!(kept["without_controller"]["simpler"], case.is_simpler, "{case:?}: {kept}");
    let unlike = from_each_start(controller, case, &settings);
    controller.forget(key);
    case.unbound.iter().for_each(|lamp| controller.bind(*lamp));
    unlike
}

fn from_lamps_nobody_read(case: &Case) -> Vec<String> {
    let from = |start| {
        let mut controller = Controller::that_read_no_lamp(start);
        let (settings, _) = controller.save((0, case.gesture), &case.action);
        assert!(controller.knows_no_lamp(), "{}: a lamp was read", case.name);
        pressed(&mut controller, &mut Button::at_the_wall(&settings, case.double_time), case, start)
    };
    case.starts.iter().filter_map(from).collect()
}

fn the_same_from_both(cases: &[Case]) {
    in_shares(cases, |share| {
        let mut controller = Controller::commissioned();
        share.iter().flat_map(|case| unlike(&mut controller, case)).collect()
    });
}

fn in_shares(cases: &[Case], unlike: impl Fn(&[&Case]) -> Vec<String> + Sync) {
    let work = |share: usize| unlike(&cases.iter().skip(share).step_by(AT_ONCE).collect::<Vec<_>>());
    let unlike: Vec<String> = thread::scope(|scope| {
        let workers: Vec<_> = (0..AT_ONCE.min(cases.len())).map(|share| scope.spawn(move || work(share))).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("a share of the cases")).collect()
    });
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}

#[test]
fn every_kind_of_action_gives_the_same_light_from_the_controller_and_from_the_button() {
    the_same_from_both(&every_kind());
}

#[test]
fn a_list_of_commands_made_by_chance_gives_the_same_light_from_both() {
    the_same_from_both(&lists_of_chance());
}

#[test]
fn a_list_whose_steps_share_lamps_or_whose_pause_is_cut_gives_the_same_light_from_both() {
    the_same_from_both(&lists_with_a_catch());
}

#[test]
fn the_first_press_after_a_restart_gives_the_same_light_from_both() {
    in_shares(&after_a_restart(), |share| share.iter().flat_map(|case| from_lamps_nobody_read(case)).collect());
}

#[test]
fn two_keys_pressed_at_once_give_the_same_light_from_both() {
    let mut controller = Controller::commissioned();
    let [first, second] = two_keys();
    controller.save((0, first.gesture), &first.action);
    let (settings, _) = controller.save((1, second.gesture), &second.action);
    let together = Case { name: "two keys at once".into(), contacts: vec![(0b11, 200), (0, 100)], ..first };
    let unlike = from_each_start(&mut controller, &together, &settings);
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}
