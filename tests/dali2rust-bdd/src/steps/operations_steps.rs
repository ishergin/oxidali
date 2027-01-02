use std::time::Duration;

use cucumber::then;
use serde_json::Value;

use crate::steps::last_json;
use crate::steps::polling::{
    fetch_json, wait_for_every_operation_to_finish, wait_for_operation_active,
    wait_for_operation_status, wait_for_operation_status_within,
};
use crate::DaliWorld;

// OP-100 COMM-001 COMM-030 POLICY-008
#[then(regex = r#"^the operations list should contain a key starting with "([^"]+)"$"#)]
async fn then_operations_list_has_key_with_prefix(world: &mut DaliWorld, prefix: String) {
    let response = world.last_response().expect("last response");
    let json: Value = serde_json::from_slice(&response.body).expect("response should be JSON");
    let keys = json
        .get("operations")
        .and_then(Value::as_array)
        .expect("operations array");
    assert!(
        keys.iter()
            .filter_map(Value::as_str)
            .any(|key| key.starts_with(&prefix)),
        "no operation key starting with {prefix:?} in {json:?}"
    );
}

// POLICY-009
#[then(regex = r#"^the operations list should contain no key starting with "([^"]+)"$"#)]
async fn then_operations_list_lacks_key_with_prefix(world: &mut DaliWorld, prefix: String) {
    let response = world.last_response().expect("last response");
    let json: Value = serde_json::from_slice(&response.body).expect("response should be JSON");
    let keys = json
        .get("operations")
        .and_then(Value::as_array)
        .expect("operations array");
    let found: Vec<&str> = keys
        .iter()
        .filter_map(Value::as_str)
        .filter(|key| key.starts_with(&prefix))
        .collect();
    assert!(found.is_empty(), "unexpected operations {found:?}");
}

// OP-100 OP-130 OP-131 OP-132 PD-041 COMM-080 PD-275 PD-283 PD-284 COMM-104 INP-098 INP-099 INP-085 PD-306
#[then(regex = r"^the operations list should contain exactly (\d+) operations?$")]
async fn then_operations_list_count(world: &mut DaliWorld, expected: usize) {
    world.send_http_request("GET", "/api/v1/operations", None, "");
    let json = last_json(world);
    let operations = json
        .get("operations")
        .and_then(Value::as_array)
        .expect("operations array");
    assert_eq!(
        operations.len(),
        expected,
        "unexpected operations list: {json:?}"
    );
}

// ADP-022 ADP-023 COMM-001 COMM-004 COMM-008 COMM-010 COMM-030 COMM-032 COMM-034 COMM-036 COMM-038 COMM-052 COMM-056 COMM-114 COMM-092 GRP-030 GRP-063 HCL-020 HCL-022 HCL-027 HCL-028 HCL-030 HCL-051 HCL-054 HCL-056 HCL-057 HCL-060 HCL-061 HCL-062 HCL-063 HCL-064 MQTT-001 MQTT-003 MQTT-005 MQTT-007 MQTT-009 MQTT-012 MQTT-013 MQTT-014 MQTT-015 MQTT-017 MQTT-018 MQTT-019 OP-100 OP-132 PD-027 PD-028 PD-029 PD-030 PD-034 PD-035 PD-036 PD-037 PD-040 PD-041 PD-042 PD-043 PD-060 PD-061 PD-062 PD-063 PD-102 PD-104 PD-105 PD-106 PD-107 PD-150 PD-155 PD-156 PD-157 PD-158 PD-159 PD-163 PD-164 PD-165 PD-166 PD-167 PD-168 PD-169 PD-170 PD-171 PD-176 PD-177 PD-178 PD-179 PD-180 PD-181 PD-183 PD-184 PD-185 PD-186 PD-188 PD-189 PD-190 PD-191 PD-192 PD-193 PD-195 PD-196 PD-197 PD-198 PD-199 PD-200 PD-201 PD-220 PD-221 PD-222 PD-230 PD-241 PD-242 PD-243 PD-250 PD-251 PD-252 PD-253 PD-254 PD-255 PERS-005 REG-030 REG-031 RULE-003 RULE-004 RULE-005 RULE-006 RULE-020 RULE-021 RULE-022 RULE-023 RULE-024 SCN-040 SCN-041 SCN-046 SCN-050 SCN-060 SCN-062 SCN-063 SCN-083 SCN-084 SCN-085 SCN-086 SCN-092 SCN-093 SET-HA-020 SYS-210 SYS-211 SYS-213 SYS-217 SYS-230 SYS-231 SYS-232 SYS-233 SYS-234 SYS-235 SYS-236 SYS-239 SYS-240 SYS-241 WS-003 WS-004 WS-013 WS-030 WS-032 WS-040 WS-041 WS-045 WS-046 MQTT-024 PD-267 PD-268 POLICY-010 POLICY-011 ADP-027 COMM-097 COMM-099 SYS-251 SYS-252 SYS-253 PD-271 RULE-027 WS-059 COMM-100 PD-272 PD-273 RULE-030 RULE-031 RULE-032 RULE-033 RULE-034 RULE-035 RULE-036 RULE-037 RULE-038 RULE-039 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-065 RULE-066 RULE-067 RULE-091 RULE-068 RULE-069 RULE-070 RULE-080 RULE-081 RULE-082 RULE-083 RULE-084 RULE-085 PD-285 ADP-021 HCL-082 PD-032 PD-033 PD-038 PD-182 PD-187 PD-244 PD-277 PD-278 PD-279 PD-280 PD-281 PD-282 RULE-086 RULE-087 RULE-088 COMM-110 COMM-112 COMM-113 RULE-090 COMM-104 INP-098 COMM-115 SCN-095 SCN-096 SCN-097 CFG-011 HCL-077 HCL-078 MQTT-021 MQTT-022 MQTT-023 PD-256 PD-257 PD-258 PD-260 PD-265 PD-266 PD-269 PD-270 POLICY-007 POLICY-008 POLICY-009 RED-023 RULE-025 RULE-026 CFG-009 CFG-010 CFG-013 MQTT-026 PERS-009 PD-286 PD-287 PD-288 PD-289 PD-290 PD-291 PD-292 PD-293 PD-294 PD-295 PD-296 PD-297 PD-298 PD-299 POLICY-017 POLICY-019 POLICY-020 POLICY-021 POLICY-022 POLICY-023 PD-300 PD-301 PD-302 PD-303 PD-304 PD-305 MQTT-027 RULE-092 RULE-093 RULE-094 RULE-095 PD-306 PD-307 PD-308 PD-309 PD-310 PD-311 INP-100 INP-101 INP-102 PD-312 PD-313 PD-314 PD-315 PD-316 PD-317 CLU-014 CLU-056 CLU-076 CLU-096 CLU-100 CLU-226 RULE-096 RULE-097 RULE-098 RULE-100 RULE-101 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-320 CLU-323 CLU-324 CLU-328 CLU-329 CLU-362 CLU-391 CLU-392 CLU-393 CLU-395 CLU-397 CLU-309 CLU-310 CLU-399 PD-319 RULE-102 STATS-012 MQTT-053 MQTT-054 CLU-415 MQTT-056 SYS-259 HCL-083 SYS-263 SYS-265 VL-104 KEYPAD-040 BTN-075 BTN-077 BTN-081 KEYPAD-061 KEYPAD-070 KEYPAD-119 RULE-103 RULE-104 RULE-105 RULE-106 RULE-107 RULE-108 RULE-109 RULE-110 RULE-111 RULE-112 RULE-113 RULE-114 RULE-115 RULE-116 RULE-117 RULE-118 RULE-119 RULE-120 RULE-121 RULE-122 RULE-123 RULE-124 RULE-125 RULE-126 RULE-127 RULE-128 RULE-129 RULE-130 RULE-131 RULE-132 RULE-133 RULE-134 RULE-136 RED-063 RED-066 RED-073 RED-075 RED-076 RED-077 RED-089 KEYPAD-142 GRP-081 GRP-082 SYS-272 RED-100 CLU-437 KEYPAD-154 KEYPAD-155 ROOM-020 ROOM-021 RULE-137 ROOM-085 ROOM-090 ROOM-091 ROOM-087 ROOM-092 ROOM-093 NIGHT-074 NIGHT-075 NIGHT-078 NIGHT-044 NIGHT-045 NIGHT-046 NIGHT-047 NIGHT-048 NIGHT-049 NIGHT-086 NIGHT-087 ROOM-120 ROOM-121 ROOM-122 ROOM-123 ROOM-124 ROOM-125 ROOM-126 ROOM-128 ROOM-129 ROOM-130 ROOM-132 ROOM-133 ROOM-135 ROOM-136 ROOM-138 ROOM-166 ROOM-196 ROOM-206 MASTER-013 MASTER-092 MASTER-093 MASTER-094 ROOM-253 ROOM-255 ROOM-276 ROOM-288 RULE-138 RULE-139 RULE-140 RULE-141 CLU-447 RULE-142 MQTT-059
#[then("the last operation eventually succeeds")]
async fn then_last_operation_eventually_succeeds(world: &mut DaliWorld) {
    wait_for_operation_status(world, "succeeded");
}

// COMM-097 INP-098 STATS-005
#[then("the last operation eventually runs")]
async fn then_last_operation_eventually_runs(world: &mut DaliWorld) {
    wait_for_operation_status(world, "running");
}

// INP-099 COMM-104 PD-306
#[then("the last operation eventually becomes active")]
async fn then_last_operation_becomes_active(world: &mut DaliWorld) {
    wait_for_operation_active(world);
}

// PD-306
#[then("every listed operation should have succeeded")]
async fn then_every_listed_operation_succeeded(world: &mut DaliWorld) {
    let port = world.server_port();
    let list = fetch_json(port, "/api/v1/operations").expect("operations list");
    let keys = list.get("operations").and_then(Value::as_array).expect("operations array");
    let outcomes: Vec<(&str, Option<Value>)> = keys
        .iter()
        .filter_map(Value::as_str)
        .map(|key| (key, fetch_json(port, &format!("/api/v1/operations/{key}"))))
        .collect();
    let succeeded = |view: &Option<Value>| {
        view.as_ref().and_then(|json| json.get("status")).and_then(Value::as_str) == Some("succeeded")
    };
    assert!(outcomes.iter().all(|(_, view)| succeeded(view)), "operations: {outcomes:?}");
}

// INP-098 INP-099 COMM-104 STATS-005 PD-306 ROOM-131
#[then("every operation eventually finishes")]
async fn then_every_operation_finishes(world: &mut DaliWorld) {
    wait_for_every_operation_to_finish(world);
}

const FULL_SEGMENT_OPERATION_TIMEOUT: Duration = Duration::from_secs(90);

// PD-240 COMM-098 PD-318 KEYPAD-030 KEYPAD-032 KEYPAD-033 KEYPAD-034 KEYPAD-036 KEYPAD-037 KEYPAD-038 KEYPAD-040 KEYPAD-041 KEYPAD-050 KEYPAD-051 KEYPAD-052 KEYPAD-053 KEYPAD-055 KEYPAD-056 KEYPAD-057 KEYPAD-058 KEYPAD-059 KEYPAD-060 KEYPAD-061 KEYPAD-062 KEYPAD-063 KEYPAD-064 KEYPAD-065 KEYPAD-067 KEYPAD-068 KEYPAD-069 KEYPAD-070 KEYPAD-071 KEYPAD-072 KEYPAD-076 KEYPAD-077 KEYPAD-078 KEYPAD-079 KEYPAD-080 KEYPAD-081 KEYPAD-082 KEYPAD-083 KEYPAD-084 KEYPAD-085 KEYPAD-086 KEYPAD-088 KEYPAD-089 KEYPAD-090 KEYPAD-091 KEYPAD-092 KEYPAD-122 KEYPAD-123 KEYPAD-124 KEYPAD-125 KEYPAD-126 KEYPAD-127 KEYPAD-128 KEYPAD-129 KEYPAD-130 KEYPAD-131 KEYPAD-132 KEYPAD-133 KEYPAD-134 KEYPAD-135 KEYPAD-136 KEYPAD-137 CLU-429 CLU-430 RED-073 RED-074 RED-081 RED-083 RED-088 BTN-082 BTN-083 BTN-084 KEYPAD-138 KEYPAD-140 KEYPAD-141 KEYPAD-142 KEYPAD-147 ROOM-147 ROOM-150
#[then("the last operation eventually succeeds within the full-segment budget")]
async fn then_full_segment_operation_succeeds(world: &mut DaliWorld) {
    wait_for_operation_status_within(world, "succeeded", FULL_SEGMENT_OPERATION_TIMEOUT);
}

// KEYPAD-037 KEYPAD-058 KEYPAD-083 KEYPAD-086 KEYPAD-090
#[then("the last operation eventually fails within the full-segment budget")]
async fn then_full_segment_operation_fails(world: &mut DaliWorld) {
    wait_for_operation_status_within(world, "failed", FULL_SEGMENT_OPERATION_TIMEOUT);
}

const GROUP_APPLY_PACING_TIMEOUT: Duration = Duration::from_secs(14);

// GRP-066
#[then("the last operation eventually succeeds within the group-apply pacing budget")]
async fn then_group_apply_operation_succeeds(world: &mut DaliWorld) {
    wait_for_operation_status_within(world, "succeeded", GROUP_APPLY_PACING_TIMEOUT);
}

// ADP-021 ADP-022 ADP-023 INP-077 INP-080 INP-081 PD-103 PD-156 PD-164 PD-169 PD-183 PD-194 RULE-022 SCN-062 SYS-231 SYS-233 ADP-025 ADP-026 PD-267 PD-268 POLICY-010 POLICY-011 COMM-099 COMM-101 HCL-079 INP-096 PD-285 CFG-012 PD-288 PD-289 PD-293 PD-294 PD-299 POLICY-023 PD-300 CLU-321 INP-112 INP-113 INP-114 INP-118 INP-125 INP-126 INP-128 INP-131 KEYPAD-035 KEYPAD-042 KEYPAD-072 RULE-129 ROOM-022 ROOM-127 ROOM-136 ROOM-137 ROOM-139
#[then("the last operation eventually fails")]
async fn then_last_operation_eventually_fails(world: &mut DaliWorld) {
    wait_for_operation_status(world, "failed");
}

// ADP-021 ADP-022 ADP-023 PD-164 PD-169 PD-183 SYS-231 SYS-233 ADP-025 ADP-026 PD-267 PD-268 POLICY-010 POLICY-011 COMM-099 COMM-101 HCL-079 PD-285 CFG-012 PD-293 PD-294 PD-299 POLICY-023 PD-300 ROOM-022 ROOM-136 ROOM-139
#[then(regex = r#"^the operation error code should be "(\w+)"$"#)]
async fn then_operation_error_code(world: &mut DaliWorld, code: String) {
    let json = last_json(world);
    assert_eq!(
        json.pointer("/error/code").and_then(Value::as_str),
        Some(code.as_str()),
        "operation view: {json:?}"
    );
}

// ADP-021 ADP-022 ADP-023 INP-077 INP-080 INP-081 PD-183 RULE-022 ADP-025 ADP-026 POLICY-010 POLICY-011 HCL-079 INP-096 CFG-012 PD-288 PD-289 PD-293 PD-294 PD-299 POLICY-023 PD-300 CLU-321 INP-112 INP-113 INP-114 INP-118 INP-125 INP-126 INP-128 INP-131 KEYPAD-035 KEYPAD-037 KEYPAD-072 KEYPAD-083 KEYPAD-090 RULE-129 ROOM-022 ROOM-136 ROOM-137
#[then(regex = r#"^the operation error message should be "(\w+)"$"#)]
async fn then_operation_error_message(world: &mut DaliWorld, message: String) {
    let json = last_json(world);
    assert_eq!(
        json.pointer("/error/message").and_then(Value::as_str),
        Some(message.as_str()),
        "operation view: {json:?}"
    );
}
