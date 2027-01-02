use std::thread;
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_domain::dali::commands::is_query_opcode;
use serde_json::Value;

use dali2rust_views::http::dali_command_body::{DaliCommandRequest, LevelRequest, RawFrameRequest};

use crate::steps::wire::{assert_frame_before, assert_nothing_between_frames};
use dali2rust_adapters::dali::transport::mock::{BusFrameSource, NO_HELD_SEND};
use dali2rust_test_support::wait_until;
use std::sync::atomic::Ordering;
use crate::DaliWorld;
use dali2rust_bus::BusConfig;

// BUS-013 BUS-014 BUS-016 CONT-001 SYS-247 DIAG-102 DIAG-104 DIAG-108 DIAG-112 DIAG-113 DIAG-114 DIAG-115 DIAG-117 DIAG-150 DIAG-031 SYS-001 SYS-002 SYS-003 SYS-004 SYS-005 SYS-007 SYS-011 SYS-012 SYS-017 DIAG-120 DIAG-121 DIAG-122 DIAG-130 DIAG-131 DIAG-132 DIAG-140 DIAG-400 DIAG-401 DIAG-404 STATS-003 STATS-010 WS-044 STATS-011
#[given(regex = r"a DALI mock transport with response (\d+)")]
async fn given_mock_transport_with_response(world: &mut DaliWorld, response: u64) {
    world.dali_mock().lock().unwrap().clear();
    world
        .dali_mock()
        .lock()
        .unwrap()
        .set_persistent_response(response as u8);
}

// DIAG-103 DIAG-109 DIAG-116 DIAG-152 DIAG-153 DIAG-213 GRP-030 GRP-063 GRP-070 GRP-072 OP-131 OP-133 SYS-006 SYS-018 SYS-210 SYS-211 SYS-213 SCN-083 SCN-084 SCN-085 SCN-086 SCN-087 SCN-088 DIAG-123 DIAG-133 DIAG-141 DIAG-210 DIAG-211 GRP-073 REG-030 REG-031 SCN-060 SCN-062 SCN-063 SCN-065 SCN-080 SCN-081 SCN-082 SCN-089 SCN-090 SCN-091 SCN-092 SCN-093 SYS-241 SYS-251 SYS-252 SYS-253 RULE-031 RULE-033 RULE-036 RULE-038 COMM-110 SCN-095 SCN-096 SCN-097 GRP-078 PD-304 VL-109 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-084 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-096 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-109 CLU-110 CLU-111 GRP-079 GRP-080 CLU-187 CLU-220 CLU-221 CLU-222 CLU-223 CLU-224 CLU-225 CLU-226 CLU-227 CLU-301 CLU-306 CLU-307 CLU-320 CLU-321 CLU-322 CLU-323 CLU-324 CLU-325 CLU-328 CLU-329 CLU-362 CLU-393 CLU-399 SYS-259 SYS-263 SYS-265 VL-104 RULE-124 GRP-081 GRP-082 SYS-272 CLU-440 CLU-441 CLU-446 CLU-442 CLU-443 CLU-444 CLU-445
#[given("a DALI mock transport with no response")]
async fn given_mock_transport_no_response(world: &mut DaliWorld) {
    world.dali_mock().lock().unwrap().clear();
}

// DIAG-408 DIAG-409
#[given(regex = r"^the DALI mock transport answers frame 0x([0-9A-Fa-f]{4}) with a violating backward frame$")]
async fn given_mock_answers_with_a_violating_frame(world: &mut DaliWorld, hex: String) {
    let frame = u16::from_str_radix(&hex, 16).expect("a 16-bit forward frame");
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.clear();
    mock.expect_forward_frame_corrupted_in_window(frame);
}

fn json_command_body(wire_address: u8, command: u8) -> Vec<u8> {
    serde_json::to_vec(&DaliCommandRequest { wire_address, command, repeat_count: 1 }).expect("a command body")
}

fn wire_for_address_command(address: u8, command: u8) -> u8 {
    let wire = address << 1;
    if is_query_opcode(command) {
        wire | 0x01
    } else {
        wire
    }
}

// CONT-001 SYS-247 DIAG-102 DIAG-103 DIAG-104 DIAG-108 DIAG-109 DIAG-112 DIAG-113 DIAG-114 DIAG-115 DIAG-116 DIAG-117 SYS-003 SYS-005 SYS-006 SYS-007 SYS-011 SYS-012 SYS-017 SYS-018 BUS-013 BUS-014 BUS-016 DIAG-141 DIAG-409
#[when(regex = r"I send a JSON DALI command with address (\d+) and command (\d+)")]
async fn send_dali_command(world: &mut DaliWorld, address: u64, command: u64) {
    let command = command as u8;
    let wire = wire_for_address_command(address as u8, command);
    let body = json_command_body(wire, command);
    world.send_http_request(
        "POST",
        "/api/v1/dali/command",
        Some(&body),
        "application/json",
    );
}

// DIAG-150 DIAG-152 DIAG-153 DIAG-210 DIAG-211 DIAG-212 DIAG-213 DIAG-400 DIAG-401 DIAG-407 DIAG-140 DIAG-151 SYS-248 DIAG-154
#[when(regex = r"I send a DALI command with wire_address (\d+) and command (\d+)")]
async fn send_dali_command_wire(world: &mut DaliWorld, wire_address: u64, command: u64) {
    let body = json_command_body(wire_address as u8, command as u8);
    world.send_http_request(
        "POST",
        "/api/v1/dali/command",
        Some(&body),
        "application/json",
    );
}

// DIAG-104
#[when("I send an invalid DALI command request")]
async fn send_invalid_dali_command(world: &mut DaliWorld) {
    world.send_http_request(
        "POST",
        "/api/v1/dali/command",
        Some(br#"{"bad":"json"}"#),
        "application/json",
    );
}

fn parse_json_response(world: &DaliWorld) -> Value {
    let resp = world.last_response().expect("no response");
    serde_json::from_slice(&resp.body).expect("failed to parse JSON response")
}

// BUS-014 DIAG-102 DIAG-103 DIAG-108 DIAG-109 DIAG-112 DIAG-113 DIAG-115 DIAG-116 DIAG-117 DIAG-151 DIAG-152 SYS-003 SYS-005 SYS-006 SYS-007 SYS-011 SYS-017 SYS-018 DIAG-140 DIAG-150 DIAG-154 DIAG-409
#[then(regex = r"the JSON DaliCommandResponse success should be (true|false)")]
async fn dali_response_success(world: &mut DaliWorld, expected: String) {
    let val = parse_json_response(world);
    let expected_bool = expected == "true";
    assert_eq!(
        val["success"].as_bool(),
        Some(expected_bool),
        "expected success={}, got {:?}",
        expected_bool,
        val["success"]
    );
}

// DIAG-115 DIAG-117 DIAG-407 DIAG-140 DIAG-409
#[then(regex = r"the JSON DaliCommandResponse backward_frame should be (\d+)")]
async fn dali_response_backward_frame(world: &mut DaliWorld, expected: u64) {
    let val = parse_json_response(world);
    assert_eq!(
        val["backward_frame"].as_u64(),
        Some(expected),
        "backward_frame mismatch"
    );
}

// GRP-073 SET-DALI-014 GRP-078 VL-109
#[then(regex = r"the DALI mock transport should have sent forward frame 0x([0-9a-fA-F]+)$")]
async fn dali_mock_sent_frame(world: &mut DaliWorld, hex: String) {
    let wanted = u16::from_str_radix(&hex, 16).expect("hex frame");
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    assert!(
        frames.contains(&wanted),
        "expected forward frame 0x{wanted:04X} on the wire, got {frames:04X?}"
    );
}

// DIAG-150
#[then(
    regex = r"the DALI mock transport should have sent forward frame 0x([0-9a-fA-F]+) before 0x([0-9a-fA-F]+)"
)]
async fn dali_mock_two_frames_order(world: &mut DaliWorld, first_hex: String, second_hex: String) {
    let first = u16::from_str_radix(&first_hex, 16).expect("first hex frame");
    let second = u16::from_str_radix(&second_hex, 16).expect("second hex frame");
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    assert_frame_before(&frames, first, second);
}

// DIAG-151
#[given(
    regex = r"^the extended frame 0x([0-9a-fA-F]+) after prelude 0x([0-9a-fA-F]+) collides once, then both go through$"
)]
async fn given_extended_frame_collides_once(
    world: &mut DaliWorld,
    frame_hex: String,
    prelude_hex: String,
) {
    let prelude = u16::from_str_radix(&prelude_hex, 16).expect("prelude hex frame");
    let extended = u16::from_str_radix(&frame_hex, 16).expect("extended hex frame");
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.clear();
    mock.expect_forward_frame(prelude);
    mock.expect_forward_frame_collision(extended);
    mock.expect_forward_frame(prelude);
    mock.expect_forward_frame(extended);
}

// DIAG-151 KEYPAD-134
#[then(
    regex = r"^the DALI mock transport should have sent exactly the forward frames ((?:0x[0-9a-fA-F]+ ?)+)$"
)]
async fn dali_mock_exact_frames(world: &mut DaliWorld, listed: String) {
    let wanted: Vec<u16> = listed
        .split_whitespace()
        .map(|hex| u16::from_str_radix(hex.trim_start_matches("0x"), 16).expect("hex frame"))
        .collect();
    let frames = world.dali_mock().lock().expect("mock lock").sent_frames();
    assert_eq!(frames, wanted, "forward frames on the wire");
}

// DIAG-152 DIAG-153 DIAG-213
#[then(
    regex = r"forward frame 0x([0-9a-fA-F]+) should be immediately followed by 0x([0-9a-fA-F]+)"
)]
async fn dali_mock_frames_adjacent(world: &mut DaliWorld, first_hex: String, second_hex: String) {
    let first = u16::from_str_radix(&first_hex, 16).expect("first hex frame");
    let second = u16::from_str_radix(&second_hex, 16).expect("second hex frame");
    let trace = world.dali_mock().lock().unwrap().bus_trace();
    assert_nothing_between_frames(&trace, first, second);
}

// DIAG-154
#[given(
    regex = r"^another master's frame 0x([0-9a-fA-F]+) lands between the halves of the first 0x([0-9a-fA-F]+) pair after prelude 0x([0-9a-fA-F]+)$"
)]
async fn given_foreign_frame_splits_first_pair(
    world: &mut DaliWorld,
    foreign_hex: String,
    frame_hex: String,
    prelude_hex: String,
) {
    let [foreign, frame, prelude] = [foreign_hex, frame_hex, prelude_hex]
        .map(|hex| u16::from_str_radix(&hex, 16).expect("hex frame"));
    let mock = world.dali_mock().lock().unwrap();
    mock.clear();
    mock.expect_forward_frame(prelude);
    mock.expect_forward_frame(frame);
    mock.expect_foreign_frame_before_next(foreign);
    for wire_frame in [frame, prelude, frame, frame] {
        mock.expect_forward_frame(wire_frame);
    }
}

// DIAG-154
#[then(regex = r"^the DALI bus should have carried ((?:(?:foreign )?0x[0-9a-fA-F]+ ?)+)$")]
async fn dali_bus_carried(world: &mut DaliWorld, trace: String) {
    let expected = expected_bus_trace(&trace);
    let carried = world.dali_mock().lock().unwrap().bus_trace();
    assert_eq!(carried, expected, "bus trace");
}

fn expected_bus_trace(trace: &str) -> Vec<(BusFrameSource, u16)> {
    let mut source = BusFrameSource::Ours;
    let mut expected = Vec::new();
    for token in trace.split_whitespace() {
        if token == "foreign" {
            source = BusFrameSource::Foreign;
            continue;
        }
        let hex = token.trim_start_matches("0x");
        expected.push((source, u16::from_str_radix(hex, 16).expect("hex frame")));
        source = BusFrameSource::Ours;
    }
    expected
}

// ADP-023 ADP-024 BUS-013 BUS-014 BUS-016 DIAG-112 DIAG-113 DIAG-114 DIAG-120 DIAG-123 DIAG-130 DIAG-133 DIAG-140 DIAG-141 DIAG-152 DIAG-153 DIAG-210 DIAG-211 DIAG-213 DIAG-400 DIAG-402 DIAG-403 DIAG-404 GRP-001 GRP-020 GRP-030 GRP-061 GRP-063 GRP-072 OP-100 PD-032 PD-033 PD-042 PD-043 PD-182 PD-187 PD-244 PD-255 SCN-001 SCN-010 SCN-020 SCN-030 SCN-040 SCN-041 SCN-046 SCN-050 SCN-061 SCN-063 SYS-003 SYS-005 SYS-006 SYS-007 SYS-212 SYS-213 SYS-214 SYS-215 VL-001 VL-010 WS-001 ADP-025 ADP-026 ADP-027 COMM-098 RULE-036 RULE-065 ADP-036 PD-275 PD-277 PD-280 RED-030 COMM-111 COMM-114 COMM-104 COMM-004 COMM-007 COMM-008 COMM-033 COMM-035 COMM-052 COMM-055 COMM-056 COMM-083 COMM-084 COMM-087 COMM-088 COMM-096 COMM-102 COMM-103 SYS-246 SET-DALI-010 SET-DALI-011 SET-DALI-014 GRP-078 PD-304 VL-109 MQTT-027 PD-303 PD-308 PD-313 CLU-077 CLU-079 CLU-080 CLU-086 CLU-087 CLU-098 GRP-080 CLU-222 CLU-224 CLU-225 CLU-227 CLU-393 PD-319 MQTT-054 MQTT-056 SYS-258 MQTT-059
#[then(regex = r"the DALI mock transport should have received (\d+) forward frame")]
async fn dali_mock_forward_frames(world: &mut DaliWorld, expected: u64) {
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    assert_eq!(
        frames.len(),
        expected as usize,
        "expected {} forward frames, got {}",
        expected,
        frames.len()
    );
}

// ADP-001 SYS-247 INP-075 RULE-003 RULE-005 RULE-007 RULE-008 RULE-009 RULE-089 CFG-008 CFG-011 INP-073 CLU-014 CLU-056 RULE-096 RULE-097 RULE-099 CLU-397 KEYPAD-052 GRP-083 MASTER-095 RULE-143
#[then(regex = r#"the response body should contain "([^"]+)""#)]
async fn response_body_contains(world: &mut DaliWorld, expected: String) {
    let resp = world.last_response().expect("no response");
    let body = String::from_utf8_lossy(&resp.body);
    assert!(
        body.contains(&expected),
        "response body should contain '{}', got: {}",
        expected,
        body
    );
}

// DIAG-212
#[given("a DALI mock transport that records timestamps")]
async fn given_timestamp_transport(world: &mut DaliWorld) {
    world.dali_mock().lock().unwrap().clear();
}

// DIAG-212 RULE-126
#[then(regex = r"forward frames (\d+) and (\d+) should be at least (\d+) milliseconds apart")]
async fn then_frames_apart(world: &mut DaliWorld, a: usize, b: usize, min_ms: u128) {
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    let gap_ms = world
        .dali_mock()
        .lock()
        .unwrap()
        .forward_frame_gap_ms(a, b)
        .unwrap_or_else(|| {
            panic!("no send timestamps for forward frames {a} and {b}; trace: {frames:?}")
        });
    assert!(
        gap_ms >= min_ms,
        "expected at least {min_ms} ms between forward frames {a} and {b}, got {gap_ms} ms \
         (frames: {frames:?})"
    );
}

// SYS-248 PD-038 COMM-090
#[given(regex = r"^a bus with confirmation timeout of (\d+) milliseconds$")]
async fn given_confirmation_timeout(world: &mut DaliWorld, timeout_ms: u64) {
    let config = BusConfig {
        confirmation_timeout_ms: timeout_ms,
        ..BusConfig::default()
    };
    world.restart_server_with_config(config);
}

// SYS-248 PD-038
#[then(regex = r"^the response arrives within (\d+) milliseconds$")]
async fn then_response_arrives_within(world: &mut DaliWorld, max_ms: u64) {
    assert!(
        world.last_response().is_some(),
        "expected a response but none was received"
    );
    let elapsed = world
        .last_request_elapsed()
        .expect("request timing was not recorded");
    assert!(
        elapsed <= Duration::from_millis(max_ms),
        "response took {} ms, expected within {} ms",
        elapsed.as_millis(),
        max_ms
    );
}

// SYS-247 SYS-248 PD-038 SYS-050 COMM-090 SCN-065 SCN-082 COMM-097 COMM-104 INP-098 INP-099 STATS-005 PD-306 PD-318 CLU-325 ROOM-131
#[given("the DALI transport blocks indefinitely")]
async fn given_transport_blocks(world: &mut DaliWorld) {
    world.dali_mock().lock().unwrap().block_next_send();
}

// PD-318 CLU-325 ROOM-130 ROOM-131
#[then("the DALI transport eventually holds an exchange")]
async fn then_transport_holds_an_exchange(world: &mut DaliWorld) {
    let held = world.held_send();
    wait_until(|| held.load(Ordering::Acquire) != NO_HELD_SEND, HELD_EXCHANGE_BUDGET);
}

const HELD_EXCHANGE_BUDGET: Duration = Duration::from_secs(5);

// SYS-230 SYS-231 SYS-232 SYS-233 SYS-234 PD-316 PD-317 GRP-083 ROOM-130
#[given(regex = r"^the DALI transport parks the next exchange for (\d+) milliseconds$")]
async fn given_transport_parks_for(world: &mut DaliWorld, ms: u64) {
    world.dali_mock().lock().unwrap().block_next_send_for(ms);
}

// SYS-050 SCN-065 COMM-097 COMM-104 INP-098 INP-099 STATS-005 PD-306 PD-318 CLU-325 ROOM-131
#[when("the DALI transport unblocks")]
async fn when_transport_unblocks(world: &mut DaliWorld) {
    world.release_held_send();
}

// DIAG-120 DIAG-121 DIAG-122 DIAG-123
#[when(regex = r"I send a JSON level command with wire_address (\d+) and level (\d+)")]
async fn send_json_level_command(world: &mut DaliWorld, wire_address: u64, level: u64) {
    let request = LevelRequest { wire_address: wire_address as u8, level: level as u8 };
    let body = serde_json::to_vec(&request).expect("a level body");
    world.send_http_request(
        "POST",
        "/api/v1/dali/level",
        Some(&body),
        "application/json",
    );
}

// DIAG-120 DIAG-121 DIAG-130 DIAG-131 DIAG-407 DIAG-408
#[then(regex = r"the JSON response success should be (true|false)")]
async fn json_response_success(world: &mut DaliWorld, expected: String) {
    let val = parse_json_response(world);
    let expected_bool = expected == "true";
    assert_eq!(
        val["success"].as_bool(),
        Some(expected_bool),
        "expected JSON success={}, got {:?}",
        expected_bool,
        val["success"]
    );
}

// DIAG-130 DIAG-131 DIAG-132 DIAG-133 DIAG-031 STATS-003 STATS-010 WS-044 DIAG-408 STATS-011
#[when(regex = r"I send a JSON raw command with frame (\d+) and expects_backward (true|false)")]
async fn send_json_raw_command(world: &mut DaliWorld, frame: u64, expects_backward: String) {
    let expects = expects_backward == "true";
    let body = serde_json::to_vec(&RawFrameRequest { frame: frame as u16, expects_backward: expects }).expect("a raw body");
    world.send_http_request("POST", "/api/v1/dali/raw", Some(&body), "application/json");
}

// SYS-249 SYS-250 DIAG-407
#[given(regex = r"the DALI transport responds with 0x([0-9a-fA-F]+)")]
async fn given_transport_responds_hex(world: &mut DaliWorld, hex: String) {
    let val = u8::from_str_radix(&hex, 16).expect("valid hex byte");
    world.dali_mock().lock().unwrap().clear();
    world
        .dali_mock()
        .lock()
        .unwrap()
        .set_persistent_response(val);
}

// DIAG-404
#[when("I send a DALI command with missing fields")]
async fn when_send_command_missing_fields(world: &mut DaliWorld) {
    world.send_http_request(
        "POST",
        "/api/v1/dali/command",
        Some(br#"{"wire_address":2}"#),
        "application/json",
    );
}

// SYS-050
#[when("I send a DALI command in background")]
async fn when_send_dali_command_background(world: &mut DaliWorld) {
    let body = json_command_body(2, 254);
    world.send_http_request_background(
        "POST",
        "/api/v1/dali/command",
        Some(&body),
        "application/json",
    );
}

// DIAG-402 POLICY-010 POLICY-011 PD-284 POLICY-006 POLICY-007 RED-022 RED-025 RED-027 RED-031 POLICY-017 POLICY-020 POLICY-023 RED-035 RED-049
#[when(regex = r#"I send a POST request to "([^"]+)" with empty body"#)]
async fn when_send_post_empty_body(world: &mut DaliWorld, path: String) {
    world.send_http_request("POST", &path, Some(b""), "");
}

// DIAG-401
#[then("the response content indicates failure")]
async fn then_response_indicates_failure(world: &mut DaliWorld) {
    let resp = world.last_response().expect("no response");
    let val: serde_json::Value = serde_json::from_slice(&resp.body).expect("parse JSON");
    let failure = match val.get("success").and_then(|v| v.as_bool()) {
        Some(false) => true,
        _ => val.get("error").and_then(|v| v.as_str()).is_some(),
    };
    assert!(failure, "expected failure indication, got {:?}", val);
}

// SYS-249
#[when(regex = r#"I send two POST requests to "([^"]+)" concurrently"#)]
async fn when_send_two_concurrent(world: &mut DaliWorld, path: String) {
    world.stored_responses.clear();
    let port = world.server_port;
    let p1 = path.clone();
    let body1 = json_command_body(3, 144);
    let body2 = json_command_body(3, 145);
    let h1 = thread::spawn(move || {
        DaliWorld::send_http_request_raw(port, "POST", &p1, Some(&body1), "application/json")
    });
    let h2 = thread::spawn(move || {
        DaliWorld::send_http_request_raw(port, "POST", &path, Some(&body2), "application/json")
    });
    world.stored_responses.push(h1.join().expect("thread 1"));
    world.stored_responses.push(h2.join().expect("thread 2"));
}

// SYS-249
#[then("both responses have status 200")]
async fn then_both_status_200(world: &mut DaliWorld) {
    assert_eq!(world.stored_responses.len(), 2);
    for (i, r) in world.stored_responses.iter().enumerate() {
        assert_eq!(
            r.status, 200,
            "response {}: expected 200, got {}",
            i, r.status
        );
    }
}

// SYS-249
#[then("both responses contain backward_frame 0x42")]
async fn then_both_backward_0x42(world: &mut DaliWorld) {
    assert_eq!(world.stored_responses.len(), 2);
    for (i, r) in world.stored_responses.iter().enumerate() {
        let val: serde_json::Value = serde_json::from_slice(&r.body)
            .unwrap_or_else(|_| panic!("response {}: parse JSON", i));
        assert_eq!(
            val["backward_frame"].as_u64(),
            Some(0x42),
            "response {}: expected backward_frame 0x42, got {:?}",
            i,
            val["backward_frame"]
        );
    }
}

// SYS-250
#[when("I send 5 DALI commands in sequence without delay")]
async fn when_send_5_commands(world: &mut DaliWorld) {
    world.stored_responses.clear();
    let body = json_command_body(2, 200);
    for _ in 0..5 {
        let resp = DaliWorld::send_http_request_raw(
            world.server_port,
            "POST",
            "/api/v1/dali/command",
            Some(&body),
            "application/json",
        );
        world.stored_responses.push(resp);
    }
}

// SYS-250
#[then("all 5 responses have status 200")]
async fn then_all_5_status_200(world: &mut DaliWorld) {
    assert_eq!(world.stored_responses.len(), 5);
    for (i, r) in world.stored_responses.iter().enumerate() {
        assert_eq!(
            r.status, 200,
            "response {}: expected 200, got {}",
            i, r.status
        );
    }
}

fn diagnostics_snapshot(world: &mut DaliWorld) -> Value {
    super::get_json(world, "/api/v1/diagnostics")
}

// DIAG-030
#[then("the JSON response should have the diagnostics blocks")]
async fn diagnostics_blocks_present(world: &mut DaliWorld) {
    let resp = world.last_response().expect("no response");
    let val: Value = serde_json::from_slice(&resp.body).expect("JSON body");
    for block in [
        "uptime_ms",
        "bus",
        "confirmation_bridge",
        "dali_worker",
        "dali_wire",
        "sniffer_translator",
        "rules",
        "projector",
        "apply_orchestrator",
        "operations",
        "registry",
        "persistence",
        "phy_sniffer",
        "hcl",
        "poller",
        "websocket",
        "mqtt",
    ] {
        assert!(val.get(block).is_some(), "missing diagnostics block {block}");
    }
    assert!(
        val["bus"]["commands"]["publish_queued"].is_u64(),
        "bus.commands.publish_queued must be a number"
    );
}

// DIAG-033
#[then("the diagnostics wire block should carry the occupancy figures")]
async fn diagnostics_wire_occupancy_present(world: &mut DaliWorld) {
    let resp = world.last_response().expect("no response");
    let val: Value = serde_json::from_slice(&resp.body).expect("JSON body");
    let wire = &val["dali_wire"];
    for tick in ["wire_ticks_total", "wire_ticks_active", "wire_ticks_tx"] {
        assert!(wire[tick].is_u64(), "dali_wire.{tick} must be a number: {wire}");
    }
    let load = wire["load_permille"].as_u64().expect("load_permille");
    let own = wire["load_own_permille"].as_u64().expect("load_own_permille");
    assert!(load <= 1000, "load_permille out of range: {load}");
    assert!(own <= load, "own share {own} exceeds total load {load}");
}

// DIAG-031
#[given("I remember the diagnostics bus commands queued total")]
async fn remember_bus_commands_queued(world: &mut DaliWorld) {
    let snapshot = diagnostics_snapshot(world);
    world.remembered_u64 = snapshot["bus"]["commands"]["publish_queued"].as_u64();
    assert!(world.remembered_u64.is_some(), "publish_queued missing");
}

// DIAG-031
#[then("the diagnostics bus commands queued total should have increased")]
async fn bus_commands_queued_increased(world: &mut DaliWorld) {
    let before = world.remembered_u64.expect("remembered queued total");
    let snapshot = diagnostics_snapshot(world);
    let now = snapshot["bus"]["commands"]["publish_queued"]
        .as_u64()
        .expect("publish_queued");
    assert!(
        now > before,
        "expected bus.commands.publish_queued to grow: before={before} now={now}"
    );
}

// PERS-005
#[then(regex = r"^the diagnostics persistence flush total should settle at exactly (\d+)$")]
async fn diagnostics_flush_total_settles(world: &mut DaliWorld, expected: u64) {
    let mut last: Option<u64> = None;
    let mut settled: u64 = 0;
    dali2rust_test_support::wait_until(
        || {
            let now = diagnostics_snapshot(world)["persistence"]["flush_success_total"].as_u64();
            let done = now.is_some() && now == last;
            last = now;
            if done {
                settled = now.expect("settled total");
            }
            done
        },
        Duration::from_secs(2),
    );
    assert_eq!(
        settled, expected,
        "flush_success_total settled at the wrong count"
    );
}

// DIAG-032
#[given("I remember the diagnostics uptime")]
async fn remember_diagnostics_uptime(world: &mut DaliWorld) {
    let snapshot = diagnostics_snapshot(world);
    world.remembered_u64 = snapshot["uptime_ms"].as_u64();
    assert!(world.remembered_u64.is_some(), "uptime_ms missing");
}

// DIAG-032
#[then("the diagnostics uptime should not decrease")]
async fn diagnostics_uptime_monotonic(world: &mut DaliWorld) {
    let before = world.remembered_u64.expect("remembered uptime");
    let resp = world.last_response().expect("no response");
    let val: Value = serde_json::from_slice(&resp.body).expect("JSON body");
    let now = val["uptime_ms"].as_u64().expect("uptime_ms");
    assert!(
        now >= before,
        "uptime went backwards: before={before} now={now}"
    );
}

// COMM-004 COMM-008 COMM-052 COMM-056 COMM-114 INP-001 INP-002 INP-003 INP-004 INP-005 OP-100 PD-042 PD-043 PD-255 RULE-020 RULE-021 RULE-023 SYS-230 SYS-231 SYS-232 SYS-233 SYS-235 SYS-236 SYS-238 SYS-239 SYS-240 COMM-098 RULE-027 RULE-031 RULE-032 RULE-036 RULE-060 RULE-061 RULE-062 RULE-065 RULE-066 RULE-080 RULE-081 RULE-083 RULE-084 PD-275 COMM-111 COMM-104 HCL-077 INP-006 INP-010 INP-011 INP-012 INP-013 INP-016 INP-017 INP-018 INP-019 INP-030 INP-031 INP-032 INP-082 INP-083 INP-084 INP-085 INP-086 INP-087 INP-088 INP-089 INP-090 INP-091 INP-092 INP-093 INP-094 INP-095 INP-096 INP-097 INP-098 INP-099 RULE-092 RULE-093 RULE-094 RULE-095 INP-100 PD-313 PD-316 PD-317 RULE-098 INP-110 INP-111 INP-112 INP-113 INP-114 INP-115 INP-116 INP-117 INP-118 INP-123 INP-124 INP-125 INP-126 INP-127 INP-128 INP-129 INP-130 INP-131 INP-132 PD-319 INP-133 KEYPAD-050 KEYPAD-051 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-063 KEYPAD-065 KEYPAD-069 KEYPAD-053 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-084 KEYPAD-085 KEYPAD-134 KEYPAD-135 RULE-103 RULE-104 RULE-105 RULE-106 RULE-107 RULE-108 RULE-113 RULE-115 RULE-116 RULE-118 RULE-119 RULE-120 RULE-121 RULE-122 RULE-123 RULE-126 RULE-127 RULE-128 RULE-129 RULE-130 RULE-132 RULE-133 RULE-134 RULE-135 RULE-136 KEYPAD-140 KEYPAD-141 KEYPAD-142 ROOM-030 ROOM-032 ROOM-033 ROOM-035 ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-048 ROOM-061 ROOM-064 ROOM-080 ROOM-090 ROOM-050 ROOM-053 ROOM-089 ROOM-051 ROOM-056 ROOM-068 NIGHT-001 NIGHT-002 NIGHT-004 NIGHT-006 NIGHT-031 ROOM-107 ROOM-110 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-178 ROOM-179 ROOM-181 ROOM-182 ROOM-186 ROOM-188 ROOM-190 ROOM-191 ROOM-193 ROOM-195 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-230 ROOM-231 ROOM-232 ROOM-234 ROOM-235 ROOM-238 ROOM-239 ROOM-248 MASTER-020 MASTER-021 MASTER-023 MASTER-026 MASTER-030 MASTER-033 MASTER-035 MASTER-038 MASTER-053 MASTER-054 MASTER-041 MASTER-042 MASTER-064 MASTER-047 MASTER-048 MASTER-066 MASTER-092 MASTER-075 ROOM-250 ROOM-251 ROOM-252 ROOM-253 ROOM-254 ROOM-255 ROOM-256 ROOM-257 ROOM-258 ROOM-259 ROOM-260 ROOM-261 ROOM-262 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-278 ROOM-279 ROOM-289 ROOM-295 ROOM-296 ROOM-297 ROOM-298 ROOM-299 ROOM-286 ROOM-213 RULE-142
#[given("the DALI mock transport trace is cleared")]
async fn given_mock_trace_cleared(world: &mut DaliWorld) {
    world.dali_mock().lock().expect("mock lock").clear();
}

// PD-316 PD-317
#[then(regex = r#"^the forward frame "([0-9A-Fa-f]{4})" should have reached the wire (\d+) times$"#)]
async fn then_forward_frame_reached_the_wire(world: &mut DaliWorld, hex: String, times: usize) {
    let expected = u16::from_str_radix(&hex, 16).expect("a 16-bit forward frame in hex");
    let frames = world.dali_mock().lock().expect("mock lock").sent_frames();
    let seen = frames.iter().filter(|frame| **frame == expected).count();
    assert_eq!(
        seen, times,
        "forward frame 0x{expected:04X} reached the wire {seen} times, not {times}: {frames:04X?}"
    );
}

fn assert_no_script_errors(world: &DaliWorld) {
    let mock = world.dali_mock().lock().expect("mock lock");
    assert_eq!(
        mock.scripted_exchanges_remaining(),
        0,
        "scripted exchanges remain: {:?}",
        mock.sent_frames()
    );
    assert_eq!(mock.script_error(), None, "unexpected mock script error");
}

// GRP-066 PD-030 PD-034 PD-040 PD-102 PD-103 PD-104 PD-105 PD-106 PD-107 PD-150 PD-155 PD-156 PD-157 PD-158 PD-159 PD-163 VL-020 VL-054 PD-169 MQTT-012 MQTT-017 PD-181 PD-183 PD-184 PD-185 PD-186 PD-188 SCN-083 SCN-084 SCN-085 COMM-010 COMM-034 COMM-038 COMM-080 COMM-081 COMM-092 PD-037 PD-164 PD-165 PD-166 PD-167 PD-168 PD-170 PD-171 PD-189 PD-190 PD-191 PD-194 PD-195 PD-196 PD-197 PD-198 PD-199 PD-240 PD-241 PD-242 PD-243 PD-250 PD-251 PD-252 PD-253 PD-254 SCN-060 SCN-092 SCN-093 SYS-234 PD-267 PD-268 POLICY-010 POLICY-011 COMM-099 PD-271 COMM-100 COMM-101 PD-272 PD-273 RULE-030 PD-285 COMM-110 SCN-095 SCN-096 SCN-097 PD-256 PD-257 PD-258 PD-269 PD-270 POLICY-007 PD-286 PD-287 PD-288 PD-289 PD-290 PD-291 PD-292 PD-293 PD-294 PD-295 PD-296 PD-297 PD-298 PD-299 POLICY-017 POLICY-018 POLICY-023 PD-300 PD-301 PD-302 PD-303 PD-305 PD-306 PD-307 PD-309 PD-310 PD-311 PD-312 PD-314 PD-315 DIAG-151 DIAG-154 SYS-266
#[then("all scripted DALI exchanges should be consumed without errors")]
async fn then_all_scripted_exchanges_consumed(world: &mut DaliWorld) {
    assert_no_script_errors(world);
}
