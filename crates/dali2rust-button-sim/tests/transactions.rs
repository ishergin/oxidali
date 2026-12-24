use dali2rust_button_core::settings::SettingsWriter;
use dali2rust_button_record::{Condition, Gesture, NewAction, PortMode, Source, Step, Target};
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::controller::Answer;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::line::Speaker;
use dali2rust_button_sim::phone::Phone;
use dali2rust_button_sim::tag::Tag;

const MILLISECOND: u64 = 1_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const PAGES: usize = 3;
const GENERATION: u16 = 7;
const LOW_MV: u16 = 5_500;
const NORMAL_MV: u16 = 9_000;
const LAMP: u8 = 20;
const EVENT: u32 = 0x82_8002;
const QUESTION: u32 = 0x93_FE3D;
const FOREIGN: u32 = 0xA3FF;
const ANSWER_WINDOW_US: u64 = 6_000;
const FALLBACK_LIMIT_US: u64 = 100 * MILLISECOND;

fn button(group: Option<u8>, steps: &[Step]) -> Bus {
    let mut bus = Bus::default();
    bus.add_lamps(&[LAMP]);
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    let mut writer = SettingsWriter::new(PortMode::FourKeys).controllers_group(group);
    let source = Source::Key(Gesture::Short);
    let action = NewAction { instance: 0, source, repeats: false, condition: Condition::Always, lit: steps, dark: &[] };
    writer.action(&action).expect("room");
    let settings = writer.finish().expect("valid");
    Phone::at(&mut bus, 0, None).tag().leave_settings(GENERATION, settings.bytes());
    bus.run_for(2 * SECOND);
    bus.heard.clear();
    bus
}

fn press(bus: &mut Bus) {
    for pressed in [1, 0] {
        let now = bus.now;
        bus.buttons[0].set_keys(pressed, now);
        bus.run_for(if pressed == 1 { 200 * MILLISECOND } else { 0 });
    }
}

fn press_and_wait_for(bus: &mut Bus, frame: u32) {
    press(bus);
    let deadline = bus.now + SECOND;
    while bus.heard.last().and_then(|heard| heard.frame).is_none_or(|(data, _)| data != frame) {
        assert!(bus.now < deadline, "{frame:06x} was never sent");
        bus.run_for(100);
    }
}

fn frames(bus: &Bus) -> Vec<u32> {
    bus.heard.iter().filter_map(|heard| heard.frame).map(|(data, _)| data).collect()
}

#[test]
fn two_clear_windows_run_the_fallback() {
    let mut bus = button(Some(9), &[Step::Max(Target::Short(LAMP))]);
    press_and_wait_for(&mut bus, 0x2905);
    let event = bus.heard.first().expect("the event");
    let command = bus.heard.last().expect("the fallback");
    let delay = command.start - event.end;
    bus.run_for(SECOND);
    assert_eq!(frames(&bus), [EVENT, QUESTION, QUESTION, 0x2905]);
    assert_eq!(bus.buttons[0].transmitted, bus.heard.len());
    assert!(delay < FALLBACK_LIMIT_US, "{delay} us");
}

#[test]
fn a_question_whose_window_another_master_took_is_put_again() {
    for (foreign, bits) in [(FOREIGN, 16), (0x0F_FE35, 24), (0x0FFB_0500, 32)] {
        let mut bus = button(Some(9), &[Step::Max(Target::Short(LAMP))]);
        press_and_wait_for(&mut bus, QUESTION);
        let at = bus.heard.last().expect("the question").end + ANSWER_WINDOW_US;
        bus.source(Speaker::Controller).frame(at, foreign, bits);
        bus.run_for(SECOND);
        assert_eq!(frames(&bus), [EVENT, QUESTION, foreign, QUESTION, QUESTION, 0x2905]);
    }
}

#[test]
fn a_button_connected_without_power_waits_for_the_supply() {
    let mut bus = Bus::default();
    bus.set_power(false);
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.run_for(SECOND);
    assert_eq!(bus.buttons[0].next(), u64::MAX);
    bus.set_power(true);
    bus.run_for(SECOND);
    assert_eq!(bus.device_query(0x7F, 0x35), Answer::Byte(4));
    assert_eq!(bus.buttons[0].transmitted, 1);
}

#[test]
fn a_watchdog_does_not_keep_running_without_power() {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, false));
    bus.run_for(SECOND);
    bus.set_power(false);
    bus.run_for(SECOND);
    assert_eq!(bus.buttons[0].next(), u64::MAX);
}

#[test]
fn a_stuck_line_cannot_block_a_query_until_the_supply_returns() {
    let mut bus = Bus::default();
    let start = bus.now;
    let fault = bus.source(Speaker::Member(0));
    fault.change(start + 20 * MILLISECOND, true);
    fault.change(start + 2 * SECOND, false);
    assert_eq!(bus.query(FOREIGN, 16), Answer::Violation);
    assert!(bus.now < start + 2 * SECOND);
}

#[test]
fn a_colour_broken_by_an_empty_store_and_another_master_is_staged_anew() {
    let mut bus = button(None, &[Step::Temperature(Target::Short(LAMP), 0x0172)]);
    press_and_wait_for(&mut bus, 0xC301);
    bus.buttons[0].supply_mv = LOW_MV;
    bus.run_for(60 * MILLISECOND);
    bus.send(FOREIGN, 16);
    bus.buttons[0].supply_mv = NORMAL_MV;
    bus.run_for(SECOND);
    let sent = frames(&bus);
    let broken = sent.iter().position(|&frame| frame == FOREIGN).expect("the foreign frame");
    assert_eq!(sent[broken + 1..], [0xA372, 0xC301, 0xC108, 0x29E7, 0xC108, 0x29E2]);
}

#[test]
fn a_frame_that_took_the_line_after_a_collision_gets_its_answer() {
    const MAX: u32 = 0x2905;
    const ASK_LEVEL: u32 = 0x29A0;
    const ANSWER_BITS: u8 = 8;
    const LINE_IS_FREE_US: u64 = 13_000;
    let steps = &[Step::Max(Target::Short(LAMP))];
    let mut calm = button(None, steps);
    press_and_wait_for(&mut calm, MAX);
    let start = calm.heard.last().expect("the command").start;
    for at in (900..9_000).step_by(700) {
        let mut bus = button(None, steps);
        press(&mut bus);
        let other = bus.source(Speaker::Controller);
        other.change(start + at, true);
        other.change(start + at + 1_000, false);
        bus.run_until(start + at + 3_000);
        let broken = bus.idle_since().expect("the break is over");
        bus.source(Speaker::Controller).frame(broken + 4_000, ASK_LEVEL, 16);
        bus.run_for(SECOND);
        let asked = bus.heard.iter().position(|heard| heard.frame == Some((ASK_LEVEL, 16))).expect("the question");
        let [answer, command] = &bus.heard[asked + 1..asked + 3] else { panic!("nothing followed the question") };
        assert!(matches!(answer.frame, Some((_, ANSWER_BITS))), "hit after {at} us: {:?}", answer.frame);
        assert_eq!(command.frame, Some((MAX, 16)));
        assert!(command.idle_before >= LINE_IS_FREE_US, "hit after {at} us: {} us", command.idle_before);
    }
}
