use std::time::Duration;

use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use dali2rust_test_support::try_wait_until;
use serde_json::{json, Map, Value};

use super::key_action_steps::save_key;
use super::last_json;
use super::room_light_steps::PANEL;
use super::rooms_steps::{changed, keys, read, target};
use crate::DaliWorld;

const MASTERS: &str = "/api/v1/master-switches";
const MASTER: &str = "master";
const ROOM: &str = "room";
const ROW: &str = "row";
const OFF: &str = "off";
const ON: &str = "on";
const PAUSE: &str = "pause";
const NOTHING: &str = "-";
const LEFT_ALONE: &str = "left alone";
const COMES_WITHIN: Duration = Duration::from_secs(4);
const ROWS_OF_A_FULL_LIST: u8 = 16;

fn path(master: u8) -> String {
    format!("{MASTERS}/{master}")
}

fn place(row: &str) -> Value {
    match row.split_once(' ') {
        Some((ROOM, id)) => json!({ "scope": "room", "id": id.parse::<u8>().expect("the number of a room") }),
        Some((MASTER, id)) => json!({ "scope": "master_switch", "id": id.parse::<u8>().expect("the number of a master switch") }),
        _ => target(row),
    }
}

fn off(told: &str) -> Value {
    let seconds = told.strip_prefix("night light for ").and_then(|rest| rest.strip_suffix(" s"));
    match (told, seconds) {
        (_, Some(seconds)) => json!({ "kind": "night_light_first", "seconds": seconds.parse::<u16>().expect("seconds") }),
        (LEFT_ALONE, _) => json!({ "kind": "leave_alone" }),
        (OFF, _) => json!({ "kind": "off" }),
        _ => panic!("{told:?} is no way to go out"),
    }
}

fn on(told: &str) -> Value {
    match (told, told.strip_prefix("at ")) {
        (NOTHING, _) => json!({ "kind": "by_the_table" }),
        (_, Some(level)) => json!({ "kind": "at_level", "level": level.parse::<u8>().expect("a level") }),
        (LEFT_ALONE, _) => json!({ "kind": "leave_alone" }),
        ("as it was", _) => json!({ "kind": "as_it_was" }),
        ("by the table", _) => json!({ "kind": "by_the_table" }),
        _ => panic!("{told:?} is no way to come on"),
    }
}

fn pause(told: &str) -> Value {
    if told == NOTHING { Value::Null } else { told.parse::<u32>().expect("a pause").into() }
}

fn rows(step: &Step) -> Vec<Value> {
    let table = &step.table.as_ref().expect("the step carries the rows of a master switch").rows;
    let (header, lines) = table.split_first().expect("the table has a header");
    let cell = |line: &[String], name: &str| header.iter().position(|one| one == name).map(|at| line[at].clone());
    let row = |line: &Vec<String>| {
        json!({
            "target": place(&cell(line, ROW).expect("a row")),
            "off": off(cell(line, OFF).as_deref().unwrap_or(OFF)),
            "on": on(cell(line, ON).as_deref().unwrap_or("by the table")),
            "pause_ms": pause(cell(line, PAUSE).as_deref().unwrap_or(NOTHING)),
        })
    };
    lines.iter().map(row).collect()
}

fn send(world: &mut DaliWorld, method: &str, path: &str, body: &Value) {
    world.send_http_request(method, path, Some(body.to_string().as_bytes()), "application/json");
}

fn add(world: &mut DaliWorld, name: &str, fields: &str, rows: Vec<Value>) {
    let new = json!({ "name": name, "pause_ms": 0, "night": "nowhere", "rows": rows });
    send(world, "POST", MASTERS, &changed(new, fields));
}

fn is_taken(world: &DaliWorld) {
    assert_eq!(world.last_response().expect("a response").status, 200, "{}", last_json(world));
}

fn save(world: &mut DaliWorld, mut master: Value) {
    let fields = master.as_object_mut().expect("a master switch");
    let _ = (fields.remove("keys"), fields.remove("part_of"));
    let id = fields.remove("id").expect("its number");
    send(world, "PUT", &format!("{MASTERS}/{id}"), &master);
}

fn named(told: &Value) -> String {
    let masters = told["master_switches"].as_array().expect("the master switches");
    masters.iter().map(|one| format!("{} {}", one["id"], one["name"].as_str().expect("a name"))).collect::<Vec<_>>().join(", ")
}

// MASTER-005 MASTER-006 MASTER-007 MASTER-010 MASTER-011 MASTER-012 MASTER-014 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-026 MASTER-027 MASTER-029 MASTER-030 MASTER-031 MASTER-034 MASTER-035 MASTER-038 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-070 MASTER-071 MASTER-072 MASTER-073 MASTER-016 MASTER-017 MASTER-018 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-044 MASTER-074 MASTER-045 MASTER-048 MASTER-059 MASTER-049 MASTER-085 MASTER-088 MASTER-089 MASTER-090 MASTER-091 MASTER-068 MASTER-069 MASTER-076 ROOM-255 ROOM-273
#[given(regex = r#"^master (\d) "([^"]+)" is$"#)]
async fn a_master_is(world: &mut DaliWorld, id: u8, name: String, step: &Step) {
    add(world, &name, "{}", rows(step));
    is_taken(world);
    assert_eq!(last_json(world)["id"], json!(id));
}

// MASTER-013 MASTER-020 MASTER-025 MASTER-028 MASTER-032 MASTER-033 MASTER-036 MASTER-037 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-043 MASTER-064 MASTER-065 MASTER-039 MASTER-046 MASTER-047 MASTER-059 MASTER-066 MASTER-067 MASTER-086 MASTER-087 MASTER-092 MASTER-093 MASTER-094 MASTER-095 MASTER-068 MASTER-069 MASTER-075
#[given(regex = r#"^master (\d) "([^"]+)" with (\{.*\}) is$"#)]
async fn a_master_with_is(world: &mut DaliWorld, id: u8, name: String, fields: String, step: &Step) {
    add(world, &name, &fields, rows(step));
    is_taken(world);
    assert_eq!(last_json(world)["id"], json!(id));
}

// MASTER-001 MASTER-004 MASTER-006 MASTER-007 MASTER-008 MASTER-009 MASTER-010 MASTER-015 MASTER-080
#[when(regex = r#"^I add a master "([^"]*)" of$"#)]
async fn i_add_a_master(world: &mut DaliWorld, name: String, step: &Step) {
    add(world, &name, "{}", rows(step));
}

// MASTER-002
#[when(regex = r#"^I add a master "([^"]*)" of room (\d+) with (\{.*\})$"#)]
async fn i_add_a_master_with(world: &mut DaliWorld, name: String, room: u8, fields: String) {
    let row = json!({ "target": place(&format!("{ROOM} {room}")), "off": off(OFF), "on": on("by the table"), "pause_ms": null });
    add(world, &name, &fields, vec![row]);
}

// MASTER-003 MASTER-008
#[when(regex = r#"^I add a master "([^"]*)" of (\d+) channels from (\d+)$"#)]
async fn i_add_a_master_of_channels(world: &mut DaliWorld, name: String, channels: u8, first: u8) {
    let row = |channel: u8| json!({ "target": place(&format!("channel {channel}")), "off": off(OFF), "on": on(LEFT_ALONE), "pause_ms": null });
    add(world, &name, "{}", (first..first + channels).map(row).collect());
}

// MASTER-008
#[given(regex = r"^there are (\d+) masters, each full of channels$")]
async fn there_are_full_masters(world: &mut DaliWorld, masters: u8) {
    for number in 0..masters {
        i_add_a_master_of_channels(world, format!("Floor {number}"), ROWS_OF_A_FULL_LIST, number * ROWS_OF_A_FULL_LIST).await;
        is_taken(world);
    }
}

// MASTER-009
#[given(regex = r#"^the masters "([^"]*)" of room (\d+) are there$"#)]
async fn the_masters_are_there(world: &mut DaliWorld, names: String, room: u8) {
    for name in names.split(", ") {
        i_add_a_master_with(world, name.to_owned(), room, "{}".to_owned()).await;
        is_taken(world);
    }
}

// MASTER-001 MASTER-010 MASTER-012 MASTER-013 MASTER-014 MASTER-015 MASTER-033 MASTER-016 MASTER-089
#[when(regex = r"^I change master (\d) to (\{.*\})$")]
async fn i_change_a_master(world: &mut DaliWorld, id: u8, fields: String) {
    let told = read(world, &path(id));
    save(world, changed(told, &fields));
}

// MASTER-005 MASTER-006 MASTER-007 MASTER-032 MASTER-016 MASTER-017 MASTER-018
#[when(regex = r"^I make master (\d) of$")]
async fn i_change_the_rows(world: &mut DaliWorld, id: u8, step: &Step) {
    let mut told = read(world, &path(id));
    told["rows"] = rows(step).into();
    save(world, told);
}

// MASTER-010
#[when(regex = r"^another screen opens master (\d)$")]
async fn another_screen_opens(world: &mut DaliWorld, id: u8) {
    world.remembered_json = Some(read(world, &path(id)));
}

// MASTER-010
#[when(regex = r"^the other screen changes that master to (\{.*\})$")]
async fn another_screen_changes(world: &mut DaliWorld, fields: String) {
    let seen = world.remembered_json.clone().expect("another screen has a master switch open");
    save(world, changed(seen, &fields));
}

// MASTER-010
#[when("the other screen deletes that master")]
async fn another_screen_deletes(world: &mut DaliWorld) {
    let seen = world.remembered_json.clone().expect("another screen has a master switch open");
    send(world, "DELETE", &format!("{MASTERS}/{}", seen["id"]), &json!({ "revision": seen["revision"] }));
}

// MASTER-007 MASTER-009 MASTER-010 MASTER-013 MASTER-014 MASTER-015 MASTER-072 MASTER-089 MASTER-094
#[when(regex = r"^I delete master (\d)$")]
async fn i_delete_a_master(world: &mut DaliWorld, id: u8) {
    let told = read(world, &path(id));
    send(world, "DELETE", &path(id), &json!({ "revision": told["revision"] }));
}

// MASTER-020 MASTER-021 MASTER-022 MASTER-023 MASTER-024 MASTER-025 MASTER-026 MASTER-027 MASTER-028 MASTER-029 MASTER-030 MASTER-031 MASTER-032 MASTER-033 MASTER-034 MASTER-035 MASTER-036 MASTER-037 MASTER-050 MASTER-051 MASTER-052 MASTER-053 MASTER-054 MASTER-055 MASTER-056 MASTER-057 MASTER-058 MASTER-060 MASTER-061 MASTER-062 MASTER-063 MASTER-072
// MASTER-070 MASTER-074 MASTER-039 MASTER-040 MASTER-041 MASTER-042 MASTER-043 MASTER-044 MASTER-064 MASTER-065 MASTER-045 MASTER-046 MASTER-047 MASTER-048 MASTER-059 MASTER-066 MASTER-067 MASTER-049 MASTER-090 MASTER-068 MASTER-069 MASTER-075 MASTER-076
#[given(regex = r"^key (\d)( held down)? leads master (\d): (toggle|on|off)$")]
#[when(regex = r"^key (\d)( held down)? leads master (\d): (toggle|on|off)$")]
async fn a_key_leads_a_master(world: &mut DaliWorld, key: u8, held: String, master: u8, verb: String) {
    let gesture = if held.is_empty() { "short_press" } else { "long_press_start" };
    let body = json!({ "master": { "master_id": master, "verb": verb } }).to_string();
    save_key(world, &body, (PANEL, key - 1, gesture));
}

// MASTER-011 MASTER-015 MASTER-038 MASTER-059 MASTER-068 MASTER-069 ROOM-255 ROOM-273
#[when(regex = r"^I turn master (\d): (\w+)$")]
async fn i_turn_a_master(world: &mut DaliWorld, id: u8, verb: String) {
    send(world, "POST", &format!("{}/turn", path(id)), &json!({ "verb": verb }));
}

// MASTER-001 MASTER-006 MASTER-010 MASTER-013 MASTER-016 MASTER-017
#[then(regex = r"^master (\d) should say (\{.*\})$")]
async fn the_master_says(world: &mut DaliWorld, id: u8, fields: String) {
    let told = read(world, &path(id));
    assert_eq!(changed(told.clone(), &fields), told);
}

// MASTER-001 MASTER-005 MASTER-012 MASTER-013 MASTER-015 MASTER-016 MASTER-017
#[then(regex = r"^master (\d) should be made of$")]
async fn the_master_is_made_of(world: &mut DaliWorld, id: u8, step: &Step) {
    let told = read(world, &path(id));
    let saved = |row: &Value| {
        ["target", OFF, ON, "pause_ms"].into_iter().map(|field| (field.to_owned(), row[field].clone())).collect::<Map<String, Value>>()
    };
    let made_of: Value = told["rows"].as_array().expect("the rows").iter().map(saved).collect();
    assert_eq!(made_of, Value::from(rows(step)), "{told}");
}

// MASTER-001 MASTER-002 MASTER-003 MASTER-004 MASTER-007 MASTER-010 MASTER-011 MASTER-012 MASTER-013 MASTER-014 MASTER-015 MASTER-016
#[then(regex = r#"^the masters should (?:eventually )?be "([^"]*)"$"#)]
async fn the_masters_are(world: &mut DaliWorld, expected: String) {
    let told = || named(&read(world, MASTERS));
    assert!(try_wait_until(|| told() == expected, COMES_WITHIN), "{}", told());
}

// MASTER-070
#[then(regex = r"^master (\d) should (?:eventually )?be led by$")]
async fn the_master_is_led_by(world: &mut DaliWorld, id: u8, step: &Step) {
    let (told, wanted) = (|| read(world, &path(id))["keys"].clone(), keys(step));
    assert!(try_wait_until(|| told() == wanted, COMES_WITHIN), "{}", told());
}
