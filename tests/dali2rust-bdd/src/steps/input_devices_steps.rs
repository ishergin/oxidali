use std::time::Duration;

use cucumber::{then, when};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command};
use dali2rust_platform::dali::TransferOutcome;
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::{remains_false_for, try_wait_until, wait_until};
use serde_json::Value;

use crate::steps::polling::fetch_json;
use crate::steps::wire::{priorities_of, priority_of_settle_us, RELEASE};
use crate::DaliWorld;

const TRANSLATE_TIMEOUT: Duration = Duration::from_secs(2);

fn parse_hex_byte(text: &str) -> u8 {
    u8::from_str_radix(text, 16).unwrap_or_else(|_| panic!("not a hex byte: {text}"))
}

fn translator_counter(world: &DaliWorld, name: &str) -> Option<u64> {
    fetch_json(world.server_port(), "/api/v1/diagnostics")?
        .pointer(&format!("/sniffer_translator/{name}"))
        .and_then(Value::as_u64)
}

// INP-001 INP-002 INP-003 INP-004 INP-005 RULE-020 RULE-023 INP-006 MQTT-025 RULE-092 INP-100 INP-101 INP-102 INP-103 INP-104 CLU-240 CLU-241 CLU-242 CLU-243 CLU-244 CLU-245 CLU-250 RULE-101 MQTT-035 MQTT-049 RULE-102 MQTT-055 INP-133 KEYPAD-022 KEYPAD-023 KEYPAD-050 KEYPAD-051 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-063 KEYPAD-065 KEYPAD-069 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-085 KEYPAD-134 KEYPAD-135 KEYPAD-136 RULE-103 RULE-104 RULE-105 RULE-135 KEYPAD-140 KEYPAD-141 KEYPAD-142 RULE-142
#[when(regex = r"^a 24-bit input event frame ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) is observed on the bus$")]
async fn when_forward24_observed(world: &mut DaliWorld, b0: String, b1: String, b2: String) {
    inject_forward24(world, [&b0, &b1, &b2]);
}

// SET-DALI-007 SET-DALI-008 SET-DALI-009 SET-DALI-012 SET-DALI-013 SET-DALI-014 SET-DALI-015 SET-DALI-019 SET-DALI-020 RED-037 SET-DALI-021 SET-DALI-022 SET-DALI-024 KEYPAD-019 RED-048
#[when(regex = r"^a 24-bit frame ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) is observed on the bus$")]
async fn when_bus_unit_frame_observed(world: &mut DaliWorld, b0: String, b1: String, b2: String) {
    inject_forward24(world, [&b0, &b1, &b2]);
}

// SET-DALI-024
#[when("another controller sends IDENTIFY DEVICE to every unit")]
async fn when_another_controller_identifies_every_unit(world: &mut DaliWorld) {
    let command = Device103Command::IdentifyDevice;
    assert!(command.metadata().send_twice, "{command:?} is a send-twice command");
    let bytes = command.frame(Device103Address::Broadcast).as_bytes();
    inject_bytes(world, bytes);
    inject_bytes(world, bytes);
}

// SET-DALI-010 SET-DALI-011 SET-DALI-023 WS-060 KEYPAD-017
#[when(regex = r"^another controller sends (START|STOP) QUIESCENT MODE to every unit$")]
async fn when_another_controller_sends_quiescent_mode(world: &mut DaliWorld, verb: String) {
    let command = match verb.as_str() {
        "START" => Device103Command::StartQuiescentMode,
        _ => Device103Command::StopQuiescentMode,
    };
    assert!(command.metadata().send_twice, "{command:?} is a send-twice command");
    let bytes = command.frame(Device103Address::Broadcast).as_bytes();
    inject_bytes(world, bytes);
    inject_bytes(world, bytes);
}

// WS-064
#[when(regex = r"^a 32-bit frame ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) is observed on the bus$")]
async fn when_forward32_observed(world: &mut DaliWorld, b0: String, b1: String, b2: String, b3: String) {
    let bytes = [b0, b1, b2, b3].map(|text| parse_hex_byte(&text));
    let injected = world.dali_mock().lock().expect("mock lock").inject_forward32(bytes);
    assert!(injected, "sniffer seam not attached or channel full");
}

// RED-050
#[then(regex = r"^the 24-bit query ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) should eventually be (answered with ([0-9A-Fa-f]{2})|left unanswered) by this controller$")]
async fn then_this_controller_answers(world: &mut DaliWorld, b0: String, b1: String, b2: String, _said: String, answer: String) {
    let query = [&b0, &b1, &b2].map(|text| parse_hex_byte(text));
    let expected = (!answer.is_empty()).then(|| parse_hex_byte(&answer));
    let given = || world.dali_mock().lock().expect("mock lock").answer_to(query);
    try_wait_until(|| given() == expected, TRANSLATE_TIMEOUT);
    assert_eq!(given(), expected, "{b0} {b1} {b2}");
}

fn inject_forward24(world: &DaliWorld, text: [&str; 3]) {
    inject_bytes(world, text.map(parse_hex_byte));
}

fn inject_bytes(world: &DaliWorld, bytes: [u8; 3]) {
    let injected = world
        .dali_mock()
        .lock()
        .expect("mock lock")
        .inject_observed_frame(bytes, ObservedRawFrameKind::Forward24);
    assert!(injected, "sniffer seam not attached or channel full");
}

// INP-001 INP-002 INP-003 INP-004 INP-005 RULE-020 INP-006 INP-103 WS-064
#[then(regex = r"^diagnostics sniffer_translator ([a-z_0-9]+) should be at least (\d+)$")]
async fn then_translator_counter_at_least(world: &mut DaliWorld, name: String, expected: u64) {
    wait_until(
        || translator_counter(world, &name).is_some_and(|value| value >= expected),
        TRANSLATE_TIMEOUT,
    );
}

// INP-001 INP-003 INP-004 INP-006 INP-103
#[then(regex = r"^diagnostics sniffer_translator ([a-z_0-9]+) should be (\d+)$")]
async fn then_translator_counter_is(world: &mut DaliWorld, name: String, expected: u64) {
    let actual = translator_counter(world, &name);
    assert_eq!(
        actual,
        Some(expected),
        "sniffer_translator.{name} should be {expected}"
    );
}

// INP-005 RULE-021 RULE-023 RULE-027 RULE-032 RULE-081 RULE-084 RULE-098 CLU-322 KEYPAD-059 KEYPAD-063
#[then("the mock transport should have sent no frames")]
async fn then_no_frames_sent(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    assert!(
        guard.sent_frames().is_empty(),
        "nothing in this scenario may put a frame on the wire: {:?}",
        guard.sent_frames()
    );
    assert!(
        guard.sent_frames24().is_empty(),
        "and that includes 24-bit frames"
    );
}

use cucumber::given;
use crate::steps::polling::wait_for_operation_status;

const PROJECT_TIMEOUT: Duration = Duration::from_secs(3);

fn seed_scan_with_feedback(
    world: &mut DaliWorld,
    types: &str,
    probe_opcode: u8,
    capability: u8,
    colour_capability: Option<u8>,
) {
    let types: Vec<u8> = types
        .split(',')
        .map(|t| t.trim().parse().expect("instance type byte"))
        .collect();
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.enqueue_response(u8::try_from(types.len()).expect("count"));
    for t in &types {
        guard.enqueue_response(*t);
    }
    for instance in 0..u8::try_from(types.len()).expect("count") {
        let feature = 0x20 | instance;
        guard.script_frame24_answer([0x01, feature, probe_opcode], capability);
        if let Some(colour) = colour_capability {
            guard.script_frame24_answer([0x01, feature, 0x46], colour);
        }
    }
}

// INP-018 INP-110 INP-111 INP-112 INP-113 INP-115 INP-116 INP-114 INP-118
#[given(regex = r#"^the mock bus answers a control-device scan with a device at address 0 holding instance types "([0-9,]+)" declaring capabilities ([0-9A-Fa-f]{2}) status ([0-9A-Fa-f]{2}) version ([0-9A-Fa-f]{2})$"#)]
async fn given_scan_with_declarations(
    world: &mut DaliWorld,
    types: String,
    capabilities: String,
    status: String,
    version: String,
) {
    let types: Vec<u8> = types
        .split(',')
        .map(|t| t.trim().parse().expect("instance type byte"))
        .collect();
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.enqueue_response(u8::try_from(types.len()).expect("count"));
    for t in &types {
        guard.enqueue_response(*t);
    }
    guard.script_frame24_answer([0x01, 0xFE, 0x46], parse_hex_byte(&capabilities));
    guard.script_frame24_answer([0x01, 0xFE, 0x30], parse_hex_byte(&status));
    guard.script_frame24_answer([0x01, 0xFE, 0x34], parse_hex_byte(&version));
}

// INP-070 INP-071 INP-072 INP-079 INP-080 INP-081 INP-089 INP-094
#[given(regex = r#"^the mock bus answers a control-device scan with a device at address 0 holding instance types "([0-9,]+)" and a corrected-map feedback answering capability ([0-9A-Fa-f]{2}) and colour capability ([0-9A-Fa-f]{2})$"#)]
async fn given_scan_with_corrected_feedback(
    world: &mut DaliWorld,
    types: String,
    capability: String,
    colour: String,
) {
    seed_scan_with_feedback(
        world,
        &types,
        0x4F,
        parse_hex_byte(&capability),
        Some(parse_hex_byte(&colour)),
    );
}

// INP-073
#[given(regex = r#"^the mock bus answers a control-device scan with a device at address 0 holding instance types "([0-9,]+)" and an ed1-map feedback answering capability ([0-9A-Fa-f]{2})$"#)]
async fn given_scan_with_ed1_feedback(world: &mut DaliWorld, types: String, capability: String) {
    seed_scan_with_feedback(world, &types, 0x2F, parse_hex_byte(&capability), None);
}

// INP-019 INP-070 INP-071 INP-076 INP-077 INP-079 INP-080 INP-081 RULE-020 RULE-023 INP-095 INP-096 INP-097 INP-084 INP-085 RED-027 RULE-092 INP-104 INP-105 INP-106 INP-107 INP-109 RULE-101 INP-110 INP-111 INP-114 INP-113 INP-123 INP-124 INP-125 INP-126 INP-127 INP-128 INP-119 INP-120 INP-122 INP-123 INP-127 INP-128 INP-131 INP-121 INP-131 RULE-102 RED-039 RED-040 RED-041 RED-042 RED-043 RED-045 RED-046 RED-048 RED-049 RED-052 RED-053 KEYPAD-069 KEYPAD-135 RULE-103 RULE-104 RULE-125 ROOM-048 RULE-142
#[when(regex = r#"^the mock bus answers 24-bit query "([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2})" with "([0-9A-Fa-f]{2})"$"#)]
#[given(regex = r#"^the mock bus answers 24-bit query "([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2})" with "([0-9A-Fa-f]{2})"$"#)]
async fn given_frame24_answer(
    world: &mut DaliWorld,
    b0: String,
    b1: String,
    b2: String,
    answer: String,
) {
    world.dali_mock().lock().expect("mock lock").script_frame24_answer(
        [
            parse_hex_byte(&b0),
            parse_hex_byte(&b1),
            parse_hex_byte(&b2),
        ],
        parse_hex_byte(&answer),
    );
}

// INP-113 INP-114 INP-109 INP-120 INP-121 INP-122 INP-126 RED-042 KEYPAD-012 KEYPAD-011 KEYPAD-016 KEYPAD-018 KEYPAD-019 KEYPAD-023 KEYPAD-024 KEYPAD-032 KEYPAD-033 KEYPAD-035 KEYPAD-036 KEYPAD-037 KEYPAD-040 KEYPAD-041 BTN-075 BTN-077 BTN-078 BTN-080 RED-039 RED-040 RED-041 RED-043 RED-044 RED-045 RED-046 RED-047 RED-048 RED-049 RED-050 RED-051 RED-052 RED-053 KEYPAD-052 KEYPAD-067 KEYPAD-069 KEYPAD-070 KEYPAD-071 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-110 KEYPAD-112 KEYPAD-119 KEYPAD-109 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-131 KEYPAD-132 KEYPAD-134 KEYPAD-135 KEYPAD-137 RED-087 RED-089 RED-088 RED-091 RED-092 RED-095 RED-096 BTN-082 BTN-083 BTN-084 KEYPAD-138 KEYPAD-142 KEYPAD-143 ROOM-023 ROOM-026 ROOM-042 ROOM-043 ROOM-060 ROOM-062 ROOM-063 ROOM-067 ROOM-080 ROOM-081 ROOM-083 ROOM-084 ROOM-051 ROOM-069 ROOM-070 ROOM-086 ROOM-087 ROOM-089 ROOM-095 NIGHT-075 NIGHT-085 ROOM-108 MASTER-070 MASTER-071 MASTER-072 MASTER-073 MASTER-074
#[then(regex = r#"^the JSON pointer "([^"]*)" at "([^"]+)" should eventually be (null|\d+)$"#)]
async fn then_pointer_eventually_is(world: &mut DaliWorld, pointer: String, path: String, expected: String) {
    let expected: serde_json::Value = serde_json::from_str(&expected).expect("a JSON scalar");
    let port = world.server_port();
    let read = || fetch_json(port, &path).and_then(|json| json.pointer(&pointer).cloned());
    wait_until(|| read().as_ref() == Some(&expected), PROJECT_TIMEOUT);
    assert_eq!(read(), Some(expected), "{path}{pointer}");
}

// INP-114 INP-118 RED-040 RED-046 RED-048 RED-053 KEYPAD-069 KEYPAD-135 ROOM-048
#[when(regex = r#"^the mock bus no longer answers 24-bit query "([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2}) ([0-9A-Fa-f]{2})"$"#)]
async fn when_frame24_answer_removed(world: &mut DaliWorld, b0: String, b1: String, b2: String) {
    let frame = [parse_hex_byte(&b0), parse_hex_byte(&b1), parse_hex_byte(&b2)];
    world.dali_mock().lock().expect("mock lock").unscript_frame24_answer(frame);
}

// INP-019 INP-070 INP-071 INP-076 INP-079 INP-095 INP-097 INP-084 INP-085 INP-110 INP-111 INP-123 INP-124 INP-127 BTN-076 BTN-079 KEYPAD-070
#[when(regex = r#"^I (PATCH|POST) JSON (.+?) to "([^"]+)" and the operation succeeds$"#)]
async fn when_write_and_operation_succeeds(world: &mut DaliWorld, method: String, body: String, path: String) {
    let before = fetch_json(world.server_port(), &detail_path_of(&path)).map(|v| v.to_string());
    world.send_http_request(&method, &path, Some(body.as_bytes()), "application/json");
    let status = world.last_response().expect("no response").status;
    assert_eq!(status, 202, "a wire-bound write answers 202 + operation");
    wait_for_operation_status(world, "succeeded");
    let port = world.server_port();
    let detail = detail_path_of(&path);
    wait_until(
        || fetch_json(port, &detail).map(|v| v.to_string()) != before,
        PROJECT_TIMEOUT,
    );
}

fn detail_path_of(patch_path: &str) -> String {
    ["/instances/", "/application-controller", "/manual-config"]
        .iter()
        .find_map(|tail| patch_path.find(tail))
        .map_or_else(|| patch_path.to_string(), |cut| patch_path[..cut].to_string())
}

// INP-019 INP-070 INP-076 INP-095 INP-096 INP-097 INP-084 RED-027 RED-035 INP-110 INP-111 INP-112 INP-113 INP-114 INP-118 INP-123 INP-124 INP-125 INP-127 INP-128 INP-126 INP-131
#[then(regex = r#"^the mock transport 24-bit trace should be exactly "([0-9A-Fa-f ,]+)"$"#)]
async fn then_frames24_trace_exactly(world: &mut DaliWorld, trace: String) {
    let expected = parse_frames24(&trace);
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert_eq!(
        sent, expected,
        "the wire order IS the contract: DTR proof, send-twice pair, read-back"
    );
}

// RULE-065 RULE-066 SET-DALI-012 SET-DALI-013 SET-DALI-014 KEYPAD-011 KEYPAD-016 KEYPAD-017 KEYPAD-020 KEYPAD-023 RULE-125
#[then(regex = r#"^the mock transport 24-bit trace should eventually be exactly "([0-9A-Fa-f ,]+)"$"#)]
async fn then_frames24_trace_eventually_exactly(world: &mut DaliWorld, trace: String) {
    let expected = parse_frames24(&trace);
    let mock = world.dali_mock().clone();
    let sent = || mock.lock().expect("mock lock").sent_frames24();
    wait_until(|| sent().len() >= expected.len(), PROJECT_TIMEOUT);
    assert_eq!(sent(), expected, "the frames, their address bytes and their order are the contract");
}

// SET-DALI-015 SET-DALI-017
#[then(regex = r#"^the mock transport 24-bit trace should be exactly "([0-9A-Fa-f ,]+)" within (\d+) ms$"#)]
async fn then_frames24_trace_exactly_within(world: &mut DaliWorld, trace: String, deadline_ms: u64) {
    let expected = parse_frames24(&trace);
    let mock = world.dali_mock().clone();
    let sent = || mock.lock().expect("mock lock").sent_frames24();
    wait_until(|| sent().len() >= expected.len(), Duration::from_millis(deadline_ms));
    assert_eq!(sent(), expected, "the frames, their address bytes and their order are the contract");
}

// SET-DALI-015 SET-DALI-016 KEYPAD-011 KEYPAD-016 KEYPAD-014 KEYPAD-023
#[then(regex = r#"^the mock transport 24-bit trace should stay exactly "([0-9A-Fa-f ,]*)" for (\d+) ms$"#)]
async fn then_frames24_trace_stays_exactly(world: &mut DaliWorld, trace: String, window_ms: u64) {
    let expected = parse_frames24(&trace);
    let mock = world.dali_mock().clone();
    let sent = || mock.lock().expect("mock lock").sent_frames24();
    let held = remains_false_for(|| sent() != expected, Duration::from_millis(window_ms));
    assert!(held, "the 24-bit trace left {expected:02X?} inside {window_ms} ms: {:02X?}", sent());
}

fn parse_frames24(trace: &str) -> Vec<[u8; 3]> {
    trace
        .split(',')
        .filter(|frame| !frame.trim().is_empty())
        .map(|frame| {
            let bytes: Vec<u8> = frame.split_whitespace().map(parse_hex_byte).collect();
            <[u8; 3]>::try_from(bytes).expect("three bytes per frame")
        })
        .collect()
}

// INP-108 INP-109 INP-121 KEYPAD-042
#[then(regex = r#"^the mock transport 24-bit trace should include "([0-9A-Fa-f ]+)"$"#)]
async fn then_frames24_include(world: &mut DaliWorld, frame: String) {
    let expected = parse_frames24(&frame);
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert!(expected.iter().all(|f| sent.contains(f)), "{expected:02X?} missing from {sent:02X?}");
}

// INP-108 INP-105 INP-121 KEYPAD-041
#[then(regex = r#"^the mock transport 24-bit trace should not include "([0-9A-Fa-f ]+)"$"#)]
async fn then_frames24_exclude(world: &mut DaliWorld, frame: String) {
    let unexpected = parse_frames24(&frame);
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert!(!unexpected.iter().any(|f| sent.contains(f)), "{unexpected:02X?} sent in {sent:02X?}");
}

// INP-083
#[then(regex = r#"^the mock transport 24-bit trace should begin with "([0-9A-Fa-f ,]+)"$"#)]
async fn then_frames24_trace_begins_with(world: &mut DaliWorld, trace: String) {
    let expected = parse_frames24(&trace);
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert!(
        sent.starts_with(&expected),
        "the trace must begin with {expected:02X?} — the frame the wire refused, sent again — got {sent:02X?}"
    );
}

// INP-083
#[given("the next 24-bit frame collides with another master's on the wire")]
async fn given_next_frame24_collides(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.script_frame24_outcome(TransferOutcome::Collision);
}

// INP-010 INP-011 INP-013 INP-016 INP-017 INP-019 INP-030 INP-031 INP-032 INP-074 INP-075 INP-076 INP-077 INP-078 RULE-020 RULE-023 INP-083 RULE-065 RULE-066 INP-086 INP-095 INP-096 INP-097 INP-090 INP-092 INP-098 INP-099 INP-006 INP-082 INP-084 INP-085 MQTT-025 MQTT-026 INP-105 INP-106 INP-107 INP-108 INP-109 MQTT-035 CLU-366 MQTT-049 INP-114 INP-119 INP-120 INP-121 INP-122 INP-123 INP-124 INP-125 INP-126 INP-127 INP-128 INP-129 INP-130 INP-131 INP-132 MQTT-055 INP-133 INP-134
#[given(regex = r#"^the mock bus answers a control-device scan with a device at address 0 holding instance types "([0-9,]+)"$"#)]
async fn given_scan_answers(world: &mut DaliWorld, types: String) {
    let types: Vec<u8> = types
        .split(',')
        .map(|t| t.trim().parse().expect("instance type byte"))
        .collect();
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.enqueue_response(u8::try_from(types.len()).expect("count"));
    for t in &types {
        guard.enqueue_response(*t);
    }
}

// CLU-366
#[given("the mock bus answers a control-device scan with a device at address 0 that declares no instance")]
async fn given_scan_answers_no_instance(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.enqueue_response(0);
}

// INP-010 INP-011 INP-013 INP-016 INP-017 INP-018 INP-019 INP-030 INP-031 INP-032 INP-070 INP-071 INP-072 INP-073 INP-074 INP-075 INP-076 INP-077 INP-078 INP-079 INP-080 INP-081 RULE-020 RULE-023 INP-083 INP-082
#[given("the segment answers no control-device scan at all")]
async fn given_empty_segment(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    guard.clear();
    guard.clear_frame24_answers();
}

// INP-006 INP-010 INP-011 INP-013 INP-016 INP-017 INP-018 INP-019 INP-030 INP-031 INP-032 INP-070 INP-071 INP-072 INP-073 INP-074 INP-075 INP-076 INP-077 INP-078 INP-079 INP-080 INP-081 INP-082 INP-083 INP-084 MQTT-025 RULE-020 RULE-023 RULE-065 RULE-066 INP-086 INP-095 INP-096 INP-097 INP-089 INP-090 INP-092 INP-094 INP-098 INP-099 INP-085 MQTT-026 RULE-092 INP-104 INP-105 INP-106 INP-107 INP-108 INP-109 RULE-101 MQTT-035 CLU-366 MQTT-049 INP-110 INP-111 INP-112 INP-113 INP-114 INP-115 INP-116 INP-118 INP-119 INP-120 INP-121 INP-122 INP-123 INP-124 INP-125 INP-126 INP-127 INP-128 INP-129 INP-130 INP-131 INP-132 RULE-102 MQTT-055 INP-133 KEYPAD-001 KEYPAD-002 KEYPAD-003 KEYPAD-004 KEYPAD-010 KEYPAD-011 KEYPAD-013 KEYPAD-014 KEYPAD-015 KEYPAD-016 KEYPAD-017 RED-042 KEYPAD-012 RED-039 RED-040 RED-041 KEYPAD-018 KEYPAD-019 KEYPAD-020 KEYPAD-021 KEYPAD-022 KEYPAD-023 KEYPAD-024 KEYPAD-025 KEYPAD-030 KEYPAD-031 KEYPAD-032 KEYPAD-033 KEYPAD-034 KEYPAD-035 KEYPAD-036 KEYPAD-037 KEYPAD-038 KEYPAD-039 KEYPAD-040 KEYPAD-041 KEYPAD-042 BTN-075 BTN-076 BTN-077 BTN-078 BTN-079 BTN-080 BTN-081 RED-043 RED-045 RED-046 RED-047 RED-048 RED-049 RED-050 RED-051 RED-052 RED-053 KEYPAD-050 KEYPAD-051 KEYPAD-052 KEYPAD-053 KEYPAD-054 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-062 KEYPAD-063 KEYPAD-064 KEYPAD-065 KEYPAD-066 KEYPAD-067 KEYPAD-068 KEYPAD-069 KEYPAD-070 KEYPAD-071 KEYPAD-072 KEYPAD-073 KEYPAD-074 KEYPAD-075 KEYPAD-076 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-084 KEYPAD-085 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-110 KEYPAD-111 KEYPAD-113 KEYPAD-114 KEYPAD-115 KEYPAD-116 KEYPAD-117 KEYPAD-118 KEYPAD-119 KEYPAD-120 KEYPAD-121 KEYPAD-104 KEYPAD-105 KEYPAD-106 KEYPAD-107 KEYPAD-108 KEYPAD-109 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 KEYPAD-134 KEYPAD-135 KEYPAD-136 KEYPAD-137 RULE-103 RULE-104 RULE-125 BTN-082 BTN-083 BTN-084 KEYPAD-138 KEYPAD-139 KEYPAD-140 KEYPAD-141 KEYPAD-142 KEYPAD-144 KEYPAD-145 KEYPAD-146 KEYPAD-147 INP-134 RULE-142
#[when("input devices are scanned on adapter 0 and the scan succeeds")]
async fn when_scan_succeeds(world: &mut DaliWorld) {
    world.send_http_request("POST", "/api/v1/adapters/0/input-devices/scan", None, "");
    let status = world.last_response().expect("no response").status;
    assert_eq!(status, 202, "scan must answer 202 + operation");
    wait_for_operation_status(world, "succeeded");
    let port = world.server_port();
    wait_until(
        || {
            fetch_json(port, "/api/v1/adapters/0/input-devices")
                .and_then(|v| v.pointer("/input_devices/0/short_address").cloned())
                .is_some()
        },
        PROJECT_TIMEOUT,
    );
}

// INP-019 INP-030 INP-070 INP-072 INP-073 INP-076 INP-078 RULE-065 RULE-066 INP-095 INP-096 INP-089 INP-090 INP-092 INP-094 INP-097 INP-098 INP-084 INP-110 INP-111 INP-112 INP-115 INP-116 INP-113 INP-114 INP-118 INP-123 INP-124 INP-125 INP-127 INP-128 INP-129 INP-126 INP-131 INP-132 KEYPAD-016 KEYPAD-017 KEYPAD-020 KEYPAD-021 KEYPAD-024 KEYPAD-032 KEYPAD-072 KEYPAD-073 KEYPAD-075 KEYPAD-053 KEYPAD-063 KEYPAD-084 KEYPAD-085 RULE-125 KEYPAD-138 KEYPAD-139 INP-134
#[given("the mock transport 24-bit trace is cleared")]
#[when("the mock transport 24-bit trace is cleared")]
async fn when_clear_frames24(world: &mut DaliWorld) {
    world.dali_mock().lock().expect("mock lock").clear_sent_frames24();
}

// KEYPAD-072
#[then(regex = r"^the mock transport should have sent no 24-bit frames to control-device address (\d+)$")]
async fn then_nothing_sent_to(world: &mut DaliWorld, short: u8) {
    let address = short << 1 | 1;
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames24();
    assert!(!sent.is_empty(), "the old button was asked");
    assert!(sent.iter().all(|frame| frame[0] != address), "{sent:02x?}");
}

// INP-030 INP-072 INP-078 ADP-025 INP-087 INP-089 INP-090 INP-091 INP-092 INP-094 INP-098 INP-073 INP-115 INP-116 INP-129 INP-132 KEYPAD-073 KEYPAD-075 KEYPAD-139 INP-134
#[then("the mock transport should have sent no 24-bit frames")]
async fn then_no_frames24(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    assert!(
        guard.sent_frames24().is_empty(),
        "a request refused at ingress must not have reached the wire first: {:?}",
        guard.sent_frames24()
    );
}

// INP-084 RULE-065
#[then(regex = r"^the first 24-bit forward frame should be sent at priority (\d+)$")]
async fn first_frame24_priority(world: &mut DaliWorld, expected: u8) {
    let settle_us = world.dali_mock().lock().expect("mock lock").sent_frame24_settle_us();
    assert!(
        !settle_us.is_empty(),
        "no 24-bit forward frames reached the wire, so there is no priority to check"
    );
    let priorities = priorities_of(&settle_us);
    let first = priorities[0];
    assert!(
        first == expected || first == RELEASE,
        "first 24-bit frame should be priority {expected} (or a §9.2 bus release); \
         whole trace: {priorities:?}"
    );
}

// INP-084 RULE-065 SET-DALI-012 SET-DALI-013 SET-DALI-015 SET-DALI-017
#[then(regex = r"^24-bit forward frame (\d+) should be sent at priority (\d+)$")]
async fn frame24_priority(world: &mut DaliWorld, ordinal: usize, expected: u8) {
    let settle_us = world.dali_mock().lock().expect("mock lock").sent_frame24_settle_us();
    let index = ordinal.checked_sub(1).expect("frames are numbered from 1");
    assert!(
        index < settle_us.len(),
        "only {} 24-bit frames were sent, no frame {ordinal}",
        settle_us.len()
    );
    let priority = priority_of_settle_us(index, settle_us[index]);
    assert_eq!(
        priority, expected,
        "24-bit frame {ordinal} announced priority {priority}; whole trace: {:?}",
        priorities_of(&settle_us)
    );
}
