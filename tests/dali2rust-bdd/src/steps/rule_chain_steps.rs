use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::remains_false_for;
use dali2rust_test_support::sync::wait_until;
use serde_json::json;

use crate::steps::physical_devices::attribute_read_steps::read_groups_membership_from_gear;
use crate::steps::physical_devices::discovery_scripts::script_scan_discovery;
use crate::steps::polling::{fetch_json, wait_for_operation_status};
use crate::steps::virtual_lamps_steps::DISCOVERY_DT8_FEATURES;
use crate::DaliWorld;

const LAMPS: u8 = 8;
const LIT_GROUP: u8 = 1;
const FIRST_RANDOM_ADDRESS: u32 = 0x10_00_01;
const BROADCAST_DAPC: u8 = 0xFE;
const BROADCAST_RECALL: u16 = 0xFF10;
const FOREIGN_LEVEL: u8 = 200;
const MORE_ROUNDS_THAN_ANYBODY_WAITS: usize = 60;
const SETTLE: Duration = Duration::from_secs(5);
const RULE_ANSWERS_WITHIN: Duration = Duration::from_millis(800);

pub(super) fn foreign_dapc(world: &DaliWorld, address: u8, level: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    assert!(mock.inject_observed_frame([address, level, 0], ObservedRawFrameKind::Forward16), "the sniffer hears");
}

pub(super) fn bind_to(world: &mut DaliWorld, lamp: u8, short: u8) {
    let body = json!({ "physical_short_address": short }).to_string();
    let path = format!("/api/v1/adapters/0/virtual-lamps/{lamp}/binding");
    world.send_http_request("PUT", &path, Some(body.as_bytes()), "application/json");
    assert_eq!(world.last_response().expect("binding response").status, 200, "lamp {lamp}");
}

// RULE-135
#[given("eight lamps are members of group 1 on the gear")]
async fn given_eight_lamps_in_a_group(world: &mut DaliWorld) {
    let present: Vec<(u8, u32)> = (0..LAMPS).map(|short| (short, FIRST_RANDOM_ADDRESS + u32::from(short))).collect();
    script_scan_discovery(&world.dali_mock().lock().expect("mock lock"), &present, DISCOVERY_DT8_FEATURES);
    let scan = Some(br#"{"mode":"scan_known_short_addresses"}"#.as_slice());
    world.send_http_request("POST", "/api/v1/adapters/0/discovery-runs", scan, "application/json");
    wait_for_operation_status(world, "succeeded");
    for lamp in 0..LAMPS {
        bind_to(world, lamp, lamp);
        read_groups_membership_from_gear(world, lamp, 1 << LIT_GROUP);
    }
}

// RULE-135
#[when(regex = r"^the rules light group 1 on (.+) and each of the eight lamps recalls its own scene$")]
async fn when_rules_fan_out(world: &mut DaliWorld, trigger: String) {
    let mut source = format!("rule \"key\" cooldown 0ms {{\n  when {trigger}\n  do group({LIT_GROUP}).on(level=200)\n}}\n");
    for lamp in 0..LAMPS {
        source += &format!("rule \"r{lamp}\" cooldown 0ms {{\n  when lamp({lamp}) turns on\n  do scene({lamp}).recall()\n}}\n");
    }
    let body = json!({ "base_revision": 0, "source": source }).to_string();
    world.send_http_request("PUT", "/api/v1/rules", Some(body.as_bytes()), "application/json");
    wait_for_operation_status(world, "succeeded");
}

fn is_dark(port: u16, lamp: u8) -> bool {
    let path = format!("/api/v1/adapters/0/virtual-lamps/{lamp}");
    fetch_json(port, &path).is_some_and(|json| json["state"]["power"] == "off")
}

// RULE-135 RULE-136 WS-066 RULE-137
#[when(regex = r"^another master darkens the whole line, lamps (\d+) to (\d+) on it$")]
async fn when_another_master_darkens_the_line(world: &mut DaliWorld, first: u8, last: u8) {
    foreign_dapc(world, BROADCAST_DAPC, 0);
    let port = world.server_port();
    wait_until(|| (first..=last).all(|lamp| is_dark(port, lamp)), SETTLE);
}

// RULE-136 WS-065 WS-066 MQTT-057 SYS-273 RULE-137 ROOM-093
#[when(regex = r"^another master sets the whole line to level (\d+)$")]
async fn when_another_master_sets_the_line(world: &mut DaliWorld, level: u8) {
    foreign_dapc(world, BROADCAST_DAPC, level);
}

// RULE-135
#[then("each of the eight scenes is eventually recalled once and no chain is cut")]
async fn then_each_scene_once(world: &mut DaliWorld) {
    let expected: Vec<u16> = (0..LAMPS).map(|scene| BROADCAST_RECALL | u16::from(scene)).collect();
    let mock = world.dali_mock().clone();
    let recalled = || {
        let mut frames = mock.lock().expect("mock lock").sent_frames();
        frames.retain(|frame| expected.contains(frame));
        frames.sort_unstable();
        frames
    };
    wait_until(|| recalled().len() >= expected.len(), SETTLE);
    let stats = fetch_json(world.server_port(), "/api/v1/stats").expect("stats");
    assert_eq!((recalled(), stats["rules"]["chain_depth_exceeded"].as_u64()), (expected.clone(), Some(0)));
}

// RULE-134
#[when(regex = r"^another master lights short address (\d+) again each time lamp (\d+) is put out, until nobody puts it out$")]
async fn when_another_master_insists(world: &mut DaliWorld, short: u8, lamp: u8) {
    let port = world.server_port();
    let dark = || is_dark(port, lamp);
    foreign_dapc(world, short << 1, 0);
    wait_until(dark, SETTLE);
    for _ in 0..MORE_ROUNDS_THAN_ANYBODY_WAITS {
        let mock = world.dali_mock().clone();
        let frames = || mock.lock().expect("mock lock").sent_frames().len();
        let before = frames();
        foreign_dapc(world, short << 1, FOREIGN_LEVEL);
        if remains_false_for(|| frames() > before, RULE_ANSWERS_WITHIN) {
            return;
        }
        wait_until(dark, SETTLE);
    }
    panic!("the rule never gave in");
}

// RULE-134
#[then(regex = r"^the DALI mock transport should have sent only ([0-9A-F]{4}), (\d+) times$")]
async fn then_sent_only(world: &mut DaliWorld, frame: String, times: usize) {
    let frame = u16::from_str_radix(&frame, 16).expect("hex frame");
    assert_eq!(world.dali_mock().lock().expect("mock lock").sent_frames(), vec![frame; times]);
}
