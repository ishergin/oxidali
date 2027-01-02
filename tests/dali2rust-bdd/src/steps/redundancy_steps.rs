use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_domain::registry::{CLUSTER_NUMBERS_PER_NODE, DEFAULT_CLUSTER_PORT};
use dali2rust_registry_runtime::{
    decode_versioned_slice, encode_persistence_blob, ClusterSettingsBeforeTombstonesSlice, PersistableButtonsSlice,
    PersistenceEnvelope, BUTTONS_SLICE_VERSION, CLUSTER_SETTINGS_SLICE_VERSION,
};
use dali2rust_test_support::{remains_false_for, try_wait_until, wait_until, FakePeerController};

use crate::steps::polling::fetch_json;
use crate::steps::wire::{frame_claim, FrameClaim};
use crate::DaliWorld;

const CLUSTER_BLOCK: usize = CLUSTER_NUMBERS_PER_NODE as usize;

const TRANSITION_TIMEOUT: Duration = Duration::from_secs(4);
const SUPERVISOR_TICKS_TIMEOUT: Duration = Duration::from_secs(10);
const PEER_WAKE_TIMEOUT: Duration = Duration::from_secs(5);
const SAVED_SLICES_POINTER: &str = "/persistence/flush_success_total";

fn scalar_text(value: &serde_json::Value) -> String {
    match value.as_str() {
        Some(s) => s.to_string(),
        None => value.to_string(),
    }
}

// CFG-009 CFG-010 CFG-011 CLU-014 CLU-015 CLU-016 CLU-017 CLU-018 CLU-020 CLU-023 CLU-024 CLU-025 CLU-026 CLU-027 CLU-056 CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-065 CLU-066 CLU-068 CLU-069 CLU-070 CLU-071 CLU-072 CLU-073 CLU-074 CLU-075 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-084 CLU-085 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-109 CLU-110 CLU-111 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-147 CLU-170 CLU-171 CLU-172 CLU-173 CLU-174 CLU-175 CLU-176 CLU-177 CLU-178 CLU-179 CLU-180 CLU-181 CLU-185 CLU-186 CLU-187 CLU-200 CLU-201 CLU-202 CLU-203 CLU-204 CLU-205 CLU-206 CLU-207 CLU-208 CLU-209 CLU-210 CLU-220 CLU-221 CLU-222 CLU-223 CLU-224 CLU-225 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-240 CLU-241 CLU-242 CLU-243 CLU-244 CLU-245 CLU-246 CLU-248 CLU-249 CLU-250 CLU-251 CLU-252 CLU-260 CLU-262 CLU-263 CLU-264 CLU-265 CLU-266 CLU-267 CLU-268 CLU-269 CLU-270 CLU-271 CLU-272 CLU-273 CLU-274 CLU-275 CLU-276 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-326 CLU-327 CLU-328 CLU-350 CLU-351 CLU-354 CLU-355 CLU-356 CLU-357 CLU-358 CLU-359 INP-105 INP-106 INP-107 INP-108 INP-109 MQTT-030 MQTT-035 PERS-006 PERS-007 PERS-008 PERS-009 RED-026 RED-027 RED-031 RED-032 RED-034 RED-035 RED-037 RULE-085 RULE-090 SET-DALI-007 SET-DALI-008 SET-DALI-009 SET-DALI-010 SET-DALI-011 SET-DALI-015 SET-DALI-016 SET-DALI-019 SET-DALI-020 SET-DALI-021 SET-DALI-022 CLU-360 CLU-361 CLU-363 CLU-364 CLU-365 CLU-366 CLU-367 MQTT-042 MQTT-043 CLU-390 CLU-391 CLU-392 CLU-394 CLU-395 CLU-396 CLU-397 CLU-309 CLU-310 CLU-368 CLU-369 CLU-398 CLU-370 CLU-371 MQTT-044 MQTT-045 MQTT-046 MQTT-047 MQTT-048 MQTT-049 CLU-400 CLU-401 CLU-402 CLU-403 CLU-404 CLU-405 CLU-406 CLU-407 CLU-408 CLU-409 CLU-410 CLU-411 CLU-412 CLU-413 CLU-414 INP-119 RED-038 MQTT-053 MQTT-055 CLU-415 WS-062 INP-133 KEYPAD-004 KEYPAD-011 KEYPAD-013 KEYPAD-014 KEYPAD-015 KEYPAD-016 KEYPAD-017 RED-039 RED-040 RED-041 RED-042 KEYPAD-001 KEYPAD-002 KEYPAD-003 KEYPAD-019 KEYPAD-020 KEYPAD-021 KEYPAD-022 KEYPAD-023 KEYPAD-032 KEYPAD-033 KEYPAD-037 KEYPAD-040 BTN-075 BTN-076 BTN-079 BTN-080 RED-043 RED-046 RED-047 RED-048 RED-049 RED-052 RED-053 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-066 KEYPAD-067 KEYPAD-069 KEYPAD-070 KEYPAD-071 KEYPAD-072 KEYPAD-079 KEYPAD-083 KEYPAD-085 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-110 KEYPAD-112 KEYPAD-120 KEYPAD-105 KEYPAD-108 KEYPAD-113 KEYPAD-122 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-135 KEYPAD-136 KEYPAD-137 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 CLU-427 CLU-432 RED-063 RED-074 RED-078 RED-082 RED-033 RED-065 RED-084 RED-085 RED-086 RED-089 RED-093 RED-094 RED-095 RED-096 BTN-082 BTN-083 KEYPAD-138 KEYPAD-141 BTN-085 KEYPAD-144 KEYPAD-148 KEYPAD-149 CLU-433 CLU-434 ROOM-023 ROOM-026 CLU-440 CLU-441 CLU-446 CLU-442 CLU-443 CLU-444 CLU-445 ROOM-046 ROOM-048 ROOM-049 ROOM-060 ROOM-055 ROOM-094 ROOM-108 ROOM-143 ROOM-144 ROOM-150 NIGHT-090 ROOM-210 ROOM-211 ROOM-212 ROOM-236 MASTER-070 MASTER-073 ROOM-295 ROOM-297 ROOM-298 RULE-141 CLU-447 MQTT-059 NIGHT-069
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually be "([^"]*)"$"#)]
async fn json_pointer_eventually(world: &mut DaliWorld, pointer: String, path: String, expected: String) {
    let port = world.server_port();
    let read = || fetch_json(port, &path).and_then(|json| json.pointer(&pointer).cloned());
    wait_until(
        || read().map(|v| scalar_text(&v)).as_deref() == Some(expected.as_str()),
        TRANSITION_TIMEOUT,
    );
    let found = read();
    assert_eq!(
        found.as_ref().map(scalar_text).as_deref(),
        Some(expected.as_str()),
        "{path}{pointer}: {found:?}"
    );
}

// RULE-090 CLU-062 RED-074
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually contain "([^"]*)"$"#)]
async fn json_pointer_eventually_contains(
    world: &mut DaliWorld,
    pointer: String,
    path: String,
    part: String,
) {
    let port = world.server_port();
    let read = || fetch_json(port, &path).and_then(|json| json.pointer(&pointer).cloned());
    let holds = || read().is_some_and(|v| scalar_text(&v).contains(part.as_str()));
    wait_until(holds, TRANSITION_TIMEOUT);
    assert!(holds(), "{path}{pointer} never contained {part:?}: {:?}", read());
}

// RED-029 SET-DALI-010 SET-DALI-011 RED-034 INP-104 CLU-015 CLU-016 CLU-017 CLU-019 CLU-023 CLU-057 CLU-058 CLU-059 CLU-060 CLU-062 CLU-065 RED-048 BTN-082 KEYPAD-138
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually be greater than (\d+)$"#)]
async fn json_pointer_eventually_greater(world: &mut DaliWorld, pointer: String, path: String, floor: u64) {
    let port = world.server_port();
    let read = || pointer_count(port, &path, &pointer);
    try_wait_until(|| read().is_some_and(|n| n > floor), SUPERVISOR_TICKS_TIMEOUT);
    let found = read();
    assert!(found.is_some_and(|n| n > floor), "{path}{pointer}: {found:?}, expected > {floor}");
}

fn pointer_count(port: u16, path: &str, pointer: &str) -> Option<u64> {
    fetch_json(port, path).and_then(|json| json.pointer(pointer).and_then(serde_json::Value::as_u64))
}

// MQTT-053 MQTT-055
#[when(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" is noted$"#)]
async fn note_json_pointer(world: &mut DaliWorld, pointer: String, path: String) {
    let noted = pointer_count(world.server_port(), &path, &pointer);
    assert!(noted.is_some(), "{path}{pointer} is not a count");
    world.remembered_u64 = noted;
}

// MQTT-053 MQTT-055
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually grow past the noted value$"#)]
async fn json_pointer_eventually_grows(world: &mut DaliWorld, pointer: String, path: String) {
    let noted = world.remembered_u64.expect("the JSON pointer was noted");
    let port = world.server_port();
    try_wait_until(|| pointer_count(port, &path, &pointer).is_some_and(|n| n > noted), SUPERVISOR_TICKS_TIMEOUT);
    let found = pointer_count(port, &path, &pointer);
    assert!(found.is_some_and(|n| n > noted), "{path}{pointer}: {found:?}, noted {noted}");
}

// CFG-009 CFG-010 CFG-011 ROOM-020 ROOM-021 ROOM-022 NIGHT-074 ROOM-166 MASTER-013 ROOM-288
#[when(regex = r#"^I export "([^"]+)" and keep the body$"#)]
async fn export_and_keep(world: &mut DaliWorld, path: String) {
    world.send_http_request("GET", &path, None, "");
    let response = world.last_response().expect("last response");
    assert_eq!(response.status, 200, "export of {path} failed: {}", response.status);
    world.kept_body = response.body.clone();
    assert!(!world.kept_body.is_empty(), "export of {path} was empty");
}

// CFG-012 CFG-013 RED-033 RED-032 CLU-014 CLU-056 CLU-395 CLU-397 RED-043 RED-050 RED-051 RED-052 KEYPAD-057 KEYPAD-069 KEYPAD-135 KEYPAD-142 ROOM-046 ROOM-049 ROOM-092 NIGHT-078 NIGHT-047 ROOM-240 ROOM-241 CFG-014
#[when(regex = r#"^I export "([^"]+)" once it is stored and keep the body$"#)]
async fn export_once_stored_and_keep(world: &mut DaliWorld, path: String) {
    let stored = |world: &mut DaliWorld| {
        world.send_http_request("GET", &path, None, "");
        world.last_response().is_some_and(|response| response.status == 200)
    };
    wait_until(|| stored(world), TRANSITION_TIMEOUT);
    world.kept_body = world.last_response().expect("last response").body.clone();
}

// CFG-012 CFG-014
#[then(regex = r#"^the export of "([^"]+)" should be the kept body$"#)]
async fn export_is_kept_body(world: &mut DaliWorld, path: String) {
    world.send_http_request("GET", &path, None, "");
    let response = world.last_response().expect("last response");
    assert_eq!(response.status, 200, "export of {path} failed: {}", response.status);
    assert!(response.body == world.kept_body, "the stored slice moved under a refused import");
}

// CFG-009 CFG-010 CFG-011 CFG-013 CLU-014 CLU-056 CLU-397 KEYPAD-069 KEYPAD-135 KEYPAD-142 ROOM-020 ROOM-021 ROOM-022 NIGHT-074 NIGHT-078 ROOM-166 MASTER-013 ROOM-288
#[when(regex = r#"^I PUT the kept body to "([^"]+)"$"#)]
async fn put_kept_body(world: &mut DaliWorld, path: String) {
    let body = world.kept_body.clone();
    assert!(!body.is_empty(), "nothing was kept to import");
    world.send_http_request("PUT", &path, Some(&body), "application/octet-stream");
}

fn cluster_settings_an_earlier_firmware_stored() -> Vec<u8> {
    let slice = ClusterSettingsBeforeTombstonesSlice {
        enabled: false,
        cluster_name: "hall".to_owned(),
        node_number: 0,
        port: DEFAULT_CLUSTER_PORT,
        wire_same_as: None,
        forward_operator: true,
        forward_home_assistant: true,
        forward_hcl: true,
        forward_foreign_master: false,
        accept_all_lamps: false,
        send_all_lamps: false,
        accept_single_lamps: true,
        wire_protection: true,
        channels: Vec::new(),
        channel_generations: [0; CLUSTER_BLOCK],
        scenes: Vec::new(),
        scene_generations: [0; CLUSTER_BLOCK],
        share_input_events: true,
        forward_rules: true,
    };
    let envelope = PersistenceEnvelope::new(CLUSTER_SETTINGS_SLICE_VERSION, slice);
    encode_persistence_blob(&envelope).expect("the slice encodes")
}

// CLU-395
#[when(regex = r#"^I PUT cluster settings an earlier firmware stored with accept_single_lamps on to "([^"]+)"$"#)]
async fn put_earlier_cluster_settings(world: &mut DaliWorld, path: String) {
    let body = cluster_settings_an_earlier_firmware_stored();
    world.send_http_request("PUT", &path, Some(&body), "application/octet-stream");
}

// RED-050 RED-051 RED-053
#[then(regex = r#"^the JSON list "([^"]*)" at "([^"]+)" should eventually be (\[.*\])$"#)]
async fn json_list_eventually(world: &mut DaliWorld, pointer: String, path: String, expected: String) {
    let port = world.server_port();
    let expected: serde_json::Value = serde_json::from_str(&expected).expect("the step names a JSON list");
    let read = || fetch_json(port, &path).and_then(|json| json.pointer(&pointer).cloned());
    try_wait_until(|| read().as_ref() == Some(&expected), TRANSITION_TIMEOUT);
    assert_eq!(read(), Some(expected), "{path}{pointer}");
}

// RED-043 RED-050 RED-051 RED-052
#[when(regex = r#"^I PUT the kept buttons to "([^"]+)" with controllers' group (\d+)$"#)]
async fn put_buttons_with_a_new_group(world: &mut DaliWorld, path: String, group: u8) {
    let mut slice: PersistableButtonsSlice =
        decode_versioned_slice(&world.kept_body, BUTTONS_SLICE_VERSION).expect("the kept buttons decode");
    assert!(!slice.controllers_groups.is_empty(), "the kept buttons name no group to change");
    slice.controllers_groups.iter_mut().for_each(|row| row.group = group);
    let body = encode_persistence_blob(&PersistenceEnvelope::new(BUTTONS_SLICE_VERSION, slice)).expect("encodes");
    world.send_http_request("PUT", &path, Some(&body), "application/octet-stream");
    assert_eq!(world.last_response().expect("last response").status, 202, "the import of the buttons");
}

// RED-021 RED-023 RED-024 RED-030 SYS-255 SET-DALI-010 CLU-013 CLU-043 CLU-054 SYS-256
#[then(regex = r#"^the response header "([^"]+)" should be "([^"]*)"$"#)]
async fn response_header_is(world: &mut DaliWorld, name: String, expected: String) {
    let response = world.last_response().expect("last response");
    let wanted = name.to_lowercase();
    let found = response
        .headers
        .iter()
        .find(|(header, _)| *header == wanted)
        .map(|(_, value)| value.as_str());
    assert_eq!(
        found,
        Some(expected.as_str()),
        "header {name}: headers were {:?}",
        response.headers
    );
}

// RED-023 RED-024 RED-025 RED-030 RED-031 RED-033 SET-DALI-011 RED-034 SET-DALI-013 CLU-013 CLU-043 CLU-054 RED-038 KEYPAD-016 RED-047 KEYPAD-069 KEYPAD-135 ROOM-048 ROOM-053 ROOM-137 RULE-138
#[given("this controller has stood down")]
async fn controller_stands_down(world: &mut DaliWorld) {
    world.send_http_request(
        "PATCH",
        "/api/v1/settings/dali",
        Some(br#"{"application_active":false}"#),
        "application/json",
    );
    let status = world.last_response().expect("last response").status;
    assert_eq!(status, 200, "standing the controller down should succeed");
}

fn supervisor_ticks(port: u16) -> Option<(u64, u64)> {
    let json = fetch_json(port, "/api/v1/redundancy")?;
    let count = |pointer: &str| json.pointer(pointer).and_then(serde_json::Value::as_u64);
    Some((count("/arbitration/defended")?, count("/arbitration/worker_stale")?))
}

// RED-034
#[when("I note the supervisor's defended and stale ticks")]
async fn note_supervisor_ticks(world: &mut DaliWorld) {
    world.remembered_pair = supervisor_ticks(world.server_port());
    assert!(world.remembered_pair.is_some(), "/api/v1/redundancy has no arbitration tick counts");
}

// RED-034
#[then(regex = r"^the supervisor should eventually have defended (\d+) more ticks with no stale worker$")]
async fn supervisor_defended_more(world: &mut DaliWorld, more: u64) {
    let (defended, stale) = world.remembered_pair.expect("noted supervisor ticks");
    let port = world.server_port();
    try_wait_until(
        || supervisor_ticks(port).is_some_and(|(now, _)| now >= defended + more),
        SUPERVISOR_TICKS_TIMEOUT,
    );
    let found = supervisor_ticks(port);
    assert!(
        found.is_some_and(|(now, now_stale)| now >= defended + more && now_stale == stale),
        "(defended, worker_stale) went from {:?} to {found:?}, expected {more} more defended and no new stale",
        (defended, stale)
    );
}

const ARBITRATION_PROBE: [u8; 3] = [0xFF, 0xFE, 0x3D];

// RED-028
#[then("the standby's arbitration probe should eventually be sent at priority 5")]
async fn probe_eventually_at_priority_five(world: &mut DaliWorld) {
    let mock = world.dali_mock().clone();
    let probe_index = || {
        mock.lock()
            .expect("mock lock")
            .sent_frames24()
            .iter()
            .position(|frame| *frame == ARBITRATION_PROBE)
    };
    wait_until(|| probe_index().is_some(), TRANSITION_TIMEOUT);
    let index = probe_index().expect("the standby never put its probe on the wire");
    let settle_us = mock.lock().expect("mock lock").sent_frame24_settle_us();
    let claim = frame_claim(index, settle_us[index]);
    assert!(
        matches!(claim, FrameClaim::Priority(5) | FrameClaim::BusRelease),
        "the probe announced {claim:?}, not priority 5 (DiiA 351 §7)"
    );
}

// RED-031 RED-032 RED-033 RED-038
#[given("a peer controller is listening")]
async fn a_peer_is_listening(world: &mut DaliWorld) {
    world.peer = Some(FakePeerController::start());
}

// RED-031 RED-032 RED-033 RED-038
#[when(regex = r#"^I PATCH JSON (.+) to "/api/v1/settings/redundancy" naming the peer$"#)]
async fn patch_redundancy_naming_the_peer(world: &mut DaliWorld, json: String) {
    let mut body: serde_json::Value = serde_json::from_str(&json).expect("redundancy settings JSON");
    body["peer_url"] = serde_json::Value::String(world.peer().base_url());
    let bytes = body.to_string().into_bytes();
    world.send_http_request("PATCH", "/api/v1/settings/redundancy", Some(&bytes), "application/json");
}

// RED-031 RED-032
#[then(regex = r#"^the peer should eventually have received (\d+) "([^"]+)"$"#)]
async fn peer_eventually_received(world: &mut DaliWorld, count: usize, line: String) {
    let peer = world.peer();
    try_wait_until(|| peer.received(&line) >= count, PEER_WAKE_TIMEOUT);
    assert_eq!(peer.received(&line), count, "how often the peer received {line:?}");
}

// RED-032 RED-033
#[then(regex = r#"^the peer should have received (\d+) "([^"]+)" and no more for (\d+) ms$"#)]
async fn peer_received_no_more(world: &mut DaliWorld, count: usize, line: String, window_ms: u64) {
    let peer = world.peer();
    let held = remains_false_for(|| peer.received(&line) > count, Duration::from_millis(window_ms));
    let seen = peer.received(&line);
    assert!(held && seen == count, "the peer received {line:?} {seen} times, expected {count}");
}

fn saved_slices(world: &DaliWorld) -> Option<u64> {
    fetch_json(world.server_port(), "/api/v1/diagnostics")
        .and_then(|json| json.pointer(SAVED_SLICES_POINTER).and_then(serde_json::Value::as_u64))
}

// RED-032
#[when("I note how many slices this controller has saved")]
async fn note_saved_slices(world: &mut DaliWorld) {
    world.remembered_u64 = saved_slices(world);
    assert!(world.remembered_u64.is_some(), "diagnostics{SAVED_SLICES_POINTER} missing");
}

// RED-032
#[then("this controller should eventually have saved more slices than noted")]
async fn saved_more_slices(world: &mut DaliWorld) {
    let before = world.remembered_u64.expect("noted saved slices");
    let grew = try_wait_until(|| saved_slices(world).is_some_and(|n| n > before), PEER_WAKE_TIMEOUT);
    assert!(grew, "no slice was saved after {before}: {:?}", saved_slices(world));
}
