use std::sync::MutexGuard;
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_button_sim::line::Speaker;
use dali2rust_platform::arbitration::LEASE_TTL_MS;
use dali2rust_platform::liveness::CLOCK_READ_SKEW_MS;
use dali2rust_test_support::{try_wait_until, wait_until};

use super::button_steps::{factory_image, frames, ButtonRig, MILLISECOND, REST, START};
use crate::button_wire::ButtonWire;
use crate::DaliWorld;

const BUS_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn wire(world: &DaliWorld) -> MutexGuard<'_, ButtonWire> {
    let wire = world.button_wire.as_ref().expect("the buttons share a bus with the controller");
    wire.lock().expect("the button bus")
}

pub(super) fn pass(world: &DaliWorld, duration: u64) {
    let end = wire(world).rig.bus.now + duration;
    wait_until(|| wire(world).rig.bus.now >= end, BUS_TIMEOUT);
}

fn by_controller(rig: &ButtonRig) -> Vec<(u32, u8)> {
    let heard = rig.bus.heard.iter().filter(|heard| heard.speakers.contains(&Speaker::Controller));
    heard.filter_map(|heard| heard.frame).collect()
}

// BTN-075 BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 BTN-081 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-110 KEYPAD-111 KEYPAD-112 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109
#[given("the controller under test runs on this bus")]
async fn controller_joins(world: &mut DaliWorld) {
    let mut rig = world.button.take().expect("the scenario sets up a button bus");
    rig.take_button_frames();
    world.button_wire = Some(ButtonWire::start(rig));
    world.restart_server();
}

// BTN-078 BTN-079 KEYPAD-067 KEYPAD-070 KEYPAD-071
#[when("the controller under test hangs")]
async fn controller_hangs(world: &mut DaliWorld) {
    world.stop_server();
}

// BTN-078 BTN-079 KEYPAD-067 KEYPAD-070 KEYPAD-071
#[when("its promise to answer runs out")]
async fn promise_lapses(world: &mut DaliWorld) {
    pass(world, u64::from(LEASE_TTL_MS + CLOCK_READ_SKEW_MS) * MILLISECOND);
}

// KEYPAD-070 KEYPAD-118 KEYPAD-104 KEYPAD-106 KEYPAD-107
#[when(regex = r"^the button at address (\d+) burns out$")]
async fn button_burns_out(world: &mut DaliWorld, address: u8) {
    {
        let rig = &mut wire(world).rig;
        let (index, now) = (rig.at(address), rig.bus.now);
        rig.bus.buttons[index].power(now, false);
    }
    pass(world, REST);
}

// KEYPAD-070
#[when("a new button without an address is wired to this bus")]
async fn new_button_is_wired(world: &mut DaliWorld) {
    wire(world).rig.bus.add_button(&factory_image());
    pass(world, START);
}

// KEYPAD-070
#[when(regex = r"^the new button is held as button (\d+)$")]
async fn new_button_is(world: &mut DaliWorld, address: u8) {
    let rig = &mut wire(world).rig;
    let newest = rig.bus.buttons.len() - 1;
    rig.stands_at(address, newest);
}

// BTN-080
#[when(regex = r#"^another master sends "([0-9A-F ]+)" twice on this bus$"#)]
async fn another_master(world: &mut DaliWorld, frame: String) {
    let data = u32::from_str_radix(&frame.replace(' ', ""), 16).expect("hexadecimal bytes");
    let mut wire = wire(world);
    for _ in 0..2 {
        wire.another_master_sends(data);
    }
}

// BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-071
#[when(regex = r"^a person holds key (\d) of button (\d+) for (\d+) ms$")]
async fn person_holds(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    wire(world).rig.take_button_frames();
    for (pressed, held) in [(1 << (key - 1), duration * MILLISECOND), (0, REST)] {
        {
            let bus = &mut wire(world).rig;
            let (index, now) = (bus.at(address), bus.bus.now);
            bus.bus.buttons[index].set_keys(pressed, now);
        }
        pass(world, held);
    }
}

// BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-071
#[then(regex = r#"^the bus heard from the buttons exactly "([^"]+)"$"#)]
async fn heard_from_buttons(world: &mut DaliWorld, expected: String) {
    assert_eq!(wire(world).rig.take_button_frames(), frames(&expected));
}

// BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-119
#[then(regex = r"^lamps (\d+) and (\d+) on this bus turn (on|off)$")]
async fn lamps_turn(world: &mut DaliWorld, one: u8, two: u8, state: String) {
    for lamp in [one, two] {
        let reached = || wire(world).rig.bus.lamp(lamp).lamp_on() == (state == "on");
        assert!(try_wait_until(reached, BUS_TIMEOUT), "lamp {lamp}");
    }
}

// BTN-077
#[then(regex = r#"^the controller under test sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})"$"#)]
async fn controller_sent(world: &mut DaliWorld, address: String, command: String) {
    let sent = by_controller(&wire(world).rig);
    assert!(sent.contains(&lamp_command(&address, &command)), "{sent:x?}");
}

fn lamp_command(address: &str, command: &str) -> (u32, u8) {
    (u32::from_str_radix(&format!("{address}{command}"), 16).expect("hexadecimal bytes"), 16)
}

// KEYPAD-067 KEYPAD-070
#[then(regex = r#"^the controller under test sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})" exactly once$"#)]
async fn controller_sent_once(world: &mut DaliWorld, address: String, command: String) {
    let wanted = lamp_command(&address, &command);
    let sent = by_controller(&wire(world).rig);
    assert_eq!(sent.iter().filter(|frame| **frame == wanted).count(), 1, "{sent:x?}");
}

// BTN-081
#[then(regex = r"^the indicators of button (\d+) blink on this bus$")]
async fn indicators_blink(world: &mut DaliWorld, address: u8) {
    for lit in [true, false, true] {
        let shows = || {
            let rig = &wire(world).rig;
            rig.bus.buttons[rig.at(address)].lights().iter().any(|duty| *duty > 0) == lit
        };
        assert!(try_wait_until(shows, BUS_TIMEOUT), "the indicators never turned {lit}");
    }
}
