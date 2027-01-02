use cucumber::when;
use dali2rust_contracts::msg::MAX_RULES_SOURCE_BYTES;

use crate::DaliWorld;

// RULE-009
#[when("I PUT an oversized rules document")]
async fn when_put_oversized_document(world: &mut DaliWorld) {
    let mut source = String::from("# ");
    source.push_str(&"x".repeat(MAX_RULES_SOURCE_BYTES - 1));
    let body = serde_json::json!({ "base_revision": 0, "source": source }).to_string();
    world.send_http_request("PUT", "/api/v1/rules", Some(body.as_bytes()), "application/json");
}

use std::time::Duration;

use cucumber::then;
use dali2rust_test_support::remains_false_for;
use dali2rust_test_support::sync::wait_until;

// RULE-020 RULE-021 RULE-023 RULE-024 RULE-027 RULE-032 RULE-080 RULE-081 RULE-084 RULE-085 RULE-025 RULE-100 CLU-300 CLU-304 CLU-306 KEYPAD-060 CLU-437
#[then(regex = r#"^within (\d+) seconds the stats pointer "([^"]+)" reaches (\d+)$"#)]
async fn then_stats_pointer_reaches(world: &mut DaliWorld, secs: u64, pointer: String, expected: u64) {
    let port = world.server_port();
    let seen = std::cell::RefCell::new(0u64);
    wait_until(
        || {
            let value = crate::steps::polling::fetch_json(port, "/api/v1/stats")
                .and_then(|json| json.pointer(&pointer).and_then(serde_json::Value::as_u64))
                .unwrap_or(0);
            *seen.borrow_mut() = value;
            value >= expected
        },
        Duration::from_secs(secs),
    );
    assert!(
        *seen.borrow() >= expected,
        "stats{pointer}: expected >= {expected} within {secs}s, last saw {}",
        seen.borrow()
    );
}

// RULE-069 RULE-134 RULE-136 ROOM-093 NIGHT-048
#[then(regex = r#"^the stats pointer "([^"]+)" eventually reads (\d+)$"#)]
async fn then_stats_pointer_reads(world: &mut DaliWorld, pointer: String, expected: u64) {
    let port = world.server_port();
    wait_until(|| stats_pointer(port, &pointer) == Some(expected), RULE_FIRE_TIMEOUT);
    assert_eq!(stats_pointer(port, &pointer), Some(expected), "stats{pointer}");
}

// RULE-070
#[then(regex = r#"^the stats pointer "([^"]+)" eventually grows by (\d+)$"#)]
async fn then_stats_pointer_grows_by(world: &mut DaliWorld, pointer: String, delta: u64) {
    let before = world.remembered_u64.expect("remembered stats pointer");
    let port = world.server_port();
    let expected = Some(before + delta);
    wait_until(|| stats_pointer(port, &pointer) == expected, RULE_FIRE_TIMEOUT);
    assert_eq!(stats_pointer(port, &pointer), expected, "stats{pointer} grew from {before}");
}

fn stats_pointer(port: u16, pointer: &str) -> Option<u64> {
    crate::steps::polling::fetch_json(port, "/api/v1/stats")
        .and_then(|json| json.pointer(pointer).and_then(serde_json::Value::as_u64))
}

// RULE-020
#[then("the mock transport should have sent a broadcast off frame")]
async fn then_broadcast_off_sent(world: &mut DaliWorld) {
    let mock = world.dali_mock();
    let guard = mock.lock().expect("mock lock");
    let frames = guard.sent_frames();
    assert!(
        frames.contains(&0xFE00),
        "expected broadcast off (DAPC 0, 0xFE00) among {frames:04X?}"
    );
}

const RULE_FIRE_TIMEOUT: Duration = Duration::from_secs(5);

fn rule_fire_count(port: u16, name: &str) -> Option<u64> {
    let json = crate::steps::polling::fetch_json(port, "/api/v1/rules?format=json")?;
    json.pointer("/rules/rules")?
        .as_array()?
        .iter()
        .find(|rule| rule["name"].as_str() == Some(name))?
        .pointer("/runtime/fire_count")?
        .as_u64()
}

// RULE-030 RULE-034 RULE-035 RULE-037 RULE-038 RULE-032 RULE-039 RULE-061 RULE-066 INP-100 INP-101 INP-102 RULE-101 CLU-302 CLU-303 CLU-391 CLU-392 CLU-309 CLU-310 RULE-102 CLU-415 CLU-431 RULE-103 RULE-113 RULE-114 RULE-120 RULE-123 RULE-128 RULE-129 CLU-437 NIGHT-087
#[then(regex = r#"^the rule "([^"]+)" eventually has fired (\d+) times?$"#)]
async fn then_rule_eventually_fired(world: &mut DaliWorld, name: String, expected: u64) {
    let port = world.server_port();
    wait_until(
        || rule_fire_count(port, &name).is_some_and(|count| count >= expected),
        RULE_FIRE_TIMEOUT,
    );
    assert_eq!(rule_fire_count(port, &name), Some(expected), "fire count of rule {name}");
}

// RULE-030 RULE-034 RULE-035 RULE-037 RULE-038 RULE-039 RULE-061 RULE-092 INP-101 RULE-100 RULE-101 CLU-302 CLU-303 CLU-304 CLU-308 CLU-309 CLU-310 RULE-102 CLU-415 RULE-103 RULE-104 RULE-105 RULE-106 RULE-107 RULE-108 RULE-109 RULE-110 RULE-111 RULE-112 RULE-113 RULE-114 RULE-115 RULE-116 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 RULE-129 CLU-437 RULE-137 RULE-138 RULE-140
#[then(regex = r#"^the rule "([^"]+)" should have fired (\d+) times?$"#)]
async fn then_rule_has_fired(world: &mut DaliWorld, name: String, expected: u64) {
    let port = world.server_port();
    assert_eq!(rule_fire_count(port, &name), Some(expected), "fire count of rule {name}");
}

// RULE-037 RULE-038 RULE-061 RULE-109 RULE-110 RULE-114 RULE-137 RULE-140
#[then(regex = r#"^the rule "([^"]+)" eventually has fired at least (\d+) times?$"#)]
async fn then_rule_eventually_fired_at_least(world: &mut DaliWorld, name: String, expected: u64) {
    let port = world.server_port();
    wait_until(
        || rule_fire_count(port, &name).is_some_and(|count| count >= expected),
        RULE_FIRE_TIMEOUT,
    );
    let count = rule_fire_count(port, &name);
    assert!(count.is_some_and(|count| count >= expected), "fire count of rule {name}: {count:?}");
}

fn rule_runtime_text(port: u16, name: &str, field: &str) -> (Option<String>, serde_json::Value) {
    let json = crate::steps::polling::fetch_json(port, "/api/v1/rules?format=json")
        .expect("rules projection");
    let rule = json
        .pointer("/rules/rules")
        .and_then(serde_json::Value::as_array)
        .and_then(|rules| rules.iter().find(|rule| rule["name"].as_str() == Some(name)))
        .cloned()
        .unwrap_or_else(|| panic!("rule {name} missing from {json}"));
    let text = rule.pointer(&format!("/runtime/{field}")).and_then(serde_json::Value::as_str);
    (text.map(str::to_owned), rule)
}

// RULE-032 RULE-060 RULE-061 RULE-064 RULE-065 RULE-066 RULE-070 RULE-093 RULE-098 CLU-300 CLU-305 CLU-306 CLU-391 CLU-392 CLU-431 RULE-123 ROOM-091 ROOM-092 NIGHT-044 NIGHT-046 NIGHT-087 MASTER-094
#[then(regex = r#"^the rule "([^"]+)" should have the last outcome "([a-z_]+)"$"#)]
async fn then_rule_last_outcome(world: &mut DaliWorld, name: String, expected: String) {
    let (outcome, rule) = rule_runtime_text(world.server_port(), &name, "last_outcome");
    assert_eq!(outcome.as_deref(), Some(expected.as_str()), "{rule}");
}

// RULE-098 CLU-305 CLU-308 CLU-391 CLU-431
#[then(regex = r#"^the rule "([^"]+)" should have the last error "([a-z_]+)"$"#)]
async fn then_rule_last_error(world: &mut DaliWorld, name: String, expected: String) {
    let (error, rule) = rule_runtime_text(world.server_port(), &name, "last_error");
    assert_eq!(error.as_deref(), Some(expected.as_str()), "{rule}");
}

// RULE-080 RULE-083 INP-100 RULE-103 RULE-104 RULE-105 RULE-106 RULE-107 RULE-108 RULE-109 RULE-110 RULE-111 RULE-112 RULE-113 RULE-114 RULE-115 RULE-116 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 RULE-123 KEYPAD-134 RULE-138 RULE-140
#[then(regex = r"^the DALI mock transport should eventually have sent forward frame 0x([0-9a-fA-F]+)$")]
async fn then_forward_frame_eventually_sent(world: &mut DaliWorld, hex: String) {
    let wanted = u16::from_str_radix(&hex, 16).expect("hex frame");
    let mock = world.dali_mock().clone();
    wait_until(
        move || mock.lock().expect("mock lock").sent_frames().contains(&wanted),
        Duration::from_secs(5),
    );
}

// RULE-092 RULE-093 RULE-094 RULE-095 CLU-076 CLU-078 CLU-081 CLU-082 CLU-083 CLU-084 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-096 CLU-098 CLU-099 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-109 CLU-110 CLU-111 GRP-079 CLU-187 CLU-220 CLU-221 CLU-223 CLU-225 CLU-226 CLU-301 CLU-306 CLU-320 CLU-321 CLU-324 CLU-328 CLU-329 CLU-362 KEYPAD-050 KEYPAD-051 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-065 KEYPAD-069 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-134 KEYPAD-135 RULE-122 RULE-126 RULE-127 RULE-128 RULE-129 RULE-130 RULE-132 RULE-133 RULE-136 KEYPAD-140 KEYPAD-141 KEYPAD-142 CLU-440 CLU-441 CLU-446 CLU-442 CLU-443 CLU-444 CLU-445 ROOM-030 ROOM-031 ROOM-032 ROOM-033 ROOM-034 ROOM-035 ROOM-036 ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-042 ROOM-043 ROOM-044 ROOM-045 ROOM-046 ROOM-047 ROOM-048 ROOM-061 ROOM-065 ROOM-067 ROOM-068 ROOM-080 ROOM-081 ROOM-082 ROOM-083 ROOM-084 ROOM-085 ROOM-090 ROOM-091 ROOM-049 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-054 ROOM-055 ROOM-069 ROOM-070 ROOM-086 ROOM-087 ROOM-088 ROOM-089 ROOM-092 ROOM-093 ROOM-094 ROOM-056 ROOM-095 NIGHT-001 NIGHT-002 NIGHT-004 NIGHT-006 NIGHT-007 NIGHT-009 NIGHT-015 NIGHT-032 NIGHT-035 NIGHT-037 NIGHT-038 NIGHT-005 NIGHT-044 NIGHT-045 NIGHT-047 NIGHT-049 ROOM-107 ROOM-110 RULE-142
#[then(regex = r#"^the DALI mock transport forward trace should eventually be exactly "([0-9A-Fa-f, ]+)"$"#)]
async fn then_forward_trace_eventually_exactly(world: &mut DaliWorld, trace: String) {
    let expected: Vec<u16> = trace
        .split(',')
        .map(|frame| u16::from_str_radix(frame.trim(), 16).expect("hex frame"))
        .collect();
    let mock = world.dali_mock().clone();
    let sent = || mock.lock().expect("mock lock").sent_frames();
    wait_until(|| sent().len() >= expected.len(), Duration::from_secs(5));
    assert_eq!(sent(), expected, "the frames, their address bytes and their order are the contract");
    let nothing_follows = remains_false_for(|| sent().len() > expected.len(), TRACE_TAIL_WINDOW);
    assert!(nothing_follows, "a frame followed the trace: {:04X?}", sent());
}

const TRACE_TAIL_WINDOW: Duration = Duration::from_millis(800);

fn rule_counter(port: u16, name: &str) -> Option<u64> {
    let json = crate::steps::polling::fetch_json(port, "/api/v1/stats")?;
    json.pointer("/rules/stats")?
        .as_array()?
        .iter()
        .find(|row| row["name"].as_str() == Some(name))?
        .get("count")?
        .as_u64()
}

// RULE-068
#[then(regex = r#"^the stats eventually list the rule counter "([^"]+)" at (\d+)$"#)]
async fn then_rule_counter_eventually(world: &mut DaliWorld, name: String, expected: u64) {
    let port = world.server_port();
    wait_until(|| rule_counter(port, &name) == Some(expected), RULE_FIRE_TIMEOUT);
    assert_eq!(rule_counter(port, &name), Some(expected), "rules.stats row {name}");
}

// RULE-068
#[then(regex = r#"^the stats list the rule counter "([^"]+)" at (\d+)$"#)]
async fn then_rule_counter_is(world: &mut DaliWorld, name: String, expected: u64) {
    assert_eq!(rule_counter(world.server_port(), &name), Some(expected), "rules.stats row {name}");
}

// RULE-068
#[then(regex = r#"^the stats do not list the rule counter "([^"]+)"$"#)]
async fn then_rule_counter_absent(world: &mut DaliWorld, name: String) {
    assert_eq!(rule_counter(world.server_port(), &name), None, "a name the document dropped");
}
