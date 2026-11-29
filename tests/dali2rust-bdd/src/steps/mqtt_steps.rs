use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_test_support::{remains_false_for, wait_until};

use crate::DaliWorld;

const PUBLISH_WAIT: Duration = Duration::from_secs(6);

const FACE_FIRST_PASS_WAIT: Duration = Duration::from_secs(20);

fn payload_json(world: &DaliWorld, topic: &str) -> serde_json::Value {
    let messages = world.mqtt_mock().published_on(topic);
    let last = messages
        .last()
        .unwrap_or_else(|| panic!("no publish on {topic}"));
    serde_json::from_slice(&last.payload)
        .unwrap_or_else(|e| panic!("payload on {topic} is not JSON: {e}"))
}

// CLU-350 CLU-351 CLU-352 CLU-353 COMM-100 MQTT-001 MQTT-002 MQTT-003 MQTT-004 MQTT-005 MQTT-006 MQTT-007 MQTT-008 MQTT-009 MQTT-010 MQTT-011 MQTT-012 MQTT-013 MQTT-014 MQTT-015 MQTT-016 MQTT-017 MQTT-018 MQTT-019 MQTT-020 MQTT-021 MQTT-022 MQTT-023 MQTT-024 MQTT-025 MQTT-026 MQTT-027 MQTT-028 MQTT-029 MQTT-030 MQTT-031 MQTT-032 MQTT-033 MQTT-034 MQTT-035 MQTT-036 MQTT-037 MQTT-038 MQTT-039 MQTT-040 MQTT-041 RULE-025 RULE-040 RULE-080 RULE-081 RULE-082 RULE-083 RULE-084 RULE-085 SET-HA-020
#[given(regex = r#"^the Home Assistant bridge is enabled with controller id "([^"]*)"$"#)]
async fn enable_bridge(world: &mut DaliWorld, controller_id: String) {
    let body = format!(
        r#"{{"enabled":true,"broker_host":"broker.test","controller_id":"{controller_id}"}}"#
    );
    world.send_http_request(
        "PATCH",
        "/api/v1/settings/home-assistant",
        Some(body.as_bytes()),
        "application/json",
    );
    let status = world.last_response().expect("no response").status;
    assert_eq!(status, 200, "enabling the bridge");
}

// MQTT-011 CLU-353 MQTT-029 MQTT-030
#[then(regex = r#"^the MQTT session should carry a retained last will on "([^"]*)"$"#)]
async fn will_registered(world: &mut DaliWorld, topic: String) {
    let mock = world.mqtt_mock().clone();
    wait_until(|| mock.last_will().is_some(), PUBLISH_WAIT);
    let will = mock.last_will().expect("a session without a will lies on reset");
    assert_eq!(will.topic, topic);
    assert_eq!(will.payload, b"offline");
    assert!(will.retain, "a non-retained will is invisible to a later client");
}

// MQTT-010 MQTT-011 MQTT-014 MQTT-019 MQTT-001 RULE-040 MQTT-021 MQTT-022 MQTT-023 MQTT-026 MQTT-028 CLU-353 MQTT-029 MQTT-030 MQTT-032 MQTT-033 MQTT-035 MQTT-036 MQTT-037 MQTT-039 MQTT-040
#[then(regex = r#"^MQTT should have a retained "([^"]*)" on "([^"]*)"$"#)]
async fn retained_text(world: &mut DaliWorld, expected: String, topic: String) {
    let mock = world.mqtt_mock().clone();
    let want = expected.clone();
    let t = topic.clone();
    wait_until(
        move || {
            mock.published_on(&t)
                .last()
                .is_some_and(|m| m.payload == want.as_bytes())
        },
        PUBLISH_WAIT,
    );
    let last = world
        .mqtt_mock()
        .published_on(&topic)
        .pop()
        .unwrap_or_else(|| panic!("no publish on {topic}"));
    assert_eq!(String::from_utf8_lossy(&last.payload), expected);
    assert!(last.retain, "availability must survive a client connecting later");
}

// MQTT-011
#[then(regex = r#"^the birth on "([^"]*)" should precede every discovery config$"#)]
async fn birth_precedes_discovery(world: &mut DaliWorld, topic: String) {
    let published = world.mqtt_mock().published();
    let birth = published
        .iter()
        .position(|m| m.topic == topic && m.payload == b"online")
        .expect("no birth message at all");
    let first_config = published.iter().position(|m| m.topic.ends_with("/config"));
    if let Some(config) = first_config {
        assert!(
            birth < config,
            "a config published before the birth is marked unavailable on arrival"
        );
    }
}

// MQTT-002 MQTT-005 MQTT-007 MQTT-008 MQTT-010 MQTT-013 MQTT-018 COMM-100 MQTT-023 RULE-025 MQTT-028 MQTT-030 MQTT-032 MQTT-034 MQTT-035 MQTT-036 MQTT-037 MQTT-038 MQTT-039
#[then(regex = r#"^MQTT should have exactly (\d+) publish(?:es)? on "([^"]*)"$"#)]
async fn publish_count(world: &mut DaliWorld, count: usize, topic: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || mock.published_on(&t).len() >= count, PUBLISH_WAIT);
    assert_eq!(
        world.mqtt_mock().published_on(&topic).len(),
        count,
        "one publish per registry commit — no more, no fewer"
    );
}

// COMM-100 MQTT-001 MQTT-002 MQTT-005 MQTT-007 MQTT-009 MQTT-013 MQTT-017 MQTT-018 MQTT-024 MQTT-025 MQTT-026 MQTT-029 MQTT-031 MQTT-033 MQTT-034 MQTT-035 MQTT-037 MQTT-039 MQTT-041 RULE-025
#[then(regex = r#"^the MQTT payload on "([^"]*)" should have string field "([^"]*)" = "([^"]*)"$"#)]
async fn payload_string(world: &mut DaliWorld, topic: String, field: String, expected: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    let at = field.split('.').fold(&v, |node, key| &node[key]);
    assert_eq!(at.as_str(), Some(expected.as_str()), "field {field}");
}

// MQTT-005 MQTT-007 MQTT-013
#[then(regex = r#"^the MQTT payload on "([^"]*)" should have numeric field "([^"]*)" = (\d+)$"#)]
async fn payload_number(world: &mut DaliWorld, topic: String, field: String, expected: u64) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    assert_eq!(v[&field].as_u64(), Some(expected), "field {field}");
}

// MQTT-003 MQTT-004 MQTT-006 MQTT-012 MQTT-016 MQTT-017 MQTT-018 MQTT-019 MQTT-020 MQTT-027 MQTT-031 MQTT-041 RULE-025
#[when(regex = r#"^Home Assistant publishes (.+) on "([^"]*)"$"#)]
async fn ha_publishes(world: &mut DaliWorld, payload: String, topic: String) {
    let mock = world.mqtt_mock().clone();
    wait_until(move || !mock.active_subscriptions().is_empty(), PUBLISH_WAIT);
    world.mqtt_mock().deliver(&topic, payload.as_bytes());
}

// MQTT-003 MQTT-017
#[then(regex = r#"^the virtual lamp (\d+) level on adapter (\d+) should eventually be (\d+)$"#)]
async fn lamp_level_eventually(world: &mut DaliWorld, lamp: u8, adapter: u8, level: u64) {
    let path = format!("/api/v1/adapters/{adapter}/virtual-lamps/{lamp}");
    dali2rust_test_support::wait_until(
        || crate::steps::get_json(world, &path)["state"]["level"].as_u64() == Some(level),
        PUBLISH_WAIT,
    );
}

// MQTT-004 MQTT-006
#[then(regex = r#"^the MQTT unroutable-command count should eventually be at least (\d+)$"#)]
async fn unroutable_at_least(world: &mut DaliWorld, want: u64) {
    dali2rust_test_support::wait_until(
        || {
            crate::steps::get_json(world, "/api/v1/diagnostics")["mqtt"]
                ["commands_unroutable_total"]
                .as_u64()
                .unwrap_or(0)
                >= want
        },
        PUBLISH_WAIT,
    );
}

// MQTT-015
#[then(regex = r#"^the MQTT payload on "([^"]*)" should have boolean field "([^"]*)" = (true|false)$"#)]
async fn payload_boolean(world: &mut DaliWorld, topic: String, field: String, expected: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    assert_eq!(v[&field].as_bool(), Some(expected == "true"), "field {field}");
}

// MQTT-008 MQTT-015 COMM-100
#[then(regex = r#"^the MQTT payload on "([^"]*)" array field "([^"]*)" should contain "([^"]*)"$"#)]
async fn payload_array_contains(world: &mut DaliWorld, topic: String, field: String, want: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    let array = v[&field]
        .as_array()
        .unwrap_or_else(|| panic!("field {field} is not an array: {v:?}"));
    assert!(
        array.iter().any(|item| item.as_str() == Some(want.as_str())),
        "field {field} does not contain {want:?}: {array:?}"
    );
}

// MQTT-007 MQTT-029 MQTT-033
#[then(regex = r#"^the MQTT payload on "([^"]*)" should list availability topic "([^"]*)"$"#)]
async fn payload_lists_availability(world: &mut DaliWorld, topic: String, want: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    let sources = v["availability"]
        .as_array()
        .unwrap_or_else(|| panic!("availability is not an array: {v:?}"));
    assert!(
        sources.iter().any(|s| s["topic"].as_str() == Some(want.as_str())),
        "availability does not list {want:?}: {sources:?}"
    );
}

// MQTT-013
#[then(regex = r#"^the MQTT payload on "([^"]*)" should not have field "([^"]*)"$"#)]
async fn payload_field_absent(world: &mut DaliWorld, topic: String, field: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || !mock.published_on(&t).is_empty(), PUBLISH_WAIT);
    let v = payload_json(world, &topic);
    assert!(
        v.get(&field).is_none(),
        "field {field} must be absent from the payload: {v:?}"
    );
}

// MQTT-010 RULE-082 MQTT-028
#[then(regex = r#"^the MQTT broker should eventually observe (\d+) connects$"#)]
async fn broker_connect_count(world: &mut DaliWorld, want: u32) {
    let mock = world.mqtt_mock().clone();
    wait_until(move || mock.connect_calls() >= want, PUBLISH_WAIT);
    assert_eq!(world.mqtt_mock().connect_calls(), want, "broker connect count");
}

// MQTT-028
#[then(regex = r#"^the MQTT session should dial "([^"]*)" as "([^"]*)"$"#)]
async fn session_dialled_with(world: &mut DaliWorld, host: String, username: String) {
    let config = world.mqtt_mock().session_config().expect("a session was dialled");
    assert_eq!(
        (config.broker_host.as_str(), config.username.as_str()),
        (host.as_str(), username.as_str()),
        "the restart dials with every field of the PATCH"
    );
}

// MQTT-016 MQTT-019 MQTT-020 MQTT-017 RULE-025 MQTT-012 MQTT-027
#[then("the scripted DALI exchanges should eventually be consumed")]
async fn scripted_exchanges_eventually_consumed(world: &mut DaliWorld) {
    let mock = world.dali_mock().clone();
    wait_until(
        move || mock.lock().expect("mock lock").scripted_exchanges_remaining() == 0,
        PUBLISH_WAIT,
    );
    let mock = world.dali_mock().lock().expect("mock lock");
    assert_eq!(
        mock.scripted_exchanges_remaining(),
        0,
        "scripted exchanges left unconsumed"
    );
    assert_eq!(mock.script_error(), None, "script error");
}

// MQTT-009
#[then(regex = r#"^the last operation result should report at least (\d+) published entit(?:y|ies)$"#)]
async fn operation_result_published_entities(world: &mut DaliWorld, want: u64) {
    let json = crate::steps::last_json(world);
    let published = json
        .pointer("/result/entities_published")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_else(|| panic!("no entities_published in operation view: {json:?}"));
    assert!(
        published >= want,
        "expected at least {want} published entities, got {published}: {json:?}"
    );
}

// RULE-080 RULE-082 RULE-085
#[then(regex = r#"^the MQTT broker should eventually hold a subscription to "([^"]*)"$"#)]
async fn broker_holds_subscription(world: &mut DaliWorld, topic: String) {
    let mock = world.mqtt_mock().clone();
    wait_until(move || mock.active_subscriptions().contains(&topic), PUBLISH_WAIT);
}

// RULE-082
#[then(regex = r#"^the MQTT broker should eventually no longer hold a subscription to "([^"]*)"$"#)]
async fn broker_dropped_subscription(world: &mut DaliWorld, topic: String) {
    let mock = world.mqtt_mock().clone();
    wait_until(
        move || !mock.active_subscriptions().contains(&topic) && mock.unsubscriptions().contains(&topic),
        PUBLISH_WAIT,
    );
}

// RULE-085
#[then(regex = r#"^the MQTT broker should never have received a subscription to "([^"]*)"$"#)]
async fn broker_never_subscribed(world: &mut DaliWorld, topic: String) {
    let subscriptions = world.mqtt_mock().subscriptions();
    assert!(!subscriptions.contains(&topic), "the bridge subscribed {topic}: {subscriptions:?}");
}

// RULE-080 RULE-081 RULE-083 RULE-084
#[when(regex = r#"^a broker client publishes "([^"]*)" on "([^"]*)"$"#)]
async fn broker_client_publishes(world: &mut DaliWorld, payload: String, topic: String) {
    let mock = world.mqtt_mock().clone();
    let covered = topic.clone();
    wait_until(move || mock.covers(&covered), PUBLISH_WAIT);
    world.mqtt_mock().broker_publish(&topic, payload.as_bytes());
}

// MQTT-035 MQTT-040
#[then(regex = r#"^the MQTT payload on "([^"]*)" should eventually have string field "([^"]*)" = "([^"]*)"$"#)]
async fn payload_string_eventually(world: &mut DaliWorld, topic: String, field: String, expected: String) {
    let mock = world.mqtt_mock().clone();
    let (t, f, want) = (topic.clone(), field.clone(), expected.clone());
    let holds = move || {
        let last = mock.published_on(&t).pop();
        let parsed = last.and_then(|m| serde_json::from_slice::<serde_json::Value>(&m.payload).ok());
        parsed.is_some_and(|v| f.split('.').fold(&v, |node, key| &node[key]).as_str() == Some(want.as_str()))
    };
    wait_until(holds, FACE_FIRST_PASS_WAIT);
    let v = payload_json(world, &topic);
    let at = field.split('.').fold(&v, |node, key| &node[key]);
    assert_eq!(at.as_str(), Some(expected.as_str()), "field {field}");
}

// MQTT-035 MQTT-036
#[then(regex = r#"^every MQTT publish on "([^"]*)" should carry a config$"#)]
async fn every_publish_carries_a_config(world: &mut DaliWorld, topic: String) {
    let published = world.mqtt_mock().published_on(&topic);
    assert!(!published.is_empty(), "no publish on {topic}");
    assert!(published.iter().all(|m| !m.payload.is_empty()), "a retraction on {topic} deletes the entity");
}

// MQTT-038
#[then(regex = r#"^every MQTT publish on "([^"]*)" should carry the same bytes$"#)]
async fn every_publish_carries_the_same_bytes(world: &mut DaliWorld, topic: String) {
    let published = world.mqtt_mock().published_on(&topic);
    let first = published.first().unwrap_or_else(|| panic!("no publish on {topic}"));
    assert!(published.iter().all(|m| m.payload == first.payload), "the payloads on {topic} differ: {published:?}");
}

// MQTT-034
#[then(regex = r#"^the last MQTT publish on "([^"]*)" should not be retained$"#)]
async fn last_publish_not_retained(world: &mut DaliWorld, topic: String) {
    let last = world.mqtt_mock().published_on(&topic).pop().unwrap_or_else(|| panic!("no publish on {topic}"));
    assert!(!last.retain, "a press is an event, never a retained state");
}

// MQTT-039
#[then(regex = r#"^MQTT should carry no publish on "([^"]*)" within (\d+) ms$"#)]
async fn no_publish_within(world: &mut DaliWorld, topic: String, window_ms: u64) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    let quiet = remains_false_for(move || !mock.published_on(&t).is_empty(), Duration::from_millis(window_ms));
    assert!(quiet, "a publish on {topic}: {:?}", world.mqtt_mock().published_on(&topic));
}

// MQTT-033 MQTT-034 MQTT-036 MQTT-037 MQTT-038
#[then(regex = r#"^MQTT should carry (\d+) publish(?:es)? on "([^"]*)" within the face's first pass$"#)]
async fn publishes_within_face_pass(world: &mut DaliWorld, count: usize, topic: String) {
    let mock = world.mqtt_mock().clone();
    let t = topic.clone();
    wait_until(move || mock.published_on(&t).len() >= count, FACE_FIRST_PASS_WAIT);
    assert!(world.mqtt_mock().published_on(&topic).len() >= count, "the face's first pass reaches {topic}");
}
