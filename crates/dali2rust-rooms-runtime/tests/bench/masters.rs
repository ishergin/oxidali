use dali2rust_contracts::msg::RoomVerb;
use dali2rust_domain::rooms::masters::{Master, MasterOff, MasterOn, MasterRow, MasterTarget, FIRST_MASTER_ID};
use dali2rust_domain::rooms::{Room, RoomTarget};

use super::sensing::{later, shows, DARK, SECOND};
use super::{lamp, room_of, Bench, BATH, HALL};

pub const KITCHEN: u8 = 3;
pub const FLOOR: u8 = FIRST_MASTER_ID;
pub const HOUSE: u8 = FIRST_MASTER_ID + 1;
pub const TURNS: u8 = 11;
pub const ONLY_LIGHTS: u8 = 12;
pub const ONLY_PUTS_OUT: u8 = 13;
pub const TURNS_THE_HOUSE: u8 = 14;
pub const NIGHT: u8 = 15;
pub const LEAVES: u8 = 16;
pub const EVERY: &[u8] = &[1, 2, 3];
pub const LONG_PAUSE: u64 = 4 * SECOND;
pub const NOON: u64 = 1_782_259_200_000 + 12 * 3_600_000;
pub const ELEVEN: u64 = NOON + 11 * 3_600_000;
pub const NIGHT_LIGHT_S: u16 = 20;
pub const AT_REST: u64 = 60 * SECOND;

pub const fn room(id: u8) -> MasterRow {
    MasterRow::of(MasterTarget::Room(id))
}

pub const fn light(target: RoomTarget) -> MasterRow {
    MasterRow::of(MasterTarget::Light(target))
}

pub const fn as_it_was(row: MasterRow) -> MasterRow {
    MasterRow { on: MasterOn::AsItWas, ..row }
}

pub const fn shows_the_way(row: MasterRow) -> MasterRow {
    MasterRow { off: MasterOff::NightLightFirst { seconds: NIGHT_LIGHT_S }, ..row }
}

pub fn three_rooms() -> Vec<MasterRow> {
    vec![MasterRow { pause_ms: Some(4_000), ..room(HALL) }, room(BATH), room(KITCHEN)]
}

pub fn floor(rows: Vec<MasterRow>) -> Master {
    Master { pause_ms: 1_000, rows, ..Master::named("Floor") }
}

pub fn with_a_night(name: &str, id: u8) -> Room {
    let mut room = room_of(name, 0, &[lamp(id)]);
    room.rows[0].night = Some(20);
    room
}

pub fn house_with(master: &Master) -> Bench {
    let mut bench = Bench::with(&[(HALL, with_a_night("Hall", 1)), (BATH, with_a_night("Bath", 2)), (KITCHEN, with_a_night("Kitchen", 3))]);
    bench.save_master(FLOOR, master);
    for (instance, verb) in [(TURNS, RoomVerb::Toggle), (ONLY_LIGHTS, RoomVerb::On), (ONLY_PUTS_OUT, RoomVerb::Off)] {
        bench.bind(instance, FLOOR, verb);
    }
    bench
}

pub fn lit_house(rows: Vec<MasterRow>) -> Bench {
    let bench = house_with(&floor(rows));
    bench.burn_at(&[(1, 120), (2, 77), (3, 200)]);
    shows(&bench, (EVERY, DARK), SECOND);
    bench
}

pub fn goes_dark(bench: &Bench) {
    bench.press(TURNS);
    bench.sent(&["1 off"]);
    later(bench, SECOND + LONG_PAUSE);
    bench.sent(&["2 off"]);
    later(bench, 2 * SECOND + LONG_PAUSE);
    bench.sent(&["3 off"]);
    bench.sent_no_more();
    shows(bench, (DARK, DARK), AT_REST);
}

pub fn everything_goes_dark(bench: &Bench) {
    while bench.next_soon().is_some() {}
    shows(bench, (DARK, DARK), AT_REST);
}

pub fn goes_dark_by(bench: &Bench, key: u8) {
    bench.press(key);
    bench.has_heard_everything();
    later(bench, AT_REST / 2);
    everything_goes_dark(bench);
}

pub fn lights_in_turn(bench: &Bench, expected: &[&str]) {
    bench.press(TURNS);
    for (told, after) in expected.iter().zip(1..) {
        bench.sent(&[told]);
        later(bench, AT_REST + after * SECOND);
    }
    bench.sent_no_more();
}
