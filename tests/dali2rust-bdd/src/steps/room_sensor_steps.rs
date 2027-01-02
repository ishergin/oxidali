use std::time::Duration;

use cucumber::{given, then, when};
use dali2rust_domain::dali::dev103::{
    instance_type, Device103Address, Device103Command, Instance103Command, InstanceAddress, OccupancyEvent,
};
use dali2rust_platform::dali::ObservedRawFrameKind;
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Map, Value};

use super::last_json;
use super::other_controller_steps::{succeeds, told};
use super::rooms_steps::{changed, path, read, save};
use crate::DaliWorld;

const ROOMS: &str = "/api/v1/rooms";
const HEARD_WITHIN: Duration = Duration::from_secs(10);
const EVENT_OF_THE_FIRST_INSTANCE: u8 = 0x80;
const ONE_INSTANCE: u8 = 1;
const HAS_INSTANCES: u8 = 0x02;
const VERSION_2_0: u8 = 0x08;
const NOTHING_WRONG: u8 = 0;
const HOLDS: [(&str, u16); 3] = [("usual_hold_s", 1_800), ("night_hold_s", 120), ("half_light_s", 0)];

fn of_the_line(short: u8) -> Value {
    json!({ "source": "dali", "adapter_id": 0, "short_address": short, "instance": 0 })
}

fn told_last(room: &Value) -> Vec<(&Value, &str)> {
    let sensors = room["sensors"].as_array().expect("the sensors of a room");
    sensors.iter().map(|sensor| (&sensor["short_address"], sensor["state"].as_str().expect("what it told"))).collect()
}

fn words_of(room: &Value) -> String {
    told_last(room).iter().map(|(_, word)| *word).collect::<Vec<_>>().join(", ")
}

fn every_room_heard(world: &DaliWorld, short: u8, word: &str) -> bool {
    let rooms = told(world.server_port(), ROOMS, "/rooms").expect("the rooms");
    let heard = |room: &Value| told_last(room).iter().all(|(sensor, state)| **sensor != short || *state == word);
    rooms.as_array().expect("the rooms").iter().all(heard)
}

fn sees(world: &DaliWorld, short: u8, (occupied, still): (bool, bool)) {
    let code = OccupancyEvent { movement: false, occupied, still, movement_based: true }.to_info();
    let frame = [short << 1, EVENT_OF_THE_FIRST_INSTANCE, u8::try_from(code).expect("an occupancy event fits the last byte")];
    let is_heard = world.dali_mock().lock().expect("mock lock").inject_observed_frame(frame, ObservedRawFrameKind::Forward24);
    assert!(is_heard, "the sniffer hears");
    let word = if occupied { "somebody" } else { "nobody" };
    assert!(try_wait_until(|| every_room_heard(world, short, word), HEARD_WITHIN), "sensor {short} is not heard");
}

fn put_a_motion_sensor_on_the_bus(world: &DaliWorld, short: u8) {
    let mock = world.dali_mock().lock().expect("mock lock");
    let address = Device103Address::Short(short);
    for (query, answer) in [
        (Device103Command::QueryNumberOfInstances, ONE_INSTANCE),
        (Device103Command::QueryDeviceCapabilities, HAS_INSTANCES),
        (Device103Command::QueryVersionNumber, VERSION_2_0),
        (Device103Command::QueryDeviceStatus, NOTHING_WRONG),
    ] {
        mock.script_frame24_answer(query.frame(address).as_bytes(), answer);
    }
    let query = Instance103Command::QueryInstanceType.frame(address, InstanceAddress::Number(0));
    mock.script_frame24_answer(query.as_bytes(), instance_type::OCCUPANCY);
}

fn on_topic(topic: &str) -> Value {
    json!({ "source": "mqtt", "topic": topic, "key": null, "somebody": "ON", "nobody": "OFF" })
}

fn on_topics(room: u8, count: u8) -> Value {
    (1..=count).map(|number| on_topic(&format!("room{room}/sensor{number}"))).collect()
}

fn says(world: &DaliWorld, topic: &str, message: &str) {
    let mock = world.mqtt_mock();
    assert!(try_wait_until(|| mock.covers(topic), HEARD_WITHIN), "nobody listens to {topic}");
    mock.broker_publish(topic, message.as_bytes());
}

fn give(world: &mut DaliWorld, room: u8, sensors: Value) {
    let mut told = read(world, &path(room));
    told["sensors"] = sensors;
    save(world, told);
}

fn is_given(world: &mut DaliWorld, room: u8, sensors: Value) {
    give(world, room, sensors);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// ROOM-162 ROOM-163 ROOM-166
#[given(regex = r#"^room (\d+) has a sensor on the topic "([^"]+)"$"#)]
async fn a_room_has_a_sensor(world: &mut DaliWorld, room: u8, topic: String) {
    is_given(world, room, json!([on_topic(&topic)]));
}

// ROOM-165
#[given(regex = r"^there are (\d+) more rooms with (\d+) sensors each$")]
async fn there_are_rooms_with_sensors(world: &mut DaliWorld, rooms: u8, sensors: u8) {
    for number in 1..=rooms {
        succeeds(world, "POST", "/api/v1/rooms", &json!({ "name": format!("Room {number}") }));
        let id = last_json(world)["id"].as_u64().and_then(|id| u8::try_from(id).ok()).expect("the number of the room");
        is_given(world, id, on_topics(id, sensors));
    }
}

// ROOM-164
#[when(regex = r"^I give room (\d+) (\d+) sensors$")]
async fn i_give_sensors(world: &mut DaliWorld, room: u8, sensors: u8) {
    give(world, room, on_topics(room, sensors));
}

// ROOM-164
#[when(regex = r"^I give room (\d+) a sensor on a topic of (\d+) bytes$")]
async fn i_give_a_long_topic(world: &mut DaliWorld, room: u8, bytes: usize) {
    give(world, room, json!([on_topic(&"t".repeat(bytes))]));
}

// ROOM-161 ROOM-162
#[when(regex = r#"^I PUT room (\d+) with (\{.*\}) and without "([^"]+)"$"#)]
async fn i_leave_fields_out(world: &mut DaliWorld, room: u8, fields: String, left_out: String) {
    let mut told = read(world, &path(room));
    let body = told.as_object_mut().expect("a room");
    left_out.split(", ").for_each(|field| drop(body.remove(field)));
    save(world, changed(told, &fields));
}

// ROOM-170 ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-164 ROOM-165 ROOM-166 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-035 ROOM-250 ROOM-251 ROOM-252 ROOM-253 ROOM-254 ROOM-255 ROOM-256 ROOM-257 ROOM-258 ROOM-259 ROOM-260 ROOM-261 ROOM-262 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-278 ROOM-279 ROOM-213
#[given(regex = r"^motion sensors (\d+) and (\d+) are on the line$")]
async fn motion_sensors_are_on_the_line(world: &mut DaliWorld, one: u8, other: u8) {
    for short in [one, other] {
        put_a_motion_sensor_on_the_bus(world, short);
    }
}

// ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-164 ROOM-165 ROOM-166 ROOM-198
#[given("the input devices of the line are found")]
async fn the_input_devices_are_found(world: &mut DaliWorld) {
    succeeds(world, "POST", "/api/v1/adapters/0/input-devices/scan", &json!({}));
}

// ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-227 ROOM-228 ROOM-229 ROOM-234 ROOM-238 ROOM-248 ROOM-249 MASTER-035 ROOM-254 ROOM-272 ROOM-213
#[given(regex = r"^room (\d+) listens to motion sensors? (\d+)(?: and (\d+))?$")]
async fn a_room_listens(world: &mut DaliWorld, room: u8, one: u8, other: String) {
    let sensors: Vec<Value> = std::iter::once(one).chain(other.parse().ok()).map(of_the_line).collect();
    let mut told = read(world, &path(room));
    told["sensors"] = sensors.into();
    does(&mut told, &json!({ "usual": "always", "night": "always" }));
    save(world, told);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

fn does(room: &mut Value, columns: &Value) {
    let holds = HOLDS.iter().map(|(name, seconds)| ((*name).to_owned(), json!(seconds)));
    let columns = columns.as_object().expect("the columns").clone();
    room["by_sensor"] = holds.chain(columns).collect::<Map<String, Value>>().into();
}

// ROOM-174 ROOM-175 ROOM-182 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-209 ROOM-272 ROOM-213
#[given(regex = r"^room (\d+) does by its sensors (\{.*\})$")]
async fn a_room_does(world: &mut DaliWorld, room: u8, columns: String) {
    let mut told = read(world, &path(room));
    does(&mut told, &serde_json::from_str(&columns).expect("the columns"));
    save(world, told);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-182 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-227 ROOM-228 ROOM-229 ROOM-234 ROOM-238 ROOM-248 ROOM-249 MASTER-035 ROOM-254 ROOM-272 ROOM-213
#[given(regex = r"^sensor (\d+) has seen (somebody|nobody)$")]
#[when(regex = r"^sensor (\d+) sees (somebody|nobody)$")]
async fn a_sensor_sees(world: &mut DaliWorld, short: u8, whom: String) {
    sees(world, short, (whom == "somebody", false));
}

// ROOM-185
#[when(regex = r"^sensor (\d+) still sees (somebody|nobody)$")]
async fn a_sensor_still_sees(world: &mut DaliWorld, short: u8, whom: String) {
    sees(world, short, (whom == "somebody", true));
}

// ROOM-185 ROOM-194
#[then(regex = r#"^the sensors of room (\d+) should have told "([^"]+)"$"#)]
async fn the_sensors_have_told(world: &mut DaliWorld, room: u8, words: String) {
    assert_eq!(words_of(&read(world, &path(room))), words);
}

// ROOM-182 ROOM-160 ROOM-161 ROOM-162 ROOM-163 ROOM-164 ROOM-165 ROOM-166 ROOM-220 ROOM-221 ROOM-247
#[given("the sun is up from six to six at home")]
async fn home_is_on_the_equator(world: &mut DaliWorld) {
    let point = json!({ "time_ref": "sunset", "offset_minutes": 0, "level_mode": "absolute", "level": 60, "color_temperature_kelvin": null });
    let schedule = json!({
        "schedule_id": "home", "enabled": false, "algorithm": "stepped", "active_days": ["mon"],
        "location": { "latitude_deg": 0.0, "longitude_deg": 0.0 },
        "targets": [{ "adapter_id": 0, "scope": "group", "group_ids": [9] }],
        "points": [point],
    });
    succeeds(world, "POST", "/api/v1/hcl-schedules", &schedule);
}

// ROOM-178 ROOM-182 ROOM-203 ROOM-204 ROOM-210 ROOM-188 ROOM-239 ROOM-236 ROOM-297
#[then(regex = r"^lamps ([\d, ]+) should be dark$")]
async fn the_lamps_are_dark(world: &mut DaliWorld, lamps: String) {
    let power = |lamp: &str| told(world.server_port(), &format!("/api/v1/adapters/0/virtual-lamps/{}", lamp.trim()), "/state/power");
    let are_dark = || lamps.split(',').all(|lamp| power(lamp) == Some(json!("off")));
    assert!(try_wait_until(are_dark, HEARD_WITHIN), "lamps {lamps} burn");
}

// ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-198 ROOM-189 ROOM-199 ROOM-209 ROOM-219
#[given(regex = r#"^room (\d+) listens to the topic "([^"]+)"(?: by the key "([^"]+)")? for (\S+)(?: and (\S+))?$"#)]
async fn a_room_listens_to_a_topic(world: &mut DaliWorld, room: u8, topic: String, key: String, somebody: String, nobody: String) {
    let or_null = |text: String| Some(text).filter(|text| !text.is_empty());
    let sensor = json!({ "source": "mqtt", "topic": topic, "key": or_null(key), "somebody": somebody, "nobody": or_null(nobody) });
    let mut told = read(world, &path(room));
    told["sensors"].as_array_mut().expect("the sensors of a room").push(sensor);
    does(&mut told, &json!({ "usual": "always", "night": "always" }));
    save(world, told);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// ROOM-190 ROOM-191 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-198 ROOM-189 ROOM-209 ROOM-219
#[when(regex = r#"^the topic "([^"]+)" says (\S+)$"#)]
async fn a_topic_says(world: &mut DaliWorld, topic: String, message: String) {
    says(world, &topic, &message);
}

// ROOM-192 ROOM-193 MQTT-059
#[given(regex = r#"^the broker keeps (.+) on the topic "([^"]+)"$"#)]
async fn the_broker_keeps(world: &mut DaliWorld, message: String, topic: String) {
    world.mqtt_mock().broker_keeps(&topic, message.as_bytes());
}

// ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-198 ROOM-189 ROOM-219
#[then(regex = r#"^the sensors of room (\d+) should soon have told "([^"]+)"$"#)]
async fn the_sensors_soon_tell(world: &mut DaliWorld, room: u8, words: String) {
    let port = world.server_port();
    let hears = || told(port, &path(room), "").is_some_and(|told| words_of(&told) == words);
    assert!(try_wait_until(hears, HEARD_WITHIN), "{}", words_of(&read(world, &path(room))));
}

// ROOM-194 ROOM-195 ROOM-189
#[then(regex = r#"^the first sensor of room (\d+) should (?:still )?have said (.+)$"#)]
async fn the_sensor_has_said(world: &mut DaliWorld, room: u8, said: String) {
    let port = world.server_port();
    let is_shown = || told(port, &path(room), "/sensors/0/said") == Some(json!(said));
    assert!(try_wait_until(is_shown, HEARD_WITHIN), "{}", read(world, &path(room))["sensors"]);
}

// ROOM-199
#[when(regex = r#"^the topic "([^"]+)" says (.+) after (\d+) spaces$"#)]
async fn a_topic_says_at_length(world: &mut DaliWorld, topic: String, message: String, spaces: usize) {
    says(world, &topic, &format!("{}{message}", " ".repeat(spaces)));
}

// ROOM-189 ROOM-194 ROOM-199
#[then(regex = r#"^the trouble of the first sensor of room (\d+) should be "([^"]+)"$"#)]
async fn the_trouble_is(world: &mut DaliWorld, room: u8, trouble: String) {
    let expected = if trouble == "none" { Value::Null } else { json!(trouble) };
    let port = world.server_port();
    let is_shown = || told(port, &path(room), "/sensors/0/trouble").as_ref() == Some(&expected);
    assert!(try_wait_until(is_shown, HEARD_WITHIN), "{}", read(world, &path(room))["sensors"]);
}
