use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use serde_json::{json, Value};

use super::night_steps::minute;
use super::other_controller_steps::succeeds;
use super::rooms_steps::{path, read};
use crate::DaliWorld;

const SCHEDULES: &str = "/api/v1/hcl-schedules";
const EVERY_DAY: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
const EVERY_LAMP: &str = "every lamp";
const GROUP: &str = "group ";
const THE_LAST_LEVEL: &str = "last active";
const NOTHING: &str = "-";
const NOBODY: &str = "nobody";

fn led(lamps: &str) -> Value {
    if lamps == EVERY_LAMP {
        return json!({ "adapter_id": 0, "scope": "broadcast" });
    }
    let group: u8 = lamps.strip_prefix(GROUP).and_then(|id| id.parse().ok()).unwrap_or_else(|| panic!("{lamps:?} is led by no schedule"));
    json!({ "adapter_id": 0, "scope": "group", "group_ids": [group] })
}

fn brightness(cell: &str) -> (&'static str, Value) {
    match cell {
        NOTHING => ("none", Value::Null),
        THE_LAST_LEVEL => ("last_active", Value::Null),
        level => ("absolute", level.parse::<u8>().expect("a level of the curve").into()),
    }
}

fn points(step: &Step) -> Vec<Value> {
    let lines = &step.table.as_ref().expect("the step carries the points of a curve").rows[1..];
    let point = |line: &Vec<String>| {
        let (mode, level) = brightness(&line[1]);
        let kelvin = line.get(2).filter(|told| *told != NOTHING).map(|told| told.parse::<u16>().expect("a colour temperature"));
        json!({ "time_ref": "absolute", "offset_minutes": minute(&line[0]), "level_mode": mode, "level": level, "color_temperature_kelvin": kelvin })
    };
    lines.iter().map(point).collect()
}

// ROOM-250 ROOM-251 ROOM-252 ROOM-253 ROOM-254 ROOM-255 ROOM-256 ROOM-257 ROOM-258 ROOM-259 ROOM-260 ROOM-261 ROOM-262 ROOM-265 ROOM-266 ROOM-267 ROOM-268 ROOM-269 ROOM-270 ROOM-271 ROOM-272 ROOM-273 ROOM-274 ROOM-275 ROOM-276 ROOM-277 ROOM-278 ROOM-279 ROOM-289
// ROOM-285 ROOM-295 ROOM-296 ROOM-297 ROOM-298 ROOM-299 ROOM-290
#[given(regex = r#"^schedule "([^"]+)" leads (every lamp|group \d+) by$"#)]
#[when(regex = r#"^schedule "([^"]+)" leads (every lamp|group \d+) by$"#)]
async fn a_schedule_leads(world: &mut DaliWorld, name: String, lamps: String, step: &Step) {
    let schedule = json!({
        "schedule_id": name, "enabled": true, "algorithm": "stepped", "active_days": EVERY_DAY,
        "location": null, "targets": [led(&lamps)], "points": points(step)
    });
    succeeds(world, "POST", SCHEDULES, &schedule);
}

// ROOM-272 ROOM-278 ROOM-285
#[when(regex = r#"^schedule "([^"]+)" goes on by$"#)]
async fn the_curve_is_changed(world: &mut DaliWorld, name: String, step: &Step) {
    succeeds(world, "PATCH", &format!("{SCHEDULES}/{name}"), &json!({ "points": points(step) }));
}

// ROOM-261
// ROOM-277
#[given(regex = r#"^schedule "([^"]+)" is switched off$"#)]
#[when(regex = r#"^schedule "([^"]+)" is switched off$"#)]
async fn a_schedule_is_switched_off(world: &mut DaliWorld, name: String) {
    succeeds(world, "PATCH", &format!("{SCHEDULES}/{name}"), &json!({ "enabled": false }));
}

// ROOM-277
#[when(regex = r#"^schedule "([^"]+)" is deleted$"#)]
async fn a_schedule_is_deleted(world: &mut DaliWorld, name: String) {
    succeeds(world, "DELETE", &format!("{SCHEDULES}/{name}"), &json!({}));
}

// ROOM-285 ROOM-286 ROOM-290
#[then(regex = r"^the lights of room (\d+) should hear from the schedules$")]
async fn the_lights_hear(world: &mut DaliWorld, room: u8, step: &Step) {
    let told = read(world, &path(room));
    let heard = |row: &Value| {
        let one = |said: &Value| format!("{} {}", said["schedule_id"].as_str().expect("a name"), said["level"]);
        let all: Vec<String> = row["hcl_says"].as_array().expect("what the schedules say").iter().map(one).collect();
        if all.is_empty() { NOBODY.to_owned() } else { all.join(", ") }
    };
    let expected: Vec<&String> = step.table.as_ref().expect("the lights of the room").rows[1..].iter().map(|line| &line[1]).collect();
    let actual: Vec<String> = told["rows"].as_array().expect("the rows").iter().map(heard).collect();
    assert_eq!(actual.iter().collect::<Vec<_>>(), expected, "{told}");
}
