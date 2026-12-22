use dali2rust_button_core::settings::SettingsWriter;
use dali2rust_button_record::{Condition, Gesture, NewAction, PortMode, Source, Step, Target};
use dali2rust_button_sim::bus::Bus;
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

fn press_and_wait_for(bus: &mut Bus, frame: u32) {
    for pressed in [1, 0] {
        let now = bus.now;
        bus.buttons[0].set_keys(pressed, now);
        bus.run_for(if pressed == 1 { 200 * MILLISECOND } else { 0 });
    }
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
fn a_question_whose_window_another_master_took_is_put_again() {
    let mut bus = button(Some(9), &[Step::Max(Target::Short(LAMP))]);
    press_and_wait_for(&mut bus, QUESTION);
    let at = bus.heard.last().expect("the question").end + ANSWER_WINDOW_US;
    bus.source(Speaker::Controller).frame(at, FOREIGN, 16);
    bus.run_for(SECOND);
    assert_eq!(frames(&bus), [EVENT, QUESTION, FOREIGN, QUESTION, QUESTION, 0x2905]);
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
