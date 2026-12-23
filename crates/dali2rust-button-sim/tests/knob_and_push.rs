use dali2rust_button_core::settings::{PortMode, SettingsWriter};
use dali2rust_button_sim::bus::Bus;
use dali2rust_button_sim::image::Image;
use dali2rust_button_sim::phone::Phone;
use dali2rust_button_sim::tag::Tag;

const PAGES: usize = 3;
const MILLISECOND: u64 = 1_000;
const SECOND: u64 = 1_000 * MILLISECOND;
const GENERATION: u16 = 7;
const TRANSITIONS: [u8; 4] = [0b01, 0b11, 0b10, 0b00];
const CONTACT_MS: u64 = 5;
const DETENT_MS: u64 = 4 * CONTACT_MS;
const PUSH: u8 = 0b100;
const FORWARD_24: u8 = 24;
const EDGES_ONLY: u32 = 0xC1_3003;
const SET_EVENT_FILTER_OF_THE_PUSH: u32 = 0xFF_0168;
const EVENT_MASK: u32 = !0x3FF;
const EVENT_OF_THE_PUSH: u32 = 0x82_8400;
const EVENT_OF_THE_KNOB: u32 = 0x84_8000;
const CENTRE: i32 = 512;
const DEADTIME_US: u64 = 100 * MILLISECOND;

fn knob_with_a_push() -> Bus {
    let mut bus = Bus::default();
    bus.add_button(&Image::new([1, 0], PAGES, true));
    bus.buttons[0].chip_mut().tag = Some(Tag::new(true));
    bus.run_for(SECOND);
    let settings = SettingsWriter::new(PortMode::EncoderWithPushAndKey).finish().expect("valid");
    Phone::at(&mut bus, 0, None).tag().leave_settings(GENERATION, settings.bytes());
    bus.run_for(2 * SECOND);
    bus.send(EDGES_ONLY, FORWARD_24);
    bus.send_twice(SET_EVENT_FILTER_OF_THE_PUSH, FORWARD_24);
    bus.run_for(SECOND);
    bus.heard.clear();
    bus
}

fn hold(bus: &mut Bus, keys: u8, milliseconds: u64) {
    let now = bus.now;
    bus.buttons[0].set_keys(keys, now);
    bus.run_for(milliseconds * MILLISECOND);
}

fn events(bus: &Bus) -> Vec<(u32, u64, u64)> {
    let frames = bus.heard.iter().filter_map(|heard| heard.frame.map(|(data, _)| (data, heard.start, heard.end)));
    frames.collect()
}

fn detents_heard(events: &[(u32, u64, u64)]) -> (i32, i32) {
    let (mut position, mut is_down, mut pushed, mut plain) = (CENTRE, false, 0, 0);
    for (data, ..) in events {
        match data & EVENT_MASK {
            EVENT_OF_THE_PUSH => is_down = data & 1 == 1,
            EVENT_OF_THE_KNOB => {
                let now = (data & !EVENT_MASK) as i32;
                *(if is_down { &mut pushed } else { &mut plain }) += now - position;
                position = now;
            }
            _ => {}
        }
    }
    (pushed, plain)
}

#[test]
fn on_the_wire_the_last_detents_come_before_the_push_changes_and_the_deadtime_is_kept() {
    for (between, before_the_change) in [(60, 5), (60, 40), (30, 5), (30, 60), (90, 40), (140, 5), (25, 100)] {
        for push in [PUSH, 0] {
            let mut bus = knob_with_a_push();
            hold(&mut bus, push, 400);
            for detent in 0..3 {
                TRANSITIONS.iter().for_each(|contact| hold(&mut bus, contact | push, CONTACT_MS));
                hold(&mut bus, push, if detent == 2 { before_the_change } else { between - DETENT_MS });
            }
            hold(&mut bus, PUSH - push, 500);
            let events = events(&bus);
            let expected = if push == 0 { (0, 3) } else { (3, 0) };
            assert_eq!(detents_heard(&events), expected, "{between} ms, {before_the_change} ms: {events:06x?}");
            assert_eq!(events.last().map(|(data, ..)| data & EVENT_MASK), Some(EVENT_OF_THE_PUSH));
            let positions: Vec<_> = events.iter().filter(|(data, ..)| data & EVENT_MASK == EVENT_OF_THE_KNOB).collect();
            assert!(positions.windows(2).all(|pair| pair[1].1 - pair[0].2 >= DEADTIME_US), "{events:06x?}");
        }
    }
}
