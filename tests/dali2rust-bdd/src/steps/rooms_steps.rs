use std::time::Duration;

use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::{remains_false_for, try_wait_until, write_slice};
use serde_json::{json, Map, Value};

use super::last_json;
use super::other_controller_steps::succeeds;
use super::polling::fetch_json;
use super::room_light_steps::PANEL;
use crate::DaliWorld;

const ROOMS: &str = "/api/v1/rooms";
const KEY_CHOICE: &str = "/api/v1/rooms/key-choice";
const LIGHTS: [(&str, &str); 3] = [("lamp", "virtual_lamp"), ("group", "group"), ("channel", "cluster_channel")];
const CHANNEL: &str = "cluster_channel";
const NUMBERS: [(&str, &str); 3] = [("usual", "usual"), ("night", "night"), ("pause", "pause_ms")];
const LIGHT: &str = "light";
const NIGHTLIGHT: &str = "nightlight";
const BY_HCL: (&str, &str) = ("hcl", "usual_by_hcl");
const YES: &str = "yes";
const NOTHING: &str = "-";
const ROOM: &str = "room";
const WITH: &str = "with";
const LED_BY_ITS_ROOM: &str = "own";
const TIMES: [(&str, &str); 2] = [(" after sunset", "after_sunset"), (" at night", "at_night")];
const BUTTON_COPY: usize = 3;
const CHANGE_DEADLINE: Duration = Duration::from_secs(4);

pub(super) fn target(light: &str) -> Value {
    let (kind, id) = light.split_once(' ').unwrap_or_else(|| panic!("{light:?} is no light"));
    let (_, scope) = LIGHTS.iter().find(|(word, _)| *word == kind).unwrap_or_else(|| panic!("{light:?} is no light"));
    let id: u8 = id.parse().expect("the number of a light");
    if *scope == CHANNEL { json!({ "scope": scope, "id": id }) } else { json!({ "scope": scope, "adapter_id": 0, "id": id }) }
}

fn link(told: &str) -> Value {
    let timed = TIMES.iter().find_map(|(words, time)| Some((told.strip_suffix(words)?, *time)));
    let (light, when) = timed.unwrap_or((told, "always"));
    let source = match light.split_once(' ') {
        Some((ROOM, id)) => json!({ "scope": ROOM, "id": id.parse::<u8>().expect("the number of a room") }),
        _ => target(light),
    };
    json!({ "source": source, "when": when })
}

fn company(with: Option<&str>, own: Option<&str>) -> Value {
    let others: Vec<Value> = with.filter(|told| *told != NOTHING).map_or_else(Vec::new, |told| told.split(", ").map(link).collect());
    json!({ "own": own != Some("no"), "others": others })
}

fn number(cell: &str) -> Value {
    if cell == NOTHING { Value::Null } else { cell.parse::<u32>().expect("a number of the table").into() }
}

fn rows(step: &Step) -> Vec<Value> {
    let table = &step.table.as_ref().expect("the step carries the rows of a room").rows;
    let (header, lines) = table.split_first().expect("the table has a header");
    let cell = |line: &[String], name: &str| header.iter().position(|one| one == name).map(|at| line[at].clone());
    let row = |line: &Vec<String>| {
        let mut row = json!({ "target": target(&cell(line, LIGHT).expect("a light")) });
        for (column, field) in NUMBERS {
            row[field] = cell(line, column).map_or(Value::Null, |told| number(&told));
        }
        for (column, field) in [(NIGHTLIGHT, NIGHTLIGHT), BY_HCL] {
            row[field] = (cell(line, column).as_deref() == Some(YES)).into();
        }
        if let Some(with) = cell(line, WITH) {
            row["comes_on_with"] = company(Some(&with), cell(line, LED_BY_ITS_ROOM).as_deref());
        }
        row
    };
    lines.iter().map(row).collect()
}

pub(super) fn path(room: u8) -> String {
    format!("{ROOMS}/{room}")
}

fn send(world: &mut DaliWorld, method: &str, path: &str, body: &Value) {
    world.send_http_request(method, path, Some(body.to_string().as_bytes()), "application/json");
}

pub(super) fn read(world: &DaliWorld, path: &str) -> Value {
    let response = DaliWorld::send_http_request_raw(world.server_port(), "GET", path, None, "");
    assert_eq!(response.status, 200, "GET {path}: {}", String::from_utf8_lossy(&response.body));
    serde_json::from_slice(&response.body).expect("a JSON body")
}

pub(super) fn changed(mut room: Value, fields: &str) -> Value {
    let fields: Map<String, Value> = serde_json::from_str(fields).expect("the changed fields of the room");
    room.as_object_mut().expect("a room").extend(fields);
    room
}

fn named_rooms(told: &Value) -> String {
    let rooms = told["rooms"].as_array().expect("the rooms");
    let named = rooms.iter().map(|room| format!("{} {}", room["id"], room["name"].as_str().expect("a name")));
    named.collect::<Vec<_>>().join(", ")
}

fn frames_sent(world: &DaliWorld) -> u64 {
    let mock = world.dali_mock().lock().expect("mock lock");
    (mock.sent_frames().len() + mock.sent_frames24().len()) as u64
}

pub(super) fn save(world: &mut DaliWorld, mut room: Value) {
    let fields = room.as_object_mut().expect("a room");
    for read_only in ["keys", "only_colour_from"] {
        fields.remove(read_only);
    }
    let id = fields.remove("id").expect("the number of the room");
    send(world, "PUT", &format!("{ROOMS}/{id}"), &room);
}

pub(super) fn save_changed(world: &mut DaliWorld, room: u8, fields: &str) {
    let told = read(world, &path(room));
    save(world, changed(told, fields));
}

fn as_saved(told: &Value) -> Value {
    let row = |row: &Value| {
        let fields = ["target", "usual", "night", "pause_ms", NIGHTLIGHT, BY_HCL.1];
        fields.into_iter().map(|field| (field.to_owned(), row[field].clone())).collect::<Map<String, Value>>()
    };
    told["rows"].as_array().expect("the rows of a room").iter().map(row).collect()
}

// ROOM-001 ROOM-002 ROOM-003 ROOM-004 ROOM-005 ROOM-006 ROOM-007 ROOM-008 ROOM-009 ROOM-010 ROOM-011 ROOM-012 ROOM-013 ROOM-014 ROOM-015 ROOM-020 ROOM-021 ROOM-022 ROOM-023 ROOM-024 ROOM-016 ROOM-017 ROOM-026 ROOM-135 ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-164 ROOM-165 ROOM-166 ROOM-241 ROOM-242 ROOM-243 ROOM-244 ROOM-245 ROOM-246 ROOM-247 MASTER-001 MASTER-002 MASTER-003 MASTER-004 MASTER-005 MASTER-006 MASTER-007 MASTER-008 MASTER-009 MASTER-010 MASTER-011 MASTER-012 MASTER-013 MASTER-014 MASTER-016 MASTER-017 MASTER-018
#[given(regex = r"^virtual lamps (\d+) to (\d+) exist$")]
async fn lamps_exist(world: &mut DaliWorld, first: u8, last: u8) {
    for lamp in first..=last {
        let named = json!({ "name": format!("Lamp {lamp}") });
        succeeds(world, "PATCH", &format!("/api/v1/adapters/0/virtual-lamps/{lamp}"), &named);
    }
}

// ROOM-002 ROOM-003 ROOM-004 ROOM-005 ROOM-009 ROOM-010 ROOM-011 ROOM-012 ROOM-013 ROOM-014 ROOM-015 ROOM-020 ROOM-021 ROOM-022 ROOM-023 ROOM-024
// ROOM-025 ROOM-027 ROOM-016 ROOM-017 ROOM-026 ROOM-030 ROOM-031 ROOM-032 ROOM-033 ROOM-034 ROOM-035 ROOM-036 ROOM-037 ROOM-038 ROOM-039 ROOM-040 ROOM-041 ROOM-042 ROOM-043 ROOM-044 ROOM-045 ROOM-046 ROOM-047 ROOM-048 ROOM-049 ROOM-060 ROOM-061 ROOM-062 ROOM-063 ROOM-064 ROOM-065 ROOM-067 ROOM-068 ROOM-080 ROOM-081 ROOM-082 ROOM-083 ROOM-084 ROOM-085 ROOM-090 ROOM-091 ROOM-055 ROOM-050 ROOM-051 ROOM-052 ROOM-053 ROOM-054 ROOM-069 ROOM-070 ROOM-086 ROOM-087 ROOM-088 ROOM-089 ROOM-092 ROOM-093 ROOM-094 ROOM-056 ROOM-095 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-001 NIGHT-002 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-022 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-033 NIGHT-034 NIGHT-035 NIGHT-036 NIGHT-037 NIGHT-038 NIGHT-039 NIGHT-040 NIGHT-041 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-056 NIGHT-057 NIGHT-058 NIGHT-059 NIGHT-060 NIGHT-070 NIGHT-071 NIGHT-072 NIGHT-073 NIGHT-074 NIGHT-075 NIGHT-084 NIGHT-085 NIGHT-023 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-027 NIGHT-028 NIGHT-029 NIGHT-043 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-076 NIGHT-077 NIGHT-078 NIGHT-044 NIGHT-045 NIGHT-046 NIGHT-047 NIGHT-064 NIGHT-065 NIGHT-066 NIGHT-067 NIGHT-086 NIGHT-087 NIGHT-048 NIGHT-049 NIGHT-068 NIGHT-069 NIGHT-088 NIGHT-089 ROOM-100 ROOM-101 ROOM-102 ROOM-103 ROOM-104 ROOM-105 ROOM-106 ROOM-107 ROOM-108 ROOM-110 ROOM-111 ROOM-120 ROOM-121 ROOM-122 ROOM-123 ROOM-124 ROOM-125 ROOM-126 ROOM-127 ROOM-128 ROOM-129 ROOM-130 ROOM-131 ROOM-132 ROOM-133 ROOM-134 ROOM-135 ROOM-137 ROOM-138 ROOM-140 ROOM-141 ROOM-142 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-147 ROOM-148 ROOM-149 ROOM-150 ROOM-151 ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-164 ROOM-165 ROOM-166 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-197 ROOM-198 NIGHT-090 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-189 ROOM-199 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-241 ROOM-242 ROOM-243 ROOM-244 ROOM-245 ROOM-246 ROOM-247 ROOM-248 ROOM-249 MASTER-001 MASTER-002 MASTER-003 MASTER-004 MASTER-005 MASTER-006 MASTER-007 MASTER-008 MASTER-009 MASTER-010 MASTER-011 MASTER-012 MASTER-013 MASTER-020 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-038 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-070 MASTER-071 MASTER-072 MASTER-073 MASTER-016 MASTER-017 MASTER-018 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-074 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-067 MASTER-049 MASTER-085 MASTER-086 MASTER-087 MASTER-088 MASTER-089 MASTER-090 MASTER-091 MASTER-092 MASTER-093 MASTER-094 MASTER-095 MASTER-068 MASTER-069 MASTER-075 MASTER-076 ROOM-250 ROOM-251 ROOM-252 ROOM-253 ROOM-254 ROOM-255 ROOM-256 ROOM-257 ROOM-258 ROOM-259 ROOM-260 ROOM-261 ROOM-262 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-278 ROOM-279 ROOM-285 ROOM-286 ROOM-287 ROOM-288 ROOM-289 ROOM-295 ROOM-296 ROOM-297 ROOM-298 ROOM-299 ROOM-290 NIGHT-091 ROOM-213 ROOM-219 ROOM-214 NIGHT-092
#[given(regex = r#"^room (\d+) "([^"]+)" is lit by$"#)]
#[when(regex = r#"^room (\d+) "([^"]+)" is lit by$"#)]
async fn a_room_is_saved(world: &mut DaliWorld, room: u8, name: String, step: &Step) {
    succeeds(world, "POST", ROOMS, &json!({ "name": name }));
    let mut added = last_json(world);
    assert_eq!(added["id"], room, "the room took another number");
    added["rows"] = rows(step).into();
    save(world, added);
    assert_eq!(last_json(world)["name"], name, "{}", last_json(world));
}

// ROOM-047 ROOM-056 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-148 ROOM-149 ROOM-150 ROOM-180 ROOM-188 ROOM-235 ROOM-236 MASTER-042 MASTER-048 MASTER-069 ROOM-279 ROOM-288 ROOM-257 ROOM-258 ROOM-267
#[given(regex = r"^room (\d+) is now lit by$")]
#[when(regex = r"^room (\d+) is now lit by$")]
async fn the_table_changes(world: &mut DaliWorld, room: u8, step: &Step) {
    let mut told = read(world, &path(room));
    told["rows"] = rows(step).into();
    save(world, told);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// ROOM-007 ROOM-008
#[given(regex = r"^there are (\d+) rooms$")]
async fn rooms_are_added(world: &mut DaliWorld, count: u8) {
    for number in 1..=count {
        succeeds(world, "POST", ROOMS, &json!({ "name": format!("Room {number}") }));
    }
}

// ROOM-008
#[given(regex = r"^room (\d+) is lit by channels 0 to (\d+), groups 0 to (\d+) and lamps 1 to (\d+)$")]
async fn a_room_is_full(world: &mut DaliWorld, room: u8, channels: u8, groups: u8, lamps: u8) {
    let kinds = [("channel", 0..=channels), ("group", 0..=groups), ("lamp", 1..=lamps)];
    let lights = kinds.into_iter().flat_map(|(kind, ids)| ids.map(move |id| target(&format!("{kind} {id}"))));
    let rows = lights.map(|target| json!({ "target": target, "usual": 1, "night": null, "pause_ms": null, "nightlight": false }));
    let mut told = read(world, &path(room));
    told["rows"] = rows.collect();
    save(world, told);
    assert_eq!(last_json(world)["id"], room, "{}", last_json(world));
}

// ROOM-026 ROOM-049
#[given(regex = r"^the stored rooms are (cut short|written by a newer firmware)$")]
async fn the_stored_rooms_are_spoilt(world: &mut DaliWorld, how: String) {
    let slices = world.persistence_slices();
    let mut stored = slices.load(SliceKey::Rooms).expect("the rooms are stored");
    if how == "cut short" {
        stored.pop();
    } else {
        stored[0] += 1;
    }
    write_slice(slices, SliceKey::Rooms, &stored);
}

// ROOM-024 NIGHT-076 MASTER-014
#[given("writes of the stored rooms fail")]
async fn writes_of_rooms_fail(world: &mut DaliWorld) {
    world.persistence_slices().fail_writes_of(SliceKey::Rooms);
}

// ROOM-001 ROOM-003 ROOM-004 ROOM-006 ROOM-007 ROOM-011 ROOM-012 ROOM-020 ROOM-023 ROOM-024 ROOM-025 ROOM-026 ROOM-244
#[when(regex = r#"^I add a room "([^"]*)"$"#)]
async fn i_add_a_room(world: &mut DaliWorld, name: String) {
    send(world, "POST", ROOMS, &json!({ "name": name }));
}

// ROOM-001 ROOM-004 ROOM-005 ROOM-006 ROOM-009 ROOM-013 ROOM-015 ROOM-022 ROOM-024 ROOM-025 ROOM-020 ROOM-027 ROOM-031 ROOM-033 NIGHT-056 NIGHT-057 NIGHT-060 ROOM-126 ROOM-160 ROOM-161 ROOM-163 ROOM-165 ROOM-166 ROOM-183 ROOM-184 ROOM-197 ROOM-162 ROOM-208 ROOM-246 ROOM-244
#[given(regex = r"^I change room (\d+) to (\{.*\})$")]
#[when(regex = r"^I change room (\d+) to (\{.*\})$")]
async fn i_change_a_room(world: &mut DaliWorld, room: u8, fields: String) {
    save_changed(world, room, &fields);
}

// ROOM-001 ROOM-002 ROOM-003 ROOM-008 ROOM-010 ROOM-011 ROOM-012 ROOM-015 ROOM-242 ROOM-243 ROOM-244 ROOM-245 ROOM-247 ROOM-287
#[when(regex = r"^I light room (\d+) by$")]
async fn i_change_the_rows(world: &mut DaliWorld, room: u8, step: &Step) {
    let mut told = read(world, &path(room));
    told["rows"] = rows(step).into();
    save(world, told);
}

// ROOM-009 ROOM-023
#[when(regex = r"^another screen opens room (\d+)$")]
async fn another_screen_opens(world: &mut DaliWorld, room: u8) {
    world.remembered_json = Some(read(world, &path(room)));
}

// ROOM-009 ROOM-023
#[when(regex = r"^the other screen changes that room to (\{.*\})$")]
async fn another_screen_changes(world: &mut DaliWorld, fields: String) {
    let seen = world.remembered_json.clone().expect("another screen has a room open");
    save(world, changed(seen, &fields));
}

// ROOM-009 ROOM-023
#[when("the other screen deletes that room")]
async fn another_screen_deletes(world: &mut DaliWorld) {
    let seen = world.remembered_json.clone().expect("another screen has a room open");
    send(world, "DELETE", &format!("{ROOMS}/{}", seen["id"]), &json!({ "revision": seen["revision"] }));
}

// ROOM-003 ROOM-004 ROOM-007 ROOM-009 ROOM-020 ROOM-021 ROOM-024 ROOM-025 ROOM-067 ROOM-068 ROOM-091 NIGHT-058 NIGHT-074 NIGHT-067 NIGHT-049 ROOM-135 ROOM-147 ROOM-149 ROOM-150 ROOM-246 MASTER-012 MASTER-016 MASTER-043 ROOM-267 ROOM-270
#[when(regex = r"^I delete room (\d+)$")]
async fn i_delete_a_room(world: &mut DaliWorld, room: u8) {
    let told = read(world, &path(room));
    send(world, "DELETE", &path(room), &json!({ "revision": told["revision"] }));
}

pub(super) fn keys(step: &Step) -> Value {
    let table = &step.table.as_ref().expect("the step carries the keys").rows;
    let key = |line: &Vec<String>| {
        let number: u8 = line[0].parse().expect("the number of a key");
        let copy = line.get(BUTTON_COPY).filter(|copy| *copy != NOTHING);
        json!({ "adapter_id": 0, "short_address": PANEL, "instance": number - 1, "gesture": line[1], "verb": line[2], "button_copy": copy })
    };
    table.iter().skip(1).map(key).collect()
}

// ROOM-060 NIGHT-039 NIGHT-074 NIGHT-078 ROOM-108 ROOM-140 ROOM-143 ROOM-144 ROOM-145 ROOM-146 ROOM-148 ROOM-149 ROOM-150 MASTER-070 ROOM-290
#[then(regex = r"^room (\d+) should (?:eventually )?be led by$")]
async fn the_room_is_led_by(world: &mut DaliWorld, room: u8, step: &Step) {
    let (told, wanted) = (|| read(world, &path(room))["keys"].clone(), keys(step));
    assert!(try_wait_until(|| told() == wanted, CHANGE_DEADLINE), "{}", told());
}

// ROOM-067 ROOM-147 ROOM-149 ROOM-150 MASTER-072
#[then("the answer should name the keys")]
async fn the_answer_names_the_keys(world: &mut DaliWorld, step: &Step) {
    assert_eq!(last_json(world), json!({ "keys": keys(step) }));
}

// ROOM-064 ROOM-065 ROOM-212
#[when(regex = r"^the screen waits for a key for (\d+) s$")]
async fn the_screen_waits(world: &mut DaliWorld, seconds: u8) {
    succeeds(world, "PUT", KEY_CHOICE, &json!({ "seconds": seconds }));
}

// ROOM-064
#[when("the screen waits for a key no more")]
async fn the_screen_waits_no_more(world: &mut DaliWorld) {
    succeeds(world, "DELETE", KEY_CHOICE, &json!({}));
}

// ROOM-001 ROOM-004 ROOM-005 ROOM-008 ROOM-010 ROOM-015 ROOM-020 ROOM-025 ROOM-012 ROOM-016 ROOM-285 ROOM-288
#[then(regex = r"^room (\d+) should be lit by$")]
async fn the_room_is_lit_by(world: &mut DaliWorld, room: u8, step: &Step) {
    let told = read(world, &path(room));
    assert_eq!(as_saved(&told), Value::from(rows(step)), "{told}");
}

// ROOM-001 ROOM-004 ROOM-009 ROOM-011 ROOM-012 ROOM-020 NIGHT-058 NIGHT-059 NIGHT-074 ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-165 ROOM-166 ROOM-241 ROOM-285 ROOM-286 ROOM-299
#[then(regex = r"^room (\d+) should say (\{.*\})$")]
async fn the_room_says(world: &mut DaliWorld, room: u8, fields: String) {
    let mut told = read(world, &path(room));
    for sensor in told["sensors"].as_array_mut().expect("the sensors of a room") {
        sensor.as_object_mut().expect("a sensor").retain(|field, _| !matches!(field.as_str(), "state" | "said" | "trouble"));
    }
    assert_eq!(changed(told.clone(), &fields), told);
}

// ROOM-001 ROOM-003 ROOM-004 ROOM-005 ROOM-006 ROOM-009 ROOM-022 ROOM-023 ROOM-024 ROOM-025 ROOM-016 ROOM-026
#[then(regex = r#"^the rooms should be "([^"]*)"$"#)]
async fn the_rooms_are(world: &mut DaliWorld, expected: String) {
    assert_eq!(named_rooms(&read(world, ROOMS)), expected);
}

// ROOM-020 ROOM-021 ROOM-023 ROOM-025 ROOM-027 ROOM-049 NIGHT-074 NIGHT-077 ROOM-262 ROOM-275 ROOM-289
#[then(regex = r#"^the rooms should eventually be "([^"]*)"$"#)]
async fn the_rooms_become(world: &mut DaliWorld, expected: String) {
    let port = world.server_port();
    let named = || fetch_json(port, ROOMS).map(|told| named_rooms(&told));
    assert!(try_wait_until(|| named().as_ref() == Some(&expected), CHANGE_DEADLINE), "{:?}", named());
}

// ROOM-002 ROOM-001 ROOM-003 ROOM-126 ROOM-134 ROOM-135 MASTER-001
#[when("I note what the lamps were sent")]
async fn note_what_was_sent(world: &mut DaliWorld) {
    world.remembered_u64 = Some(frames_sent(world));
}

// ROOM-002 ROOM-001 ROOM-003 ROOM-126 ROOM-134 ROOM-135 MASTER-001
#[then(regex = r"^the lamps should be sent nothing more for (\d+) ms$")]
async fn nothing_more_is_sent(world: &mut DaliWorld, window_ms: u64) {
    let noted = world.remembered_u64.expect("what was sent is noted");
    let silent = remains_false_for(|| frames_sent(world) != noted, Duration::from_millis(window_ms));
    assert!(silent, "{} frames after {noted}", frames_sent(world));
}

// ROOM-001 ROOM-005 ROOM-006 ROOM-007 ROOM-008 ROOM-009 ROOM-010 ROOM-011 ROOM-012 ROOM-013 ROOM-015 ROOM-016 NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-041 NIGHT-056 NIGHT-057 NIGHT-060 NIGHT-027 NIGHT-040 ROOM-123 ROOM-131 ROOM-134 ROOM-143 ROOM-163 ROOM-164 ROOM-165 ROOM-183 ROOM-197 ROOM-243 ROOM-244 ROOM-245 ROOM-247 MASTER-001 MASTER-002 MASTER-003 MASTER-004 MASTER-005 MASTER-006 MASTER-007 MASTER-008 MASTER-009 MASTER-010 MASTER-011 MASTER-016 MASTER-017 MASTER-018 MASTER-074 ROOM-287
#[then(regex = r"^the answer should say (\{.*\})$")]
async fn the_answer_says(world: &mut DaliWorld, fields: String) {
    let told = last_json(world);
    assert_eq!(changed(told.clone(), &fields), told);
}

// ROOM-022
#[when("a newer firmware wrote the kept rooms")]
async fn a_newer_firmware_wrote_them(world: &mut DaliWorld) {
    let version = world.kept_body.first_mut().expect("the kept rooms carry their version");
    *version += 1;
}
