use dali2rust_button_record::{Condition, NewAction, Source, Step, Target, Turn};

use crate::core::tests::Bus;
use crate::frame::Reply;
use crate::outbox::Outcome;
use crate::settings::{PortMode, SettingsWriter};
use crate::time::MILLISECOND;

const DETENT: [u8; 4] = [0b01, 0b11, 0b10, 0b00];
const PUSH: u8 = 0b100;
const FOURTH_KEY: u8 = 0b1000;
const KNOB_TYPE: u32 = 0x84;
const PUSH_EVENT: u32 = 0x82_8400;
const EDGES_ONLY: u32 = 0b11;
const CENTRE: i32 = 512;
const SETTLED_MS: u32 = 28;
const DEADTIME_MS: u32 = 100;
const LAMP: Target = Target::Short(5);

#[derive(Clone, Copy)]
struct Hand {
    push: u8,
    clockwise: bool,
}

impl Hand {
    fn turns(self, bus: &mut Bus) -> Vec<u32> {
        let order: Vec<u8> = if self.clockwise { DETENT.to_vec() } else { vec![0b10, 0b11, 0b01, 0b00] };
        order.into_iter().flat_map(|contacts| bus.keys(contacts | self.push, 4)).collect()
    }

    fn rests(self, bus: &mut Bus, milliseconds: u32) -> Vec<u32> {
        bus.keys(self.push, milliseconds)
    }

    const fn changes(self) -> Self {
        Self { push: self.push ^ PUSH, ..self }
    }
}

fn button() -> Bus {
    let mut bus = Bus::new();
    let settings = SettingsWriter::new(PortMode::EncoderWithPushAndKey).finish().expect("valid");
    assert!(bus.core.offer_settings(settings.bytes(), bus.now));
    bus.send(0xC1_3000 | EDGES_ONLY);
    bus.twice(0xFF_0168);
    bus.keys(0, 40);
    bus
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Heard {
    pushed: i32,
    plain: i32,
}

fn heard(frames: &[u32]) -> Heard {
    let (mut position, mut is_down, mut heard) = (CENTRE, false, Heard::default());
    for frame in frames {
        if frame & !0x3FF == PUSH_EVENT {
            is_down = frame & 1 != 0;
        } else if frame >> 16 == KNOB_TYPE {
            let now = (frame & 0x3FF) as i32;
            let by = std::mem::replace(&mut position, now) - now;
            *(if is_down { &mut heard.pushed } else { &mut heard.plain }) -= by;
        }
    }
    heard
}

#[test]
fn every_detent_is_heard_with_the_push_it_was_made_with() {
    for (between, before_the_change) in (8..=140).step_by(12).flat_map(|gap| [4, 16, 40, 80, 100, 160].map(|ms| (gap, ms))) {
        for (starts_pushed, clockwise) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut bus = button();
            let first = Hand { push: if starts_pushed { PUSH } else { 0 }, clockwise };
            let mut frames = first.rests(&mut bus, 120);
            for _ in 0..2 {
                frames.extend(first.turns(&mut bus));
                frames.extend(first.rests(&mut bus, between));
            }
            frames.extend(first.turns(&mut bus));
            frames.extend(first.rests(&mut bus, before_the_change));
            let second = first.changes();
            frames.extend(second.rests(&mut bus, SETTLED_MS + DEADTIME_MS));
            frames.extend(second.turns(&mut bus));
            frames.extend(second.rests(&mut bus, 400));
            let way = if clockwise { 1 } else { -1 };
            let expected = if starts_pushed { Heard { pushed: 3 * way, plain: way } } else { Heard { pushed: way, plain: 3 * way } };
            assert_eq!(heard(&frames), expected, "{between} ms between, {before_the_change} ms before: {frames:06x?}");
        }
    }
}

#[test]
fn an_event_of_the_push_waits_out_the_deadtime_of_the_knob_and_the_position_never_breaks_it() {
    let mut bus = button();
    let hand = Hand { push: PUSH, clockwise: true };
    hand.rests(&mut bus, 200);
    assert_eq!(hand.turns(&mut bus), [0x84_8201]);
    assert_eq!(hand.turns(&mut bus), []);
    let released = hand.changes();
    let mut waited = 16;
    let sent = loop {
        let sent = released.rests(&mut bus, 4);
        waited += 4;
        if !sent.is_empty() {
            break sent;
        }
    };
    assert_eq!(sent, [0x84_8202, 0x82_8400]);
    assert_eq!(waited, DEADTIME_MS);
}

#[test]
fn a_detent_made_while_the_position_waits_goes_with_it_and_none_is_lost() {
    let mut bus = button();
    let hand = Hand { push: PUSH, clockwise: true };
    let mut frames = hand.rests(&mut bus, 200);
    frames.extend(hand.turns(&mut bus));
    frames.extend(hand.turns(&mut bus));
    let released = hand.changes();
    frames.extend(released.rests(&mut bus, SETTLED_MS));
    frames.extend(released.turns(&mut bus));
    frames.extend(released.rests(&mut bus, 400));
    assert_eq!(heard(&frames), Heard { pushed: 3, plain: 0 });
}

#[test]
fn a_knob_turned_without_end_holds_the_push_back_for_one_report() {
    let mut bus = button();
    let hand = Hand { push: PUSH, clockwise: true };
    hand.rests(&mut bus, 200);
    hand.turns(&mut bus);
    hand.turns(&mut bus);
    let released = hand.changes();
    let mut frames = Vec::new();
    for _ in 0..12 {
        frames.extend(released.turns(&mut bus));
    }
    let events: Vec<usize> = (0..frames.len()).filter(|&at| frames[at] == PUSH_EVENT).collect();
    assert_eq!(events, [1], "{frames:06x?}");
}

#[test]
fn a_push_without_an_unreported_turn_and_a_knob_nobody_hears_wait_for_nothing() {
    let mut bus = button();
    assert_eq!(bus.keys(PUSH, 24), [0x82_8401]);
    assert_eq!(bus.keys(0, 24), [0x82_8400]);
    bus.twice(0xFF_0063);
    let hand = Hand { push: 0, clockwise: true };
    assert_eq!(hand.turns(&mut bus), []);
    assert_eq!(bus.keys(PUSH, 24), [0x82_8401]);
    assert_eq!(bus.keys(0, 24), [0x82_8400]);
}

#[test]
fn a_deadtime_of_seconds_does_not_hold_the_push_back() {
    let mut bus = button();
    bus.send(0xC1_3014);
    bus.twice(0xFF_0011);
    let hand = Hand { push: PUSH, clockwise: true };
    hand.rests(&mut bus, 200);
    hand.turns(&mut bus);
    assert_eq!(hand.turns(&mut bus), []);
    assert_eq!(bus.keys(0, 24), [0x82_8400]);
}

fn let_go_during_a_report_after_which_the_deadtime_is(units: u8) -> (Vec<u32>, u32) {
    let mut bus = button();
    bus.send(0xC1_3000 | u32::from(units));
    bus.twice(0xFF_0011);
    let hand = Hand { push: PUSH, clockwise: true };
    hand.rests(&mut bus, 200);
    let mut scan = |contacts: u8| {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, contacts);
    };
    DETENT.iter().for_each(|contacts| scan(contacts | PUSH));
    let position = bus.core.next(bus.now).expect("the first detent is due");
    assert_eq!(position.data, 0x84_8201);
    let mut scan = |contacts: u8| {
        bus.now += 4 * MILLISECOND;
        bus.core.inputs(bus.now, contacts);
    };
    DETENT.iter().for_each(|contacts| scan(contacts | PUSH));
    (0..SETTLED_MS / 4).for_each(|_| scan(0));
    bus.core.transmitted(bus.now, Outcome::Sent(Reply::None));
    let mut waited = 0;
    loop {
        waited += 4;
        let sent = bus.keys(0, 4);
        if sent.contains(&PUSH_EVENT) {
            return (sent, waited);
        }
    }
}

#[test]
fn a_detent_made_while_a_position_flies_is_told_before_the_push_unless_the_new_deadtime_is_long() {
    assert_eq!(let_go_during_a_report_after_which_the_deadtime_is(2), (vec![0x84_8202, PUSH_EVENT], DEADTIME_MS));
    for units in [3, 255] {
        assert_eq!(let_go_during_a_report_after_which_the_deadtime_is(units), (vec![PUSH_EVENT], 4), "{units} × 50 ms");
    }
}

#[test]
fn a_position_the_line_refused_still_leaves_before_the_push() {
    let mut bus = button();
    let hand = Hand { push: PUSH, clockwise: true };
    hand.rests(&mut bus, 200);
    hand.turns(&mut bus);
    hand.turns(&mut bus);
    bus.line = |_, before| if before == 0 { Outcome::Lost } else { Outcome::Sent(Reply::None) };
    assert_eq!(bus.keys(0, 120), [0x84_8202, 0x84_8202, 0x82_8400]);
}

#[test]
fn a_button_alone_does_the_deed_of_the_push_the_detent_was_made_with() {
    let knob = |turn, step: &'static [Step]| NewAction {
        instance: 0, source: Source::Knob(turn), repeats: false, condition: Condition::Always, lit: step, dark: &[],
    };
    let actions = [knob(Turn::PressedClockwise, &[Step::Warmer(LAMP)]), knob(Turn::Clockwise, &[Step::StepUp(LAMP)])];
    for gap in [4, 40, 80, 120] {
        let mut writer = SettingsWriter::new(PortMode::EncoderWithPushAndKey);
        actions.iter().for_each(|action| writer.action(action).expect("room"));
        let mut bus = Bus::new();
        assert!(bus.core.offer_settings(writer.finish().expect("valid").bytes(), bus.now));
        let pushed = Hand { push: PUSH, clockwise: true };
        let mut frames = bus.keys(0, 40);
        frames.extend(pushed.rests(&mut bus, 100));
        frames.extend(pushed.turns(&mut bus));
        frames.extend(pushed.turns(&mut bus));
        frames.extend(pushed.rests(&mut bus, gap));
        frames.extend(pushed.changes().rests(&mut bus, SETTLED_MS));
        frames.extend(pushed.changes().turns(&mut bus));
        assert_eq!(frames, [0xC108, 0x0BE9, 0xC108, 0x0BE9, 0x0B03], "{gap} ms");
    }
}

#[test]
fn another_key_is_not_held_back_by_the_knob() {
    let mut bus = button();
    let hand = Hand { push: 0, clockwise: true };
    hand.turns(&mut bus);
    hand.turns(&mut bus);
    bus.send(0xC1_3000 | EDGES_ONLY);
    bus.twice(0xFF_0268);
    hand.turns(&mut bus);
    assert_eq!(bus.keys(FOURTH_KEY, 24).last(), Some(&0x82_8801));
}
