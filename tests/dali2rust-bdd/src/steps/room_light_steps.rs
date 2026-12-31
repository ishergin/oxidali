use std::collections::BTreeMap;
use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::{remains_false_for, try_wait_until};
use serde_json::json;

use super::frames::standard_frame;
use super::groups_steps::{patch_membership_row, script_group_membership_add};
use super::key_action_steps::{save_key, send_every_event};
use super::keypad_steps::put_a_panel_on_the_bus;
use super::other_controller_steps::{succeeds, told};
use super::physical_devices::discovery_scripts::script_scan_discovery;
use super::rule_chain_steps::{bind_to, foreign_dapc};
use super::virtual_lamps_steps::DISCOVERY_DT8_FEATURES;
use crate::DaliWorld;

pub(super) const PANEL: u8 = 5;
const FIRST_RANDOM_ADDRESS: u32 = 0x2A_00_01;
const EVENT_OF_AN_INSTANCE: u8 = 0x80;
const INSTANCE_SHIFT: u8 = 2;
const SETTLES_WITHIN: Duration = Duration::from_secs(10);
const NOTHING_FOLLOWS: Duration = Duration::from_millis(800);
// IEC 62386-102 §11.5
const FIRST_QUERY: u16 = 0x90;
// IEC 62386-102 §11.6
const FIRST_EXTENDED: u16 = 0xE0;
const CARRIES_A_COMMAND: u16 = 0x0100;

fn on_the_panel(key: u8, event: ButtonEvent) -> [u8; 3] {
    let code = u8::try_from(event.code()).expect("a button event fits the last byte");
    [PANEL << 1, EVENT_OF_AN_INSTANCE | (key - 1) << INSTANCE_SHIFT, code]
}

fn tell(world: &DaliWorld, key: u8, event: ButtonEvent) {
    let mock = world.dali_mock().lock().expect("mock lock");
    assert!(mock.inject_observed_frame(on_the_panel(key, event), ObservedRawFrameKind::Forward24), "the sniffer hears");
}

fn lamp_level(world: &DaliWorld, lamp: u8) -> Option<u64> {
    told(world.server_port(), &format!("/api/v1/adapters/0/virtual-lamps/{lamp}"), "/state/level")?.as_u64()
}

fn is_question(frame: u16) -> bool {
    frame & CARRIES_A_COMMAND != 0 && (FIRST_QUERY..FIRST_EXTENDED).contains(&(frame & u16::from(u8::MAX)))
}

fn told_to_lamps(world: &DaliWorld) -> Vec<u16> {
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames();
    sent.into_iter().filter(|frame| !is_question(*frame)).collect()
}

fn last_levels(world: &DaliWorld) -> BTreeMap<u16, u16> {
    told_to_lamps(world).into_iter().map(|frame| (frame >> u8::BITS, frame & u16::from(u8::MAX))).collect()
}

fn listed(frames: &str) -> Vec<u16> {
    frames.split(',').map(|frame| u16::from_str_radix(frame.trim(), 16).expect("hex frame")).collect()
}

// ROOM-030 ROOM-031 ROOM-032 ROOM-033 ROOM-034 ROOM-035 ROOM-036 ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-041 ROOM-042 ROOM-043 ROOM-044 ROOM-045 ROOM-046 ROOM-047 ROOM-048 ROOM-049 ROOM-060 ROOM-061 ROOM-062 ROOM-063 ROOM-064 ROOM-065 ROOM-067 ROOM-068 ROOM-080 ROOM-081 ROOM-082 ROOM-083 ROOM-084 ROOM-085 ROOM-090 ROOM-091 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-054 ROOM-055 ROOM-069 ROOM-070 ROOM-086 ROOM-087 ROOM-088 ROOM-089 ROOM-092 ROOM-093 ROOM-094 ROOM-056 ROOM-095 NIGHT-001 NIGHT-002 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-022 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-033 NIGHT-034 NIGHT-035 NIGHT-036 NIGHT-037 NIGHT-038 NIGHT-039 NIGHT-040 NIGHT-041 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-056 NIGHT-057 NIGHT-058 NIGHT-059 NIGHT-060 NIGHT-070 NIGHT-071 NIGHT-072 NIGHT-073 NIGHT-074 NIGHT-075 NIGHT-023 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-027 NIGHT-028 NIGHT-029 NIGHT-042 NIGHT-043 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-076 NIGHT-077 NIGHT-078 NIGHT-044 NIGHT-045 NIGHT-046 NIGHT-047 NIGHT-064 NIGHT-065 NIGHT-066 NIGHT-067 NIGHT-048 NIGHT-049 NIGHT-068 NIGHT-069 NIGHT-088 NIGHT-089 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-104 ROOM-105 ROOM-106 ROOM-107 ROOM-108 ROOM-109 ROOM-110 ROOM-111 ROOM-120 ROOM-121 ROOM-122 ROOM-123 ROOM-124 ROOM-125 ROOM-126 ROOM-127 ROOM-128 ROOM-129 ROOM-130 ROOM-131 ROOM-132 ROOM-133 ROOM-134 ROOM-135 ROOM-136 ROOM-137 ROOM-138 ROOM-139 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-197 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-189 ROOM-199 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-020 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-038 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-070 MASTER-071 MASTER-072 MASTER-073 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-074 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-067 MASTER-049 MASTER-085 MASTER-086 MASTER-087 MASTER-088 MASTER-089 MASTER-090 MASTER-091 MASTER-092 MASTER-093 MASTER-094 MASTER-095 MASTER-068 MASTER-069 MASTER-075 MASTER-076
#[given(regex = r"^lamps 1 to (\d+) and a panel are on the line$")]
async fn the_line_is_set_up(world: &mut DaliWorld, last: u8) {
    let present: Vec<(u8, u32)> = (0..last).map(|short| (short, FIRST_RANDOM_ADDRESS + u32::from(short))).collect();
    script_scan_discovery(&world.dali_mock().lock().expect("mock lock"), &present, DISCOVERY_DT8_FEATURES);
    let scan = json!({ "mode": "scan_known_short_addresses" });
    succeeds(world, "POST", "/api/v1/adapters/0/discovery-runs", &scan);
    for lamp in 1..=last {
        bind_to(world, lamp, lamp - 1);
    }
    put_a_panel_on_the_bus(world, PANEL);
    send_every_event(world, PANEL);
    succeeds(world, "POST", "/api/v1/adapters/0/input-devices/scan", &json!({}));
    succeeds(world, "POST", &format!("/api/v1/adapters/0/input-devices/{PANEL}/events/setup"), &json!({}));
}

// ROOM-030 ROOM-036 ROOM-038 ROOM-045 ROOM-031 ROOM-032 ROOM-033 ROOM-034 ROOM-035 ROOM-037 ROOM-039 ROOM-040 ROOM-041 ROOM-042 ROOM-043 ROOM-044 ROOM-047 ROOM-048 ROOM-061 ROOM-064 ROOM-065 ROOM-067 ROOM-068 ROOM-080 ROOM-081 ROOM-082 ROOM-083 ROOM-084 ROOM-085 ROOM-090 ROOM-091 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-054 ROOM-055 ROOM-069 ROOM-070 ROOM-086 ROOM-087 ROOM-088 ROOM-093 ROOM-094 ROOM-049 ROOM-056 ROOM-095 NIGHT-003 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-022 NIGHT-036 NIGHT-051 NIGHT-071 NIGHT-001 NIGHT-002 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-033 NIGHT-034 NIGHT-035 NIGHT-037 NIGHT-038 NIGHT-050 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-056 NIGHT-057 NIGHT-058 NIGHT-059 NIGHT-060 NIGHT-075 NIGHT-023 NIGHT-024 NIGHT-029 NIGHT-063 NIGHT-025 NIGHT-026 NIGHT-027 NIGHT-028 NIGHT-042 NIGHT-061 NIGHT-062 NIGHT-044 NIGHT-045 NIGHT-046 NIGHT-047 NIGHT-064 NIGHT-065 NIGHT-066 NIGHT-067 NIGHT-048 NIGHT-049 NIGHT-068 NIGHT-069 NIGHT-088 NIGHT-089 ROOM-109 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-104 ROOM-105 ROOM-106 ROOM-107 ROOM-110 ROOM-111 ROOM-130 ROOM-178 ROOM-187 ROOM-188 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-197 ROOM-198 ROOM-207 ROOM-211 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-208 ROOM-210 ROOM-212 ROOM-189 ROOM-199 ROOM-209 ROOM-233 ROOM-236 ROOM-240 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-234 ROOM-235 ROOM-237 ROOM-238 ROOM-239 ROOM-248 ROOM-249 MASTER-020 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-038 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-070 MASTER-071 MASTER-072 MASTER-073 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-074 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-067 MASTER-049 MASTER-085 MASTER-086 MASTER-087 MASTER-088 MASTER-089 MASTER-090 MASTER-091 MASTER-092 MASTER-093 MASTER-094 MASTER-068 MASTER-069 MASTER-075 MASTER-076
#[given(regex = r"^another master has set lamps? ([\d, ]+) to level (\d+)$")]
#[when(regex = r"^another master sets lamps? ([\d, ]+) to level (\d+)$")]
async fn another_master_sets(world: &mut DaliWorld, lamps: String, level: u8) {
    for lamp in lamps.split(',').map(|lamp| lamp.trim().parse::<u8>().expect("the number of a lamp")) {
        foreign_dapc(world, (lamp - 1) << 1, level);
        assert!(try_wait_until(|| lamp_level(world, lamp) == Some(level.into()), SETTLES_WITHIN), "lamp {lamp}");
    }
    world.dali_mock().lock().expect("mock lock").clear();
}

// ROOM-083 ROOM-084 ROOM-050 ROOM-055 ROOM-086 ROOM-094 ROOM-095 ROOM-125 ROOM-236 MASTER-049
#[given(regex = r"^lamps (\d+) to (\d+) are in group (\d+)$")]
async fn the_lamps_are_in_a_group(world: &mut DaliWorld, first: u8, last: u8, group: u8) {
    for lamp in first..=last {
        patch_membership_row(world, lamp, 1 << group);
        script_group_membership_add(&world.dali_mock().lock().expect("mock lock"), lamp - 1, group);
    }
    succeeds(world, "POST", "/api/v1/adapters/0/groups/apply", &json!({}));
}

fn lit_frame(lamp: u8, level: u8) -> u16 {
    standard_frame(lamp - 1, StandardCommand::DirectArcPower { level })
}

// ROOM-042 ROOM-051
#[given(regex = r"^the line does not carry the next frame, lamp (\d+) lit at (\d+)$")]
async fn the_line_loses_a_frame(world: &mut DaliWorld, lamp: u8, level: u8) {
    world.dali_mock().lock().expect("mock lock").expect_forward_frame_send_error(lit_frame(lamp, level));
}

// ROOM-110
#[given(regex = r"^the line does not carry the next frame, lamp (\d+) lit from its minimum$")]
async fn the_line_loses_the_first_step(world: &mut DaliWorld, lamp: u8) {
    let frame = standard_frame(lamp - 1, StandardCommand::OnAndStepUp);
    world.dali_mock().lock().expect("mock lock").expect_forward_frame_send_error(frame);
}

// ROOM-043
#[given(regex = r"^another master runs into the next (\d+) frames, lamp (\d+) lit at (\d+)$")]
async fn another_master_runs_into(world: &mut DaliWorld, frames: usize, lamp: u8, level: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    for _ in 0..frames {
        mock.expect_forward_frame_collision(lit_frame(lamp, level));
    }
}

// ROOM-030 ROOM-031 ROOM-033 ROOM-046 ROOM-049 ROOM-060 ROOM-032 ROOM-034 ROOM-035 ROOM-036 ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-041 ROOM-042 ROOM-043 ROOM-044 ROOM-045 ROOM-047 ROOM-048 ROOM-064 ROOM-065 ROOM-067 ROOM-068 ROOM-055 ROOM-069 ROOM-070 ROOM-092 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-054 ROOM-056 NIGHT-001 NIGHT-002 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-031 NIGHT-032 NIGHT-034 NIGHT-035 NIGHT-037 NIGHT-038 NIGHT-039 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-056 NIGHT-057 NIGHT-058 NIGHT-059 NIGHT-060 NIGHT-075 NIGHT-074 NIGHT-023 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-027 NIGHT-028 NIGHT-029 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-078 NIGHT-088 NIGHT-089 ROOM-108 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-104 ROOM-105 ROOM-106 ROOM-107 ROOM-110 ROOM-111 ROOM-130 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-149 ROOM-150 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-197 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-189 ROOM-199 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-028 MASTER-058 MASTER-072 MASTER-073
#[given(regex = r"^key (\d) leads room (\d+): (toggle|on|off|usual_on|dim|dim_up|dim_down|good_night|good_morning)$")]
#[when(regex = r"^key (\d) leads room (\d+): (toggle|on|off|usual_on|dim|dim_up|dim_down|good_night|good_morning)$")]
async fn a_key_leads_a_room(world: &mut DaliWorld, key: u8, room: u8, verb: String) {
    let gesture = if verb.starts_with("dim") { "long_press_start" } else { "short_press" };
    let body = json!({ "room": { "room_id": room, "verb": verb } }).to_string();
    save_key(world, &body, (PANEL, key - 1, gesture));
}

// ROOM-210 ROOM-211 ROOM-212 ROOM-239
#[given(regex = r"^key (\d) puts out every lamp$")]
async fn a_key_puts_everything_out(world: &mut DaliWorld, key: u8) {
    save_key(world, &json!({ "action": { "kind": "all_off" } }).to_string(), (PANEL, key - 1, "short_press"));
}

// ROOM-030 ROOM-031 ROOM-032 ROOM-033 ROOM-034 ROOM-035 ROOM-036 ROOM-037 ROOM-039 ROOM-040 ROOM-042 ROOM-043 ROOM-044 ROOM-045 ROOM-046 ROOM-047 ROOM-048 ROOM-049 ROOM-061 ROOM-064 ROOM-065 ROOM-067 ROOM-068 ROOM-085 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-055 ROOM-069 ROOM-070 ROOM-056 NIGHT-001 NIGHT-002 NIGHT-004 NIGHT-006 NIGHT-007 NIGHT-009 NIGHT-015 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-034 NIGHT-035 NIGHT-037 NIGHT-038 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-059 NIGHT-075 NIGHT-005 NIGHT-042 NIGHT-053 NIGHT-061 NIGHT-063 NIGHT-088 NIGHT-089 ROOM-107 ROOM-111 ROOM-130 ROOM-173 ROOM-176 ROOM-177 ROOM-178 ROOM-182 ROOM-186 ROOM-191 ROOM-202 ROOM-210 ROOM-211 ROOM-212 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-020 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-072 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-074 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-067 MASTER-049 MASTER-090 MASTER-075 MASTER-076
#[when(regex = r"^key (\d) is pressed$")]
async fn a_key_is_pressed(world: &mut DaliWorld, key: u8) {
    tell(world, key, ButtonEvent::ShortPress);
}

// ROOM-064
#[when(regex = r"^key (\d) goes (down|up)$")]
async fn a_key_moves(world: &mut DaliWorld, key: u8, way: String) {
    tell(world, key, if way == "down" { ButtonEvent::Press } else { ButtonEvent::Release });
}

// ROOM-040 ROOM-041
#[when(regex = r"^key (\d) is pressed (\d+) times in a row$")]
async fn a_key_is_pressed_quickly(world: &mut DaliWorld, key: u8, times: usize) {
    for _ in 0..times {
        tell(world, key, ButtonEvent::ShortPress);
    }
}

// ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-054 NIGHT-005 NIGHT-053 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-104 ROOM-105 ROOM-106 ROOM-107 ROOM-109 ROOM-110 ROOM-111 MASTER-055
#[when(regex = r"^key (\d) is (held down|held on|let go)$")]
async fn a_key_is_held(world: &mut DaliWorld, key: u8, how: String) {
    let event = match how.as_str() {
        "held down" => ButtonEvent::LongPressStart,
        "held on" => ButtonEvent::LongPressRepeat,
        _ => ButtonEvent::LongPressStop,
    };
    tell(world, key, event);
}

// ROOM-030 ROOM-031 ROOM-033 ROOM-035 ROOM-037 ROOM-040 ROOM-042 ROOM-044 ROOM-064 ROOM-065 ROOM-068 ROOM-051 ROOM-052 ROOM-053 ROOM-056 NIGHT-001 NIGHT-003 NIGHT-008 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-022 NIGHT-037 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-059 NIGHT-071 NIGHT-023 NIGHT-024 NIGHT-026 NIGHT-029 NIGHT-063 ROOM-106 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-178 ROOM-179 ROOM-181 ROOM-182 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-193 ROOM-195 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-176 ROOM-177 ROOM-209 ROOM-222 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-233 ROOM-234 ROOM-238 ROOM-239 ROOM-249 MASTER-020 MASTER-022 MASTER-025 MASTER-028 MASTER-032 MASTER-033 MASTER-035 MASTER-036 MASTER-037 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-056 MASTER-057 MASTER-061 MASTER-039 MASTER-040 MASTER-041 MASTER-043 MASTER-064 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-086 MASTER-087 MASTER-092 MASTER-093 MASTER-068 MASTER-069 MASTER-075
#[when(regex = r"^(\d+) s pass$")]
async fn time_passes(world: &mut DaliWorld, seconds: u64) {
    world.clock.skip(Duration::from_secs(seconds));
}

// ROOM-064 ROOM-065 ROOM-067 ROOM-048 ROOM-053 ROOM-051 ROOM-056 ROOM-068 NIGHT-001 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-031 NIGHT-033 NIGHT-046 NIGHT-047 NIGHT-065 NIGHT-048 ROOM-104 ROOM-110 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-178 ROOM-179 ROOM-180 ROOM-182 ROOM-186 ROOM-187 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-198 ROOM-200 ROOM-201 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-188 ROOM-203 ROOM-204 ROOM-199 ROOM-209 ROOM-222 ROOM-227 ROOM-228 ROOM-230 ROOM-231 ROOM-233 ROOM-234 ROOM-239 ROOM-240 MASTER-072 MASTER-064 MASTER-066 MASTER-088
#[then(regex = r"^no lamp should be spoken to for (\d+) ms$")]
async fn no_lamp_is_spoken_to(world: &mut DaliWorld, window_ms: u64) {
    let quiet = remains_false_for(|| !last_levels(world).is_empty(), Duration::from_millis(window_ms));
    assert!(quiet, "{:04X?}", last_levels(world));
}

// ROOM-052
#[then(regex = r"^no lamp but lamp (\d+) should be spoken to for (\d+) ms$")]
async fn only_that_lamp_is_spoken_to(world: &mut DaliWorld, lamp: u8, window_ms: u64) {
    let its_own = u16::from((lamp - 1) << 1);
    let others = || last_levels(world).keys().any(|address| *address != its_own);
    assert!(remains_false_for(others, Duration::from_millis(window_ms)), "{:04X?}", last_levels(world));
}

// ROOM-038 ROOM-039 ROOM-040 ROOM-054 NIGHT-031 NIGHT-034 NIGHT-042 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-105 ROOM-106 ROOM-107 ROOM-109 ROOM-110 ROOM-111 ROOM-121 ROOM-123 ROOM-124 ROOM-133 ROOM-129 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-179 ROOM-181 ROOM-182 ROOM-186 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-193 ROOM-195 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-189 ROOM-199 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-020 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-038 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-072 MASTER-039 MASTER-040 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-045 MASTER-046 MASTER-047 MASTER-059 MASTER-066 MASTER-049 MASTER-086 MASTER-087 MASTER-090 MASTER-092 MASTER-093 MASTER-094 MASTER-068 MASTER-069 MASTER-075 MASTER-076
#[then(regex = r#"^the lamps should be told "([0-9A-F, ]+)" and nothing more$"#)]
async fn the_lamps_are_told(world: &mut DaliWorld, frames: String) {
    let expected = listed(&frames);
    let told = try_wait_until(|| told_to_lamps(world) == expected, SETTLES_WITHIN);
    let nothing_more = remains_false_for(|| told_to_lamps(world) != expected, NOTHING_FOLLOWS);
    assert!(told && nothing_more, "{:04X?}", told_to_lamps(world));
}

// ROOM-040 ROOM-041 ROOM-045 ROOM-049 ROOM-064 ROOM-052 NIGHT-030 NIGHT-036 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-061 NIGHT-063 NIGHT-088 NIGHT-089 ROOM-176 ROOM-177 ROOM-178 ROOM-186 ROOM-188 ROOM-196 ROOM-207 ROOM-208 ROOM-212 ROOM-203 ROOM-204 ROOM-226 ROOM-229 ROOM-230 ROOM-231 ROOM-238 ROOM-249 MASTER-021 MASTER-041 MASTER-042 MASTER-074 MASTER-048 MASTER-092 MASTER-064 MASTER-066
#[then(regex = r#"^the lamps should end on "([0-9A-F, ]+)"$"#)]
async fn the_lamps_end_on(world: &mut DaliWorld, frames: String) {
    let expected: BTreeMap<u16, u16> = listed(&frames).into_iter().map(|frame| (frame >> u8::BITS, frame & u16::from(u8::MAX))).collect();
    let ended = try_wait_until(|| last_levels(world) == expected, SETTLES_WITHIN);
    let stays = remains_false_for(|| last_levels(world) != expected, NOTHING_FOLLOWS);
    assert!(ended && stays, "{:04X?}", last_levels(world));
}
