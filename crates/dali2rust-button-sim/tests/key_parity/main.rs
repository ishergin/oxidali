mod button;
mod cases;
mod controller;

use dali2rust_button_record::Settings;
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::KeyGesture;
use dali2rust_gear_model::{ColorMode, Gear};

use button::{acts_alone, Alone};
use cases::{every_kind, lists_of_chance, two_keys, Case, STARTS};
use controller::{device_of, Controller, LAMPS};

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
    let repeated = case.action.repeats() && u16::from(info) == ButtonEvent::LongPressRepeat.code();
    u16::from(info) == event.code() || repeated
}

fn compare(controller: &mut Controller, case: &Case, start: usize) -> Option<String> {
    let (settings, kept) = controller.save((0, case.gesture), &case.action);
    assert_eq!(kept["without_controller"]["simpler"], false, "{case:?}: {kept}");
    both_ways(controller, case, &settings, start)
}

fn both_ways(controller: &mut Controller, case: &Case, settings: &Settings, start: usize) -> Option<String> {
    let (levels, before) = STARTS[start];
    controller.light(&levels, &before);
    let lamps = controller.lamps();
    let sent_before = controller.sent().len();
    let Alone { lamps: alone, told, sent } = acts_alone(settings, &lamps, &case.contacts, case.double_time());
    for told in &told {
        controller.told(device_of(case.gesture), told, starts_the_action(case, told.info));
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

#[test]
fn every_kind_of_action_gives_the_same_light_from_the_controller_and_from_the_button() {
    let mut controller = Controller::commissioned();
    let cases = every_kind();
    let runs = cases.iter().flat_map(|case| (0..STARTS.len()).map(move |start| (case, start)));
    let unlike: Vec<String> = runs.filter_map(|(case, start)| compare(&mut controller, case, start)).collect();
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}

#[test]
fn a_list_of_commands_made_by_chance_gives_the_same_light_from_both() {
    let mut controller = Controller::commissioned();
    let unlike: Vec<String> = lists_of_chance().iter().zip((0..STARTS.len()).cycle())
        .filter_map(|(case, start)| compare(&mut controller, case, start)).collect();
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}

#[test]
fn two_keys_pressed_at_once_give_the_same_light_from_both() {
    let mut controller = Controller::commissioned();
    let [first, second] = two_keys();
    controller.save((0, first.gesture), &first.action);
    let (settings, _) = controller.save((1, second.gesture), &second.action);
    let together = Case { name: "two keys at once".into(), contacts: vec![(0b11, 200), (0, 100)], ..first };
    let unlike: Vec<String> = (0..STARTS.len()).filter_map(|start| both_ways(&mut controller, &together, &settings, start)).collect();
    assert!(unlike.is_empty(), "{} differ\n{}", unlike.len(), unlike.join("\n"));
}
