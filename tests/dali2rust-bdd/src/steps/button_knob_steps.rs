use std::time::Duration;

use cucumber::{then, when};
use dali2rust_test_support::try_wait_until;

use super::button_controller_steps::{by_controller, pass, wire};
use super::button_steps::{ENCODER_PATTERN, LAMP_FRAME_TEXT, MILLISECOND, REST};
use crate::DaliWorld;

const LEVEL_TIMEOUT: Duration = Duration::from_secs(20);
const PUSH: u8 = 0b100;
const FORWARD_16: u8 = 16;
const DTR0_AT_THE_POSITION: (u32, u8) = (0xC1_3009, 24);
const SET_BEFORE: usize = 1;
const LAST_FRAMES: usize = 24;

// KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-137 RED-070
#[when(regex = r"^a person turns the knob of button (\d+) by (\d+) detents (clockwise|counter-clockwise)( while pushing it)? within (\d+) ms$")]
async fn person_turns(world: &mut DaliWorld, address: u8, detents: usize, way: String, pushed: String, duration: u64) {
    wire(world).rig.take_button_frames();
    let push = if pushed.is_empty() { 0 } else { PUSH };
    if push != 0 {
        hold(world, address, push, REST / 5);
    }
    let steps = detents * ENCODER_PATTERN.len();
    let mut contacts: Vec<u8> = ENCODER_PATTERN.iter().copied().cycle().take(steps).collect();
    if way == "counter-clockwise" {
        contacts = contacts.iter().rev().skip(1).copied().chain([0]).collect();
    }
    for held in contacts {
        hold(world, address, held | push, duration * MILLISECOND / steps as u64);
    }
    hold(world, address, 0, REST);
}

fn hold(world: &DaliWorld, address: u8, contacts: u8, duration: u64) {
    {
        let rig = &mut wire(world).rig;
        let (index, now) = (rig.at(address), rig.bus.now);
        rig.bus.buttons[index].set_keys(contacts, now);
    }
    pass(world, duration);
}

// KEYPAD-126 KEYPAD-127 KEYPAD-128 RED-070 RED-071 RED-072 RED-075 RED-076 RED-077 RED-079 RED-081 RED-082 RED-083 RED-088 RED-090 RED-100 NIGHT-080 NIGHT-084 NIGHT-086 NIGHT-087
#[then(regex = r"^lamps (\d+) and (\d+) on this bus reach level (\d+)$")]
async fn lamps_reach(world: &mut DaliWorld, one: u8, two: u8, level: u8) {
    for lamp in [one, two] {
        let at = || wire(world).rig.bus.lamp(lamp).level;
        let reached = try_wait_until(|| at() == level, LEVEL_TIMEOUT);
        assert!(reached, "lamp {lamp} is at {}, {}", at(), told(world));
    }
}

fn told(world: &DaliWorld) -> String {
    let sent = by_controller(&wire(world).rig);
    let heard = wire(world).rig.take_button_frames();
    format!("{:x?} for {heard:?}", &sent[sent.len().saturating_sub(LAST_FRAMES)..])
}

// KEYPAD-129 KEYPAD-137
#[then(regex = r"^lamps (\d+) and (\d+) on this bus reach (\d+) mirek at level (\d+)$")]
async fn lamps_reach_a_temperature(world: &mut DaliWorld, one: u8, two: u8, mirek: u16, level: u8) {
    for lamp in [one, two] {
        let at = || {
            let rig = &wire(world).rig;
            (rig.bus.lamp(lamp).color_ct, rig.bus.lamp(lamp).level)
        };
        assert!(try_wait_until(|| at() == (mirek, level), LEVEL_TIMEOUT), "lamp {lamp} is at {:?}", at());
    }
}

// KEYPAD-127
#[then(regex = r#"^the controller under test sent no more levels to "([0-9A-F]{2})" than positions were reported, the last one (\d+)$"#)]
async fn few_levels(world: &mut DaliWorld, address: String, last: u32) {
    let address = u32::from_str_radix(&address, 16).expect("a hexadecimal byte");
    let mut levels = by_controller(&wire(world).rig);
    levels.retain(|(data, bits)| (data >> u8::BITS, *bits) == (address, FORWARD_16));
    let reported = wire(world).rig.take_button_frames().len();
    assert!(levels.len() - SET_BEFORE <= reported, "{reported} positions: {levels:x?}");
    assert_eq!(levels.last().map(|(data, _)| data & 0xFF), Some(last));
}

// KEYPAD-126 ROOM-147 ROOM-146 ROOM-150
#[then("the buttons sent no lamp command")]
async fn no_lamp_command(world: &mut DaliWorld) {
    let mut sent = wire(world).rig.take_button_frames();
    sent.retain(|frame| frame.len() == LAMP_FRAME_TEXT);
    assert_eq!(sent, Vec::<String>::new());
}

// KEYPAD-126
#[then(regex = r#"^the buttons sent the lamp command "([^"]+)"$"#)]
async fn button_lamp_command(world: &mut DaliWorld, command: String) {
    let sent = wire(world).rig.take_button_frames();
    assert!(sent.contains(&command), "{sent:?}");
}

// KEYPAD-128
#[then("the controller under test puts the knob back to its centre")]
async fn knob_is_recentred(world: &mut DaliWorld) {
    let written = || by_controller(&wire(world).rig).contains(&DTR0_AT_THE_POSITION);
    assert!(try_wait_until(written, LEVEL_TIMEOUT));
    pass(world, REST);
}
