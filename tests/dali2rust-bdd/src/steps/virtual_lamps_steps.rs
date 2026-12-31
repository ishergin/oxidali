use cucumber::{given, then};
use serde_json::{json, Value};

use crate::steps::physical_devices::attribute_read_steps::read_groups_membership_from_gear;
use crate::steps::physical_devices::discovery_scripts::script_scan_discovery;
use crate::steps::polling::wait_for_operation_status;
use crate::{DaliWorld};
use crate::steps::last_json;

pub(crate) const TWO_DEVICE_RANDOM_ADDRESSES: [(u8, u32); 2] = [(0, 0x5C_1D_C2), (1, 0x2A_0F_13)];

pub(crate) const DISCOVERY_DT8_FEATURES: u8 = 0x02;

// VL-036 VL-102 RULE-037 RULE-038 RULE-032 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-070 POLICY-007 CFG-013 PWR-002 PWR-003 PWR-004 PWR-005 PWR-006 PWR-008 POLICY-013 POLICY-014 POLICY-015 POLICY-017 POLICY-018 POLICY-019 POLICY-020 POLICY-021 POLICY-022 CLU-094 CLU-097 CLU-100 CLU-206 CLU-207 CLU-208 CLU-209 CLU-211 CLU-362 CLU-399 RULE-134 RULE-136 MQTT-057 RULE-137 SYS-273 WS-065 WS-066 MQTT-058 WS-067
#[given("adapter 0 has discovered physical devices 0 and 1")]
async fn given_two_discovered_devices(world: &mut DaliWorld) {
    {
        let mock = world.dali_mock().lock().expect("mock lock");
        script_scan_discovery(&mock, &TWO_DEVICE_RANDOM_ADDRESSES, DISCOVERY_DT8_FEATURES);
    }
    world.send_http_request(
        "POST",
        "/api/v1/adapters/0/discovery-runs",
        Some(br#"{"mode":"scan_known_short_addresses"}"#),
        "application/json",
    );
    wait_for_operation_status(world, "succeeded");
}

// VL-036 VL-102 RULE-037 RULE-038 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-070 CLU-094 CLU-100 CLU-209 CLU-211 CLU-306 CLU-307 CLU-362 CLU-309 CLU-310 RULE-107 RULE-137
#[given(regex = r"^physical device (\d+) reports membership of group (\d+) read from the gear$")]
async fn given_device_reports_group_membership(world: &mut DaliWorld, short: u8, group_id: u8) {
    read_groups_membership_from_gear(world, short, 1u16 << group_id);
}

// VL-001 VL-107 VL-108
#[given(regex = r#"^virtual lamp (\d+) has name "([^"]+)"$"#)]
async fn given_virtual_lamp_named(world: &mut DaliWorld, lamp_id: u8, name: String) {
    let path = format!("/api/v1/adapters/0/virtual-lamps/{lamp_id}");
    let body = serde_json::to_vec(&json!({ "name": name })).expect("vl patch body");
    world.send_http_request("PATCH", &path, Some(&body), "application/json");
    assert_eq!(
        world.last_response().expect("vl patch response").status,
        200,
        "virtual lamp {lamp_id} name patch should succeed"
    );
}

// VL-001
#[then(regex = r#"^the virtual lamps list should contain lamp (\d+) named "([^"]+)"$"#)]
async fn then_vl_list_contains_lamp(world: &mut DaliWorld, lamp_id: u8, name: String) {
    let json = last_json(world);
    let lamps = json
        .get("virtual_lamps")
        .and_then(Value::as_array)
        .expect("virtual_lamps array");
    let lamp = lamps
        .iter()
        .find(|lamp| {
            lamp.get("virtual_lamp_id").and_then(Value::as_u64) == Some(u64::from(lamp_id))
        })
        .unwrap_or_else(|| panic!("virtual lamp {lamp_id} missing from list: {json:?}"));
    assert_eq!(
        lamp.get("name").and_then(Value::as_str),
        Some(name.as_str()),
        "unexpected name for virtual lamp {lamp_id}: {lamp:?}"
    );
}

// VL-100 CFG-013
#[then(regex = r"^the virtual lamps list should not contain lamp (\d+)$")]
async fn then_vl_list_omits_lamp(world: &mut DaliWorld, lamp_id: u8) {
    let json = last_json(world);
    let lamps = json
        .get("virtual_lamps")
        .and_then(Value::as_array)
        .expect("virtual_lamps array");
    assert!(
        !lamps.iter().any(|lamp| {
            lamp.get("virtual_lamp_id").and_then(Value::as_u64) == Some(u64::from(lamp_id))
        }),
        "virtual lamp {lamp_id} is still listed after a delete: {json:?}"
    );
}

const VL_STATE_CONTRACT_KEYS: &[&str] = &[
    "power",
    "level",
    "color_mode",
    "color_temperature_kelvin",
    "xy",
    "rgb",
    "status",
    "failure_status",
    "value_source",
    "last_seen_ms",
    "last_dapc_source",
    "error",
];

const VL_CAPABILITY_KEYS: &[&str] = &[
    "brightness",
    "cct",
    "xy",
    "rgb",
    "rgbwaf",
    "scenes",
    "groups",
];

// VL-010
#[then("the virtual lamp detail should expose the full runtime-state contract")]
async fn then_vl_detail_exposes_contract(world: &mut DaliWorld) {
    let json = last_json(world);
    let obj = json.as_object().expect("detail DTO object");
    for key in [
        "device_type_effective",
        "device_type_source",
        "color_mode_effective",
        "color_mode_source",
        "ha_entity_enabled",
    ] {
        assert!(obj.contains_key(key), "missing {key} in detail: {json:?}");
    }
    let state = obj
        .get("state")
        .and_then(Value::as_object)
        .expect("state object");
    for key in VL_STATE_CONTRACT_KEYS {
        assert!(state.contains_key(*key), "missing state.{key}: {json:?}");
    }
    let caps = obj
        .get("capabilities")
        .and_then(Value::as_object)
        .expect("capabilities object");
    for key in VL_CAPABILITY_KEYS {
        assert!(
            caps.get(*key).map(Value::is_boolean) == Some(true),
            "missing boolean capabilities.{key}: {json:?}"
        );
    }
}

// VL-011
#[then("all virtual lamp capability flags should be false")]
async fn then_vl_capabilities_all_false(world: &mut DaliWorld) {
    let json = last_json(world);
    let caps = json
        .get("capabilities")
        .and_then(Value::as_object)
        .expect("capabilities object");
    for key in VL_CAPABILITY_KEYS {
        assert_eq!(
            caps.get(*key).and_then(Value::as_bool),
            Some(false),
            "capability {key} should be false: {caps:?}"
        );
    }
}
