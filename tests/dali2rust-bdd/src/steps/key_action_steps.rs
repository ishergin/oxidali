use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_domain::dali::dev103::{
    Button301Command, Device103Address, ForwardFrame24, Instance103Command, InstanceAddress,
};
use dali2rust_test_support::remains_false_for;
use serde_json::json;

use crate::steps::keypad_steps::put_a_panel_on_the_bus;
use crate::steps::polling::{fetch_json, wait_for_operation_status};
use crate::DaliWorld;

const KEYS: u8 = 4;
const EVERY_EVENT: u8 = 0xFF;
const DOUBLE_PRESS_TIME: u8 = 20;
const EVENTS_NAME_THEIR_DEVICE: u8 = 2;
const OK: u16 = 200;
const ACCEPTED: u16 = 202;
const GESTURES: [&str; 4] = ["short_press", "double_press", "long_press_start", "long_press_stop"];
const ALL_OFF: &str = r#"{"action":{"kind":"all_off"}}"#;

// KEYPAD-050 KEYPAD-051 KEYPAD-052 KEYPAD-053 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-062 KEYPAD-063 KEYPAD-064 KEYPAD-065 KEYPAD-068 KEYPAD-069 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-084 KEYPAD-085 KEYPAD-036 KEYPAD-040 KEYPAD-134 KEYPAD-135 KEYPAD-136 KEYPAD-140 KEYPAD-141 KEYPAD-142
#[given(regex = r"^the keys at address (\d+) send every event with their address$")]
async fn keys_send_every_event(world: &mut DaliWorld, short: u8) {
    send_every_event(world, short);
}

pub(super) fn send_every_event(world: &DaliWorld, short: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.hold_event_schemes24(short, EVENTS_NAME_THEIR_DEVICE);
    for instance in 0..KEYS {
        let address = (Device103Address::Short(short), InstanceAddress::Number(instance));
        let query = Instance103Command::QueryEventFilter0To7.frame(address.0, address.1);
        mock.script_frame24_answer(query.as_bytes(), EVERY_EVENT);
        let query = ForwardFrame24::command(address.0, address.1, Button301Command::QueryDoubleTimer.metadata().opcode);
        mock.script_frame24_answer(query.as_bytes(), DOUBLE_PRESS_TIME);
    }
}

// KEYPAD-050 KEYPAD-051 KEYPAD-052 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-062 KEYPAD-063 KEYPAD-064 KEYPAD-065 KEYPAD-066 KEYPAD-068 KEYPAD-069 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-084 KEYPAD-085 KEYPAD-134 KEYPAD-135 KEYPAD-136 KEYPAD-140 KEYPAD-141 KEYPAD-142 ROOM-061 ROOM-064 ROOM-085 ROOM-070 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-084 NIGHT-085 NIGHT-086 NIGHT-087 ROOM-109 ROOM-148 NIGHT-090 MASTER-073 MASTER-080
#[when(regex = r"^I save (\{.*\}) to key (\d+) of button (\d+) for a ([a-z_]+)$")]
async fn save_a_key(world: &mut DaliWorld, body: String, instance: u8, short: u8, gesture: String) {
    save_key(world, &body, (short, instance, &gesture));
}

pub(super) fn save_key(world: &mut DaliWorld, body: &str, (short, instance, gesture): (u8, u8, &str)) {
    save(world, body, &format!("/api/v1/adapters/0/input-devices/{short}/keys/{instance}/{gesture}"));
}

fn save(world: &mut DaliWorld, body: &str, path: &str) {
    world.send_http_request("PUT", path, Some(body.as_bytes()), "application/json");
    let response = world.last_response().expect("a response");
    let (status, answer) = (response.status, response.body.clone());
    assert!([OK, ACCEPTED].contains(&status), "{status}: {}", String::from_utf8_lossy(&answer));
    if status == ACCEPTED {
        wait_for_operation_status(world, "succeeded");
    }
}

// KEYPAD-149 KEYPAD-150 CLU-433 CLU-434 CLU-435 CLU-436 CLU-437 CLU-438 KEYPAD-153 KEYPAD-155 KEYPAD-156 CLU-447
#[when(regex = r"^I set the indicator of key (\d) of button (\d+) to (\{.*\})$")]
async fn set_the_indicator(world: &mut DaliWorld, key: u8, short: u8, body: String) {
    save(world, &body, &format!("/api/v1/adapters/0/input-devices/{short}/keys/{}/indicator", key - 1));
}

// KEYPAD-063 KEYPAD-053 KEYPAD-059 KEYPAD-084 KEYPAD-085 KEYPAD-134 ROOM-001 ROOM-003
#[then(regex = r"^nothing should be sent to the lamps or the input devices for (\d+) ms$")]
async fn wire_stays_silent(world: &mut DaliWorld, window_ms: u64) {
    let sent = || {
        let mock = world.dali_mock().lock().expect("mock lock");
        (mock.sent_frames(), mock.sent_frames24())
    };
    let silent = remains_false_for(|| sent() != (Vec::new(), Vec::new()), Duration::from_millis(window_ms));
    assert!(silent, "{:04X?}", sent());
}

// KEYPAD-066
#[given(regex = r"^ordinary panels with every event set up answer at control-device addresses (\d+) to (\d+)$")]
async fn panels_answer(world: &mut DaliWorld, first: u8, last: u8) {
    for short in first..=last {
        put_a_panel_on_the_bus(world, short);
        send_every_event(world, short);
    }
}

// KEYPAD-066
#[when(regex = r"^every key of the panels at addresses (\d+) to (\d+) switches everything off at 4 gestures$")]
async fn fill_the_keys(world: &mut DaliWorld, first: u8, last: u8) {
    for (short, instance) in (first..=last).flat_map(|short| (0..KEYS).map(move |instance| (short, instance))) {
        for gesture in GESTURES {
            save_key(world, ALL_OFF, (short, instance, gesture));
        }
    }
}

// KEYPAD-065
#[when(regex = r"^I add the rule text of key (\d+) of button (\d+) for a ([a-z_]+) to the rules document$")]
async fn turn_into_a_rule(world: &mut DaliWorld, instance: u8, short: u8, gesture: String) {
    let port = world.server_port();
    let key = fetch_json(port, &format!("/api/v1/adapters/0/input-devices/{short}/keys/{instance}/{gesture}"));
    let text = key.and_then(|key| key["rule_text"].as_str().map(String::from)).expect("the text of the key");
    let body = json!({ "base_revision": 0, "source": text }).to_string();
    world.send_http_request("PUT", "/api/v1/rules", Some(body.as_bytes()), "application/json");
    wait_for_operation_status(world, "succeeded");
}
