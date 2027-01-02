use std::sync::MutexGuard;
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_button_sim::line::Speaker;
use dali2rust_button_sim::tag::Verdict;
use dali2rust_platform::arbitration::LEASE_TTL_MS;
use dali2rust_platform::liveness::CLOCK_READ_SKEW_MS;
use dali2rust_test_support::{remains_false_for, try_wait_until, wait_until};
use serde_json::json;

use super::button_phone_steps::{leave_a_toggle, verdict_on_the_settings};
use super::button_steps::{factory_image, frames, numbers, ButtonRig, MILLISECOND, REST, START};
use super::last_json;
use crate::button_wire::ButtonWire;
use crate::DaliWorld;

const FLIP_PRESS: u64 = 200 * MILLISECOND;
const FLIP_REST: u64 = 400 * MILLISECOND;
const WRITES_WITHIN: u64 = 2000 * MILLISECOND;
const LAST_FRAMES: usize = 40;
const BUS_TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn wire(world: &DaliWorld) -> MutexGuard<'_, ButtonWire> {
    let wire = world.button_wire.as_ref().expect("the buttons share a bus with the controller");
    wire.lock().expect("the button bus")
}

pub(super) fn pass(world: &DaliWorld, duration: u64) {
    let end = wire(world).rig.bus.now + duration;
    wait_until(|| wire(world).rig.bus.now >= end, BUS_TIMEOUT);
}

pub(super) fn by_controller(rig: &ButtonRig) -> Vec<(u32, u8)> {
    let heard = rig.bus.heard.iter().filter(|heard| heard.speakers.contains(&Speaker::Controller));
    heard.filter_map(|heard| heard.frame).collect()
}

// BTN-075 BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 BTN-081 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-110 KEYPAD-111 KEYPAD-112 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 KEYPAD-137 BTN-082 BTN-083 BTN-084 BTN-085 KEYPAD-143 KEYPAD-144 KEYPAD-145 KEYPAD-146 KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 KEYPAD-153 KEYPAD-154 KEYPAD-155 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 ROOM-290 KEYPAD-156 CLU-447
#[given("the controller under test runs on this bus")]
async fn controller_joins(world: &mut DaliWorld) {
    let mut rig = world.button.take().expect("the scenario sets up a button bus");
    rig.take_button_frames();
    world.button_wire = Some(ButtonWire::start(rig));
    world.restart_server();
}

// KEYPAD-148 KEYPAD-149 KEYPAD-150 KEYPAD-151 KEYPAD-152 KEYPAD-153 KEYPAD-154 KEYPAD-155 KEYPAD-156
#[given(regex = r"^the controller asks its buttons for their status every (\d+) ms$")]
async fn status_period(world: &mut DaliWorld, period_ms: u64) {
    world.poller_config.buttons.period = Duration::from_millis(period_ms);
}

// BTN-078 BTN-079 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-126 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-146 ROOM-147 ROOM-290
#[when("the controller under test hangs")]
async fn controller_hangs(world: &mut DaliWorld) {
    world.stop_server();
}

// BTN-078 BTN-079 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-126 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-146 ROOM-147 ROOM-290
#[when("its promise to answer runs out")]
async fn promise_lapses(world: &mut DaliWorld) {
    pass(world, u64::from(LEASE_TTL_MS + CLOCK_READ_SKEW_MS) * MILLISECOND);
}

// KEYPAD-070 KEYPAD-086 KEYPAD-118 KEYPAD-104 KEYPAD-106 KEYPAD-107 KEYPAD-125 KEYPAD-131 RED-074
#[when(regex = r"^the button at address (\d+) burns out$")]
async fn button_burns_out(world: &mut DaliWorld, address: u8) {
    {
        let rig = &mut wire(world).rig;
        let (index, now) = (rig.at(address), rig.bus.now);
        rig.bus.buttons[index].power(now, false);
    }
    pass(world, REST);
}

// KEYPAD-070 KEYPAD-086 KEYPAD-125 KEYPAD-131 RED-074 RED-088
#[when("a new button without an address is wired to this bus")]
async fn new_button_is_wired(world: &mut DaliWorld) {
    wire(world).rig.bus.add_button(&factory_image());
    pass(world, START);
}

// KEYPAD-070 KEYPAD-086 KEYPAD-131
#[when(regex = r"^the new button is held as button (\d+)$")]
async fn new_button_is(world: &mut DaliWorld, address: u8) {
    let rig = &mut wire(world).rig;
    let newest = rig.bus.buttons.len() - 1;
    rig.stands_at(address, newest);
}

// KEYPAD-086
#[when(regex = r"^the controller under test is about to lose the bus (\d+) frames after it moves a button$")]
async fn controller_loses_the_line(world: &mut DaliWorld, frames: usize) {
    wire(world).lose_the_line_after_a_move(frames);
}

// KEYPAD-086
#[when("the controller under test is back on this bus")]
async fn controller_is_back(world: &mut DaliWorld) {
    pass(world, REST);
    wire(world).plug_in();
}

// BTN-080 RED-091 RED-092 BTN-083 BTN-085
#[when(regex = r#"^another master sends "([0-9A-F ]+)" twice on this bus$"#)]
async fn another_master(world: &mut DaliWorld, frame: String) {
    let data = u32::from_str_radix(&frame.replace(' ', ""), 16).expect("hexadecimal bytes");
    let mut wire = wire(world);
    for _ in 0..2 {
        wire.another_master_sends(data);
    }
}

// BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-132 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-425 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 CLU-431 RED-060 RED-061 RED-062 RED-063 RED-064 RED-065 RED-066 RED-067 RED-068 RED-070 RED-071 RED-072 RED-077 RED-079 RED-081 RED-082 RED-083 RED-088 BTN-082 BTN-083 BTN-084 BTN-085 RED-097 RED-098 RED-100 KEYPAD-148 KEYPAD-149 KEYPAD-150 CLU-433 CLU-434 CLU-435 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-439 NIGHT-080 NIGHT-084 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-146 ROOM-147 ROOM-150 NIGHT-090 MASTER-080 ROOM-290 CLU-447
#[when(regex = r"^a person holds key (\d) of button (\d+) for (\d+) ms$")]
async fn person_holds(world: &mut DaliWorld, key: u8, address: u8, duration: u64) {
    hold_a_key(|| wire(world), (key, address), duration);
}

// RED-099
#[then(regex = r"^each of (\d+) presses of key (\d) of button (\d+) flips lamps (\d+) and (\d+) on this bus$")]
async fn each_press_flips(world: &mut DaliWorld, presses: usize, key: u8, address: u8, one: u8, two: u8) {
    let lit = |world: &DaliWorld| [one, two].map(|lamp| wire(world).rig.bus.lamp(lamp).lamp_on());
    for press in 1..=presses {
        let wanted = lit(world).map(|on| !on);
        move_the_key(world, address, &[(1 << (key - 1), FLIP_PRESS), (0, FLIP_REST)]);
        let reached = try_wait_until(|| lit(world) == wanted, BUS_TIMEOUT);
        pass(world, FLIP_REST);
        assert!(reached && lit(world) == wanted, "press {press}; the bus heard last {:x?}", last_frames(world));
    }
}

// KEYPAD-077 RED-071
#[when(regex = r"^a person presses key (\d) of button (\d+) twice (\d+) ms apart$")]
async fn person_presses_twice(world: &mut DaliWorld, key: u8, address: u8, apart: u64) {
    let (down, pause) = (1 << (key - 1), apart * MILLISECOND);
    move_the_key(world, address, &[(down, pause), (0, pause), (down, pause), (0, REST)]);
}

fn move_the_key(world: &DaliWorld, address: u8, contacts: &[(u8, u64)]) {
    move_the_key_on(|| wire(world), address, contacts);
}

fn move_the_key_on<'w>(line: impl Fn() -> MutexGuard<'w, ButtonWire>, address: u8, contacts: &[(u8, u64)]) {
    line().rig.take_button_frames();
    for (pressed, held) in contacts {
        let end = {
            let rig = &mut line().rig;
            let (index, now) = (rig.at(address), rig.bus.now);
            rig.bus.buttons[index].set_keys(*pressed, now);
            now + held
        };
        wait_until(|| line().rig.bus.now >= end, BUS_TIMEOUT);
    }
}

pub(super) fn hold_a_key<'w>(line: impl Fn() -> MutexGuard<'w, ButtonWire>, (key, address): (u8, u8), duration_ms: u64) {
    move_the_key_on(line, address, &[(1 << (key - 1), duration_ms * MILLISECOND), (0, REST)]);
}

// KEYPAD-078 ROOM-142
#[then(regex = r#"^the bus heard from the buttons "([^"]+)" first and "([^"]+)" (\d+) times or more$"#)]
async fn heard_repeated(world: &mut DaliWorld, first: String, repeated: String, times: usize) {
    let heard = wire(world).rig.take_button_frames();
    assert!(heard.starts_with(&frames(&first)), "{heard:?}");
    assert!(heard.iter().filter(|frame| **frame == repeated).count() >= times, "{heard:?}");
}

// KEYPAD-078
#[then(regex = r#"^the controller under test sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})" (\d+) times or more$"#)]
async fn controller_repeated(world: &mut DaliWorld, address: String, command: String, times: usize) {
    let wanted = lamp_command(&address, &command);
    let sent = by_controller(&wire(world).rig);
    assert!(sent.iter().filter(|frame| **frame == wanted).count() >= times, "{sent:x?}");
}

// BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-128 KEYPAD-130 KEYPAD-132 CLU-423 CLU-430 RED-060 RED-061 RED-064 RED-065 RED-081 RED-083 BTN-082 BTN-083 BTN-084 BTN-085 ROOM-140 ROOM-141 ROOM-143 ROOM-144 ROOM-146 ROOM-290
#[then(regex = r#"^the bus heard from the buttons exactly "([^"]*)"$"#)]
async fn heard_from_buttons(world: &mut DaliWorld, expected: String) {
    assert_eq!(wire(world).rig.take_button_frames(), frames(&expected));
}

// KEYPAD-131
#[then(regex = r#"^the bus heard from the buttons the events "([^"]*)" in this order and the question "([^"]*)" once$"#)]
async fn heard_events_and_a_question(world: &mut DaliWorld, events: String, question: String) {
    let heard = wire(world).rig.take_button_frames();
    let (asked, told): (Vec<_>, Vec<_>) = heard.into_iter().partition(|frame| *frame == question);
    assert_eq!((told, asked), (frames(&events), vec![question]));
}

// BTN-077 BTN-078 BTN-079 BTN-080 KEYPAD-067 KEYPAD-070 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-092 KEYPAD-119 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-137 CLU-420 CLU-421 CLU-422 CLU-423 CLU-424 CLU-426 CLU-427 CLU-428 CLU-429 CLU-430 RED-060 RED-061 RED-062 RED-064 RED-065 RED-066 RED-067 RED-068 RED-072 RED-097 RED-098 KEYPAD-148 CLU-439 NIGHT-084
#[then(regex = r"^lamps (\d+) and (\d+) on this bus turn (on|off)$")]
async fn lamps_turn(world: &mut DaliWorld, one: u8, two: u8, state: String) {
    for lamp in [one, two] {
        let reached = || wire(world).rig.bus.lamp(lamp).lamp_on() == (state == "on");
        assert!(try_wait_until(reached, BUS_TIMEOUT), "lamp {lamp}; the bus heard last {:x?}", last_frames(world));
    }
}

type SpokenFrame = (Vec<Speaker>, Option<(u32, u8)>);

pub(super) fn last_frames(world: &DaliWorld) -> Vec<SpokenFrame> {
    let heard = &wire(world).rig.bus.heard;
    let told = heard.iter().filter(|heard| !matches!(heard.frame, Some((_, 24 | 8))));
    let told: Vec<_> = told.map(|heard| (heard.speakers.clone(), heard.frame)).collect();
    told[told.len().saturating_sub(LAST_FRAMES)..].to_vec()
}

// BTN-077 BTN-085
#[then(regex = r#"^the controller under test sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})"$"#)]
async fn controller_sent(world: &mut DaliWorld, address: String, command: String) {
    let sent = by_controller(&wire(world).rig);
    assert!(sent.contains(&lamp_command(&address, &command)), "{sent:x?}");
}

pub(super) fn lamp_command(address: &str, command: &str) -> (u32, u8) {
    (u32::from_str_radix(&format!("{address}{command}"), 16).expect("hexadecimal bytes"), 16)
}

// KEYPAD-067 KEYPAD-070 KEYPAD-077 KEYPAD-078 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-123
#[then(regex = r#"^the controller under test sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})" exactly once$"#)]
async fn controller_sent_once(world: &mut DaliWorld, address: String, command: String) {
    let wanted = lamp_command(&address, &command);
    let sent = by_controller(&wire(world).rig);
    assert_eq!(sent.iter().filter(|frame| **frame == wanted).count(), 1, "{sent:x?}");
}

// KEYPAD-089 KEYPAD-090 KEYPAD-130
#[then(regex = r#"^the controller under test never sent the lamp command "([0-9A-F]{2}) ([0-9A-F]{2})"$"#)]
async fn controller_never_sent(world: &mut DaliWorld, address: String, command: String) {
    let sent = by_controller(&wire(world).rig);
    assert!(!sent.contains(&lamp_command(&address, &command)), "{sent:x?}");
}

fn put_the_settings(world: &mut DaliWorld, address: u8, edit: impl FnOnce(&mut serde_json::Value)) {
    let path = format!("/api/v1/adapters/0/input-devices/{address}/button/settings");
    world.send_http_request("GET", &path, None, "application/json");
    let held = last_json(world);
    let mut body = json!({ "base_generation": held["generation"], "settings": held["settings"] });
    edit(&mut body);
    world.send_http_request("PUT", &path, Some(body.to_string().as_bytes()), "application/json");
}

// KEYPAD-089 KEYPAD-090 KEYPAD-079 KEYPAD-092 KEYPAD-130 CLU-429 CLU-430 RED-081 RED-083 KEYPAD-152 KEYPAD-155 ROOM-150
#[when(regex = r#"^I choose the mode "(\w+)" for the button at address (\d+)$"#)]
async fn choose_the_mode(world: &mut DaliWorld, mode: String, address: u8) {
    put_the_settings(world, address, |body| body["mode"] = json!(mode));
}

// KEYPAD-091 KEYPAD-132
#[when(regex = r#"^I change what is connected to the button at address (\d+) to "(\w+)"(?: and choose the mode "(\w+)")?$"#)]
async fn connect_something_else(world: &mut DaliWorld, address: u8, port_mode: String, mode: String) {
    put_the_settings(world, address, |body| {
        body["settings"]["port_mode"] = json!(port_mode);
        body["settings"]["actions"] = json!([]);
        body["mode"] = if mode.is_empty() { json!(null) } else { json!(mode) };
    });
}

// KEYPAD-154
#[when(regex = r#"^I tell the button at address (\d+) that its indicators are "(fitted|not fitted)"$"#)]
async fn fit_the_indicators(world: &mut DaliWorld, address: u8, told: String) {
    put_the_settings(world, address, |body| body["settings"]["indicators_fitted"] = json!(told == "fitted"));
}

// KEYPAD-128
#[when(regex = r"^I reverse the knob of the button at address (\d+)$")]
async fn reverse_the_knob(world: &mut DaliWorld, address: u8) {
    put_the_settings(world, address, |body| body["settings"]["encoder_reversed"] = json!(true));
}

// KEYPAD-090
#[when(regex = r"^a phone makes button (\d+) toggle group (\d+) with key (\d) by itself$")]
async fn phone_makes_it_autonomous(world: &mut DaliWorld, address: u8, group: u8, key: u8) {
    let rig = &mut wire(world).rig;
    leave_a_toggle(rig, address, key, group);
    assert_eq!(verdict_on_the_settings(rig, address), Verdict::Accepted);
}

// KEYPAD-088
#[then(regex = r"^button (\d+) has written nothing to its memory$")]
async fn nothing_written(world: &mut DaliWorld, address: u8) {
    pass(world, REST);
    assert_eq!(writes_of(world, address), 0);
}

fn writes_of(world: &DaliWorld, address: u8) -> usize {
    let rig = &wire(world).rig;
    rig.bus.buttons[rig.at(address)].chip().write_starts.len()
}

// ROOM-143 ROOM-147
#[when(regex = r"^I note what button (\d+) has written$")]
async fn note_what_was_written(world: &mut DaliWorld, address: u8) {
    pass(world, REST);
    world.remembered_u64 = Some(writes_of(world, address) as u64);
}

// ROOM-143 ROOM-147
#[then(regex = r"^button (\d+) should write nothing more$")]
async fn nothing_more_is_written(world: &mut DaliWorld, address: u8) {
    pass(world, WRITES_WITHIN);
    assert_eq!(Some(writes_of(world, address) as u64), world.remembered_u64);
}

pub(super) fn lit_on(rig: &ButtonRig, address: u8) -> Vec<u8> {
    let lights = rig.bus.buttons[rig.at(address)].lights();
    (1..).zip(lights).filter(|(_, duty)| *duty > 0).map(|(key, _)| key).collect()
}

fn lit_on_this_bus(world: &DaliWorld, address: u8) -> Vec<u8> {
    lit_on(&wire(world).rig, address)
}

// KEYPAD-148 KEYPAD-149 KEYPAD-150 CLU-433 CLU-434 CLU-435 CLU-437 CLU-438 KEYPAD-153 KEYPAD-154 KEYPAD-155 CLU-447
#[then(regex = r#"^the lit indicators of button (\d+) on this bus are eventually "([^"]*)"$"#)]
async fn eventually_lit(world: &mut DaliWorld, address: u8, expected: String) {
    let expected = numbers(&expected);
    let reached = try_wait_until(|| lit_on_this_bus(world, address) == expected, BUS_TIMEOUT);
    assert!(reached, "lit are {:?}, not {expected:?}", lit_on_this_bus(world, address));
}

// KEYPAD-149 CLU-435 KEYPAD-155
#[then(regex = r#"^the lit indicators of button (\d+) on this bus stay "([^"]*)" for (\d+) ms$"#)]
async fn stay_lit(world: &mut DaliWorld, address: u8, expected: String, window_ms: u64) {
    let expected = numbers(&expected);
    let kept = remains_false_for(|| lit_on_this_bus(world, address) != expected, Duration::from_millis(window_ms));
    assert!(kept, "lit are {:?}, not {expected:?}", lit_on_this_bus(world, address));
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
