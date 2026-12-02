use std::net::Ipv4Addr;
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_platform::slice_store::SliceKey;
use dali2rust_registry_runtime::HELD_SLICE_REREAD_INTERVAL;
use dali2rust_test_support::wait_until;
use serde_json::Value;

use crate::steps::last_json;
use crate::steps::polling::fetch_json;
use crate::steps::wire::{frame_index, priorities_of, priority_of_settle_us, RELEASE};
use crate::DaliWorld;

const MAX_LABELLED_ADAPTERS: u8 = 8;

// ADP-001 ADP-002 ADP-020 COMM-001 COMM-030 COMM-080 DIAG-030 DIAG-032 GRP-001 GRP-020 GRP-030 GRP-061 GRP-063 GRP-066 HCL-001 HCL-002 HCL-010 HCL-011 HCL-043 HCL-072 HCL-073 HCL-074 HCL-075 HCL-076 INP-010 INP-011 INP-012 INP-016 INP-018 INP-071 INP-073 INP-074 INP-076 INP-079 MQTT-017 MQTT-018 OP-100 OP-101 OP-121 OP-133 PD-035 PD-061 PD-176 PD-200 PD-201 PD-220 PD-221 PD-222 PD-223 PD-230 PD-231 PERS-002 PERS-004 REG-030 REG-031 RULE-001 RULE-003 RULE-004 RULE-006 SCN-001 SCN-010 SCN-011 SCN-012 SCN-020 SCN-030 SCN-040 SCN-041 SCN-046 SCN-050 SCN-060 SCN-061 SCN-062 SCN-063 SCN-065 SCN-080 SCN-081 SCN-082 SCN-083 SCN-084 SCN-085 SCN-092 SCN-093 SET-DALI-001 SET-DALI-002 SET-DALI-005 SET-HA-001 SET-HA-002 SET-HA-010 SET-HA-019 SET-POL-001 SET-POL-002 SET-POL-014 SET-POL-017 SET-POL-019 STATS-001 STATS-002 STATS-004 STATS-005 STATS-010 SYS-001 SYS-002 SYS-004 SYS-007 SYS-008 SYS-009 SYS-010 SYS-011 SYS-012 SYS-013 SYS-014 SYS-015 SYS-016 SYS-050 SYS-210 SYS-211 SYS-213 SYS-216 SYS-241 VL-001 VL-002 VL-010 VL-011 VL-012 VL-013 VL-020 VL-025 VL-034 VL-035 VL-036 WEB-001 WEB-002 WEB-003 WEB-004 VL-100 VL-101 VL-102 VL-103 ADP-026 SYS-251 SYS-252 SYS-253 RULE-027 WS-059 RED-029 RED-026 ADP-028 ADP-029 ADP-030 ADP-031 ADP-032 ADP-033 COMM-100 COMM-101 RULE-030 RULE-031 RULE-033 RULE-034 RULE-036 RULE-038 RULE-032 RULE-081 RULE-084 RULE-085 INP-097 ADP-034 HCL-080 HCL-082 RULE-086 RULE-088 COMM-110 COMM-111 COMM-113 RULE-089 COMM-115 PERS-006 SCN-095 SCN-096 SCN-097 CFG-001 CFG-002 CFG-003 CFG-004 CFG-005 CFG-007 CFG-008 CFG-011 DIAG-033 HCL-077 INP-082 INP-083 INP-085 INP-087 INP-088 PD-260 PD-261 PD-262 PD-263 PD-265 POLICY-001 POLICY-002 POLICY-008 POLICY-009 RED-001 RED-002 RED-004 RED-020 RED-021 RED-023 RED-024 RED-027 RULE-025 RULE-026 STATS-006 SYS-242 VL-104 CFG-013 MQTT-026 PERS-007 GRP-076 SCN-098 SCN-099 VL-107 GRP-077 VL-108 SET-POL-021 POLICY-013 POLICY-014 POLICY-019 POLICY-020 POLICY-021 SET-DALI-011 RED-035 RED-036 SET-DALI-018 RED-037 SET-DALI-019 SET-DALI-022 RULE-095 INP-104 INP-108 INP-109 SET-DISP-001 SET-DISP-003 SET-DISP-007 SET-DISP-008 CLU-001 CLU-002 CLU-003 CLU-004 CLU-009 CLU-011 CLU-012 CLU-013 CLU-014 CLU-015 CLU-019 CLU-020 CLU-021 CLU-026 CLU-028 CLU-031 CLU-032 CLU-033 CLU-034 CLU-035 CLU-036 CLU-039 CLU-042 CLU-043 CLU-044 CLU-045 CLU-046 CLU-048 CLU-049 CLU-050 CLU-051 CLU-052 CLU-053 CLU-054 CLU-055 CLU-056 CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-071 CLU-072 CLU-074 CLU-076 CLU-085 CLU-186 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-147 CLU-200 CLU-201 CLU-202 CLU-203 CLU-205 CLU-209 CLU-248 CLU-249 CLU-226 CLU-229 RULE-096 RULE-097 CLU-261 CLU-262 CLU-274 CLU-320 CLU-321 CLU-324 CLU-325 CLU-326 CLU-328 CLU-329 CLU-350 CLU-361 CLU-362 CLU-363 CLU-364 CLU-365 CLU-366 CLU-367 CLU-390 CLU-395 CLU-397 VL-120 MQTT-051
#[when(regex = r#"^I send a (GET|POST|PUT|DELETE|PATCH) request to "([^"]+)"$"#)]
async fn send_http_request(world: &mut DaliWorld, method: String, path: String) {
    world.send_http_request(&method, &path, None, "");
}

// ADP-021 ADP-022 ADP-023 ADP-024 COMM-001 COMM-004 COMM-007 COMM-008 COMM-010 COMM-030 COMM-032 COMM-033 COMM-034 COMM-035 COMM-036 COMM-038 COMM-052 COMM-055 COMM-056 COMM-114 COMM-080 COMM-081 COMM-082 COMM-083 COMM-084 COMM-087 COMM-088 COMM-089 COMM-090 COMM-091 COMM-092 COMM-093 COMM-094 COMM-095 HCL-020 HCL-022 HCL-051 HCL-054 HCL-056 HCL-057 HCL-060 HCL-061 HCL-062 HCL-063 HCL-064 MQTT-009 MQTT-014 OP-120 PD-030 PD-032 PD-033 PD-034 PD-038 PD-100 PD-101 PD-158 PD-181 PD-182 PD-183 PD-184 PD-185 PD-186 PD-187 PD-188 PD-241 PD-242 PD-243 PD-244 PD-252 PD-253 PD-254 PD-255 RULE-001 RULE-002 RULE-008 RULE-021 RULE-022 SCN-086 SCN-087 SCN-088 SCN-089 SCN-090 SCN-091 SET-HA-020 SYS-233 SYS-236 SYS-239 SYS-241 ADP-025 PD-267 PD-268 COMM-097 COMM-098 COMM-099 RULE-027 COMM-100 COMM-101 RULE-031 RULE-032 RULE-033 RULE-037 RULE-038 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-065 RULE-066 RULE-067 RULE-091 RULE-068 RULE-069 RULE-070 PD-285 ADP-036 INP-091 INP-092 PD-275 PD-277 PD-280 PD-281 PD-282 PD-283 RED-030 SYS-254 INP-093 COMM-110 COMM-111 COMM-112 COMM-113 RULE-089 COMM-104 INP-098 INP-099 COMM-115 COMM-096 COMM-102 COMM-103 HCL-077 HCL-078 MQTT-022 RULE-026 SYS-244 MQTT-026 PD-286 PD-287 PD-288 PD-289 PD-290 SET-DALI-010 RULE-093 RULE-094 RULE-095 PD-306 PD-307 PD-308 PD-312 PD-313 PD-314 PD-315 CLU-028 CLU-029 CLU-030 CLU-031 CLU-032 CLU-033 CLU-034 CLU-035 CLU-036 CLU-037 CLU-038 CLU-039 CLU-040 CLU-041 CLU-042 CLU-043 CLU-044 CLU-046 CLU-052 CLU-057 CLU-065 CLU-066 CLU-067 CLU-068 CLU-069 CLU-070 CLU-084 CLU-085 CLU-086 CLU-094 CLU-095 CLU-096 CLU-097 CLU-099 CLU-100 CLU-107 CLU-108 CLU-208 RULE-098 RULE-099 RULE-100 CLU-262 CLU-270 CLU-300 CLU-301 CLU-304 CLU-305 CLU-308 CLU-328 CLU-364 CLU-365 CLU-367 CLU-368 CLU-309 CLU-310 MQTT-042 CLU-370 CLU-371 MQTT-044 MQTT-045 CLU-401
#[when(regex = r#"^I POST JSON (.+?) to "([^"]+)"$"#)]
async fn post_json_to_path(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request(
        "POST",
        &path,
        Some(body.as_bytes()),
        "application/json",
    );
}

// CLU-035 CLU-036 CLU-037 CLU-038 CLU-039 CLU-040 CLU-041 CLU-042 CLU-043 CLU-044 CLU-052 CLU-054 CLU-272 CLU-262 CLU-275 CLU-276 CLU-328 CLU-364 MQTT-042 CLU-370 CLU-371 MQTT-044 MQTT-045 CLU-401
#[when(regex = r#"^I DELETE JSON (.+?) to "([^"]+)"$"#)]
async fn delete_json_to_path(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request("DELETE", &path, Some(body.as_bytes()), "application/json");
}

// CLU-033 CLU-038
#[when(regex = r#"^I POST JSON (.+?) to "([^"]+)" (\d+) times$"#)]
async fn post_json_to_path_times(world: &mut DaliWorld, body: String, path: String, times: u32) {
    for attempt in 1..=times {
        world.send_http_request("POST", &path, Some(body.as_bytes()), "application/json");
        let status = world.last_response().map(|response| response.status);
        assert!(status.is_some_and(|s| (200..300).contains(&s)), "POST {attempt} of {times} to {path}: {status:?}");
    }
}

// CLU-106
#[when(regex = r#"^I PUT JSON (.+?) to "([^"]+)" (\d+) times$"#)]
async fn put_json_to_path_times(world: &mut DaliWorld, body: String, path: String, times: u32) {
    for attempt in 1..=times {
        world.send_http_request("PUT", &path, Some(body.as_bytes()), "application/json");
        let status = world.last_response().map(|response| response.status);
        assert!(status.is_some_and(|s| (200..300).contains(&s)), "PUT {attempt} of {times} to {path}: {status:?}");
    }
}

// ADP-027 CFG-006 CFG-010 CFG-011 CFG-012 CFG-013 CLU-045 CLU-046 CLU-047 CLU-048 CLU-049 CLU-050 CLU-051 CLU-053 CLU-054 CLU-055 CLU-056 CLU-072 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-084 CLU-085 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-110 CLU-111 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-170 CLU-172 CLU-173 CLU-174 CLU-175 CLU-176 CLU-177 CLU-178 CLU-179 CLU-180 CLU-185 CLU-187 CLU-206 CLU-207 CLU-208 CLU-209 CLU-211 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-260 CLU-261 CLU-262 CLU-263 CLU-264 CLU-265 CLU-266 CLU-267 CLU-268 CLU-269 CLU-271 CLU-273 CLU-274 CLU-275 CLU-276 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-320 CLU-321 CLU-322 CLU-323 CLU-324 CLU-325 CLU-326 CLU-327 CLU-329 CLU-354 CLU-355 CLU-356 CLU-357 CLU-358 CLU-359 COMM-092 COMM-100 COMM-101 COMM-110 COMM-111 COMM-112 COMM-113 GRP-070 GRP-072 GRP-073 GRP-078 GRP-079 GRP-080 HCL-077 HCL-078 INP-100 INP-101 INP-102 MQTT-001 MQTT-002 MQTT-003 MQTT-005 MQTT-007 MQTT-008 MQTT-012 MQTT-013 MQTT-015 MQTT-018 MQTT-019 MQTT-021 MQTT-022 MQTT-023 MQTT-024 MQTT-027 OP-100 OP-130 OP-131 OP-132 PD-037 PD-040 PD-041 PD-042 PD-043 PD-157 PD-166 PD-168 PD-179 PD-180 PD-250 PD-266 PD-271 PD-276 PD-303 PD-304 PD-305 PERS-009 RED-023 RULE-003 RULE-004 RULE-005 RULE-006 RULE-020 RULE-021 RULE-022 RULE-023 RULE-024 RULE-025 RULE-026 RULE-027 RULE-030 RULE-031 RULE-032 RULE-033 RULE-034 RULE-035 RULE-037 RULE-038 RULE-039 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-065 RULE-066 RULE-067 RULE-068 RULE-069 RULE-070 RULE-080 RULE-081 RULE-082 RULE-083 RULE-084 RULE-085 RULE-086 RULE-087 RULE-088 RULE-089 RULE-090 RULE-091 RULE-092 RULE-093 RULE-094 RULE-095 RULE-096 RULE-097 RULE-098 RULE-100 RULE-101 SCN-051 SYS-210 SYS-235 SYS-240 VL-020 VL-034 VL-035 VL-036 VL-050 VL-051 VL-052 VL-053 VL-054 VL-100 VL-102 VL-109 VL-110 WS-003 WS-004 WS-013 WS-030 WS-032 WS-040 WS-041 WS-045 WS-046 WS-059 CLU-362 CLU-363 MQTT-030 MQTT-042 MQTT-043 CLU-391 CLU-392 CLU-393 CLU-394 CLU-309 CLU-310 CLU-369 CLU-398 CLU-399 MQTT-046 MQTT-047 MQTT-048 MQTT-050
#[when(regex = r#"^I PUT JSON (.+?) to "([^"]+)"$"#)]
async fn put_json_to_path(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request(
        "PUT",
        &path,
        Some(body.as_bytes()),
        "application/json",
    );
}

// ADP-010 ADP-011 ADP-012 ADP-021 ADP-022 ADP-023 ADP-024 ADP-025 ADP-026 ADP-027 ADP-028 ADP-030 ADP-035 ADP-036 CFG-002 CFG-008 CFG-009 CFG-012 CLU-002 CLU-003 CLU-004 CLU-005 CLU-006 CLU-007 CLU-008 CLU-009 CLU-010 CLU-011 CLU-012 CLU-013 CLU-014 CLU-015 CLU-016 CLU-017 CLU-018 CLU-019 CLU-020 CLU-022 CLU-023 CLU-024 CLU-025 CLU-026 CLU-027 CLU-028 CLU-034 CLU-035 CLU-039 CLU-040 CLU-041 CLU-042 CLU-043 CLU-044 CLU-057 CLU-058 CLU-059 CLU-060 CLU-061 CLU-062 CLU-063 CLU-064 CLU-065 CLU-066 CLU-067 CLU-068 CLU-069 CLU-070 CLU-071 CLU-072 CLU-073 CLU-074 CLU-075 CLU-076 CLU-077 CLU-078 CLU-079 CLU-080 CLU-081 CLU-082 CLU-083 CLU-084 CLU-085 CLU-086 CLU-087 CLU-088 CLU-089 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-098 CLU-099 CLU-100 CLU-101 CLU-102 CLU-103 CLU-104 CLU-105 CLU-106 CLU-107 CLU-108 CLU-109 CLU-110 CLU-111 CLU-120 CLU-121 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-146 CLU-147 CLU-170 CLU-171 CLU-172 CLU-173 CLU-174 CLU-175 CLU-176 CLU-177 CLU-178 CLU-179 CLU-180 CLU-181 CLU-185 CLU-186 CLU-187 CLU-200 CLU-201 CLU-202 CLU-203 CLU-204 CLU-205 CLU-206 CLU-207 CLU-208 CLU-209 CLU-210 CLU-211 CLU-220 CLU-221 CLU-222 CLU-223 CLU-224 CLU-225 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-240 CLU-241 CLU-242 CLU-243 CLU-244 CLU-245 CLU-246 CLU-247 CLU-248 CLU-249 CLU-250 CLU-251 CLU-252 CLU-262 CLU-263 CLU-264 CLU-265 CLU-266 CLU-267 CLU-268 CLU-269 CLU-270 CLU-271 CLU-272 CLU-273 CLU-274 CLU-275 CLU-276 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-323 CLU-326 CLU-327 CLU-328 CLU-350 CLU-351 CLU-354 CLU-355 CLU-356 CLU-357 CLU-358 CLU-359 COMM-100 COMM-115 GRP-020 GRP-021 GRP-074 GRP-075 GRP-076 GRP-077 HCL-028 HCL-029 HCL-030 HCL-031 HCL-046 HCL-047 HCL-048 HCL-049 INP-013 INP-017 INP-030 INP-031 INP-032 INP-072 INP-073 INP-075 INP-077 INP-078 INP-080 INP-081 INP-086 INP-089 INP-090 INP-094 INP-096 MQTT-008 MQTT-010 MQTT-025 MQTT-026 MQTT-028 MQTT-030 MQTT-035 PD-027 PD-028 PD-029 PD-035 PD-036 PD-037 PD-060 PD-061 PD-062 PD-063 PD-176 PD-177 PD-192 PD-193 PD-250 PD-265 PD-274 PD-278 PD-279 PD-289 PD-290 PD-291 PD-292 PD-293 PD-294 PD-295 PD-296 PD-297 PD-298 PD-299 PD-300 PD-301 PD-302 PERS-002 PERS-005 PERS-006 PERS-007 PERS-008 PERS-009 POL-030 POL-031 POLICY-002 POLICY-003 POLICY-004 POLICY-005 POLICY-007 POLICY-008 POLICY-010 POLICY-011 POLICY-012 POLICY-013 POLICY-014 POLICY-015 POLICY-017 POLICY-018 POLICY-019 POLICY-020 POLICY-021 POLICY-022 POLICY-023 PWR-006 RED-002 RED-003 RED-004 RED-005 RED-006 RED-007 RED-008 RED-024 RED-026 RED-027 RED-028 RED-032 RED-033 RED-035 RED-036 RED-037 RULE-006 RULE-007 RULE-022 RULE-023 RULE-086 RULE-087 RULE-088 RULE-089 RULE-090 SCN-020 SCN-021 SCN-040 SCN-041 SCN-042 SCN-043 SCN-044 SCN-045 SCN-046 SCN-047 SCN-048 SCN-094 SCN-098 SCN-099 SET-DALI-002 SET-DALI-003 SET-DALI-004 SET-DALI-005 SET-DALI-006 SET-DALI-009 SET-DALI-011 SET-DALI-017 SET-DALI-018 SET-DALI-019 SET-DALI-021 SET-DALI-023 SET-DISP-002 SET-DISP-003 SET-DISP-004 SET-DISP-005 SET-DISP-006 SET-DISP-007 SET-DISP-008 SET-DISP-010 SET-DISP-011 SET-DISP-012 SET-DISP-013 SET-HA-001 SET-HA-010 SET-HA-011 SET-HA-012 SET-HA-013 SET-HA-014 SET-HA-015 SET-HA-016 SET-HA-017 SET-HA-018 SET-HA-019 SET-POL-010 SET-POL-011 SET-POL-012 SET-POL-013 SET-POL-014 SET-POL-015 SET-POL-016 SET-POL-017 SET-POL-018 SET-POL-019 SET-POL-020 SET-POL-021 SYS-216 VL-012 VL-020 VL-022 VL-023 VL-024 VL-025 VL-026 VL-105 VL-106 VL-107 VL-108 CLU-360 CLU-361 CLU-363 CLU-364 CLU-365 CLU-366 CLU-367 MQTT-042 MQTT-043 CLU-390 CLU-391 CLU-392 CLU-393 CLU-394 CLU-395 CLU-396 CLU-397 VL-120 VL-121 CLU-309 CLU-310 CLU-368 CLU-369 CLU-398 CLU-399 CLU-370 CLU-371 MQTT-044 MQTT-045 MQTT-046 MQTT-047 MQTT-048 MQTT-049 MQTT-050 MQTT-051 MQTT-052 CLU-400 CLU-401
#[when(regex = r#"^I PATCH JSON (.+?) to "([^"]+)"$"#)]
async fn patch_json_to_path(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request(
        "PATCH",
        &path,
        Some(body.as_bytes()),
        "application/json",
    );
}

// SYS-230 SYS-231 SYS-233 SYS-234
#[when(regex = r#"^I PUT JSON (.+?) to "([^"]+)" in background$"#)]
async fn put_json_to_path_background(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request_background("PUT", &path, Some(body.as_bytes()), "application/json");
}

// COMM-093 COMM-094 COMM-095 SYS-232
#[when(regex = r#"^I POST JSON (.+?) to "([^"]+)" in background$"#)]
async fn post_json_to_path_background(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request_background("POST", &path, Some(body.as_bytes()), "application/json");
}

// PERS-002 SET-POL-017 PERS-004 PERS-005 SET-HA-019 SET-POL-019 PERS-006 SCN-097 PERS-007 PERS-008 PERS-009 SCN-099 GRP-077 VL-108 SET-POL-021 SET-DALI-015 SET-DALI-016 SET-DALI-017 SET-DALI-020 SET-DISP-008 CLU-012 CLU-042 CLU-053 CLU-140 CLU-395 CLU-396
#[when("I restart the host stack")]
async fn restart_host_stack(world: &mut DaliWorld) {
    world.restart_server();
}

// ADP-011 ADP-012 ADP-024 ADP-035 ADP-036 CFG-003 CFG-004 CFG-005 CFG-006 CLU-003 CLU-006 CLU-007 CLU-013 CLU-031 CLU-039 CLU-043 CLU-044 CLU-046 CLU-048 CLU-051 CLU-054 CLU-055 CLU-085 CLU-086 CLU-108 CLU-228 CLU-229 CLU-261 CLU-265 CLU-268 CLU-269 CLU-275 CLU-356 CLU-359 COMM-036 COMM-097 COMM-098 COMM-102 COMM-103 COMM-104 COMM-111 COMM-114 GRP-021 GRP-072 GRP-074 GRP-075 GRP-080 HCL-002 HCL-011 HCL-021 HCL-023 HCL-024 HCL-025 HCL-026 HCL-029 HCL-031 HCL-032 HCL-033 HCL-034 HCL-035 HCL-036 HCL-037 HCL-038 HCL-039 HCL-040 HCL-041 HCL-042 HCL-044 HCL-045 HCL-046 HCL-047 HCL-048 HCL-049 HCL-073 HCL-074 HCL-080 HCL-081 INP-086 INP-087 INP-088 INP-089 INP-090 INP-091 INP-092 INP-093 INP-094 INP-098 INP-099 OP-121 PD-028 PD-029 PD-032 PD-033 PD-042 PD-043 PD-061 PD-101 PD-177 PD-179 PD-180 PD-182 PD-187 PD-193 PD-222 PD-223 PD-231 PD-255 PD-261 PD-263 PD-274 PD-275 PD-276 PD-277 PD-278 PD-280 PD-281 PD-282 PD-283 PD-284 PD-295 PD-296 PD-297 PD-298 PD-301 PD-302 PD-304 PD-313 PD-318 POLICY-004 POLICY-005 POLICY-006 POLICY-012 POLICY-014 POLICY-015 POLICY-016 RED-003 RED-004 RED-005 RED-006 RED-007 RED-022 RED-023 RED-025 RED-030 RED-035 RED-036 RULE-086 RULE-087 RULE-088 SCN-011 SCN-012 SCN-021 SCN-042 SCN-043 SCN-044 SCN-045 SCN-047 SCN-048 SCN-051 SCN-065 SCN-082 SCN-087 SCN-088 SCN-089 SCN-090 SCN-091 SCN-094 SET-DALI-003 SET-DALI-004 SET-DALI-006 SET-DALI-010 SET-DALI-018 SET-DISP-004 SET-DISP-005 SET-DISP-006 SET-HA-011 SET-HA-012 SET-HA-013 SET-HA-014 SET-HA-015 SET-HA-016 SET-HA-017 SET-POL-011 SET-POL-012 SET-POL-013 SET-POL-015 SET-POL-016 SET-POL-020 SYS-216 SYS-254 SYS-255 VL-002 VL-013 VL-022 VL-023 VL-024 VL-026 VL-034 VL-050 VL-051 VL-052 VL-101 VL-103 VL-105 VL-106 VL-110 WEB-004 CLU-393 CLU-394 VL-121
#[then(regex = r#"^the JSON error should be "([^"]*)"$"#)]
async fn json_error_should_be(world: &mut DaliWorld, code: String) {
    let val = last_json(world);
    assert_eq!(
        val.get("error").and_then(|v| v.as_str()),
        Some(code.as_str()),
        "expected error={code}, got {val:?}"
    );
}

// ADP-002 ADP-010 ADP-024 ADP-027 ADP-028 ADP-029 ADP-030 ADP-031 ADP-032 ADP-033 ADP-036 CLU-001 CLU-002 CLU-003 CLU-005 CLU-008 CLU-009 CLU-010 CLU-012 CLU-013 CLU-020 CLU-021 CLU-028 CLU-029 CLU-031 CLU-032 CLU-033 CLU-034 CLU-035 CLU-040 CLU-042 CLU-043 CLU-044 CLU-046 CLU-048 CLU-083 CLU-085 CLU-107 CLU-181 CLU-186 CLU-227 CLU-228 CLU-229 CLU-261 CLU-265 CLU-271 CLU-275 CLU-276 CLU-322 CLU-323 CLU-325 CLU-356 CLU-357 CLU-358 CLU-359 GRP-020 GRP-063 GRP-066 HCL-010 HCL-027 PD-027 PD-030 PD-038 PD-060 PD-061 PD-062 PD-063 PD-100 PD-181 PD-184 PD-185 PD-186 PD-192 PD-252 PD-279 PD-291 PD-295 PD-296 PD-297 PD-301 PD-302 PD-312 PERS-002 PERS-004 PERS-006 PERS-007 RED-001 RED-002 RED-004 RED-008 RED-020 RED-035 RED-036 SCN-010 SCN-020 SCN-060 SCN-080 SCN-086 SET-DALI-018 SET-HA-001 SET-HA-002 SET-HA-010 SET-HA-018 SET-HA-019 SET-HA-020 SYS-243 SYS-244 VL-010 VL-011 VL-012 VL-020 VL-025 CLU-364 CLU-365 CLU-367 CLU-393 CLU-394 VL-120 CLU-398 CLU-399
#[then(regex = r#"^the JSON field "([^"]*)" should be "([^"]*)"$"#)]
async fn json_field_string(world: &mut DaliWorld, field: String, expected: String) {
    let val = last_json(world);
    let got = val.get(&field).and_then(|v| v.as_str()).unwrap_or_default();
    assert_eq!(got, expected.as_str(), "field {field}: got {got}");
}

// SET-POL-002 SET-POL-014 GRP-076 SCN-098 SCN-099 VL-107 GRP-077 VL-108 POLICY-001 POLICY-013 POLICY-014 RED-036 SET-DALI-018 SET-DISP-001 SET-DISP-002 SET-DISP-003 SET-DISP-007 SET-DISP-008
#[then(regex = r#"^the JSON field "([^"]*)" should equal (.+)$"#)]
async fn json_field_should_equal(world: &mut DaliWorld, field: String, expected_json: String) {
    let val = last_json(world);
    let expected: Value =
        serde_json::from_str(&expected_json).expect("expected literal must be valid JSON");
    assert_eq!(
        val.get(&field),
        Some(&expected),
        "field {field}: got {val:?}"
    );
}

// OP-120
#[then(regex = r#"^the JSON field "([^"]*)" should be one of "([^"]*)"$"#)]
async fn json_field_one_of(world: &mut DaliWorld, field: String, expected_csv: String) {
    let val = last_json(world);
    let got = val.get(&field).and_then(|v| v.as_str()).unwrap_or_default();
    let expected: Vec<_> = expected_csv.split(',').map(str::trim).collect();
    assert!(
        expected.contains(&got),
        "field {field}: got {got}, expected one of {expected:?}"
    );
}

// GRP-063 OP-120 PD-100 SCN-063 SET-HA-020
#[then(regex = r#"^the JSON field "([^"]*)" should be non-empty$"#)]
async fn json_field_nonempty(world: &mut DaliWorld, field: String) {
    let val = last_json(world);
    let s = val
        .get(&field)
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    assert!(!s.is_empty(), "field {field} should be non-empty, got {val:?}");
}

// GRP-061 VL-011 VL-034 VL-053 HCL-072 HCL-076 PD-063 SCN-061 SET-HA-001 DIAG-030 ADP-034
#[then(regex = r#"^the JSON field "([^"]*)" should be absent$"#)]
async fn json_field_absent(world: &mut DaliWorld, field: String) {
    let val = last_json(world);
    assert!(
        val.get(&field).is_none(),
        "expected field {field} absent, got {val:?}"
    );
}

// ADP-002 ADP-010 ADP-021 ADP-024 HCL-010 HCL-072 HCL-075 PD-176 PERS-002 REG-031 SCN-010 SCN-062 SCN-063 SCN-084 SET-DALI-001 SET-DALI-002 SET-DALI-005 SET-HA-001 SET-HA-002 SET-HA-010 SET-POL-001 SET-POL-002 SET-POL-014 SET-POL-018 SET-POL-019 SCN-097 CFG-008 HCL-077 POLICY-001 POLICY-002 POLICY-008 RED-001 RED-002 RED-020 RED-024 RED-027 PWR-006 SET-POL-021 SET-DALI-011 SET-DALI-017 RED-035 RED-037 SET-DALI-021 SET-DISP-001 SET-DISP-002 SET-DISP-003 CLU-001 CLU-002 CLU-003 CLU-004 CLU-009 CLU-010 CLU-012 CLU-013 CLU-186
#[then(regex = r#"^the JSON boolean field "([^"]*)" should be (true|false)$"#)]
async fn json_boolean_field(world: &mut DaliWorld, field: String, expected: String) {
    let val = last_json(world);
    assert_eq!(
        val.get(&field).and_then(|v| v.as_bool()),
        Some(expected == "true"),
        "expected field {field} == {expected}, got {val:?}"
    );
}

// ADP-020 SET-POL-002 SET-POL-010 SET-POL-014 SET-POL-017 SCN-010 SET-HA-002 POLICY-002 RED-001 RED-002 SET-DISP-001 SET-DISP-002 SET-DISP-003 SET-DISP-007 SET-DISP-008 CLU-001 CLU-002 CLU-011 CLU-012 CLU-028 CLU-030 CLU-034 CLU-035 CLU-037 CLU-038 CLU-040 CLU-042 CLU-364
#[then(regex = r#"^the JSON numeric field "([^"]*)" should be (\d+)$"#)]
async fn json_numeric_field(world: &mut DaliWorld, field: String, expected: u64) {
    let val = last_json(world);
    assert_eq!(
        val.get(&field).and_then(|v| v.as_u64()),
        Some(expected),
        "expected field {field} == {expected}, got {val:?}"
    );
}

// INP-010 INP-018 INP-071 INP-076 INP-079 PD-200 PD-201 PD-220 PD-230 RULE-001 RULE-002 RULE-003 RULE-006 STATS-002 VL-010 VL-020 VL-034 VL-035 VL-100 RED-029 RED-026 COMM-100 COMM-101 RULE-081 RULE-084 INP-097 COMM-111 COMM-113 RULE-089 COMM-115 INP-083 RED-020 RED-023 RULE-026 GRP-076 SCN-098 VL-107 SET-DALI-011 SET-DALI-019 SET-DALI-022 CLU-001 CLU-002 CLU-012 CLU-028 CLU-033 CLU-034 CLU-037 CLU-038 CLU-039 CLU-041 CLU-042 CLU-043 CLU-045 CLU-046 CLU-047 CLU-048 CLU-052 CLU-053 CLU-055 CLU-057 CLU-059 CLU-060 CLU-061 CLU-063 CLU-064 CLU-072 CLU-085 CLU-140 CLU-141 CLU-142 CLU-143 CLU-144 CLU-145 CLU-147 CLU-200 CLU-203 CLU-209 CLU-248 CLU-226 CLU-229 RULE-096 RULE-097 RULE-099 CLU-261 CLU-265 CLU-274 CLU-320 CLU-322 CLU-323 CLU-326 CLU-361 CLU-362 CLU-363 CLU-366 CLU-393 CLU-394 CLU-398 CLU-399
#[then(regex = r#"^the JSON pointer "([^"]*)" should be (\d+)$"#)]
async fn json_pointer_number(world: &mut DaliWorld, pointer: String, expected: u64) {
    let val = last_json(world);
    assert_eq!(
        val.pointer(&pointer).and_then(Value::as_u64),
        Some(expected),
        "expected {pointer} == {expected}, got {val:?}"
    );
}

// ADP-029 ADP-030 ADP-032 ADP-033 CFG-007 CLU-028 CLU-057 CLU-059 CLU-060 CLU-061 CLU-062 CLU-064 CLU-069 CLU-072 CLU-140 CLU-141 CLU-142 CLU-143 CLU-145 CLU-146 CLU-147 CLU-200 CLU-201 CLU-202 CLU-203 CLU-248 CLU-262 CLU-320 CLU-326 CLU-328 CLU-355 COMM-097 COMM-100 COMM-104 COMM-111 COMM-115 GRP-076 INP-011 INP-013 INP-071 INP-073 INP-098 INP-099 PD-265 RED-027 RED-035 RULE-001 RULE-002 RULE-004 RULE-026 RULE-089 RULE-096 RULE-097 RULE-099 SCN-098 SET-DALI-019 SET-DALI-021 VL-011 VL-107 CLU-361 CLU-362 MQTT-046 MQTT-047 MQTT-048 MQTT-049 MQTT-050 MQTT-051
#[then(regex = r#"^the JSON pointer "([^"]*)" should be "([^"]*)"$"#)]
async fn json_pointer_string(world: &mut DaliWorld, pointer: String, expected: String) {
    let val = last_json(world);
    assert_eq!(
        val.pointer(&pointer).and_then(Value::as_str),
        Some(expected.as_str()),
        "expected {pointer} == {expected}, got {val:?}"
    );
}

// INP-010 INP-011 INP-013 INP-071 INP-074 PD-035 PD-036 RULE-001 RULE-004 RULE-006 STATS-002 VL-025 RED-026 COMM-100 RULE-086 RULE-088 COMM-115 INP-082 INP-083 RED-027 POLICY-019 POLICY-020 POLICY-021 CLU-004 CLU-045 CLU-047 CLU-049 CLU-053 CLU-054 CLU-057 CLU-248 CLU-320 CLU-326 CLU-328 CLU-350 CLU-362 CLU-363 CLU-390 VL-120
#[then(regex = r#"^the JSON pointer "([^"]*)" should be (true|false)$"#)]
async fn json_pointer_bool(world: &mut DaliWorld, pointer: String, expected: String) {
    let val = last_json(world);
    assert_eq!(
        val.pointer(&pointer).and_then(Value::as_bool),
        Some(expected == "true"),
        "expected {pointer} == {expected}, got {val:?}"
    );
}

// INP-011 INP-079 VL-011 RULE-027 WS-059 ADP-031 ADP-033 CFG-011 INP-082 POLICY-001 POLICY-003 SET-DALI-019 SET-DALI-022 INP-104 INP-108 INP-109 CLU-001 CLU-008 CLU-026 CLU-015 CLU-201 CLU-202 CLU-203 CLU-209 CLU-248
#[then(regex = r#"^the JSON pointer "([^"]*)" should be null$"#)]
async fn json_pointer_null(world: &mut DaliWorld, pointer: String) {
    let val = last_json(world);
    assert_eq!(
        val.pointer(&pointer),
        Some(&Value::Null),
        "expected {pointer} to be null, got {val:?}"
    );
}

// PD-200 PD-201 PD-221 RED-029 RULE-085 COMM-100 PD-260 PD-262 PD-265 POLICY-021 SET-DALI-022 CLU-019 CLU-028 CLU-031 CLU-033 CLU-036 CLU-043 CLU-044 CLU-045 CLU-048 CLU-050 CLU-057 CLU-058 CLU-061 CLU-062 CLU-071 CLU-143 CLU-144 CLU-200 CLU-320 CLU-064 CLU-361 CLU-362 CLU-001 CLU-395
#[then(regex = r#"^the JSON pointer "([^"]*)" should be absent$"#)]
async fn json_pointer_absent(world: &mut DaliWorld, pointer: String) {
    let val = last_json(world);
    assert!(
        val.pointer(&pointer).is_none(),
        "expected {pointer} absent, got {val:?}"
    );
}

// PD-266 INP-010 RULE-026 CLU-248
#[then(regex = r#"^the JSON pointer "([^"]*)" should be greater than (\d+)$"#)]
async fn json_pointer_greater_than(world: &mut DaliWorld, pointer: String, floor: u64) {
    let val = last_json(world);
    let got = val.pointer(&pointer).and_then(Value::as_u64);
    assert!(
        got.is_some_and(|n| n > floor),
        "expected {pointer} > {floor}, got {got:?} in {val:?}"
    );
}

// RED-026
#[then(regex = r#"^the JSON pointer "([^"]*)" should be at least the JSON pointer "([^"]*)"$"#)]
async fn json_pointer_at_least_pointer(world: &mut DaliWorld, left: String, right: String) {
    let val = last_json(world);
    let a = val.pointer(&left).and_then(Value::as_u64);
    let b = val.pointer(&right).and_then(Value::as_u64);
    assert!(
        a.zip(b).is_some_and(|(a, b)| a >= b),
        "expected {left} >= {right}, got {a:?} and {b:?} in {val:?}"
    );
}

// RED-029 CLU-361
#[then(regex = r#"^the JSON pointer "([^"]*)" should be a count$"#)]
async fn json_pointer_count(world: &mut DaliWorld, pointer: String) {
    let val = last_json(world);
    assert!(
        val.pointer(&pointer).is_some_and(Value::is_u64),
        "expected {pointer} to be a count, got {val:?}"
    );
}

// PD-200 PD-220 PD-222 PD-230 PD-201 PD-221 CFG-001
#[then(regex = r#"^the JSON pointer "([^"]*)" should be present$"#)]
async fn json_pointer_present(world: &mut DaliWorld, pointer: String) {
    let val = last_json(world);
    assert!(
        val.pointer(&pointer).is_some(),
        "expected {pointer} present, got {val:?}"
    );
}

// DIAG-122 DIAG-132 DIAG-403
#[when(regex = r#"I POST invalid JSON "([^"]*)" to "([^"]+)""#)]
async fn send_post_with_invalid_json(world: &mut DaliWorld, body: String, path: String) {
    world.send_http_request("POST", &path, Some(body.as_bytes()), "application/json");
}

// ADP-001 ADP-002 ADP-010 ADP-011 ADP-012 ADP-020 ADP-021 ADP-022 ADP-023 ADP-024 ADP-025 ADP-026 ADP-027 ADP-028 ADP-029 ADP-031 ADP-032 ADP-033 ADP-034 ADP-035 ADP-036 BUS-013 BUS-014 BUS-016 CFG-001 CFG-002 CFG-003 CFG-004 CFG-005 CFG-006 CFG-007 CFG-008 CFG-009 CFG-010 CFG-011 CFG-012 CFG-013 CLU-001 CLU-002 CLU-003 CLU-004 CLU-005 CLU-006 CLU-007 CLU-008 CLU-009 CLU-010 CLU-011 CLU-012 CLU-013 CLU-014 CLU-015 CLU-019 CLU-020 CLU-021 CLU-023 CLU-024 CLU-026 CLU-027 CLU-028 CLU-029 CLU-030 CLU-031 CLU-032 CLU-033 CLU-034 CLU-035 CLU-036 CLU-037 CLU-038 CLU-039 CLU-040 CLU-041 CLU-042 CLU-043 CLU-044 CLU-045 CLU-046 CLU-047 CLU-048 CLU-049 CLU-050 CLU-051 CLU-052 CLU-053 CLU-054 CLU-055 CLU-056 CLU-057 CLU-058 CLU-059 CLU-063 CLU-064 CLU-065 CLU-067 CLU-069 CLU-071 CLU-072 CLU-074 CLU-076 CLU-077 CLU-083 CLU-084 CLU-085 CLU-086 CLU-090 CLU-091 CLU-092 CLU-093 CLU-094 CLU-095 CLU-096 CLU-097 CLU-099 CLU-100 CLU-101 CLU-107 CLU-108 CLU-110 CLU-120 CLU-121 CLU-140 CLU-141 CLU-144 CLU-146 CLU-147 CLU-181 CLU-186 CLU-200 CLU-201 CLU-205 CLU-206 CLU-207 CLU-208 CLU-224 CLU-226 CLU-227 CLU-228 CLU-229 CLU-230 CLU-248 CLU-249 CLU-260 CLU-261 CLU-262 CLU-265 CLU-268 CLU-269 CLU-271 CLU-274 CLU-275 CLU-300 CLU-301 CLU-302 CLU-303 CLU-304 CLU-305 CLU-306 CLU-307 CLU-308 CLU-320 CLU-321 CLU-322 CLU-323 CLU-324 CLU-325 CLU-328 CLU-329 CLU-350 CLU-355 CLU-356 CLU-357 CLU-358 CLU-359 COMM-001 COMM-004 COMM-007 COMM-008 COMM-010 COMM-030 COMM-032 COMM-033 COMM-034 COMM-035 COMM-036 COMM-038 COMM-052 COMM-055 COMM-056 COMM-080 COMM-081 COMM-082 COMM-083 COMM-084 COMM-087 COMM-088 COMM-089 COMM-090 COMM-091 COMM-092 COMM-093 COMM-094 COMM-095 COMM-096 COMM-097 COMM-098 COMM-099 COMM-100 COMM-101 COMM-102 COMM-103 COMM-104 COMM-110 COMM-111 COMM-112 COMM-113 COMM-114 COMM-115 DIAG-030 DIAG-031 DIAG-032 DIAG-033 DIAG-102 DIAG-103 DIAG-104 DIAG-108 DIAG-109 DIAG-112 DIAG-113 DIAG-114 DIAG-115 DIAG-116 DIAG-117 DIAG-120 DIAG-121 DIAG-122 DIAG-123 DIAG-130 DIAG-131 DIAG-132 DIAG-133 DIAG-140 DIAG-141 DIAG-150 DIAG-151 DIAG-152 DIAG-153 DIAG-154 DIAG-210 DIAG-211 DIAG-212 DIAG-213 DIAG-400 DIAG-402 DIAG-403 DIAG-404 DIAG-407 GRP-001 GRP-020 GRP-021 GRP-030 GRP-061 GRP-063 GRP-066 GRP-070 GRP-072 GRP-073 GRP-074 GRP-075 GRP-076 GRP-077 GRP-078 GRP-079 GRP-080 HCL-001 HCL-002 HCL-010 HCL-011 HCL-020 HCL-021 HCL-022 HCL-023 HCL-024 HCL-025 HCL-026 HCL-027 HCL-028 HCL-029 HCL-030 HCL-031 HCL-032 HCL-033 HCL-034 HCL-035 HCL-036 HCL-037 HCL-038 HCL-039 HCL-040 HCL-041 HCL-042 HCL-043 HCL-044 HCL-045 HCL-046 HCL-047 HCL-048 HCL-049 HCL-051 HCL-054 HCL-056 HCL-057 HCL-060 HCL-061 HCL-062 HCL-063 HCL-064 HCL-072 HCL-073 HCL-074 HCL-075 HCL-076 HCL-077 HCL-078 HCL-079 HCL-080 HCL-081 HCL-082 INP-010 INP-011 INP-012 INP-013 INP-016 INP-017 INP-018 INP-030 INP-031 INP-032 INP-071 INP-072 INP-073 INP-074 INP-075 INP-077 INP-078 INP-080 INP-081 INP-082 INP-083 INP-085 INP-086 INP-087 INP-088 INP-089 INP-090 INP-091 INP-092 INP-093 INP-094 INP-096 INP-097 INP-098 INP-099 INP-100 INP-101 INP-102 MQTT-001 MQTT-002 MQTT-003 MQTT-005 MQTT-007 MQTT-008 MQTT-009 MQTT-010 MQTT-012 MQTT-013 MQTT-014 MQTT-015 MQTT-018 MQTT-019 MQTT-021 MQTT-022 MQTT-023 MQTT-024 MQTT-025 MQTT-026 MQTT-027 MQTT-028 MQTT-035 OP-100 OP-101 OP-120 OP-121 OP-130 OP-131 OP-132 OP-133 PD-027 PD-028 PD-029 PD-030 PD-032 PD-033 PD-034 PD-035 PD-036 PD-037 PD-038 PD-040 PD-041 PD-042 PD-043 PD-060 PD-061 PD-062 PD-063 PD-100 PD-101 PD-102 PD-103 PD-104 PD-105 PD-106 PD-107 PD-150 PD-155 PD-156 PD-157 PD-158 PD-159 PD-163 PD-164 PD-165 PD-166 PD-167 PD-168 PD-169 PD-170 PD-171 PD-176 PD-177 PD-178 PD-179 PD-180 PD-181 PD-182 PD-183 PD-184 PD-185 PD-186 PD-187 PD-188 PD-189 PD-191 PD-192 PD-193 PD-194 PD-195 PD-196 PD-197 PD-198 PD-199 PD-200 PD-201 PD-220 PD-221 PD-222 PD-223 PD-230 PD-231 PD-240 PD-241 PD-242 PD-243 PD-244 PD-250 PD-251 PD-252 PD-253 PD-254 PD-255 PD-256 PD-257 PD-258 PD-260 PD-261 PD-262 PD-263 PD-265 PD-266 PD-267 PD-268 PD-271 PD-272 PD-273 PD-274 PD-275 PD-276 PD-277 PD-278 PD-279 PD-280 PD-281 PD-282 PD-283 PD-284 PD-285 PD-286 PD-287 PD-288 PD-289 PD-290 PD-291 PD-292 PD-293 PD-294 PD-295 PD-296 PD-297 PD-298 PD-299 PD-300 PD-301 PD-302 PD-303 PD-304 PD-305 PD-306 PD-307 PD-308 PD-309 PD-310 PD-311 PD-312 PD-313 PD-314 PD-315 PD-316 PD-317 PD-318 PERS-002 PERS-004 PERS-005 PERS-006 PERS-007 PERS-008 PERS-009 POL-030 POL-031 POLICY-001 POLICY-002 POLICY-003 POLICY-004 POLICY-005 POLICY-006 POLICY-007 POLICY-008 POLICY-009 POLICY-010 POLICY-011 POLICY-012 POLICY-013 POLICY-014 POLICY-015 POLICY-016 POLICY-017 POLICY-018 POLICY-019 POLICY-020 POLICY-021 POLICY-022 POLICY-023 PWR-006 RED-001 RED-002 RED-003 RED-004 RED-005 RED-006 RED-007 RED-008 RED-020 RED-021 RED-022 RED-023 RED-024 RED-025 RED-026 RED-027 RED-028 RED-029 RED-030 RED-031 RED-032 RED-033 RED-035 RED-036 RED-037 REG-030 REG-031 RULE-001 RULE-002 RULE-003 RULE-004 RULE-005 RULE-006 RULE-007 RULE-008 RULE-009 RULE-020 RULE-021 RULE-022 RULE-023 RULE-024 RULE-025 RULE-026 RULE-027 RULE-030 RULE-031 RULE-032 RULE-033 RULE-034 RULE-035 RULE-037 RULE-038 RULE-039 RULE-060 RULE-061 RULE-062 RULE-063 RULE-064 RULE-065 RULE-066 RULE-067 RULE-068 RULE-069 RULE-070 RULE-080 RULE-081 RULE-082 RULE-083 RULE-084 RULE-085 RULE-086 RULE-087 RULE-088 RULE-089 RULE-090 RULE-091 RULE-092 RULE-093 RULE-094 RULE-095 RULE-096 RULE-097 RULE-098 RULE-099 RULE-100 RULE-101 SCN-001 SCN-010 SCN-011 SCN-012 SCN-020 SCN-021 SCN-030 SCN-040 SCN-041 SCN-042 SCN-043 SCN-044 SCN-045 SCN-046 SCN-047 SCN-048 SCN-050 SCN-051 SCN-060 SCN-061 SCN-062 SCN-063 SCN-065 SCN-080 SCN-081 SCN-082 SCN-083 SCN-084 SCN-085 SCN-086 SCN-087 SCN-088 SCN-089 SCN-090 SCN-091 SCN-092 SCN-093 SCN-094 SCN-096 SCN-098 SCN-099 SET-DALI-001 SET-DALI-002 SET-DALI-003 SET-DALI-004 SET-DALI-005 SET-DALI-006 SET-DALI-009 SET-DALI-010 SET-DALI-011 SET-DALI-017 SET-DALI-018 SET-DALI-019 SET-DALI-021 SET-DALI-023 SET-DISP-001 SET-DISP-002 SET-DISP-003 SET-DISP-004 SET-DISP-005 SET-DISP-006 SET-DISP-007 SET-DISP-008 SET-DISP-010 SET-DISP-011 SET-DISP-012 SET-DISP-013 SET-HA-001 SET-HA-002 SET-HA-010 SET-HA-011 SET-HA-012 SET-HA-013 SET-HA-014 SET-HA-015 SET-HA-016 SET-HA-017 SET-HA-018 SET-HA-019 SET-HA-020 SET-POL-001 SET-POL-002 SET-POL-010 SET-POL-011 SET-POL-012 SET-POL-013 SET-POL-014 SET-POL-015 SET-POL-016 SET-POL-017 SET-POL-018 SET-POL-019 SET-POL-020 SET-POL-021 STATS-001 STATS-002 STATS-003 STATS-004 STATS-005 STATS-006 STATS-010 SYS-001 SYS-002 SYS-003 SYS-004 SYS-005 SYS-006 SYS-007 SYS-008 SYS-009 SYS-010 SYS-011 SYS-012 SYS-013 SYS-014 SYS-015 SYS-016 SYS-017 SYS-018 SYS-050 SYS-210 SYS-211 SYS-216 SYS-230 SYS-231 SYS-232 SYS-233 SYS-234 SYS-235 SYS-236 SYS-239 SYS-240 SYS-241 SYS-242 SYS-243 SYS-244 SYS-245 SYS-247 SYS-248 SYS-249 SYS-250 SYS-254 SYS-255 VL-001 VL-002 VL-010 VL-011 VL-012 VL-013 VL-020 VL-022 VL-023 VL-024 VL-025 VL-026 VL-034 VL-035 VL-036 VL-050 VL-051 VL-052 VL-053 VL-054 VL-100 VL-101 VL-102 VL-103 VL-104 VL-105 VL-106 VL-107 VL-108 VL-109 VL-110 WEB-001 WEB-002 WEB-003 WEB-004 WS-003 WS-004 WS-010 WS-013 WS-030 WS-032 WS-040 WS-041 WS-044 WS-045 WS-046 WS-059 CLU-361 CLU-362 CLU-364 CLU-365 CLU-366 CLU-367 MQTT-030 MQTT-042 MQTT-043 CLU-390 CLU-391 CLU-392 CLU-393 CLU-394 CLU-395 CLU-396 CLU-397 VL-120 VL-121 CLU-309 CLU-310 CLU-369 CLU-398 CLU-399 CLU-370 CLU-371 MQTT-044 MQTT-045 MQTT-046 MQTT-047 MQTT-048 MQTT-049 MQTT-050 MQTT-051 MQTT-052
#[then(regex = r#"the response status should be (\d+)"#)]
async fn response_status_should_be(world: &mut DaliWorld, expected: u64) {
    let resp = world.last_response().expect("no response");
    assert_eq!(
        resp.status as u64, expected,
        "expected status {}, got {}",
        expected, resp.status
    );
}

// SYS-001 SYS-004 SYS-007 SYS-010 SYS-012 SYS-013 SYS-002 SYS-050
#[then(regex = r#"the JSON HealthResponse status should be "([^"]+)""#)]
async fn health_response_status(world: &mut DaliWorld, expected_status: String) {
    let resp = world.last_response().expect("no response");
    let health: serde_json::Value =
        serde_json::from_slice(&resp.body).expect("failed to parse JSON HealthResponse");
    let status = health["status"].as_str().expect("status field");
    assert_eq!(
        status, expected_status,
        "expected status '{}', got '{}'",
        expected_status, status
    );
}

// SYS-001 SYS-016
#[then(regex = r"the JSON HealthResponse version should not be empty")]
async fn health_response_version_not_empty(world: &mut DaliWorld) {
    let resp = world.last_response().expect("no response");
    let health: serde_json::Value =
        serde_json::from_slice(&resp.body).expect("failed to parse JSON HealthResponse");
    let version = health["version"].as_str().expect("version field");
    assert!(!version.is_empty(), "version should not be empty");
}

// SYS-050 SYS-230 SYS-231 SYS-232 SYS-233 SYS-234
#[when("I drain the background request")]
async fn when_drain_background(world: &mut DaliWorld) {
    world.drain_background();
}

// GRP-063 OP-120
#[when("I GET the operation from the last JSON response")]
async fn get_operation_from_last_json_response(world: &mut DaliWorld) {
    let json = last_json(world);
    let op_id = json
        .get("operation_id")
        .and_then(|v| v.as_str())
        .expect("operation_id in last JSON response");
    let path = format!("/api/v1/operations/{op_id}");
    world.send_http_request("GET", &path, None, "");
}

// PERS-002 SET-POL-017 PERS-004 PERS-005 SET-HA-019 SET-POL-019 PERS-006 SCN-097 CFG-001 CFG-002 CFG-003 CFG-004 CFG-005 CFG-006 CFG-007 CFG-008 CFG-009 CFG-010 CFG-011 CFG-012 CFG-013 RED-032 RED-033 PERS-007 PERS-008 PERS-009 SCN-099 GRP-077 VL-108 SET-POL-021 SET-DALI-015 SET-DALI-016 SET-DALI-017 SET-DALI-020 SET-DISP-008 CLU-012 CLU-014 CLU-042 CLU-053 CLU-056 CLU-140 CLU-395 CLU-396 CLU-397
#[given("in-memory slice persistence is enabled for the host stack")]
async fn enable_in_memory_persistence(world: &mut DaliWorld) {
    world.enable_in_memory_persistence();
    world.restart_server();
}

// PERS-006 PERS-007 PERS-008 PERS-009
#[given(regex = r#"^reads of the stored "([^"]+)" slice fail$"#)]
async fn stored_slice_reads_fail(world: &mut DaliWorld, label: String) {
    let key = SliceKey::every(MAX_LABELLED_ADAPTERS)
        .find(|key| key.label() == label)
        .unwrap_or_else(|| panic!("no stored slice is labelled {label:?}"));
    world.persistence_slices().fail_reads_of(key);
}

// PERS-006 PERS-007 PERS-008 PERS-009
#[given("reads of the stored slices succeed again")]
async fn stored_slices_read_again(world: &mut DaliWorld) {
    world.persistence_slices().read_everything();
}

const REREAD_ATTEMPTS: u32 = 3;
const RELOAD_BUDGET: Duration = Duration::from_secs(2);
const HELD_SLICES_READ_AGAIN_DEADLINE: Duration =
    HELD_SLICE_REREAD_INTERVAL.saturating_mul(REREAD_ATTEMPTS).saturating_add(RELOAD_BUDGET);
const UNREAD_SLICES_POINTER: &str = "/persistence/unread_slices";

// PERS-007 PERS-008 PERS-009
#[then("the held slices should be read again without a restart")]
async fn held_slices_read_again(world: &mut DaliWorld) {
    let port = world.server_port();
    let diagnostics = || fetch_json(port, "/api/v1/diagnostics");
    let unread = || diagnostics()?.pointer(UNREAD_SLICES_POINTER)?.as_u64();
    wait_until(|| unread() == Some(0), HELD_SLICES_READ_AGAIN_DEADLINE);
    assert_eq!(unread(), Some(0), "the held slices were not read again");
}

// ADP-029 ADP-030 ADP-032
#[given(regex = r#"^the host stack runs on a network link with hardware address "([0-9a-f:]{17})", IPv4 address "([0-9.]+)" and hostname "([^"]*)"$"#)]
async fn host_stack_on_network_link(world: &mut DaliWorld, mac: String, ipv4: String, hostname: String) {
    let ipv4: Ipv4Addr = ipv4.parse().expect("an IPv4 address");
    world.run_on_network_link(hardware_address(&mac), Some(ipv4.octets()), hostname);
}

// ADP-033
#[given(regex = r#"^the host stack runs on a network link with hardware address "([0-9a-f:]{17})", no IPv4 address and hostname "([^"]*)"$"#)]
async fn host_stack_on_network_link_without_lease(world: &mut DaliWorld, mac: String, hostname: String) {
    world.run_on_network_link(hardware_address(&mac), None, hostname);
}

fn hardware_address(text: &str) -> [u8; 6] {
    let bytes: Vec<u8> = text
        .split(':')
        .map(|byte| u8::from_str_radix(byte, 16).expect("a hex byte"))
        .collect();
    bytes.try_into().expect("six bytes")
}


// SYS-235 SYS-236 SYS-237 SYS-238 RULE-092 CLU-100
#[then(regex = r"^the first forward frame should be sent at priority (\d+)$")]
async fn first_forward_frame_priority(world: &mut DaliWorld, expected: u8) {
    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    assert!(
        !settle_us.is_empty(),
        "no forward frames reached the wire, so there is no priority to check"
    );
    let priorities = priorities_of(&settle_us);
    let first = priorities[0];
    assert!(
        first == expected || first == RELEASE,
        "first frame should be priority {expected} (or a §9.2 bus release); \
         whole trace: {priorities:?}"
    );
}

// SYS-236 SYS-238 SYS-237 SYS-240
#[then(regex = r"^no forward frame should be sent at priority ([\d, or]+)$")]
async fn no_forward_frame_at_priorities(world: &mut DaliWorld, spec: String) {
    let forbidden: Vec<u8> = spec
        .split(|c: char| !c.is_ascii_digit())
        .filter(|piece| !piece.is_empty())
        .map(|piece| piece.parse().expect("priority digit"))
        .collect();
    assert!(!forbidden.is_empty(), "step matched no priorities to forbid");

    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    assert!(
        !settle_us.is_empty(),
        "no forward frames reached the wire, so this assertion would be vacuous"
    );
    let priorities = priorities_of(&settle_us);
    let offenders: Vec<(usize, u8)> = priorities
        .iter()
        .enumerate()
        .filter(|(_, priority)| forbidden.contains(priority))
        .map(|(index, priority)| (index, *priority))
        .collect();
    assert!(
        offenders.is_empty(),
        "frames {offenders:?} were sent at a forbidden priority ({forbidden:?}); \
         whole trace: {priorities:?}"
    );
}

// SYS-239
#[then("the first forward frame should not be sent at priority 1")]
async fn first_forward_frame_is_not_a_continuation(world: &mut DaliWorld) {
    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    let priorities = priorities_of(&settle_us);
    let first = *priorities.first().expect(
        "no forward frame reached the wire, so this assertion would be vacuous",
    );
    assert_ne!(
        first,
        1,
        "the opening frame of a unit carried priority 1, which IEC 62386-103 \
         §9.13.1 forbids with a \"shall\" for a frame that starts a transaction; \
         whole trace: {priorities:?}, frames {frames:02X?}"
    );
}

// SYS-239
#[then("every forward frame after the first should be sent at priority 1")]
async fn later_forward_frames_are_continuations(world: &mut DaliWorld) {
    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    let priorities = priorities_of(&settle_us);
    assert!(
        priorities.len() > 1,
        "a unit of one frame proves nothing about continuations; trace: {priorities:?}"
    );
    let offenders: Vec<(usize, u8)> = priorities
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, priority)| **priority != 1)
        .map(|(index, priority)| (index, *priority))
        .collect();
    assert!(
        offenders.is_empty(),
        "frames {offenders:?} continued a transaction at something other than \
         priority 1, so another master was free to precede them; whole trace: \
         {priorities:?}, frames {frames:02X?}"
    );
}

// SYS-240
#[then(regex = r"^the forward frames should be sent at priorities \[([\d, ]+)\]$")]
async fn forward_frames_priority_vector(world: &mut DaliWorld, spec: String) {
    let expected: Vec<u8> = spec
        .split(',')
        .map(|piece| piece.trim().parse().expect("priority digit"))
        .collect();
    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    let priorities = priorities_of(&settle_us);
    assert_eq!(
        priorities, expected,
        "priority vector mismatch; frames were {frames:02X?}"
    );
}

// SYS-235 SET-DALI-014
#[then(regex = r"^forward frame 0x([0-9a-fA-F]+) should be sent at priority (\d+)$")]
async fn one_forward_frame_priority(world: &mut DaliWorld, frame_hex: String, expected: u8) {
    let frame = u16::from_str_radix(&frame_hex, 16).expect("hex frame");
    let frames = world.dali_mock().lock().unwrap().sent_frames();
    let settle_us = world.dali_mock().lock().unwrap().sent_frame_settle_us();
    let index = frame_index(&frames, frame);
    let priority = priority_of_settle_us(index, settle_us[index]);
    assert_eq!(
        priority, expected,
        "frame 0x{frame:04X} (index {index}) should be priority {expected}; \
         whole trace: {:?}",
        priorities_of(&settle_us)
    );
}

// SYS-255
#[when(regex = r#"^I POST a body declared as (\d+) bytes but carrying (\d+) to "([^"]+)"$"#)]
async fn post_declared_body(world: &mut DaliWorld, declared: usize, carried: usize, path: String) {
    world.send_declared_body(&path, declared, carried);
}
