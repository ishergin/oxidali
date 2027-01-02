use dali2rust_button_core::settings::{Settings, SETTINGS_BYTES};
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::phone::{Outcome, Phone, INSTALL, QUERY};
use dali2rust_button_sim::tag::{Tag, Verdict};

const PAGES: usize = 3;
const PAGE_WORDS: usize = 32;
const MILLISECOND: u64 = 1_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const MINUTE: u64 = 60 * SECOND;
const LOW_MV: u16 = 5_500;
const NORMAL_MV: u16 = 9_000;
const SUPPLY_SAMPLE_US: u64 = 16_000;
const SHORT_PRESS_OF_KEY_1: u32 = 0x82_8002;
const GROUP_AT: usize = 2;
const GENERATION: u16 = 7;
const UPDATE_GENERATION: u16 = 2;
const TRIAL_US: u64 = 10 * MINUTE;

fn started() -> Bus {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    bus
}

fn click(bus: &mut Bus) {
    for pressed in [1, 0] {
        let now = bus.now;
        bus.buttons[0].set_keys(pressed, now);
        bus.run_for(200 * MILLISECOND);
    }
}

fn frames(bus: &Bus) -> Vec<u32> {
    bus.heard.iter().filter_map(|heard| heard.frame).map(|(data, _)| data).collect()
}

fn settings_with(group: u8) -> [u8; SETTINGS_BYTES] {
    let mut bytes = *Settings::DEFAULT.bytes();
    bytes[GROUP_AT] = group;
    bytes
}

fn controllers_group(bus: &mut Bus) -> u8 {
    let answer = bus.read_bank(0x7F, 2, 0x10 + GROUP_AT as u8, 1)[0];
    match answer {
        dali2rust_button_sim::controller::Answer::Byte(byte) => byte,
        other => panic!("memory bank 2 answers {other:?}"),
    }
}

fn install(bus: &mut Bus, image: &Image) -> Outcome {
    let blocks = image.package();
    let mut phone = Phone::at(bus, 0, None);
    phone.open_mailbox(UPDATE_GENERATION);
    phone.send_blocks(&blocks);
    let outcome = phone.install();
    bus.run_for(5 * SECOND);
    outcome
}

fn second() -> Image {
    Image::new([2, 0], PAGES, true)
}

fn runs(bus: &Bus) -> u8 {
    Image::version(bus.buttons[0].image())[0]
}

#[test]
fn a_key_pressed_on_a_low_store_is_told_when_the_store_is_back() {
    let mut bus = started();
    bus.buttons[0].supply_mv = LOW_MV;
    bus.run_for(50 * MILLISECOND);
    click(&mut bus);
    assert!(frames(&bus).is_empty());
    bus.buttons[0].supply_mv = NORMAL_MV;
    bus.run_for(200 * MILLISECOND);
    assert_eq!(frames(&bus), [SHORT_PRESS_OF_KEY_1]);
}

#[test]
fn an_image_on_trial_keeps_the_previous_one_whole() {
    let mut bus = started();
    assert_eq!(install(&mut bus, &second()), Outcome::Complete);
    assert_eq!(runs(&bus), 2);
    let previous = bus.buttons[0].chip().slots[0].clone();
    let blocks = Image::new([3, 0], PAGES, true).package();
    let mut phone = Phone::at(&mut bus, 0, None);
    phone.open_mailbox(3);
    assert_eq!(phone.insist(&Phone::block_message(0, &blocks[0])), Outcome::Accepted);
    assert_eq!(phone.exchange(&Phone::block_message(1, &blocks[1])), Outcome::Accepted);
    for _ in 0..3 {
        assert_eq!(phone.exchange(&Phone::block_message(2, &blocks[2])), Outcome::Busy);
    }
    assert!(phone.bus.buttons[0].chip().slots[0] == previous, "the previous image is untouched");
    phone.bus.device_query(0x7F, 0x30);
    phone.send_blocks(&blocks);
    assert_eq!(phone.install(), Outcome::Complete);
}

#[test]
fn an_image_that_only_ever_hears_itself_is_kept() {
    let mut bus = started();
    assert_eq!(install(&mut bus, &second()), Outcome::Complete);
    click(&mut bus);
    bus.run_for(4 * TRIAL_US);
    assert_eq!(runs(&bus), 2);
}

#[test]
fn accepted_settings_survive_a_power_loss() {
    for delay in (0..400).step_by(20) {
        let mut bus = started();
        let mut phone = Phone::at(&mut bus, 0, None);
        phone.tag().leave_settings(GENERATION, &settings_with(9));
        bus.run_for(delay * MILLISECOND);
        let accepted = Phone::at(&mut bus, 0, None).tag().settings_verdict(GENERATION) == Verdict::Accepted;
        let now = bus.now;
        bus.buttons[0].reset(now);
        bus.run_for(2 * SECOND);
        assert_eq!(controllers_group(&mut bus), 9, "power lost after {delay} ms, accepted before: {accepted}");
    }
}

fn leave(bus: &mut Bus, generation: u16, settings: &[u8; SETTINGS_BYTES]) -> Verdict {
    let mut phone = Phone::at(bus, 0, None);
    phone.tag().leave_settings(generation, settings);
    phone.settings_verdict(generation)
}

#[test]
fn settings_the_memory_did_not_take_are_refused_and_stored_when_they_come_again() {
    for settings in [settings_with(9), *Settings::DEFAULT.bytes()] {
        let mut bus = started();
        bus.buttons[0].chip_mut().stores_records = false;
        assert_eq!(leave(&mut bus, GENERATION, &settings), Verdict::Refused);
        bus.buttons[0].chip_mut().stores_records = true;
        assert_eq!(leave(&mut bus, GENERATION + 1, &settings), Verdict::Accepted);
        let now = bus.now;
        bus.buttons[0].reset(now);
        bus.run_for(2 * SECOND);
        assert_eq!(controllers_group(&mut bus), settings[GROUP_AT]);
    }
}

#[test]
fn settings_are_stored_after_any_silence() {
    let mut bus = started();
    for silence in [40 * MINUTE, 40 * MINUTE] {
        bus.run_for(silence);
        let mut phone = Phone::at(&mut bus, 0, None);
        phone.tag().leave_settings(GENERATION, &settings_with(5));
        assert_eq!(phone.settings_verdict(GENERATION), Verdict::Accepted);
    }
}

#[test]
fn a_refused_image_cannot_be_started_by_the_loader() {
    let mut bus = started();
    assert_eq!(install(&mut bus, &second().damaged()), Outcome::Refused);
    assert_eq!(runs(&bus), 1);
    assert!(bus.buttons[0].chip().slots[1][..PAGE_WORDS].iter().all(|&word| word == 0));
}

#[test]
fn a_page_that_did_not_take_is_written_again() {
    let mut bus = started();
    bus.buttons[0].chip_mut().lost_writes = 2;
    assert_eq!(install(&mut bus, &second()), Outcome::Complete);
    assert_eq!(runs(&bus), 2);
}

#[test]
fn every_write_has_a_supply_sample_of_its_own() {
    let mut bus = started();
    assert_eq!(install(&mut bus, &second()), Outcome::Complete);
    let starts = &bus.buttons[0].chip().write_starts;
    assert!(starts.len() > PAGES * 3);
    for three in starts.windows(3).filter(|three| three[2] != three[0]) {
        assert!(three[2] - three[0] >= SUPPLY_SAMPLE_US, "{three:?}");
    }
}

#[test]
fn a_slow_phone_still_reads_that_the_update_is_complete() {
    let mut bus = started();
    let blocks = Image::new([2, 0], PAGES, true).package();
    let mut phone = Phone::at(&mut bus, 0, None);
    phone.open_mailbox(2);
    phone.send_blocks(&blocks);
    assert_eq!(phone.insist(&[INSTALL]), Outcome::Accepted);
    phone.bus.run_for(600 * MILLISECOND);
    assert_eq!(phone.insist(&[QUERY]), Outcome::Complete);
}
