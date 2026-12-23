use crate::action::NewAction;
use crate::bank::crc16;
use crate::raw::{endangers_the_devices, endangers_the_gear};
use crate::settings::KEYS;
use crate::{
    Condition, Gesture, PortMode, RecordError, Settings, SettingsWriter, Source, Step, Target, Turn, MAX_STEPS,
    POOL_BYTES, SETTINGS_BYTES,
};

const GROUP: Target = Target::Group(3);
const LAMP: Target = Target::Short(5);
const POOL: usize = SETTINGS_BYTES - POOL_BYTES;

fn toggle(instance: u8, gesture: Gesture) -> NewAction<'static> {
    NewAction {
        instance,
        source: Source::Key(gesture),
        repeats: false,
        condition: Condition::Lamp(GROUP),
        lit: &[Step::Off(GROUP)],
        dark: &[Step::LastActive(GROUP)],
    }
}

fn written(mode: PortMode, actions: &[NewAction<'_>]) -> Result<Settings, RecordError> {
    let mut writer = SettingsWriter::new(mode);
    for action in actions {
        writer.action(action)?;
    }
    writer.finish()
}

fn edited(edits: &[(usize, u8)]) -> Result<Settings, RecordError> {
    let mut bytes = *Settings::DEFAULT.bytes();
    for &(at, value) in edits {
        bytes[at] = value;
    }
    Settings::parse(&bytes)
}

fn pool(entry: &[u8]) -> Result<Settings, RecordError> {
    let mut bytes = *Settings::DEFAULT.bytes();
    bytes[POOL..POOL + entry.len()].copy_from_slice(entry);
    Settings::parse(&bytes)
}

#[test]
fn the_defaults_are_valid_map_nothing_and_ask_nobody() {
    let settings = Settings::parse(Settings::DEFAULT.bytes()).expect("defaults parse");
    assert_eq!(settings.port_mode(), PortMode::FourKeys);
    assert_eq!(settings.controllers_group(), None);
    assert_eq!(settings.actions().count(), 0);
}

#[test]
fn each_field_out_of_range_is_refused_by_name() {
    let refused = [
        ((0, 3), RecordError::PortMode), ((1, 2), RecordError::Flags), ((2, 32), RecordError::ControllersGroup),
        ((3, 2), RecordError::EncoderFlags), ((4, 3), RecordError::TransitionsPerDetent),
        ((5, 1), RecordError::Reserved), ((7, 1), RecordError::Reserved), ((SETTINGS_BYTES - 1, 1), RecordError::Reserved),
    ];
    for (edit, error) in refused {
        assert_eq!(edited(&[edit]), Err(error), "{edit:?}");
    }
    for edit in [(0, 2), (1, 1), (2, 31), (2, 0), (3, 1), (4, 1), (4, 2)] {
        assert!(edited(&[edit]).is_ok(), "{edit:?}");
    }
}

#[test]
fn a_toggle_takes_these_bytes() {
    let settings = written(PortMode::FourKeys, &[toggle(2, Gesture::Short)]).expect("valid");
    assert_eq!(settings.bytes()[POOL..POOL + 9], [8, 0x22, 0x43, 0x11, 1, 0x43, 4, 0x43, 0]);
}

#[test]
fn every_step_reads_back_as_it_was_written() {
    let plain = [
        Step::Off, Step::Max, Step::Min, Step::LastActive, Step::Up, Step::Down, Step::DimAlternate, Step::StepUp,
        Step::StepDown, Step::OnAndStepUp, Step::StepDownAndOff, Step::StopFading, Step::Warmer, Step::Cooler,
        Step::HueForward, Step::HueBack,
    ];
    let mut steps: Vec<Step> = plain.iter().zip([LAMP, GROUP, Target::Broadcast].into_iter().cycle()).map(|(step, target)| step(target)).collect();
    steps.extend([
        Step::Level(LAMP, 254), Step::Scene(GROUP, 15), Step::Temperature(LAMP, 0x0172), Step::Colour(GROUP, [1, 2, 254]),
        Step::Pause(60_000), Step::Raw16 { frame: 0x8705, twice: false }, Step::Raw16 { frame: 0x8720, twice: true },
        Step::Raw24 { frame: [0xFF, 0xFE, 0x10], twice: true }, Step::Raw24 { frame: [1, 2, 3], twice: false },
    ]);
    for step in steps {
        let action = NewAction { condition: Condition::Always, lit: &[step], dark: &[], ..toggle(0, Gesture::Short) };
        let settings = written(PortMode::FourKeys, &[action]).unwrap_or_else(|error| panic!("{step:?}: {error:?}"));
        let (_, action) = settings.action(0, Source::Key(Gesture::Short)).expect("mapped");
        assert_eq!(action.steps(true).collect::<Vec<_>>(), [step]);
        assert_eq!(action.steps(false).collect::<Vec<_>>(), [step], "an unconditional action has one branch");
    }
}

#[test]
fn a_step_out_of_range_is_refused() {
    let refused = [
        Step::Level(LAMP, 255), Step::Scene(LAMP, 16), Step::Temperature(LAMP, 0), Step::Temperature(LAMP, u16::MAX),
        Step::Colour(LAMP, [0, 0, 255]), Step::Pause(0), Step::Pause(60_001),
        Step::Raw16 { frame: 0xA500, twice: true }, Step::Raw24 { frame: [0xFF, 0xFE, 0x1D], twice: true },
    ];
    for step in refused {
        let action = NewAction { condition: Condition::Always, lit: &[step], dark: &[], ..toggle(0, Gesture::Short) };
        assert_eq!(written(PortMode::FourKeys, &[action]), Err(RecordError::Action { index: 0 }), "{step:?}");
    }
    for unknown in [0, 26] {
        assert_eq!(pool(&[6, 0x02, 0xFD, 1, unknown, 5]), Err(RecordError::Action { index: 0 }), "verb {unknown}");
    }
}

#[test]
fn branches_are_told_apart() {
    let action = NewAction { lit: &[Step::Off(GROUP), Step::Off(LAMP)], dark: &[Step::Max(LAMP)], ..toggle(1, Gesture::Double) };
    let settings = written(PortMode::FourKeys, &[toggle(0, Gesture::Short), action]).expect("valid");
    let (at, action) = settings.action(1, Source::Key(Gesture::Double)).expect("mapped");
    assert_eq!(action.steps(true).collect::<Vec<_>>(), [Step::Off(GROUP), Step::Off(LAMP)]);
    assert_eq!(action.steps(false).collect::<Vec<_>>(), [Step::Max(LAMP)]);
    assert_eq!(settings.action_at(at).map(|action| action.instance), Some(1));
    assert!(settings.action(1, Source::Key(Gesture::Short)).is_none());
}

#[test]
fn a_condition_needs_something_to_decide() {
    let empty = NewAction { lit: &[], dark: &[], ..toggle(0, Gesture::Short) };
    let two_ways = NewAction { condition: Condition::Always, ..toggle(0, Gesture::Short) };
    let nobody = NewAction { condition: Condition::Remembered, lit: &[Step::Pause(5)], dark: &[], ..toggle(0, Gesture::Short) };
    for action in [empty, two_ways, nobody] {
        assert_eq!(written(PortMode::FourKeys, &[action]), Err(RecordError::Action { index: 0 }), "{action:?}");
    }
    let one_way = NewAction { lit: &[], ..toggle(0, Gesture::Short) };
    let remembered = NewAction { condition: Condition::Remembered, ..toggle(0, Gesture::Short) };
    for (action, asked) in [(one_way, GROUP), (remembered, GROUP)] {
        let settings = written(PortMode::FourKeys, &[action]).expect("valid");
        assert_eq!(settings.actions().next().and_then(|(_, action)| action.asked()), Some(asked));
    }
}

#[test]
fn only_a_hold_repeats_and_never_with_a_pause() {
    let held = NewAction { repeats: true, ..toggle(0, Gesture::LongStart) };
    assert!(written(PortMode::FourKeys, &[held]).is_ok());
    let short = NewAction { repeats: true, ..toggle(0, Gesture::Short) };
    let paused = NewAction { lit: &[Step::Pause(10), Step::Off(GROUP)], ..held };
    let paused_dark = NewAction { dark: &[Step::Pause(10)], ..held };
    for action in [short, paused, paused_dark] {
        assert_eq!(written(PortMode::FourKeys, &[action]), Err(RecordError::Action { index: 0 }), "{action:?}");
    }
}

#[test]
fn a_gesture_has_one_action() {
    let actions = [toggle(0, Gesture::Short), toggle(1, Gesture::Short), toggle(0, Gesture::Double), toggle(0, Gesture::Short)];
    assert!(written(PortMode::FourKeys, &actions[..3]).is_ok());
    assert_eq!(written(PortMode::FourKeys, &actions), Err(RecordError::ActionTwice { index: 3 }));
}

#[test]
fn the_port_mode_decides_which_sources_exist() {
    let turn = |turn| NewAction { source: Source::Knob(turn), ..toggle(0, Gesture::Short) };
    let pressed = turn(Turn::PressedClockwise);
    assert!(written(PortMode::EncoderAndTwoKeys, &[turn(Turn::CounterClockwise)]).is_ok());
    assert!(written(PortMode::EncoderWithPushAndKey, &[pressed]).is_ok());
    let nowhere = Err(RecordError::Action { index: 0 });
    assert_eq!(written(PortMode::EncoderAndTwoKeys, &[pressed]), nowhere, "nothing to press");
    assert_eq!(written(PortMode::EncoderAndTwoKeys, &[toggle(3, Gesture::Short)]), nowhere, "three instances");
    assert_eq!(written(PortMode::EncoderAndTwoKeys, &[toggle(0, Gesture::LongStart)]), nowhere, "a knob has no hold");
    assert!(written(PortMode::FourKeys, &[toggle(3, Gesture::Short)]).is_ok());
}

#[test]
fn a_damaged_entry_is_refused() {
    let good = [8, 0x22, 0x43, 0x11, 1, 0x43, 4, 0x43];
    assert!(pool(&good).is_ok());
    let damages: [(usize, u8); 7] = [(0, 7), (0, 9), (0, 255), (1, 0x29), (1, 0xA2), (2, 0x50), (3, 0x12)];
    for (at, value) in damages {
        let mut entry = good;
        entry[at] = value;
        assert!(pool(&entry).is_err(), "byte {at} = {value:#x}");
    }
}

#[test]
fn twelve_toggles_and_a_long_list_fit_and_too_much_is_refused() {
    let gestures = [Gesture::Short, Gesture::Double, Gesture::LongStart];
    let mut actions: Vec<_> =
        (0..KEYS as u8).flat_map(|key| gestures.map(|gesture| toggle(key, gesture))).collect();
    let steps = [Step::Colour(GROUP, [1, 2, 3]); MAX_STEPS];
    let list = NewAction { condition: Condition::Always, lit: &steps, dark: &[], ..toggle(0, Gesture::Pressed) };
    actions.push(list);
    assert!(written(PortMode::FourKeys, &actions).is_ok());
    actions.push(NewAction { instance: 1, ..list });
    assert!(written(PortMode::FourKeys, &actions).is_ok());
    actions.push(NewAction { instance: 2, dark: &steps, condition: Condition::Lamp(GROUP), ..list });
    assert_eq!(written(PortMode::FourKeys, &actions), Err(RecordError::Full));
    let nine = [Step::Off(LAMP); MAX_STEPS + 1];
    assert_eq!(written(PortMode::FourKeys, &[NewAction { lit: &nine, ..list }]), Err(RecordError::Full));
}

#[test]
fn words_round_trip() {
    let settings = written(PortMode::EncoderWithPushAndKey, &[toggle(1, Gesture::Short)]).expect("valid");
    assert_eq!(Settings::from_words(&settings.to_words()), Some(settings));
}

// IEC 62386-102 §7.2.2
#[test]
fn targets_encode_as_part_102_addresses() {
    assert_eq!(LAMP.command_byte(), 0x0B);
    assert_eq!(GROUP.command_byte(), 0x87);
    assert_eq!(Target::Broadcast.command_byte(), 0xFF);
    assert_eq!(GROUP.level_byte(), 0x86);
}

#[test]
fn a_frame_that_takes_addresses_away_or_silences_the_bus_is_told() {
    for frame in [0xA500, 0xA7FF, 0xB701, 0x0B80, 0xFF80, 0x8780] {
        assert!(endangers_the_gear(frame), "{frame:04x}");
    }
    for frame in [0x0A80, 0xA100, 0xA380, 0xC180, 0x0B20, 0xFF10] {
        assert!(!endangers_the_gear(frame), "{frame:04x}");
    }
    for frame in [[0xC1, 1, 0], [0xC1, 2, 0], [0xC1, 8, 5], [0xFF, 0xFE, 0x14], [0x0B, 0xFE, 0x1D]] {
        assert!(endangers_the_devices(frame), "{frame:02x?}");
    }
    for frame in [[0xC1, 0x30, 1], [0xFF, 0xFE, 0x1E], [0xFF, 0x00, 0x14], [0x0A, 0xFE, 0x1D]] {
        assert!(!endangers_the_devices(frame), "{frame:02x?}");
    }
}

// IEC 62386-105 Annex B
#[test]
fn crc16_matches_both_vectors_of_the_standard() {
    assert_eq!(crc16(&[0x1A, 0x2B, 0x3C, 0x4D]), 0x01A6);
    assert_eq!(crc16(&[0x12, 0x34, 0x56, 0x78]), 0x107B);
}

#[test]
fn an_action_without_room_leaves_the_record_valid() {
    let steps = [Step::Colour(GROUP, [1, 2, 3]); MAX_STEPS];
    let long = |instance| NewAction { condition: Condition::Lamp(GROUP), lit: &steps, dark: &steps, ..toggle(instance, Gesture::Pressed) };
    let mut writer = SettingsWriter::new(PortMode::FourKeys);
    writer.action(&long(0)).expect("room");
    writer.action(&long(1)).expect("room");
    assert_eq!(writer.action(&long(2)), Err(RecordError::Full));
    writer.action(&toggle(2, Gesture::Short)).expect("room for a short one");
    assert!(writer.finish().is_ok());
}
