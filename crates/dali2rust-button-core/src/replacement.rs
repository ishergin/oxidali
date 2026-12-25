use dali2rust_button_record::statistics::Counter;
use dali2rust_button_record::{Condition, Gesture, NewAction, Source, Step, Target, Turn};

use crate::conformance::turn;
use crate::core::tests::Bus;
use crate::frame::{Received, Reply, FORWARD_24};
use crate::outbox::{Outcome, Transmit};
use crate::settings::{PortMode, SettingsWriter};
use crate::statistics::LineCounts;
use crate::time::{MILLISECOND, SECOND};

const GROUP: Target = Target::Group(3);
const LAMP: Target = Target::Short(5);
const EVENT: u32 = 0x82_8002;
const QUESTION: u32 = 0x81 << 16 | 9 << 17 | 0xFE3D;
const SILENCE: Outcome = Outcome::Sent(Reply::None);
const GROUP_IS_ON: u32 = 0x8793;
const GROUP_IS_THERE: u32 = 0x8791;

const TOGGLE: NewAction<'_> = NewAction {
    instance: 0,
    source: Source::Key(Gesture::Short),
    repeats: false,
    condition: Condition::Lamp(GROUP),
    lit: &[Step::Off(GROUP)],
    dark: &[Step::LastActive(GROUP)],
};

const fn list(lit: &'static [Step]) -> NewAction<'static> {
    NewAction { condition: Condition::Always, lit, dark: &[], ..TOGGLE }
}

fn button(mode: PortMode, group: Option<u8>, actions: &[NewAction<'_>], line: fn(&Transmit, usize) -> Outcome) -> Bus {
    let mut writer = SettingsWriter::new(mode).controllers_group(group);
    for action in actions {
        writer.action(action).expect("room");
    }
    let mut bus = Bus::new();
    assert!(bus.core.offer_settings(writer.finish().expect("valid").bytes(), bus.now));
    bus.line = line;
    bus
}

fn alone(actions: &[NewAction<'_>]) -> Bus {
    button(PortMode::FourKeys, None, actions, |_, _| SILENCE)
}

fn asking(line: fn(&Transmit, usize) -> Outcome) -> Bus {
    button(PortMode::FourKeys, Some(9), &[TOGGLE], line)
}

#[test]
fn the_question_is_put_after_the_event_and_two_silences_let_the_button_act() {
    let mut bus = asking(|_, _| SILENCE);
    assert_eq!(bus.click(0), [EVENT, QUESTION, QUESTION, GROUP_IS_ON, GROUP_IS_THERE, 0x870A]);
}

#[test]
fn any_answer_to_the_question_leaves_the_lamps_to_the_controller() {
    for line in [
        (|sent, _| Outcome::Sent(if sent.data == QUESTION { Reply::Byte(0xFF) } else { Reply::None })) as fn(&Transmit, usize) -> Outcome,
        |sent, _| Outcome::Sent(if sent.data == QUESTION { Reply::Violation } else { Reply::None }),
    ] {
        let mut bus = asking(line);
        assert_eq!(bus.click(0), [EVENT, QUESTION]);
        let counted = [Counter::ControllerAnswers, Counter::ControllerSilences].map(|counter| bus.counted(counter));
        assert_eq!(counted, [1, 0], "an answer nobody can read is an answer");
    }
    for second in [
        (|sent, before| Outcome::Sent(if (sent.data, before) == (QUESTION, 2) { Reply::Byte(0xFF) } else { Reply::None })) as fn(&Transmit, usize) -> Outcome,
        |sent, before| Outcome::Sent(if (sent.data, before) == (QUESTION, 2) { Reply::Violation } else { Reply::None }),
    ] {
        assert_eq!(asking(second).click(0), [EVENT, QUESTION, QUESTION]);
    }
}

#[test]
fn a_question_spoilt_by_another_frame_is_not_a_silence() {
    let spoilt = |_: &Transmit, before: usize| if matches!(before, 1 | 3) { Outcome::Lost } else { SILENCE };
    let sent = asking(spoilt).click(0);
    assert_eq!(sent[..5], [EVENT, QUESTION, QUESTION, QUESTION, QUESTION]);
    assert_eq!(sent[5], GROUP_IS_ON);
}

#[test]
fn every_press_asks_again() {
    let mut bus = asking(|_, _| SILENCE);
    bus.click(0);
    bus.line = |sent, _| Outcome::Sent(if sent.data == QUESTION { Reply::Byte(0xFF) } else { Reply::None });
    assert_eq!(bus.click(0), [EVENT, QUESTION]);
}

#[test]
fn a_button_without_actions_or_without_the_right_to_drive_asks_nobody() {
    assert_eq!(button(PortMode::FourKeys, Some(9), &[], |_, _| SILENCE).click(0), [EVENT]);
    let mut bus = asking(|_, _| SILENCE);
    bus.twice(0xFF_FE17);
    assert_eq!(bus.click(0), [EVENT]);
    let mut bus = asking(|_, _| SILENCE);
    bus.twice(0xFF_0063);
    assert_eq!(bus.click(0), []);
}

#[test]
fn priorities_follow_the_transaction() {
    let mut bus = asking(|_, _| SILENCE);
    bus.keys(0, 40);
    bus.keys(1, 200);
    let mut frames = Vec::new();
    for _ in 0..25 {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, 0);
        while let Some(sent) = bus.core.next(bus.now) {
            frames.push((sent.data, sent.priority, sent.expects_answer));
            bus.core.transmitted(bus.now, SILENCE);
        }
    }
    let expected = [(QUESTION, 5, true), (QUESTION, 5, true), (GROUP_IS_ON, 2, true), (GROUP_IS_THERE, 1, true), (0x870A, 1, false)];
    assert_eq!(frames[1..], expected);
}

#[test]
fn an_interrupted_lamp_transaction_starts_over_from_its_question() {
    let mut bus = alone(&[TOGGLE]);
    bus.line = |_, before| if before == 2 { Outcome::Lost } else { SILENCE };
    let unit = [GROUP_IS_ON, GROUP_IS_THERE, 0x870A];
    assert_eq!(bus.click(0), [unit, unit].concat());
}

#[test]
fn the_lamp_decides_the_branch_and_silence_leaves_it_to_memory() {
    let mut bus = alone(&[TOGGLE]);
    bus.line = |sent, _| Outcome::Sent(if sent.data == GROUP_IS_ON { Reply::Violation } else { Reply::None });
    assert_eq!(bus.click(0), [GROUP_IS_ON, 0x8700]);
    bus.line = |sent, _| Outcome::Sent(if sent.data == GROUP_IS_THERE { Reply::Byte(0xFF) } else { Reply::None });
    assert_eq!(bus.click(0)[2], 0x870A);
    assert_eq!(bus.click(0)[2], 0x870A, "answered: every lamp is dark");
    bus.line = |_, _| SILENCE;
    assert_eq!(bus.click(0)[2], 0x8700, "nobody answers: it was switched on last");
    let single = NewAction { condition: Condition::Lamp(LAMP), lit: &[Step::Off(LAMP)], dark: &[Step::Max(LAMP)], ..TOGGLE };
    for (answer, command) in [(Reply::Byte(0), 0x0B05), (Reply::Byte(1), 0x0B00), (Reply::Byte(0xFF), 0x0B05), (Reply::Violation, 0x0B05)] {
        let mut bus = alone(&[single]);
        bus.core.next(bus.now);
        let sent = answered_level(&mut bus, answer);
        assert_eq!(sent, [0x0BA0, command], "{answer:?}");
    }
}

fn answered_level(bus: &mut Bus, answer: Reply) -> Vec<u32> {
    let mut sent = Vec::new();
    for pressed in [[0; 10], [1; 10], [0; 10]].concat() {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, pressed);
        while let Some(frame) = bus.core.next(bus.now) {
            sent.push(frame.data);
            bus.core.transmitted(bus.now, Outcome::Sent(if frame.data == 0x0BA0 { answer } else { Reply::None }));
        }
    }
    sent
}

#[test]
fn a_remembered_condition_asks_no_lamp_and_alternates() {
    let mut bus = alone(&[NewAction { condition: Condition::Remembered, ..TOGGLE }]);
    let frames: Vec<_> = (0..3).map(|_| bus.click(0)).collect();
    assert_eq!(frames, [[0x870A], [0x8700], [0x870A]]);
}

// IEC 62386-102 Table 15
#[test]
fn every_plain_step_is_its_part_102_frame() {
    let steps: [(&'static [Step], u32); 16] = [
        (&[Step::Off(GROUP)], 0x8700), (&[Step::Max(GROUP)], 0x8705), (&[Step::Min(GROUP)], 0x8706),
        (&[Step::LastActive(GROUP)], 0x870A), (&[Step::Up(GROUP)], 0x8701), (&[Step::Down(GROUP)], 0x8702),
        (&[Step::StepUp(GROUP)], 0x8703), (&[Step::StepDown(GROUP)], 0x8704), (&[Step::OnAndStepUp(GROUP)], 0x8708),
        (&[Step::StepDownAndOff(GROUP)], 0x8707), (&[Step::StopFading(GROUP)], 0x86FF), (&[Step::Scene(GROUP, 15)], 0x871F),
        (&[Step::Level(GROUP, 254)], 0x86FE), (&[Step::Level(LAMP, 0)], 0x0A00), (&[Step::Off(Target::Broadcast)], 0xFF00),
        (&[Step::Raw16 { frame: 0xC103, twice: false }], 0xC103),
    ];
    for (step, frame) in steps {
        assert_eq!(alone(&[list(step)]).click(0), [frame], "{step:?}");
    }
}

#[test]
fn a_list_runs_in_order_and_a_pause_lets_events_through() {
    let steps = &[Step::Max(GROUP), Step::Pause(1_000), Step::Off(LAMP)];
    let mut bus = button(PortMode::FourKeys, Some(9), &[list(steps)], |_, _| SILENCE);
    assert_eq!(bus.click(0), [EVENT, QUESTION, QUESTION, 0x8705]);
    assert_eq!(bus.click(1), [0x82_8402]);
    assert_eq!(bus.keys(0, 500), []);
    assert_eq!(bus.keys(0, 400), [0x0B00]);
}

#[test]
fn a_new_press_ends_the_pause_of_the_last_one() {
    let mut bus = alone(&[list(&[Step::Max(GROUP), Step::Pause(1_000), Step::Off(GROUP)])]);
    bus.click(0);
    assert_eq!(bus.click(0), [0x8705]);
    assert_eq!(bus.keys(0, 3_000), [0x8700], "one list is left, not two");
}

#[test]
fn a_colour_is_staged_whole_and_ends_with_an_activation_or_a_level() {
    let lamp = |opcode: u32| 0x0B00 | opcode;
    let sent = alone(&[list(&[Step::Temperature(LAMP, 0x0172)])]).click(0);
    assert_eq!(sent, [0xA372, 0xC301, 0xC108, lamp(0xE7), 0xC108, lamp(0xE2)]);
    let sent = alone(&[list(&[Step::Temperature(LAMP, 0x0172), Step::Level(LAMP, 200), Step::Off(GROUP)])]).click(0);
    assert_eq!(sent, [0xA372, 0xC301, 0xC108, lamp(0xE7), 0x0AC8, 0x8700]);
    let sent = alone(&[list(&[Step::Temperature(LAMP, 0x0172), Step::Level(GROUP, 200)])]).click(0);
    assert_eq!(sent[4..], [0xC108, lamp(0xE2), 0x86C8], "the level is of another lamp");
    let sent = alone(&[list(&[Step::Colour(LAMP, [1, 2, 3])])]).click(0);
    let channels = [0xA301, 0xC302, 0xC503, 0xC108, lamp(0xEB), 0xA300, 0xC300, 0xC500, 0xC108, lamp(0xEC), 0xC108, lamp(0xE2)];
    assert_eq!(sent, channels);
}

#[test]
fn a_spoilt_colour_frame_repeats_the_whole_colour() {
    let mut bus = alone(&[list(&[Step::Temperature(LAMP, 0x0172)])]);
    bus.line = |_, before| if before == 3 { Outcome::Lost } else { SILENCE };
    let staged = [0xA372, 0xC301, 0xC108, 0x0BE7];
    assert_eq!(bus.click(0), [&staged[..], &staged, &[0xC108, 0x0BE2]].concat());
}

#[test]
fn a_long_first_unit_leaves_the_transaction_of_the_question() {
    let colour = NewAction { dark: &[Step::Colour(LAMP, [1, 2, 3])], condition: Condition::Lamp(LAMP), lit: &[Step::Off(LAMP)], ..TOGGLE };
    let mut bus = alone(&[colour]);
    bus.keys(0, 40);
    bus.keys(1, 200);
    let mut priorities = Vec::new();
    for _ in 0..25 {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, 0);
        while let Some(sent) = bus.core.next(bus.now) {
            priorities.push(sent.priority);
            bus.core.transmitted(bus.now, SILENCE);
        }
    }
    assert_eq!(priorities[..3], [2, 2, 1], "the lamp's question, then the colour as its own transaction");
}

#[test]
fn a_raw_frame_is_sent_as_written_and_twice_when_asked() {
    let steps = &[Step::Raw24 { frame: [0xFF, 0xFE, 0x10], twice: true }, Step::Raw16 { frame: 0x0B20, twice: true }];
    let mut bus = alone(&[list(steps)]);
    bus.keys(0, 40);
    bus.keys(1, 200);
    let mut frames = Vec::new();
    for _ in 0..25 {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, 0);
        while let Some(sent) = bus.core.next(bus.now) {
            frames.push((sent.data, sent.bits, sent.priority));
            bus.core.transmitted(bus.now, SILENCE);
        }
    }
    assert_eq!(frames, [(0xFF_FE10, FORWARD_24, 2), (0xFF_FE10, FORWARD_24, 1), (0x0B20, 16, 2), (0x0B20, 16, 1)]);
}

const ALL_EVENTS: u32 = 0xFF;
const NO_DOUBLE_PRESS: u32 = 0xF7;

fn with_events(mut bus: Bus, instance: u32, filter: u32) -> Bus {
    bus.send(0xC1_3000 | filter);
    bus.twice(0xFF_0068 | instance << 8);
    bus
}

fn events(sent: &[u32], instance: u32) -> usize {
    let of_instance = |kind: u32| kind << 17 | 1 << 15 | instance << 10;
    sent.iter().filter(|&&frame| [1, 2].iter().any(|&kind| frame & !0x3FF == 0x80_0000 | of_instance(kind))).count()
}

const POSITION_AND_KEYS: [NewAction<'_>; 2] = [knob(Turn::Clockwise, &[Step::StepUp(GROUP)]), NewAction { instance: 1, ..list(&[Step::Max(LAMP)]) }];

fn everything_done(bus: &mut Bus) -> Vec<u32> {
    const STUCK: u32 = 21_000;
    bus.keys(0, 40);
    let mut sent = turn(bus);
    for key in [0b100, 0b1000] {
        sent.extend([bus.keys(key, 100), bus.keys(0, 100), bus.keys(key, STUCK), bus.keys(0, 100)].concat());
    }
    sent
}

#[test]
fn a_button_that_acts_itself_sends_no_event_whatever_its_filters_let_through() {
    let of = |group, actions: &[NewAction<'_>], filter| {
        let bus = button(PortMode::EncoderAndTwoKeys, group, actions, |_, _| SILENCE);
        everything_done(&mut [1, 2].into_iter().fold(bus, |bus, instance| with_events(bus, instance, filter)))
    };
    let of_every_instance = |sent: &[u32]| [0, 1, 2].map(|instance| events(sent, instance) > 0);
    assert_eq!(of_every_instance(&of(None, &POSITION_AND_KEYS, ALL_EVENTS)), [false; 3]);
    assert_eq!(of(None, &POSITION_AND_KEYS, NO_DOUBLE_PRESS), [0x8703, 0x0B05], "its own commands only");
    for sent in [of(Some(9), &POSITION_AND_KEYS, ALL_EVENTS), of(None, &[], ALL_EVENTS)] {
        assert_eq!(of_every_instance(&sent), [true; 3], "the knob and both keys: {sent:06x?}");
    }
}

const MAX_OF_THE_LAMP: u32 = 0x0B05;

fn acts_at_once_or_waits(actions: &[NewAction<'_>], filter: u32, double_time: u32) -> [Vec<u32>; 3] {
    let mut bus = with_events(alone(actions), 0, filter);
    bus.send(0xC1_3000 | double_time);
    bus.twice(0xFF_0001);
    bus.keys(0, 40);
    bus.keys(1, 80);
    let one = bus.keys(0, 40);
    bus.keys(0, 1_000);
    let two = [bus.keys(1, 80), bus.keys(0, 80), bus.keys(1, 80), bus.keys(0, 40)].concat();
    [one, two, bus.keys(0, 1_000)]
}

#[test]
fn a_button_that_acts_itself_waits_for_a_second_press_only_for_its_own_command() {
    let short = list(&[Step::Max(LAMP)]);
    let double = NewAction { source: Source::Key(Gesture::Double), ..list(&[Step::Off(LAMP)]) };
    for (filter, double_time) in [(ALL_EVENTS, 0), (ALL_EVENTS, 25), (NO_DOUBLE_PRESS, 25), (NO_DOUBLE_PRESS, 0)] {
        let place = format!("filter {filter:02x}, double time {double_time}");
        let [one, two, later] = acts_at_once_or_waits(&[short], filter, double_time);
        assert_eq!((one, two), (vec![MAX_OF_THE_LAMP], vec![MAX_OF_THE_LAMP; 2]), "{place}");
        assert_eq!(later, [], "{place}");
        let [one, two, later] = acts_at_once_or_waits(&[short, double], filter, double_time);
        assert_eq!((one, two, later), (vec![], vec![0x0B00], vec![]), "{place}");
    }
}

#[test]
fn events_come_back_with_another_mode_and_as_their_filters_were() {
    let mut bus = with_events(alone(&[TOGGLE]), 1, NO_DOUBLE_PRESS);
    assert_eq!(bus.click(1), []);
    bus.twice(0xFF_FE17);
    let every_event = [0x82_8401, 0x82_8402];
    assert_eq!(bus.click(1), every_event, "it only sends events now");
    bus.twice(0xFF_FE16);
    assert_eq!(bus.click(1), []);
    let into_a_group = SettingsWriter::new(PortMode::FourKeys).controllers_group(Some(9));
    let (mut spare, factory) = (into_a_group, SettingsWriter::new(PortMode::FourKeys));
    spare.action(&TOGGLE).expect("room");
    for record in [spare, factory] {
        assert!(bus.core.offer_settings(record.finish().expect("valid").bytes(), bus.now));
        assert_eq!(bus.click(1), every_event, "no restart in between");
        assert!(bus.core.offer_settings(alone(&[TOGGLE]).core.device.settings.bytes(), bus.now));
        assert_eq!(bus.click(1), []);
    }
}

#[test]
fn an_event_that_waits_is_not_sent_once_the_button_acts_itself() {
    let mut bus = alone(&[TOGGLE]);
    bus.twice(0xFF_FE17);
    for pressed in [[0; 10], [2; 10], [0; 10]].concat() {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, pressed);
    }
    bus.twice(0xFF_FE16);
    assert_eq!(bus.keys(0, 40), []);
}

const HOLD: NewAction<'_> = NewAction {
    source: Source::Key(Gesture::LongStart),
    repeats: true,
    condition: Condition::Lamp(GROUP),
    lit: &[Step::DimAlternate(GROUP)],
    dark: &[Step::DimAlternate(GROUP)],
    ..TOGGLE
};

fn commands(sent: Vec<u32>) -> Vec<u32> {
    sent.into_iter().filter(|frame| *frame <= 0xFFFF && !matches!(*frame, GROUP_IS_ON | GROUP_IS_THERE)).collect()
}

#[test]
fn a_hold_dims_on_without_asking_again_and_the_next_one_dims_back() {
    let mut bus = asking(|_, _| SILENCE);
    bus = button(PortMode::FourKeys, Some(9), &[HOLD], bus.line);
    bus.keys(0, 40);
    let sent = bus.keys(1, 1_500);
    assert_eq!(sent.iter().filter(|&&frame| frame == QUESTION).count(), 2, "one question for the whole hold");
    assert_eq!(sent.iter().filter(|&&frame| frame == GROUP_IS_ON).count(), 1);
    let dims = commands(sent);
    assert_eq!(dims[..3], [0x8708, 0x8701, 0x8701], "from dark the first step also lights the lamp");
    bus.keys(0, 100);
    bus.line = |sent, _| Outcome::Sent(if sent.data == GROUP_IS_ON { Reply::Byte(0xFF) } else { Reply::None });
    let dims = commands(bus.keys(1, 1_500));
    assert!(dims.len() > 2 && dims.iter().all(|&frame| frame == 0x8702), "{dims:04x?}");
    bus.keys(0, 100);
    let dims = commands(bus.keys(1, 1_500));
    assert!(dims.iter().all(|&frame| frame == 0x8701), "{dims:04x?}");
}

#[test]
fn a_hold_that_does_not_repeat_acts_once() {
    let mut bus = alone(&[NewAction { repeats: false, condition: Condition::Always, lit: &[Step::Max(GROUP)], dark: &[], ..HOLD }]);
    bus.keys(0, 40);
    assert_eq!(commands(bus.keys(1, 2_000)), [0x8705]);
}

// IEC 62386-301 §9.5.1
#[test]
fn a_double_press_action_changes_no_event() {
    let double = NewAction { source: Source::Key(Gesture::Double), ..list(&[Step::Max(LAMP)]) };
    let mut bus = button(PortMode::FourKeys, Some(9), &[double], |_, _| SILENCE);
    let mut sent = bus.keys(0, 40);
    for _ in 0..2 {
        sent.extend(bus.keys(1, 100));
        sent.extend(bus.keys(0, 80));
    }
    sent.extend(bus.keys(0, 600));
    assert_eq!(sent, [EVENT, EVENT, QUESTION, QUESTION, 0x0B05]);
}

const fn knob(direction: Turn, lit: &'static [Step]) -> NewAction<'static> {
    NewAction { source: Source::Knob(direction), condition: Condition::Always, lit, dark: &[], ..TOGGLE }
}

#[test]
fn a_turn_asks_once_until_the_knob_rests() {
    let actions = [knob(Turn::Clockwise, &[Step::StepUp(GROUP)]), knob(Turn::CounterClockwise, &[Step::StepDown(GROUP)])];
    let mut bus = button(PortMode::EncoderAndTwoKeys, Some(9), &actions, |_, _| SILENCE);
    bus.keys(0, 40);
    let questions = |sent: &[u32]| sent.iter().filter(|&&frame| frame == QUESTION).count();
    let first = turn(&mut bus);
    let second = turn(&mut bus);
    assert_eq!((questions(&first), questions(&second)), (2, 0));
    assert_eq!(commands([first, second].concat()).len(), 2);
    bus.keys(0, 600);
    assert_eq!(questions(&turn(&mut bus)), 2);
}

#[test]
fn a_command_already_sent_takes_no_place_from_the_detents_after_it() {
    let detent = |bus: &mut Bus| [0b01, 0b11, 0b10, 0b00].iter().for_each(|contacts| bus.core.inputs(bus.now, *contacts));
    for after_it in [2, 3] {
        let mut bus = button(PortMode::EncoderAndTwoKeys, None, &[knob(Turn::Clockwise, &[Step::StepUp(LAMP)])], |_, _| SILENCE);
        bus.keys(0, 40);
        detent(&mut bus);
        let mut sent = Vec::new();
        for turned in [after_it, 0, 0, 0, 0] {
            sent.extend(bus.core.next(bus.now).map(|frame| frame.data));
            bus.core.transmitted(bus.now, SILENCE);
            (0..turned).for_each(|_| detent(&mut bus));
        }
        assert_eq!(sent, [0x0B03; 3], "two may wait, whatever else is turned: {after_it}");
    }
}

#[test]
fn a_push_that_turned_the_knob_is_no_press() {
    let actions = [
        knob(Turn::PressedClockwise, &[Step::Warmer(LAMP)]), knob(Turn::PressedCounterClockwise, &[Step::Cooler(LAMP)]),
        knob(Turn::Clockwise, &[Step::StepUp(LAMP)]), knob(Turn::CounterClockwise, &[Step::StepDown(LAMP)]),
        NewAction { instance: 1, ..list(&[Step::Max(LAMP)]) },
    ];
    let mut bus = button(PortMode::EncoderWithPushAndKey, None, &actions, |_, _| SILENCE);
    bus.keys(0, 40);
    assert_eq!(commands(bus.keys(0b100, 100)), []);
    let mut sent = Vec::new();
    for contacts in [0b101, 0b111, 0b110, 0b100] {
        sent.extend(bus.keys(contacts, 8));
    }
    assert_eq!(sent.iter().filter(|&&frame| matches!(frame, 0x0BE8 | 0x0BE9)).count(), 1, "{sent:04x?}");
    assert_eq!(commands(bus.keys(0b100, 1_000)), [], "the hold is no long press");
    assert_eq!(commands(bus.keys(0, 600)), [], "nor a short one");
    assert_eq!(commands(bus.keys(0b100, 100)), []);
    assert_eq!(commands(bus.keys(0, 600)), [0x0B05]);
}

#[test]
fn the_hue_goes_round_and_back() {
    let actions = [list(&[Step::HueForward(LAMP)]), NewAction { instance: 1, ..list(&[Step::HueBack(LAMP)]) }];
    let mut bus = alone(&actions);
    let red = |sent: &[u32]| [sent[0], sent[1], sent[2]];
    assert_eq!(red(&bus.click(0)), [0xA3FE, 0xC340, 0xC500]);
    assert_eq!(red(&bus.click(0)), [0xA3FE, 0xC380, 0xC500]);
    let round = (0..22).map(|_| red(&bus.click(0))).last();
    assert_eq!(round, Some([0xA3FE, 0xC300, 0xC500]));
    assert_eq!(red(&bus.click(1)), [0xA3FE, 0xC300, 0xC53E], "another key has its own place on the circle");
}

#[test]
fn what_waits_is_dropped_with_the_right_to_drive_and_with_the_bus() {
    let waiting = || {
        let mut bus = alone(&[TOGGLE]);
        for pressed in [[0; 10], [1; 10], [0; 10]].concat() {
            bus.now += 4 * MILLISECOND;
            bus.core.inputs(bus.now, pressed);
        }
        bus
    };
    assert_eq!(waiting().keys(0, 40).len(), 3);
    let mut bus = waiting();
    bus.twice(0xFF_FE17);
    assert_eq!(bus.keys(0, 40), []);
    let mut bus = waiting();
    bus.core.bus_down();
    assert_eq!(bus.keys(0, 40), []);
}

#[test]
fn a_line_that_never_answers_ends_the_action() {
    let mut bus = asking(|sent, _| if sent.data == QUESTION { Outcome::Lost } else { SILENCE });
    let sent = bus.click(0);
    assert_eq!(sent.iter().filter(|&&frame| frame == QUESTION).count(), 20);
    assert_eq!(commands(sent), [], "a question never put is no silence");
    let counted = [Counter::ActionsDiscarded, Counter::ControllerSilences].map(|counter| bus.counted(counter));
    assert_eq!(counted, [1, 0]);
}

#[test]
fn an_action_that_waits_too_long_for_the_line_is_given_up_and_counted() {
    let mut bus = alone(&[TOGGLE]);
    bus.keys(0, 40);
    bus.keys(1, 200);
    for _ in 0..10 {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, 0);
    }
    let first_loss = bus.now;
    for (after, given_up) in [(0, 0), (3 * SECOND - 1, 0), (3 * SECOND, 1)] {
        assert_eq!(bus.core.next(first_loss + after).map(|sent| sent.data), Some(GROUP_IS_ON), "{after}");
        bus.core.transmitted(first_loss + after, Outcome::Lost);
        assert_eq!(bus.counted(Counter::ActionsDiscarded), given_up, "{after}");
    }
    assert_eq!(bus.core.next(first_loss + 3 * SECOND), None);
}

const fn remembered(lit: &'static [Step], dark: &'static [Step]) -> NewAction<'static> {
    NewAction { condition: Condition::Remembered, lit, dark, ..TOGGLE }
}

#[test]
fn the_memory_alternates_whatever_verb_the_lists_use() {
    let first_commands = |action: NewAction<'static>| {
        let mut bus = alone(&[action]);
        (0..4).map(|_| bus.click(0)[0]).collect::<Vec<_>>()
    };
    let scene = remembered(&[Step::Off(GROUP)], &[Step::Scene(GROUP, 1)]);
    assert_eq!(first_commands(scene), [0x8711, 0x8700, 0x8711, 0x8700]);
    let whites = remembered(&[Step::Temperature(GROUP, 0x0172)], &[Step::Temperature(GROUP, 0x00FA)]);
    assert_eq!(first_commands(whites), [0xA3FA, 0xA372, 0xA3FA, 0xA372]);
    let swap = remembered(&[Step::Off(GROUP), Step::Max(LAMP)], &[Step::LastActive(GROUP), Step::Off(LAMP)]);
    assert_eq!(first_commands(swap), [0x870A, 0x8700, 0x870A, 0x8700], "the other lamp does not speak for the group");
    let white = remembered(&[Step::Level(GROUP, 9), Step::Temperature(GROUP, 370)], &[Step::Off(GROUP)]);
    assert_eq!(first_commands(white)[..2], [0x8700, 0x8700], "the list for dark lamps left them dark");
}

fn spin(bus: &mut Bus, clockwise: bool) -> Vec<u32> {
    let pattern = if clockwise { [0b01, 0b11, 0b10, 0b00] } else { [0b10, 0b11, 0b01, 0b00] };
    pattern.iter().flat_map(|&contacts| bus.keys(contacts, 8)).collect()
}

#[test]
fn a_long_pause_outlives_any_number_of_other_actions() {
    let staircase = NewAction { instance: 1, ..list(&[Step::Max(GROUP), Step::Pause(60_000), Step::Off(GROUP)]) };
    let actions = [staircase, knob(Turn::Clockwise, &[Step::StepUp(LAMP)])];
    let mut bus = button(PortMode::EncoderAndTwoKeys, None, &actions, |_, _| SILENCE);
    bus.keys(0, 40);
    assert_eq!(commands([bus.keys(0b100, 200), bus.keys(0, 100)].concat()), [0x8705]);
    let turned: usize = (0..600).map(|_| commands(spin(&mut bus, true)).len()).sum();
    assert_eq!(turned, 600);
    assert_eq!(commands(bus.keys(0, 60_000)), [0x8700]);
}

fn hurried(bus: &mut Bus, presses: usize) {
    for pressed in [vec![1; 15], vec![0; 15]].concat().repeat(presses) {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, pressed);
    }
}

#[test]
fn a_controller_that_leaves_between_queued_presses_owns_only_the_first() {
    let mut bus = asking(|sent, before| match (sent.data, before) {
        (QUESTION, 2) => Outcome::Sent(Reply::Byte(0xFF)),
        _ => SILENCE,
    });
    bus.keys(0, 40);
    hurried(&mut bus, 2);
    assert_eq!(bus.keys(0, 40), [EVENT, EVENT, QUESTION, QUESTION, QUESTION, GROUP_IS_ON, GROUP_IS_THERE, 0x870A]);
}

#[test]
fn a_controller_that_returns_between_queued_presses_owns_the_second() {
    let mut bus = asking(|sent, before| match (sent.data, before) {
        (QUESTION, 7) => Outcome::Sent(Reply::Byte(0xFF)),
        _ => SILENCE,
    });
    bus.keys(0, 40);
    hurried(&mut bus, 2);
    assert_eq!(bus.keys(0, 40), [EVENT, EVENT, QUESTION, QUESTION, GROUP_IS_ON, GROUP_IS_THERE, 0x870A, QUESTION]);
}

#[test]
fn a_press_that_came_before_the_pause_ends_it_too() {
    let mut bus = alone(&[list(&[Step::Max(GROUP), Step::Pause(1_000), Step::Off(GROUP)])]);
    bus.keys(0, 40);
    hurried(&mut bus, 2);
    assert_eq!(commands(bus.keys(0, 900)), [0x8705, 0x8705]);
    assert_eq!(commands(bus.keys(0, 5_000)), [0x8700], "one list is left, not two");
}

#[test]
fn a_foreign_frame_inside_a_transaction_starts_it_over() {
    let mut bus = alone(&[list(&[Step::Temperature(LAMP, 0x0172)])]);
    bus.keys(0, 40);
    hurried(&mut bus, 1);
    let send = |bus: &mut Bus, count: usize| -> Vec<u32> {
        let frames = (0..count).map_while(|_| {
            let frame = bus.core.next(bus.now)?.data;
            bus.core.transmitted(bus.now, SILENCE);
            Some(frame)
        });
        frames.collect()
    };
    assert_eq!(send(&mut bus, 2), [0xA372, 0xC301]);
    let waiting = bus.core.next(bus.now).map(|frame| frame.data);
    assert_eq!(waiting, Some(0xC108));
    let end = bus.now;
    bus.core.receive(&Received { data: 0xFF, bits: 8, start: end, end }, LineCounts::default, 1);
    assert_eq!(bus.core.next(bus.now).map(|frame| frame.data), Some(0xC108), "an answer to another master is harmless");
    bus.core.receive(&Received { data: 0xA3FF, bits: 16, start: end, end }, LineCounts::default, 1);
    assert_eq!(send(&mut bus, 9), [0xA372, 0xC301, 0xC108, 0x0BE7, 0xC108, 0x0BE2]);
}

#[test]
fn every_turn_goes_by_the_lamp_it_asks() {
    let asks = NewAction {
        condition: Condition::Lamp(GROUP), dark: &[Step::OnAndStepUp(GROUP)], ..knob(Turn::Clockwise, &[Step::StepUp(GROUP)])
    };
    let actions = [knob(Turn::CounterClockwise, &[Step::StepDown(LAMP)]), asks];
    let line = |sent: &Transmit, _| Outcome::Sent(if sent.data == GROUP_IS_THERE { Reply::Byte(0xFF) } else { Reply::None });
    let mut bus = button(PortMode::EncoderAndTwoKeys, None, &actions, line);
    bus.keys(0, 40);
    let sent = [spin(&mut bus, false), spin(&mut bus, true), spin(&mut bus, true)].concat();
    let sent: Vec<_> = sent.into_iter().filter(|frame| *frame <= 0xFFFF).collect();
    assert_eq!(sent.len(), 5, "{sent:04x?}");
    assert!(sent.ends_with(&[GROUP_IS_ON, GROUP_IS_THERE, 0x8708, 0x8703]), "{sent:04x?}");
}

#[test]
fn a_hold_that_asks_one_lamp_of_its_group_lights_and_then_fades() {
    let hold = NewAction { condition: Condition::Lamp(LAMP), ..HOLD };
    let mut bus = alone(&[hold]);
    bus.line = |sent, _| Outcome::Sent(if sent.data == 0x0BA0 { Reply::Byte(0) } else { Reply::None });
    bus.keys(0, 40);
    let dims = commands(bus.keys(1, 1_500));
    assert_eq!(dims[..4], [0x0BA0, 0x8708, 0x8701, 0x8701]);
}

#[test]
fn only_dimming_turns_the_direction_round() {
    let hold = NewAction { condition: Condition::Always, repeats: false, dark: &[], ..HOLD };
    let mut bus = alone(&[hold, list(&[Step::Level(GROUP, 100)])]);
    let mut held = Vec::new();
    for _ in 0..3 {
        bus.keys(0, 40);
        held.extend(commands(bus.keys(1, 700)));
        bus.keys(0, 200);
        assert_eq!(commands(bus.click(0)), [0x8664]);
    }
    assert_eq!(held, [0x8701, 0x8702, 0x8701]);
}

#[test]
fn indicators_shine_through_a_pause() {
    let steps = &[Step::Max(GROUP), Step::Pause(1_000), Step::Off(GROUP)];
    let mut writer = SettingsWriter::new(PortMode::FourKeys).indicators(true);
    writer.action(&list(steps)).expect("room");
    let mut bus = Bus::new();
    bus.line = |_, _| SILENCE;
    assert!(bus.core.offer_settings(writer.finish().expect("valid").bytes(), bus.now));
    bus.core.supply(7_000);
    bus.click(0);
    bus.core.supply(7_000);
    assert_eq!(bus.core.lights(bus.now), [0xFF, 0, 0, 0]);
    bus.keys(0, 1_100);
    assert_eq!(bus.core.lights(bus.now), [0; 4]);
}

#[test]
fn a_repeating_list_never_pushes_out_the_release() {
    let repeat = NewAction { source: Source::Key(Gesture::LongRepeat), ..list(&[Step::Colour(LAMP, [1, 2, 3])]) };
    let stop = NewAction { source: Source::Key(Gesture::LongStop), ..list(&[Step::Off(LAMP)]) };
    let mut bus = alone(&[repeat, stop]);
    let mut sent = Vec::new();
    for scan in 0..2_500 {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, u8::from((10..750).contains(&scan)));
        if scan % 8 == 0 {
            if let Some(frame) = bus.core.next(bus.now) {
                sent.push(frame.data);
                bus.core.transmitted(bus.now, SILENCE);
            }
        }
    }
    assert_eq!(sent.last(), Some(&0x0B00));
}

#[test]
fn a_level_or_a_switch_on_waits_for_the_colour_that_follows_it() {
    let staged = [0xA372, 0xC301, 0xC108, 0x0BE7];
    let sent = |steps| alone(&[list(steps)]).click(0);
    assert_eq!(sent(&[Step::Level(LAMP, 200), Step::Temperature(LAMP, 0x0172)]), [&staged[..], &[0x0AC8]].concat());
    assert_eq!(sent(&[Step::LastActive(LAMP), Step::Temperature(LAMP, 0x0172)]), [&staged[..], &[0xC108, 0x0BE2, 0x0B0A]].concat());
    assert_eq!(sent(&[Step::Level(GROUP, 200), Step::Temperature(LAMP, 0x0172)])[0], 0x86C8, "another lamp waits for nothing");
    let mut bus = alone(&[list(&[Step::Level(LAMP, 200), Step::HueForward(LAMP)])]);
    let greens: Vec<_> = (0..2).map(|_| bus.click(0)[1]).collect();
    assert_eq!(greens, [0xC340, 0xC380], "the hue moves on in the merged change too");
}

#[test]
fn a_command_that_never_passes_is_given_up() {
    let mut bus = alone(&[NewAction { condition: Condition::Lamp(LAMP), lit: &[Step::Off(LAMP)], dark: &[Step::Max(LAMP)], ..TOGGLE }]);
    bus.line = |sent, _| if sent.data == 0x0B05 { Outcome::Lost } else { SILENCE };
    let sent = bus.click(0);
    assert_eq!(sent.iter().filter(|&&frame| frame == 0x0B05).count(), 20);
}

#[test]
fn a_scene_counts_even_when_its_list_is_cut_short() {
    let mut bus = alone(&[remembered(&[Step::Off(GROUP)], &[Step::Scene(GROUP, 1), Step::Pause(60_000), Step::Off(GROUP)])]);
    let sent: Vec<_> = (0..4).map(|_| bus.click(0)[0]).collect();
    assert_eq!(sent, [0x8711, 0x8700, 0x8711, 0x8700]);
}

#[test]
fn a_key_that_dims_to_dark_can_always_light_again() {
    let mut bus = alone(&[remembered(&[Step::StepDownAndOff(GROUP)], &[Step::OnAndStepUp(GROUP)])]);
    let sent: Vec<_> = (0..4).map(|_| bus.click(0)[0]).collect();
    assert_eq!(sent, [0x8708, 0x8707, 0x8708, 0x8707]);
}

#[test]
fn an_empty_list_changes_nothing_in_the_memory() {
    let only_on = remembered(&[], &[Step::LastActive(GROUP)]);
    let toggle = NewAction { instance: 1, ..remembered(&[Step::Off(GROUP)], &[Step::LastActive(GROUP)]) };
    let mut bus = alone(&[only_on, toggle]);
    let sent = [bus.click(0), bus.click(0), bus.click(1)].concat();
    assert_eq!(commands(sent), [0x870A, 0x8700]);
}

fn turns(actions: &[NewAction<'_>], line: fn(&Transmit, usize) -> Outcome, clockwise: &[bool]) -> Vec<u32> {
    let mut bus = button(PortMode::EncoderAndTwoKeys, None, actions, line);
    bus.keys(0, 40);
    commands(clockwise.iter().flat_map(|&turn| spin(&mut bus, turn)).collect())
}

fn dark(sent: &Transmit, _: usize) -> Outcome {
    let there = sent.data == GROUP_IS_THERE;
    Outcome::Sent(if sent.data == 0x0BA0 { Reply::Byte(0) } else if there { Reply::Byte(0xFF) } else { Reply::None })
}

#[test]
fn a_knob_lights_the_lamps_once_and_then_steps() {
    for (first, frame) in [(Step::Min(GROUP), 0x8706), (Step::LastActive(GROUP), 0x870A), (Step::Scene(GROUP, 1), 0x8711)] {
        let up = NewAction { condition: Condition::Lamp(LAMP), dark: &[first], ..knob(Turn::Clockwise, &[Step::StepUp(GROUP)]) };
        assert_eq!(turns(&[up], dark, &[true; 3]), [0x0BA0, frame, 0x8703, 0x8703]);
    }
}

#[test]
fn a_knob_turned_to_dark_lights_again_when_turned_back() {
    let asks = |lit, dark| NewAction { condition: Condition::Lamp(GROUP), lit, dark, ..knob(Turn::Clockwise, &[]) };
    let up = asks(&[Step::StepUp(GROUP)], &[Step::OnAndStepUp(GROUP)]);
    let off = [up, knob(Turn::CounterClockwise, &[Step::Off(GROUP)])];
    let sent = turns(&off, dark, &[true, true, false, true]);
    assert_eq!(sent, [0x8708, 0x8703, 0x8700, 0x8708]);
    let down = [up, knob(Turn::CounterClockwise, &[Step::StepDownAndOff(GROUP)])];
    let sent = turns(&down, dark, &[true, false, false, true]);
    assert_eq!(sent, [0x8708, 0x8707, 0x8707, 0x8708]);
}

#[test]
fn hurried_keys_do_not_push_out_a_list_that_has_begun() {
    let timed = list(&[Step::Max(GROUP), Step::Pause(10_000), Step::Off(GROUP)]);
    let press = NewAction { source: Source::Key(Gesture::Pressed), instance: 1, ..list(&[Step::Up(LAMP)]) };
    let mut bus = alone(&[timed, press, NewAction { instance: 1, ..list(&[Step::Down(LAMP)]) }]);
    assert_eq!(commands(bus.click(0)), [0x8705]);
    for pressed in [vec![2; 15], vec![0; 15]].concat().repeat(4) {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, pressed);
    }
    assert_eq!(commands(bus.keys(0, 10_000)).last(), Some(&0x8700));
}
