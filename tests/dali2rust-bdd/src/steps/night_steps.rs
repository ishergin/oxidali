use std::time::Duration;

use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use dali2rust_domain::dali::pres::standard::StandardCommand;
use dali2rust_test_support::{remains_false_for, try_wait_until};
use serde_json::{json, Map, Value};

use super::hcl_steps::{MS_PER_MINUTE, SCENARIO_MIDNIGHT_UNIX_MS};
use super::key_action_steps::save_key;
use super::other_controller_steps::{succeeds, told};
use super::polling::fetch_json;
use super::room_light_steps::PANEL;
use super::rooms_steps::{changed, keys, read, save_changed};
use super::{frames::standard_frame, last_json};
use crate::DaliWorld;

const NIGHT: &str = "/api/v1/night";
const NOWHERE: &str = "nowhere";
const EVERYWHERE: &str = "everywhere";
const THE_HOUSE: &str = "the house";
const MINUTES_PER_HOUR: u64 = 60;
const MINUTES_PER_DAY: u64 = 24 * MINUTES_PER_HOUR;
const COMES_WITHIN: Duration = Duration::from_secs(8);
const YES: u8 = 0xFF;
// IEC 62386-102 §7.2.2.2
const LAMP_SHIFT: u32 = 9;
const DAYS_TILL_THE_CLOCKS_GO_BACK: u64 = 122;
const WEEK: [&str; 7] = ["Wednesday", "Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday"];

pub(super) fn minute(clock: &str) -> u64 {
    let (hour, minute) = clock.split_once(':').expect("HH:MM");
    hour.parse::<u64>().expect("an hour") * MINUTES_PER_HOUR + minute.parse::<u64>().expect("a minute")
}

fn unix_ms(clock: &str, weekday: &str) -> u64 {
    let day = WEEK.iter().position(|one| *one == weekday).expect("a day of the week") as u64;
    SCENARIO_MIDNIGHT_UNIX_MS + (day * MINUTES_PER_DAY + minute(clock)) * MS_PER_MINUTE
}

fn listed(rooms: &str) -> Vec<u8> {
    let told = rooms.trim_start_matches("in rooms ").trim_start_matches("in room ");
    told.split(',').map(|room| room.trim().parse().expect("the number of a room")).collect()
}

fn night(world: &DaliWorld) -> Option<Value> {
    fetch_json(world.server_port(), NIGHT)
}

fn is_night(world: &DaliWorld, place: &str) -> bool {
    let Some(told) = night(world) else { return false };
    match place {
        NOWHERE => told["rooms"] == json!([]),
        EVERYWHERE => told["everywhere"] == json!(true),
        rooms => told["rooms"] == json!(listed(rooms)),
    }
}

fn scope(world: &DaliWorld, name: &str) -> Option<Value> {
    let told = night(world)?;
    if name == THE_HOUSE {
        return Some(told["house"].clone());
    }
    let room: u8 = name.trim_start_matches("room ").parse().expect("the number of a room");
    told["by_room"].as_array()?.iter().find(|one| one["room_id"] == json!(room)).cloned()
}

fn says(told: &Value, fields: &str) -> bool {
    let fields: Map<String, Value> = serde_json::from_str(fields).expect("fields of the night");
    fields.iter().all(|(name, value)| told[name] == *value)
}

fn scope_body(place: &str) -> Value {
    if place == "in the house" {
        json!({ "scope": "house" })
    } else if place.starts_with("in room ") {
        json!({ "scope": "room", "room_id": listed(place)[0] })
    } else {
        json!({ "scope": "rooms", "room_ids": listed(place) })
    }
}

fn asked(world: &DaliWorld, lamp: u8) -> usize {
    let question = standard_frame(lamp - 1, StandardCommand::QueryLampPowerOn);
    world.dali_mock().lock().expect("mock lock").sent_frames().into_iter().filter(|frame| *frame == question).count()
}

// NIGHT-001 NIGHT-002 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-022 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-033 NIGHT-034 NIGHT-035 NIGHT-036 NIGHT-037 NIGHT-038 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-058 NIGHT-059 NIGHT-070 NIGHT-071 NIGHT-072 NIGHT-073 NIGHT-075 NIGHT-080 NIGHT-081 NIGHT-083
// NIGHT-016 NIGHT-026 NIGHT-029 NIGHT-023 NIGHT-024 NIGHT-028 NIGHT-042 NIGHT-043 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-084 NIGHT-085 NIGHT-044 NIGHT-045 NIGHT-046 NIGHT-047 NIGHT-064 NIGHT-065 NIGHT-066 NIGHT-067 NIGHT-048 NIGHT-049 NIGHT-068 NIGHT-069 NIGHT-086 NIGHT-087 NIGHT-088 NIGHT-089 ROOM-182 ROOM-170 ROOM-171 ROOM-172 ROOM-173 ROOM-174 ROOM-175 ROOM-176 ROOM-177 ROOM-178 ROOM-179 ROOM-180 ROOM-181 ROOM-183 ROOM-184 ROOM-185 ROOM-186 ROOM-187 ROOM-188 ROOM-190 ROOM-191 ROOM-192 ROOM-193 ROOM-194 ROOM-195 ROOM-196 ROOM-197 ROOM-198 ROOM-200 ROOM-201 ROOM-202 ROOM-203 ROOM-204 ROOM-205 ROOM-206 ROOM-207 ROOM-208 ROOM-210 ROOM-211 ROOM-212 ROOM-189 ROOM-199 ROOM-209 ROOM-220 ROOM-221 ROOM-222 ROOM-223 ROOM-224 ROOM-225 ROOM-226 ROOM-227 ROOM-228 ROOM-229 ROOM-230 ROOM-231 ROOM-232 ROOM-233 ROOM-234 ROOM-235 ROOM-236 ROOM-237 ROOM-238 ROOM-239 ROOM-240 ROOM-248 ROOM-249 MASTER-029 MASTER-034 MASTER-035 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-044 MASTER-064 MASTER-065 MASTER-066 MASTER-067 ROOM-250 ROOM-251 ROOM-252 ROOM-253 ROOM-254 ROOM-255 ROOM-256 ROOM-257 ROOM-258 ROOM-259 ROOM-260 ROOM-261 ROOM-262 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-278 ROOM-279 ROOM-285 ROOM-286 ROOM-287 ROOM-288 ROOM-289 ROOM-295 ROOM-296 ROOM-297 ROOM-298 ROOM-299 ROOM-290 NIGHT-091 ROOM-213 ROOM-219 NIGHT-092
#[given(regex = r"^it is (\d\d:\d\d) on a (\w+)$")]
#[when(regex = r"^the clock is set to (\d\d:\d\d) on a (\w+)$")]
async fn it_is(world: &mut DaliWorld, clock: String, weekday: String) {
    world.network_says(unix_ms(&clock, &weekday));
}

// NIGHT-025
#[given(regex = r"^it is (\d\d:\d\d) on the Saturday before the clocks go back$")]
async fn the_clocks_go_back_next_night(world: &mut DaliWorld, clock: String) {
    let minutes = DAYS_TILL_THE_CLOCKS_GO_BACK * MINUTES_PER_DAY + minute(&clock);
    world.network_says(SCENARIO_MIDNIGHT_UNIX_MS + minutes * MS_PER_MINUTE);
}

// NIGHT-015 ROOM-262 NIGHT-092
#[given("nobody tells the controller the time")]
async fn nobody_tells_the_time(world: &mut DaliWorld) {
    world.network_says_nothing();
}

// NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-009 NIGHT-010 NIGHT-013 NIGHT-014 NIGHT-016 NIGHT-032 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-070 NIGHT-083 NIGHT-017 NIGHT-024 NIGHT-025 NIGHT-028 NIGHT-029 NIGHT-061 NIGHT-063 NIGHT-047 NIGHT-088 NIGHT-089 ROOM-221 ROOM-251 ROOM-252 ROOM-257 ROOM-258 ROOM-259 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-279 ROOM-297 ROOM-298 ROOM-296 ROOM-299 NIGHT-043
#[when(regex = r"^it gets (\d\d:\d\d)$")]
async fn it_gets(world: &mut DaliWorld, clock: String) {
    let now_ms = world.network_time_ms();
    let today_ms = now_ms - now_ms % (MINUTES_PER_DAY * MS_PER_MINUTE);
    let then_ms = today_ms + minute(&clock) * MS_PER_MINUTE;
    let then_ms = if then_ms > now_ms { then_ms } else { then_ms + MINUTES_PER_DAY * MS_PER_MINUTE };
    world.clock.skip(Duration::from_millis(then_ms - now_ms));
}

// NIGHT-003 NIGHT-005 NIGHT-017 NIGHT-018 NIGHT-074
// NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-074 NIGHT-082
#[given(regex = r"^the night is set to (\{.*\})$")]
async fn the_night_was_set(world: &mut DaliWorld, fields: String) {
    set_the_night(world, &fields);
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-027 NIGHT-028 NIGHT-074 NIGHT-076 NIGHT-077 NIGHT-082
#[when(regex = r"^I set the night to (\{.*\})$")]
async fn i_set_the_night(world: &mut DaliWorld, fields: String) {
    set_the_night(world, &fields);
}

fn set_the_night(world: &mut DaliWorld, fields: &str) {
    let settings = changed(read(world, NIGHT)["settings"].clone(), fields);
    world.send_http_request("PUT", NIGHT, Some(settings.to_string().as_bytes()), "application/json");
}

// NIGHT-031 NIGHT-050 NIGHT-051 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-056 NIGHT-057 NIGHT-058 NIGHT-059 NIGHT-072 NIGHT-074 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-088 ROOM-181 ROOM-231 ROOM-249 MASTER-065
#[given(regex = r"^room (\d+) begins the night by itself with (\{.*\})$")]
async fn a_room_begins_by_itself(world: &mut DaliWorld, room: u8, fields: String) {
    let night = json!({ "begins": "by_itself", "key": null, "hours": null, "dark_minutes": null, "takes_along": [] });
    save_changed(world, room, &json!({ "night": changed(night, &fields) }).to_string());
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

// NIGHT-030 NIGHT-032 NIGHT-039 NIGHT-042 NIGHT-074 NIGHT-078 ROOM-151 ROOM-186 ROOM-230 MASTER-064 MASTER-066 MASTER-067
#[given(regex = r"^key (\d) leads the house: (good_night|good_morning)$")]
#[when(regex = r"^key (\d) leads the house: (good_night|good_morning)$")]
async fn a_key_leads_the_house(world: &mut DaliWorld, key: u8, verb: String) {
    let body = json!({ "room": { "room_id": null, "verb": verb } }).to_string();
    save_key(world, &body, (PANEL, key - 1, "short_press"));
}

// NIGHT-002 NIGHT-006 NIGHT-007 NIGHT-013 NIGHT-032 NIGHT-034 NIGHT-035 NIGHT-036 NIGHT-037 NIGHT-038 NIGHT-058 NIGHT-070 NIGHT-071 NIGHT-075
// NIGHT-015 NIGHT-033 NIGHT-054 NIGHT-055 NIGHT-073 NIGHT-080 NIGHT-081 NIGHT-028 NIGHT-062 NIGHT-063 NIGHT-077 NIGHT-025 NIGHT-085 NIGHT-042 NIGHT-044 NIGHT-045 NIGHT-064 NIGHT-066 NIGHT-047 NIGHT-048 NIGHT-049 NIGHT-069 NIGHT-086 NIGHT-087 NIGHT-088 ROOM-102 ROOM-171 ROOM-173 ROOM-174 ROOM-179 ROOM-180 ROOM-175 ROOM-222 ROOM-237 ROOM-248 MASTER-029 MASTER-034 MASTER-063 MASTER-044 MASTER-049 ROOM-271 ROOM-251 ROOM-258 ROOM-296 NIGHT-091 NIGHT-092
#[given(regex = r"^the night has begun (in .+)$")]
#[when(regex = r"^I begin the night (in .+)$")]
async fn i_begin_the_night(world: &mut DaliWorld, place: String) {
    succeeds(world, "POST", &format!("{NIGHT}/begin"), &scope_body(&place));
}

// NIGHT-013 NIGHT-015 NIGHT-033 NIGHT-036 NIGHT-054 NIGHT-055 NIGHT-073 NIGHT-081 NIGHT-083 NIGHT-028 NIGHT-062 NIGHT-063 NIGHT-044 NIGHT-064 NIGHT-089 ROOM-175 MASTER-029 ROOM-271
#[when(regex = r"^I end the night (in .+)$")]
async fn i_end_the_night(world: &mut DaliWorld, place: String) {
    succeeds(world, "POST", &format!("{NIGHT}/end"), &scope_body(&place));
}

// NIGHT-001 NIGHT-002 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-008 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-022 NIGHT-030 NIGHT-031 NIGHT-032 NIGHT-033 NIGHT-036 NIGHT-041 NIGHT-050 NIGHT-052 NIGHT-053 NIGHT-054 NIGHT-055 NIGHT-058 NIGHT-059 NIGHT-070 NIGHT-071 NIGHT-072 NIGHT-080 NIGHT-081 NIGHT-082 NIGHT-083 NIGHT-023 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-028 NIGHT-029 NIGHT-061 NIGHT-062 NIGHT-063 NIGHT-077 NIGHT-084 NIGHT-046 NIGHT-047 NIGHT-064 NIGHT-065 NIGHT-049 NIGHT-069 NIGHT-087 NIGHT-088 NIGHT-089 ROOM-102 ROOM-186 MASTER-029 MASTER-060 MASTER-062 MASTER-064 MASTER-065 MASTER-066 MASTER-067 NIGHT-091 NIGHT-092
#[then(regex = r"^it should be night (nowhere|everywhere|in rooms? [\d, ]+)$")]
async fn it_is_night(world: &mut DaliWorld, place: String) {
    assert!(try_wait_until(|| is_night(world, &place), COMES_WITHIN), "{:?}", night(world));
}

// NIGHT-083 NIGHT-085
#[then(regex = r"^it should be night (nowhere|everywhere|in rooms? [\d, ]+) within (\d+) s$")]
async fn it_is_night_within(world: &mut DaliWorld, place: String, seconds: u64) {
    assert!(try_wait_until(|| is_night(world, &place), Duration::from_secs(seconds)), "{:?}", night(world));
}

// NIGHT-001 NIGHT-003 NIGHT-004 NIGHT-005 NIGHT-006 NIGHT-007 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-018 NIGHT-051 NIGHT-052 NIGHT-071 NIGHT-080 NIGHT-081 NIGHT-083 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-028 NIGHT-029 NIGHT-042 NIGHT-043 NIGHT-061 NIGHT-082 NIGHT-085 NIGHT-066 NIGHT-067 NIGHT-086 ROOM-181 MASTER-060 MASTER-061 MASTER-063 MASTER-067 NIGHT-092
#[then(regex = r"^it should stay night (nowhere|everywhere|in rooms? [\d, ]+) for (\d+) ms$")]
async fn it_stays_night(world: &mut DaliWorld, place: String, window_ms: u64) {
    let stays = remains_false_for(|| !is_night(world, &place), Duration::from_millis(window_ms));
    assert!(stays, "{:?}", night(world));
}

// NIGHT-001 NIGHT-003 NIGHT-004 NIGHT-008 NIGHT-009 NIGHT-010 NIGHT-011 NIGHT-012 NIGHT-013 NIGHT-014 NIGHT-015 NIGHT-016 NIGHT-017 NIGHT-018 NIGHT-022 NIGHT-030 NIGHT-033 NIGHT-050 NIGHT-052 NIGHT-053 NIGHT-059 NIGHT-070 NIGHT-071 NIGHT-023 NIGHT-024 NIGHT-025 NIGHT-026 NIGHT-029 NIGHT-063 NIGHT-084 NIGHT-042 NIGHT-046 NIGHT-065 NIGHT-088 NIGHT-089
#[then(regex = r"^the night of (the house|room \d+) should say (\{.*\})$")]
async fn the_night_says(world: &mut DaliWorld, name: String, fields: String) {
    let told = || scope(world, &name);
    assert!(try_wait_until(|| told().is_some_and(|told| says(&told, &fields)), COMES_WITHIN), "{:?}", night(world));
}

// NIGHT-013 NIGHT-015 NIGHT-032 NIGHT-042 NIGHT-092
#[then(regex = r"^the night should say (\{.*\})$")]
async fn the_whole_night_says(world: &mut DaliWorld, fields: String) {
    let told = || night(world);
    assert!(try_wait_until(|| told().is_some_and(|told| says(&told, &fields)), COMES_WITHIN), "{:?}", told());
}

// NIGHT-039 NIGHT-074 NIGHT-078 ROOM-151
#[then(regex = "^the house should (?:eventually )?be led by$")]
async fn the_house_is_led_by(world: &mut DaliWorld, step: &Step) {
    let (told, wanted) = (|| read(world, NIGHT)["keys"].clone(), keys(step));
    assert!(try_wait_until(|| told() == wanted, COMES_WITHIN), "{}", told());
}

// NIGHT-019 NIGHT-020 NIGHT-021 NIGHT-074 NIGHT-027 NIGHT-076
#[then(regex = r"^the settings of the night should say (\{.*\})$")]
async fn the_settings_say(world: &mut DaliWorld, fields: String) {
    let told = read(world, NIGHT)["settings"].clone();
    assert_eq!(changed(told.clone(), &fields), told);
}

// NIGHT-012
#[given(regex = r"^lamp (\d+) answers no more$")]
async fn a_lamp_is_gone(world: &mut DaliWorld, lamp: u8) {
    let short = lamp - 1;
    let presence = standard_frame(short, StandardCommand::QueryControlGearPresent);
    world.dali_mock().lock().expect("mock lock").answer_frame(presence, None);
    let body = json!({ "attribute_groups": ["runtime_status"], "memory_banks": "none" }).to_string();
    let path = format!("/api/v1/adapters/0/physical-devices/{short}/attribute-reads");
    world.send_http_request("POST", &path, Some(body.as_bytes()), "application/json");
    let device = format!("/api/v1/adapters/0/physical-devices/{short}");
    let trouble = || told(world.server_port(), &device, "/state/error/code");
    assert!(try_wait_until(|| trouble() == Some(json!("device_absent")), COMES_WITHIN), "{:?}", trouble());
}

// NIGHT-017 NIGHT-018
#[given(regex = r"^lamp (\d+) answers that it is (lit|dark)$")]
async fn a_lamp_answers(world: &mut DaliWorld, lamp: u8, how: String) {
    let mock = world.dali_mock().lock().expect("mock lock");
    let question = |command| standard_frame(lamp - 1, command);
    mock.answer_frame(question(StandardCommand::QueryLampPowerOn), (how == "lit").then_some(YES));
    mock.answer_frame(question(StandardCommand::QueryControlGearPresent), Some(YES));
}

// NIGHT-017 NIGHT-022
#[then(regex = r"^lamp (\d+) should be asked (\d+) times? for (\d+) ms$")]
async fn a_lamp_is_asked(world: &mut DaliWorld, lamp: u8, times: usize, window_ms: u64) {
    assert!(try_wait_until(|| asked(world, lamp) >= times, COMES_WITHIN), "asked {} times", asked(world, lamp));
    let no_more = remains_false_for(|| asked(world, lamp) != times, Duration::from_millis(window_ms));
    assert!(no_more, "asked {} times", asked(world, lamp));
}

// NIGHT-022
#[then(regex = r"^lamp (\d+) should hear nothing for (\d+) ms$")]
async fn a_lamp_hears_nothing(world: &mut DaliWorld, lamp: u8, window_ms: u64) {
    let told = || world.dali_mock().lock().expect("mock lock").sent_frames();
    let is_to_the_lamp = |frame: &u16| frame >> LAMP_SHIFT == u16::from(lamp - 1);
    let hears_nothing = remains_false_for(|| told().iter().any(is_to_the_lamp), Duration::from_millis(window_ms));
    assert!(hears_nothing, "{:04X?}", told());
}

// NIGHT-036 NIGHT-051 ROOM-252 ROOM-253
#[when(regex = r"^I switch (on|off) lamp (\d+) without a level$")]
async fn a_lamp_is_switched(world: &mut DaliWorld, power: String, lamp: u8) {
    let path = format!("/api/v1/adapters/0/virtual-lamps/{lamp}/target-state");
    succeeds(world, "PUT", &path, &json!({ "power": power }));
}

// NIGHT-040
#[when(regex = r"^I give key (\d) the room action (\{.*\}) for a (\w+)$")]
async fn a_key_is_given_a_room(world: &mut DaliWorld, key: u8, action: String, gesture: String) {
    let action: Value = serde_json::from_str(&action).expect("the room action of a key");
    let path = format!("/api/v1/adapters/0/input-devices/{PANEL}/keys/{}/{gesture}", key - 1);
    world.send_http_request("PUT", &path, Some(json!({ "room": action }).to_string().as_bytes()), "application/json");
}

// NIGHT-059 NIGHT-074 NIGHT-078
#[when(regex = r"^key (\d) of the panel leads nothing any more$")]
async fn a_key_leads_nothing(world: &mut DaliWorld, key: u8) {
    let path = format!("/api/v1/adapters/0/input-devices/{PANEL}/keys/{}/short_press", key - 1);
    succeeds(world, "DELETE", &path, &json!({}));
}
