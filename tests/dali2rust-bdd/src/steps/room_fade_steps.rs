use cucumber::gherkin::Step;
use cucumber::{given, then};
use dali2rust_adapters::dali::transport::mock::GearFade;
use serde_json::{json, Value};

use super::last_json;
use super::rooms_steps::{read, target};
use crate::DaliWorld;

const NOT_READ: &str = "-";
const NO_SUCH_VALUE: &str = "none";
const EXTENDED_WAITS: &str = "extended waits";
const OUTCOMES: [&str; 3] = ["written", "skipped", "failed"];
const FADE_OPCODES: std::ops::RangeInclusive<u16> = 0x2E..=0x30;
// IEC 62386-102 Table 4
const FADE_TIMES_MS: [(u32, u8); 4] = [(0, 0), (1000, 2), (1400, 3), (2000, 4)];
// IEC 62386-102 Table 6, Table 7
const EXTENDED_TIMES_MS: [(u32, u8); 3] = [(0, 0x00), (300, 0x12), (500, 0x14)];

type Row = Vec<String>;

fn lines(step: &Step) -> &[Row] {
    let table = &step.table.as_ref().expect("the step carries a table").rows;
    table.split_first().expect("the table has a header").1
}

fn code(codes: &[(u32, u8)], cell: &str) -> u8 {
    let told: u32 = cell.parse().expect("milliseconds");
    codes.iter().find(|(ms, _)| *ms == told).unwrap_or_else(|| panic!("no code for {told} ms here")).1
}

fn fade(line: &Row) -> (u8, GearFade) {
    let [lamp, time, extended, rate] = line.as_slice() else { panic!("lamp, time, extended, rate: {line:?}") };
    let time_and_rate = code(&FADE_TIMES_MS, time) << 4 | rate.parse::<u8>().expect("a rate");
    let extended = (extended != NO_SUCH_VALUE).then(|| code(&EXTENDED_TIMES_MS, extended));
    (lamp.parse::<u8>().expect("a lamp") - 1, GearFade { time_and_rate, extended, ..GearFade::default() })
}

fn change(world: &DaliWorld, lamp: u8, change: impl FnOnce(&mut GearFade)) {
    let mock = world.dali_mock().lock().expect("mock lock");
    let mut held = mock.held_fade(lamp - 1).expect("the fade of the lamp is set");
    change(&mut held);
    mock.hold_fade(lamp - 1, held);
}

// ROOM-120 ROOM-121 ROOM-122 ROOM-123 ROOM-124 ROOM-125 ROOM-126 ROOM-127 ROOM-128 ROOM-129 ROOM-130 ROOM-131 ROOM-132 ROOM-133 ROOM-134 ROOM-135 ROOM-136 ROOM-137 ROOM-138 ROOM-139 ROOM-206
#[given("the lamps hold")]
async fn the_lamps_hold(world: &mut DaliWorld, step: &Step) {
    let mock = world.dali_mock().lock().expect("mock lock");
    mock.clear();
    for (short, held) in lines(step).iter().map(fade) {
        mock.hold_fade(short, held);
    }
}

// ROOM-128 ROOM-136 ROOM-138
#[given(regex = r"^lamp (\d+) has no extended fade time$")]
async fn a_lamp_has_no_extended_fade_time(world: &mut DaliWorld, lamp: u8) {
    change(world, lamp, |held| held.extended = None);
}

// ROOM-127 ROOM-139
#[given(regex = r"^lamp (\d+) keeps its own fade$")]
async fn a_lamp_keeps_its_own(world: &mut DaliWorld, lamp: u8) {
    change(world, lamp, |held| held.keeps_its_own = true);
}

// ROOM-127
#[given(regex = r"^lamp (\d+) answers nothing about its fade$")]
async fn a_lamp_is_silent(world: &mut DaliWorld, lamp: u8) {
    change(world, lamp, |held| held.is_silent = true);
}

// ROOM-120 ROOM-121 ROOM-122 ROOM-124 ROOM-125 ROOM-127 ROOM-128 ROOM-130 ROOM-131 ROOM-132 ROOM-133 ROOM-136 ROOM-138 ROOM-139
#[then("the lamps should hold")]
async fn the_lamps_should_hold(world: &mut DaliWorld, step: &Step) {
    let mock = world.dali_mock().lock().expect("mock lock");
    for (short, expected) in lines(step).iter().map(fade) {
        let held = mock.held_fade(short).expect("the fade of the lamp is set");
        assert_eq!((held.time_and_rate, held.extended), (expected.time_and_rate, expected.extended), "lamp {}", short + 1);
    }
}

fn shown(cell: &str) -> Value {
    if cell == NOT_READ { Value::Null } else { json!(cell.parse::<u32>().expect("a number")) }
}

// ROOM-120 ROOM-121 ROOM-126 ROOM-127
#[then(regex = r"^room (\d+) should show the fades$")]
async fn the_room_shows(world: &mut DaliWorld, step: &Step, room: u8) {
    let told = read(world, &format!("/api/v1/rooms/{room}/fade"));
    let of_a_lamp = |lamp: &Value| json!([lamp["id"], lamp["fade_time_ms"], lamp["extended_fade_time_ms"], lamp["fade_rate"]]);
    let lamps: Vec<Value> = told["lamps"].as_array().expect("the lamps").iter().map(of_a_lamp).collect();
    let expected: Vec<Value> = lines(step).iter().map(|line| line.iter().map(|cell| shown(cell)).collect()).collect();
    assert_eq!(lamps, expected, "{told}");
}

// ROOM-129
#[then(regex = r"^room (\d+) should name channels ([\d, ]+) as set elsewhere$")]
async fn the_room_names_its_channels(world: &mut DaliWorld, room: u8, channels: String) {
    let expected: Vec<Value> = channels.split(',').map(|number| shown(number.trim())).collect();
    assert_eq!(read(world, &format!("/api/v1/rooms/{room}/fade"))["channels"], Value::from(expected));
}

fn outcome_row(outcome: &str, row: &Value) -> (Value, String, String) {
    let mut light = json!({ "scope": row["scope"], "id": row["id"] });
    if let Some(adapter) = row.get("adapter_id") {
        light["adapter_id"] = adapter.clone();
    }
    let waits = row["extended_waits"] == json!(true);
    let why = row["reason"].as_str().unwrap_or(if waits { EXTENDED_WAITS } else { "" });
    (light, outcome.to_owned(), why.to_owned())
}

// ROOM-120 ROOM-125 ROOM-127 ROOM-128 ROOM-129 ROOM-132 ROOM-135 ROOM-138
#[then("the lamps of the room should have been")]
async fn what_became_of_the_lamps(world: &mut DaliWorld, step: &Step) {
    let told = last_json(world);
    let result = &told["result"];
    let of = |outcome: &'static str| {
        let rows = result[outcome].as_array().unwrap_or_else(|| panic!("no {outcome} in {told}"));
        assert_eq!(result[format!("{outcome}_total")], json!(rows.len()), "{told}");
        rows.iter().map(move |row| outcome_row(outcome, row))
    };
    let became: Vec<_> = OUTCOMES.into_iter().flat_map(of).collect();
    let cell = |line: &Row, at: usize| line.get(at).cloned().unwrap_or_default();
    let expected: Vec<_> = lines(step).iter().map(|line| (target(&line[0]), cell(line, 1), cell(line, 2))).collect();
    assert_eq!(became, expected, "{told}");
}

// ROOM-128 ROOM-136 ROOM-137
#[then(regex = r"^lamp (\d+) should have been sent no fade$")]
async fn no_fade_was_sent(world: &mut DaliWorld, lamp: u8) {
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames();
    let command_of_the_lamp = u16::from((lamp - 1) << 1 | 1);
    let of_the_fade = |frame: &u16| frame >> u8::BITS == command_of_the_lamp && FADE_OPCODES.contains(&(frame & u16::from(u8::MAX)));
    assert_eq!(sent.into_iter().filter(of_the_fade).collect::<Vec<_>>(), Vec::<u16>::new());
}

// ROOM-130
#[then(regex = r"^frame ([0-9A-F]{4}) should have gone before frame ([0-9A-F]{4})$")]
async fn one_frame_goes_before_another(world: &mut DaliWorld, first: String, second: String) {
    let sent = world.dali_mock().lock().expect("mock lock").sent_frames();
    let place = |frame: &str| {
        let frame = u16::from_str_radix(frame, 16).expect("a hex frame");
        sent.iter().position(|one| *one == frame).unwrap_or_else(|| panic!("{frame:04X} is not in {sent:04X?}"))
    };
    assert!(place(&first) < place(&second), "{sent:04X?}");
}
