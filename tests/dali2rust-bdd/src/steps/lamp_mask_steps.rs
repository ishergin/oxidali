use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::{remains_false_for, wait_until};
use serde_json::{json, Value};

use crate::steps::poller_steps::probe_within;
use crate::steps::polling::fetch_json;
use crate::steps::websocket_steps::last_client;
use crate::DaliWorld;

const WAIT: Duration = Duration::from_secs(8);
const SILENCE: Duration = Duration::from_millis(300);
const EVERY_LAMP_COMMAND: u8 = 0xFF;
const GO_TO_LAST_ACTIVE_LEVEL: u8 = 0x0A;

fn observed(world: &DaliWorld, frame: [u8; 2]) -> bool {
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.inject_observed_frame([frame[0], frame[1], 0], ObservedRawFrameKind::Forward16)
}

// WS-066
#[when("a foreign go-to-last-active-level for every lamp is observed on the bus")]
async fn when_foreign_last_active_for_every_lamp(world: &mut DaliWorld) {
    assert!(observed(world, [EVERY_LAMP_COMMAND, GO_TO_LAST_ACTIVE_LEVEL]), "the sniffer hears");
}

// WS-067 MQTT-058
#[when(regex = r"^another master moves the lamps at short addresses (\d+) and (\d+) in turn through levels (\d+) to (\d+)$")]
async fn when_another_master_slides(world: &mut DaliWorld, one: u8, other: u8, from: u8, to: u8) {
    for level in from..=to {
        for short in [one, other] {
            wait_until(|| observed(world, [short << 1, level]), WAIT);
        }
        wait_until(|| level_of(world, other) == Some(u64::from(level)), WAIT);
    }
}

fn level_of(world: &DaliWorld, short: u8) -> Option<u64> {
    let path = format!("/api/v1/adapters/0/physical-devices/{short}");
    fetch_json(world.server_port(), &path)?["state"]["level"].as_u64()
}

fn is_runtime_state(frame: &Value) -> bool {
    frame["type"] == "RuntimeStateChangedEvent" && frame["channel"] == "virtual_lamps"
}

fn names(frame: &Value, lamps: &Value, level: u8) -> bool {
    is_runtime_state(frame) && frame["payload"]["virtual_lamp_ids"] == *lamps && frame["payload"]["state"]["level"] == level
}

// WS-065 WS-066
#[then(regex = r"^the WebSocket client should receive one runtime state frame of virtual lamps? ([\d, ]+) at level (\d+)$")]
async fn then_one_state_frame(world: &mut DaliWorld, lamps: String, level: u8) {
    let lamps = json!(lamps.split(',').map(|lamp| lamp.trim().parse::<u8>().expect("a lamp")).collect::<Vec<u8>>());
    let frame = last_client(world).wait_for(|frame| names(frame, &lamps, level));
    let frame = frame.unwrap_or_else(|| panic!("no runtime state frame of lamps {lamps} at level {level}"));
    let shorts: Vec<u64> = lamps.as_array().into_iter().flatten().filter_map(Value::as_u64).map(|lamp| lamp - 1).collect();
    assert_eq!(frame["payload"]["short_addresses"], json!(shorts), "the frame names the gear of its lamps");
}

// WS-067
#[then(regex = r"^the runtime state frames of virtual lamp (\d+) should end on level (\d+)$")]
async fn then_state_frames_end_on(world: &mut DaliWorld, lamp: u8, level: u8) {
    let of_the_lamp = |frame: &Value| {
        is_runtime_state(frame) && frame["payload"]["virtual_lamp_ids"].as_array().is_some_and(|lamps| lamps.contains(&json!(lamp)))
    };
    let mut levels = Vec::new();
    while levels.last() != Some(&u64::from(level)) {
        let frame = last_client(world).wait_for(of_the_lamp);
        let frame = frame.unwrap_or_else(|| panic!("the frames ended before level {level}: {levels:?}"));
        levels.push(frame["payload"]["state"]["level"].as_u64().expect("a level"));
    }
    assert!(levels.is_sorted(), "a frame went back: {levels:?}");
}

// MQTT-058
#[given(regex = r"^the bridge has said all it had and the MQTT broker takes (\d+) ms for each publish$")]
async fn given_slow_broker(world: &mut DaliWorld, millis: u64) {
    let said = || world.mqtt_mock().published().len();
    let falls_silent = |before: usize| remains_false_for(|| said() != before, SILENCE);
    wait_until(|| falls_silent(said()), WAIT);
    world.mqtt_mock().slow_publishes(Duration::from_millis(millis));
}

fn brightness_told(world: &DaliWorld, topic: &str) -> Vec<u64> {
    let told = world.mqtt_mock().published_on(topic);
    let brightness = |payload: &[u8]| serde_json::from_slice::<Value>(payload).ok()?["brightness"].as_u64();
    told.iter().filter_map(|message| brightness(&message.payload)).collect()
}

// MQTT-057 MQTT-058
#[then(regex = r#"^MQTT should end on brightness (\d+) on "([^"]*)" after at most (\d+) publish(?:es)?$"#)]
async fn then_mqtt_ends_on(world: &mut DaliWorld, level: u64, topic: String, at_most: usize) {
    wait_until(|| brightness_told(world, &topic).last() == Some(&level), WAIT);
    let told = brightness_told(world, &topic);
    assert!(told.len() <= at_most, "{} publishes: {told:?}", told.len());
    assert!(told.is_sorted(), "a publish went back: {told:?}");
}

// MQTT-058 WS-067
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually be at least (\d+)$"#)]
async fn then_pointer_at_least(world: &mut DaliWorld, pointer: String, path: String, least: u64) {
    let port = world.server_port();
    let read = || fetch_json(port, &path)?.pointer(&pointer)?.as_u64();
    let is_there = probe_within(WAIT, || read().is_some_and(|found| found >= least));
    assert!(is_there, "{pointer} is {:?}, not at least {least}", read());
}
