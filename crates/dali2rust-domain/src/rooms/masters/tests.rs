use std::sync::Arc;

use dali2rust_contracts::msg::{ClusterRecordRef, KeyRoom, RoomVerb};

use super::*;
use crate::rooms::night::{Begun, RoomSet};
use crate::rooms::presence::Glow;
use crate::rooms::together::{ComesOnWith, LightSource, Link, LinkTime, Links};
use crate::rooms::{
    AdapterLamps, Brightness, Column, LampSet, Room, RoomLamp, RoomLampsReadPort, RoomLight, RoomRow, RoomSightReadPort, RoomsReadPort, RoomsTable, Sight, FIRST_ROOM_ID,
};

const HALL: u8 = FIRST_ROOM_ID;
const BATH: u8 = FIRST_ROOM_ID + 1;
const KITCHEN: u8 = FIRST_ROOM_ID + 2;
const FLOOR: u8 = FIRST_MASTER_ID;
const HOUSE: u8 = FIRST_MASTER_ID + 1;
const THE_GROUP: u8 = 3;
const LIT: StageNow = StageNow { glow: Glow::Lit, has_a_night_light: true, is_to_be_lit: false };
const DARK: StageNow = StageNow { glow: Glow::Dark, has_a_night_light: true, is_to_be_lit: true };
const BY_THE_TABLE: Unsure = Unsure::ByTheTable(Column::Usual);
const NOTHING_TAKEN: fn(&Stage) -> Option<Act> = |_| None;
const LEFT_ALONE: Unsure = Unsure::LeftAlone(Column::Usual);
const UNKNOWN: StageNow = StageNow { glow: Glow::Unknown, has_a_night_light: true, is_to_be_lit: true };

const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

const fn room(id: u8) -> MasterRow {
    MasterRow::of(MasterTarget::Room(id))
}

const fn light(target: RoomTarget) -> MasterRow {
    MasterRow::of(MasterTarget::Light(target))
}

const fn part(id: u8) -> MasterRow {
    MasterRow::of(MasterTarget::Master(id))
}

fn world() -> RoomLamps {
    let mut adapter = AdapterLamps { known: (1 << 30) - 1, ..AdapterLamps::default() };
    adapter.groups[usize::from(THE_GROUP)] = 0b1100_0000;
    adapter.in_effect = adapter.groups;
    RoomLamps { adapters: vec![adapter] }
}

fn room_with(name: &str, targets: &[RoomTarget]) -> Room {
    let row = |target: &RoomTarget| RoomRow {
        target: *target,
        usual: Some(200),
        night: None,
        pause_ms: None,
        is_nightlight: false,
        is_by_hcl: false,
        with: ComesOnWith::default(),
    };
    Room { rows: targets.iter().map(row).collect(), ..Room::named(name) }
}

fn house() -> Rooms {
    let rooms = [(HALL, "Hall", 1), (BATH, "Bath", 2), (KITCHEN, "Kitchen", 3)];
    rooms.into_iter().fold(Rooms::default(), |rooms, (id, name, at)| rooms.with(id, room_with(name, &[lamp(at)]), &world()).expect("a room"))
}

fn master(name: &str, pause_ms: u16, rows: &[MasterRow]) -> Master {
    Master { pause_ms, rows: rows.to_vec(), ..Master::named(name) }
}

fn saved(rooms: &Rooms, id: u8, name: &str, rows: &[MasterRow]) -> Result<Rooms, MasterRefusal> {
    rooms.with_master(id, master(name, 1_000, rows), &world())
}

fn three_rooms() -> Stages {
    let rows = [MasterRow { pause_ms: Some(4_000), ..room(HALL) }, room(BATH), room(KITCHEN)];
    saved(&house(), FLOOR, "Floor", &rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages")
}

fn times(turns: &[Turn]) -> Vec<(u32, usize)> {
    turns.iter().map(|turn| (turn.after_ms, turn.stage)).collect()
}

#[test]
fn a_row_says_only_what_its_place_can_do() {
    let field = |row: MasterRow| master("Floor", 0, &[room(HALL), row]).check();
    let wrong = |name: &str| Err(format!("rows[1].{name}"));
    let night_light = |seconds| MasterOff::NightLightFirst { seconds };
    for seconds in [1, LONGEST_NIGHT_LIGHT_S] {
        assert_eq!(field(MasterRow { off: night_light(seconds), ..room(BATH) }), Ok(()));
    }
    for seconds in [0, LONGEST_NIGHT_LIGHT_S + 1] {
        assert_eq!(field(MasterRow { off: night_light(seconds), ..room(BATH) }), wrong("off"));
    }
    for place in [light(lamp(9)), part(HOUSE)] {
        assert_eq!(field(MasterRow { off: night_light(20), ..place }), wrong("off"));
    }
    for level in [1, 254] {
        assert_eq!(field(MasterRow { on: MasterOn::AtLevel(level), ..light(lamp(9)) }), Ok(()));
    }
    for level in [0, 255] {
        assert_eq!(field(MasterRow { on: MasterOn::AtLevel(level), ..light(lamp(9)) }), wrong("on"));
    }
    for place in [room(BATH), part(HOUSE)] {
        assert_eq!(field(MasterRow { on: MasterOn::AtLevel(100), ..place }), wrong("on"));
    }
    assert_eq!(field(MasterRow { on: MasterOn::AsItWas, ..part(HOUSE) }), wrong("on"));
    for place in [room(BATH), light(lamp(9))] {
        assert_eq!(field(MasterRow { on: MasterOn::AsItWas, ..place }), Ok(()));
    }
    assert_eq!(field(MasterRow { pause_ms: Some(60_100), ..room(BATH) }), wrong("pause_ms"));
    assert_eq!(field(MasterRow { pause_ms: Some(150), ..room(BATH) }), wrong("pause_ms"));
    assert_eq!(field(room(HALL)), wrong("target"), "a place stands in a list once");
    for nowhere in [room(0), room(33), light(RoomTarget::Channel(u8::MAX)), part(1), part(LAST_MASTER_ID + 1)] {
        assert_eq!(field(nowhere), wrong("target"), "{nowhere:?}");
    }
}

#[test]
fn a_master_has_a_name_a_pause_and_sixteen_rows_at_most() {
    let lamps = |count: u8| (0..count).map(|id| light(lamp(id))).collect::<Vec<_>>();
    assert_eq!(master("Floor", 60_000, &lamps(16)).check(), Ok(()));
    assert_eq!(master("Floor", 0, &lamps(17)).check(), Err("rows".to_owned()));
    assert_eq!(master("Floor", 50, &[]).check(), Err("pause_ms".to_owned()));
    for name in ["", " Floor"] {
        assert_eq!(master(name, 0, &[]).check(), Err("name".to_owned()));
    }
}

#[test]
fn a_table_of_masters_ends_at_eight_and_at_sixty_four_rows() {
    let of_lamps = |from: u8, count: u8| (from..from + count).map(|id| light(RoomTarget::Lamp { adapter_id: id / 30, id: id % 30 })).collect::<Vec<_>>();
    let wide = RoomLamps { adapters: vec![AdapterLamps { known: (1 << 30) - 1, ..AdapterLamps::default() }; 4] };
    let with = |rooms: &Rooms, at: u8, rows: &[MasterRow]| rooms.with_master(FLOOR + at, master(&format!("M{at}"), 0, rows), &wide);
    let four = (0..4).fold(house(), |rooms, at| with(&rooms, at, &of_lamps(at * 16, 16)).expect("within the limit"));
    assert_eq!(with(&four, 4, &of_lamps(70, 1)), Err(MasterRefusal::TooManyRows));
    assert!(with(&four, 3, &of_lamps(70, 16)).is_ok(), "its rows of before are not counted");
    let eight = (0..8).fold(house(), |rooms, at| with(&rooms, at, &of_lamps(at * 8, 8)).expect("within the limit"));
    assert_eq!(eight.free_master_id(|_| false), Err(MasterRefusal::TooManyMasters));
    assert_eq!(with(&eight, 8, &of_lamps(70, 1)), Err(MasterRefusal::TooManyMasters));
    let seven = eight.without_master(FLOOR + 5).expect("held by nobody");
    assert_eq!(seven.free_master_id(|_| false), Ok(FLOOR + 5));
    assert_eq!(seven.free_master_id(|id| id == FLOOR + 5), Err(MasterRefusal::TooManyMasters), "a key still names it");
}

#[test]
fn a_new_row_names_what_there_is_and_an_old_one_may_have_gone() {
    let unknown = |row: MasterRow| saved(&house(), FLOOR, "Floor", &[room(HALL), row]);
    for nothing in [room(9), light(lamp(40)), part(HOUSE)] {
        assert_eq!(unknown(nothing), Err(MasterRefusal::RowUnknown { row: 1 }), "{nothing:?}");
    }
    assert!(unknown(light(RoomTarget::Channel(5))).is_ok(), "a channel may belong to a node that is away");
    let held = saved(&house(), FLOOR, "Floor", &[light(lamp(29))]).expect("a known lamp");
    let without_it = RoomLamps { adapters: vec![AdapterLamps { known: 0b1110, ..AdapterLamps::default() }] };
    let again = held.with_master(FLOOR, master("Ground", 0, &[light(lamp(29))]), &without_it);
    assert!(again.is_ok(), "a lamp that was forgotten does not lock its master");
}

#[test]
fn masters_stand_in_masters_one_deep() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    assert_eq!(saved(&floor, FLOOR, "Floor", &[room(HALL), part(FLOOR)]), Err(MasterRefusal::HoldsMasters { row: 1 }));
    let whole = saved(&floor, HOUSE, "House", &[part(FLOOR), room(BATH)]).expect("a house");
    let third = HOUSE + 1;
    assert_eq!(saved(&whole, third, "All", &[room(KITCHEN), part(HOUSE)]), Err(MasterRefusal::HoldsMasters { row: 1 }));
    assert_eq!(saved(&whole, third, "Attic", &[]), Err(MasterRefusal::Field("rows".to_owned())));
    let other = saved(&whole, third, "Attic", &[room(KITCHEN)]).expect("a third one");
    assert_eq!(saved(&other, FLOOR, "Floor", &[room(HALL), part(third)]), Err(MasterRefusal::IsAPart { row: 1, by: HOUSE }));
    assert_eq!(saved(&other, third, "Attic", &[part(third)]), Err(MasterRefusal::HoldsMasters { row: 0 }));
    assert_eq!(whole.without_master(FLOOR), Err(MasterRefusal::IsHeld { by: HOUSE }));
    let in_itself = HeldMaster { id: FLOOR, master: master("Floor", 0, &[part(FLOOR)]) };
    assert!(house().with_masters(vec![in_itself]).is_err());
    let left = whole.without_master(HOUSE).and_then(|rooms| rooms.without_master(FLOOR)).expect("the holder goes first");
    assert!(left.masters().is_empty());
}

#[test]
fn a_light_stands_in_the_whole_list_once() {
    let twice = |row, holder, light| Err(MasterRefusal::LightTwice { row, holder, light: Some(light) });
    assert_eq!(saved(&house(), FLOOR, "Floor", &[room(BATH), light(lamp(1)), room(HALL)]), twice(2, None, lamp(1)));
    let grouped = [light(lamp(6)), light(RoomTarget::Group { adapter_id: 0, id: THE_GROUP })];
    assert_eq!(saved(&house(), FLOOR, "Floor", &grouped), twice(1, None, lamp(6)));
    let with_a_channel = house().with(HALL, room_with("Hall", &[lamp(1), RoomTarget::Channel(5)]), &world()).expect("a channel");
    assert_eq!(saved(&with_a_channel, FLOOR, "Floor", &[room(HALL), light(RoomTarget::Channel(5))]), twice(1, None, RoomTarget::Channel(5)));
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    assert_eq!(saved(&floor, HOUSE, "House", &[room(HALL), part(FLOOR)]), twice(1, None, lamp(1)));
    let whole = saved(&floor, HOUSE, "House", &[part(FLOOR), room(BATH)]).expect("a house");
    assert_eq!(saved(&whole, FLOOR, "Floor", &[room(HALL), room(BATH)]), twice(1, Some(HOUSE), lamp(2)), "the part is told whose list it breaks");
}

#[test]
fn a_light_a_room_took_later_does_not_lock_the_master() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL), light(lamp(9))]).expect("a floor");
    let taken = floor.with(HALL, room_with("Hall", &[lamp(1), lamp(9)]), &world()).expect("a room is free to take a lamp");
    assert!(saved(&taken, FLOOR, "Ground", &[room(HALL), light(lamp(9))]).is_ok());
    let another = saved(&taken, FLOOR, "Floor", &[room(HALL), light(lamp(9)), light(lamp(1))]);
    assert_eq!(another, Err(MasterRefusal::LightTwice { row: 2, holder: None, light: Some(lamp(1)) }));
    assert!(saved(&taken, FLOOR, "Floor", &[light(lamp(9)), room(HALL)]).is_ok(), "the same two rows the other way round");
}

#[test]
fn a_part_is_weighed_in_every_list_it_stands_in() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    let whole = saved(&floor, HOUSE, "House", &[part(FLOOR), room(KITCHEN)]).expect("a house");
    let third = HOUSE + 1;
    let both = saved(&whole, third, "Night", &[part(FLOOR), room(BATH)]).expect("another list of the same floor");
    assert_eq!(both.masters_holding(FLOOR).collect::<Vec<_>>(), [HOUSE, third]);
    let refused = saved(&both, FLOOR, "Floor", &[room(HALL), room(BATH)]);
    assert_eq!(refused, Err(MasterRefusal::LightTwice { row: 1, holder: Some(third), light: Some(lamp(2)) }));
    assert_eq!(both.without_master(HOUSE).expect("one list less").without_master(FLOOR), Err(MasterRefusal::IsHeld { by: third }));
}

#[test]
fn a_list_its_rooms_left_empty_is_still_renamed_but_no_other_list_is_emptied() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    assert_eq!(saved(&floor, FLOOR, "Floor", &[]), Err(MasterRefusal::Field("rows".to_owned())));
    let left = floor.without(HALL, &world());
    let renamed = saved(&left, FLOOR, "Ground", &[]).expect("an empty list takes a name");
    assert!(saved(&renamed, FLOOR, "Ground", &[room(BATH)]).is_ok());
}

#[test]
fn a_room_without_lights_stands_in_a_whole_list_once_too() {
    let bare = house().with(HALL, room_with("Hall", &[]), &world()).expect("a room without lights");
    let floor = saved(&bare, FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    let whole = saved(&floor, HOUSE, "House", &[part(FLOOR), room(HALL)]);
    assert_eq!(whole, Err(MasterRefusal::LightTwice { row: 1, holder: None, light: None }));
}

#[test]
fn a_room_that_goes_takes_its_rows_along() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL), room(BATH)]).expect("a floor");
    let left = floor.without(HALL, &world());
    assert_eq!(left.master(FLOOR).map(|master| master.rows.clone()), Some(vec![room(BATH)]));
}

#[test]
fn a_name_and_a_revision_belong_to_one_master() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    assert_eq!(saved(&floor, HOUSE, "Floor", &[room(BATH)]), Err(MasterRefusal::NameTaken { master: FLOOR }));
    let seen = floor.master(FLOOR).map(Master::revision);
    assert_eq!(floor.check_seen_master(FLOOR, seen), Ok(()));
    assert_eq!(floor.check_seen_master(FLOOR, seen.map(|seen| seen ^ 1)), Err(MasterRefusal::Stale));
    assert_eq!(floor.check_seen_master(FLOOR, None), Err(MasterRefusal::Stale), "another client was quicker");
    assert_eq!(floor.check_seen_master(HOUSE, seen), Err(MasterRefusal::Unknown));
}

#[test]
fn masters_read_from_the_store_are_checked_like_new_ones() {
    let held = |id: u8, rows: &[MasterRow]| HeldMaster { id, master: master(&format!("M{id}"), 0, rows) };
    let read = |masters: Vec<HeldMaster>| house().with_masters(masters).map(|rooms| rooms.masters().len());
    assert_eq!(read(vec![held(FLOOR, &[room(HALL)]), held(HOUSE, &[part(FLOOR), light(lamp(50))])]), Ok(2));
    assert_eq!(read(vec![held(HOUSE, &[]), held(FLOOR, &[])]), Err("masters.id".to_owned()));
    assert_eq!(read(vec![held(HALL, &[])]), Err("masters.id".to_owned()));
    assert_eq!(read(vec![held(FLOOR, &[room(9)])]), Err("rows[0].target".to_owned()));
    assert_eq!(read(vec![held(FLOOR, &[part(HOUSE)]), held(HOUSE, &[part(FLOOR)])]), Err("master_is_a_part".to_owned()));
}

#[test]
fn a_part_is_unfolded_with_its_own_pauses_and_the_word_of_its_row() {
    let of_the_floor = [MasterRow { pause_ms: Some(300), ..room(HALL) }, MasterRow { on: MasterOn::AsItWas, ..room(BATH) }];
    let floor = saved(&house(), FLOOR, "Floor", &of_the_floor).expect("a floor");
    let unfolded = |row: MasterRow| {
        let whole = saved(&floor, HOUSE, "House", &[row, room(KITCHEN)]).expect("a house");
        whole.stages_of(HOUSE, &world()).expect("its stages")
    };
    let stages = unfolded(MasterRow { pause_ms: Some(7_000), ..part(FLOOR) });
    let pauses: Vec<(Place, u16, MasterOn)> = stages.iter().map(|stage| (stage.place, stage.pause_ms, stage.on)).collect();
    let expected = [
        (Place::Room(HALL), 300, MasterOn::ByTheTable),
        (Place::Room(BATH), 7_000, MasterOn::AsItWas),
        (Place::Room(KITCHEN), 1_000, MasterOn::ByTheTable),
    ];
    assert_eq!(pauses, expected);
    let left = unfolded(MasterRow { off: MasterOff::LeaveAlone, on: MasterOn::LeaveAlone, ..part(FLOOR) });
    let words: Vec<_> = left.iter().map(|stage| (stage.off, stage.on)).collect();
    let alone = (MasterOff::LeaveAlone, MasterOn::LeaveAlone);
    assert_eq!(words, [alone, alone, (MasterOff::Off, MasterOn::ByTheTable)]);
    assert_eq!(left.rooms(), [HALL, BATH, KITCHEN].into_iter().collect());
}

#[test]
fn a_master_leads_the_rooms_of_its_parts_and_a_room_only_itself() {
    let floor = saved(&house(), FLOOR, "Floor", &[room(HALL), room(BATH)]).expect("a floor");
    let whole = saved(&floor, HOUSE, "House", &[part(FLOOR), light(lamp(9)), room(KITCHEN)]).expect("a house");
    let led = |id| whole.rooms_led_by(id).iter().collect::<Vec<_>>();
    assert_eq!((led(HOUSE), led(FLOOR), led(BATH)), (vec![HALL, BATH, KITCHEN], vec![HALL, BATH], vec![BATH]));
    let stands = |rooms: &Rooms, room_id| rooms.leads_the_key(&KeyRoom { room_id, verb: RoomVerb::Toggle });
    assert!(stands(&whole, FLOOR) && !stands(&house(), FLOOR));
}

#[test]
fn a_room_is_to_be_lit_by_its_column_and_a_group_until_every_lamp_of_it_burns() {
    let mut hall = room_with("Hall", &[lamp(1)]);
    hall.rows[0].usual = None;
    hall.rows[0].night = Some(20);
    let rooms = house().with(HALL, hall, &world()).expect("a room");
    let light_of_the_hall = RoomLight::of(&rooms, HALL, &world());
    let stages = saved(&rooms, FLOOR, "Floor", &[room(HALL), light(RoomTarget::Group { adapter_id: 0, id: THE_GROUP })]).expect("a floor");
    let stages = stages.stages_of(FLOOR, &world()).expect("its stages");
    let now = |at: usize, sight: &Sight, is_at_night| stages.0[at].now(light_of_the_hall.as_ref(), sight, is_at_night);
    assert!(now(0, &lit(&[]), true).is_to_be_lit && !now(0, &lit(&[]), false).is_to_be_lit && !now(0, &lit(&[1]), true).is_to_be_lit);
    let of_the_group = [&[][..], &[6], &[6, 7]].map(|burn| now(1, &lit(burn), false));
    assert_eq!(of_the_group.map(|now| (now.glow == Glow::Lit, now.is_to_be_lit)), [(false, true), (true, true), (true, false)]);
}

#[test]
fn the_pause_of_a_row_stands_between_it_and_the_next_in_both_directions() {
    let stages = three_rooms();
    assert_eq!(times(&stages.out_in_turn(&[LIT, LIT, LIT], false)), [(0, 0), (4_000, 1), (5_000, 2)]);
    assert_eq!(times(&stages.lit_in_turn(&[DARK, DARK, DARK])), [(0, 2), (1_000, 1), (5_000, 0)]);
    let back = stages.back_in_turn(&[(0, Act::Back), (1, Act::Light)]);
    assert_eq!((times(&back), back[0].act, back[1].act), (vec![(0, 1), (4_000, 0)], Act::Light, Act::Back));
}

#[test]
fn a_dark_row_is_skipped_with_its_pause_and_an_unknown_one_is_put_out() {
    let stages = three_rooms();
    assert_eq!(times(&stages.out_in_turn(&[DARK, LIT, LIT], false)), [(0, 1), (1_000, 2)]);
    assert_eq!(times(&stages.out_in_turn(&[LIT, DARK, UNKNOWN], false)), [(0, 0), (4_000, 2)]);
    assert_eq!(times(&stages.lit_in_turn(&[DARK, LIT, DARK])), [(0, 2), (4_000, 0)]);
}

#[test]
fn only_off_tells_the_dark_ones_too_and_after_the_rest() {
    let turns = three_rooms().out_in_turn(&[DARK, LIT, LIT], true);
    assert_eq!(times(&turns), [(0, 1), (1_000, 2), (1_000, 0)]);
    assert_eq!(times(&three_rooms().out_in_turn(&[DARK, DARK, DARK], true)), [(0, 0), (0, 1), (0, 2)]);
}

#[test]
fn the_way_is_decided_by_what_the_master_can_light() {
    let left_dark = MasterRow { on: MasterOn::LeaveAlone, ..room(BATH) };
    let stages = |rows: &[MasterRow]| saved(&house(), FLOOR, "Floor", rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
    let two = stages(&[room(HALL), left_dark]);
    assert!(two.goes_dark(&[LIT, DARK]) && !two.goes_dark(&[DARK, LIT]));
    assert!(!two.goes_dark(&[UNKNOWN, LIT]), "a light nobody knows of is taken for a dark one");
    assert!(stages(&[left_dark]).goes_dark(&[DARK]), "a master that lights nothing only puts out");
    assert_eq!(times(&two.lit_in_turn(&[DARK, DARK])), [(0, 0)]);
}

#[test]
fn a_lit_row_the_master_never_puts_out_leaves_it_the_way_to_the_others() {
    let kept = MasterRow { off: MasterOff::LeaveAlone, ..room(HALL) };
    let left_dark = MasterRow { on: MasterOn::LeaveAlone, ..room(BATH) };
    let goes_dark = |rows: &[MasterRow], now: &[StageNow]| {
        let stages = saved(&house(), FLOOR, "Floor", rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
        stages.goes_dark(now)
    };
    let with_another = [[LIT, DARK], [LIT, UNKNOWN], [DARK, LIT], [LIT, LIT]].map(|now| goes_dark(&[kept, room(BATH)], &now));
    assert_eq!(with_another, [false, false, true, true]);
    let with_one_it_never_lights = [[LIT, LIT], [DARK, LIT], [DARK, DARK]].map(|now| goes_dark(&[kept, left_dark], &now));
    assert_eq!(with_one_it_never_lights, [true, false, false], "nothing is left to light, so the other goes out");
    assert_eq!([LIT, DARK].map(|now| goes_dark(&[kept], &[now])), [false; 2], "a master that puts nothing out only lights");
}

#[test]
fn a_night_light_for_the_way_is_lit_even_from_the_dark_and_goes_out_later() {
    let rows = [MasterRow { off: MasterOff::NightLightFirst { seconds: 20 }, ..room(HALL) }, room(BATH), MasterRow { off: MasterOff::LeaveAlone, ..room(KITCHEN) }];
    let stages = saved(&house(), FLOOR, "Floor", &rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
    let turn = |after_ms, stage, act| Turn { after_ms, stage, act };
    let expected = [turn(0, 0, Act::NightLight), turn(1_000, 1, Act::Out), turn(20_000, 0, Act::Out)];
    for hall in [LIT, DARK] {
        assert_eq!(stages.out_in_turn(&[hall, LIT, LIT], true), expected);
    }
    let has_none = StageNow { has_a_night_light: false, ..DARK };
    assert_eq!(stages.out_in_turn(&[has_none, LIT, LIT], false), [turn(0, 1, Act::Out)]);
    let lit_without = StageNow { has_a_night_light: false, ..LIT };
    assert_eq!(stages.out_in_turn(&[lit_without, DARK, LIT], false), [turn(0, 0, Act::Out)]);
}

fn going_dark() -> MasterPass {
    let stages = three_rooms();
    let turns = stages.out_in_turn(&[LIT, LIT, LIT], false);
    MasterPass::going_dark(FLOOR, stages, (turns, false), 10_000)
}

fn told(pass: &mut MasterPass, now_ms: u64) -> Vec<(Place, Act)> {
    std::iter::from_fn(|| pass.due(now_ms)).map(|due| (due.stage.place, due.act)).collect()
}

#[test]
fn a_pass_goes_on_by_the_clock_and_turns_back_the_way_it_came() {
    let mut pass = going_dark();
    assert_eq!(told(&mut pass, 9_999), []);
    assert_eq!(told(&mut pass, 14_000), [(Place::Room(HALL), Act::Out), (Place::Room(BATH), Act::Out)]);
    assert_eq!((pass.next_at_ms(), pass.is_over()), (Some(15_000), false));
    let mut back = pass.turned_back(NOTHING_TAKEN, 14_500);
    assert!(!back.is_going_dark);
    assert_eq!(told(&mut back, 14_500), [(Place::Room(BATH), Act::Back)]);
    assert_eq!(told(&mut back, 18_499), []);
    assert_eq!(told(&mut back, 18_500), [(Place::Room(HALL), Act::Back)]);
    assert!(back.is_over());
}

#[test]
fn what_a_hand_took_is_left_alone_on_the_way_there_and_back() {
    let mut pass = going_dark();
    assert_eq!(told(&mut pass, 10_000), [(Place::Room(HALL), Act::Out)]);
    pass.leave(|stage| stage.place == Place::Room(HALL) || stage.place == Place::Room(BATH));
    assert_eq!(told(&mut pass, 15_000), [(Place::Room(KITCHEN), Act::Out)]);
    assert_eq!(told(&mut pass.turned_back(NOTHING_TAKEN, 16_000), 60_000), [(Place::Room(KITCHEN), Act::Back)]);
}

#[test]
fn a_room_that_waits_at_its_night_light_is_put_out_once() {
    let rows = [MasterRow { off: MasterOff::NightLightFirst { seconds: 20 }, ..room(HALL) }];
    let stages = saved(&house(), FLOOR, "Floor", &rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
    let turns = stages.out_in_turn(&[LIT], false);
    let mut pass = MasterPass::going_dark(FLOOR, stages, (turns, false), 0);
    let first: Vec<bool> = std::iter::from_fn(|| pass.due(20_000)).map(|due| due.is_put_out_now).collect();
    assert_eq!(first, [true, false], "how it burnt is kept before the night light");
    assert_eq!(told(&mut pass.turned_back(NOTHING_TAKEN, 20_000), 20_000), [(Place::Room(HALL), Act::Back)]);
}

fn lamps(ids: &[u8]) -> LampSet {
    ids.iter().map(|id| RoomLamp { adapter_id: 0, id: *id }).collect()
}

const fn at(id: u8, level: u8) -> (RoomLamp, Brightness) {
    (RoomLamp { adapter_id: 0, id }, Brightness::Level(level))
}

fn numbers(lit: Vec<LitLight>) -> Vec<(RoomTarget, Option<u8>)> {
    lit.into_iter().map(|(target, level)| (target, level.and_then(Brightness::known))).collect()
}

fn lit(ids: &[u8]) -> Sight {
    Sight { lit: lamps(ids), ..Sight::default() }
}

#[test]
fn a_pass_keeps_how_each_lamp_burnt_when_it_first_came_to_it() {
    let mut before = AsItWas::default();
    before.keeps(&lamps(&[1, 2, 3, 4]), &Sight { unknown: lamps(&[4]), ..lit(&[1, 3, 9]) }, &[at(1, 120), at(2, 77)]);
    let of_the_hall = lamps(&[1, 2, 3]);
    assert_eq!(before.levels(&of_the_hall).lamps, [at(1, 120)], "a dark lamp has no level to come back to");
    assert_eq!((before.lamp_set(), before.dark_lamps()), (of_the_hall, lamps(&[2])), "nothing is kept of a lamp nobody knows of");
    before.keeps(&lamps(&[1, 2, 4]), &lit(&[2]), &[at(2, 77)]);
    assert_eq!((before.levels(&of_the_hall).lamps, before.dark_lamps()), (vec![at(1, 120)], lamps(&[2, 4])));
}

#[test]
fn a_lamp_is_remembered_as_it_burnt_until_somebody_lights_it() {
    let (mut before, mut was) = (AsItWas::default(), AsItWas::default());
    before.keeps(&lamps(&[1, 2, 3]), &lit(&[1, 3]), &[at(1, 120)]);
    was.stay_dark(&lamps(&[1, 7]), &[]);
    was.takes(&before, &lamps(&[1, 2, 7]), &[]);
    assert!(was.knows(&lamps(&[2]), &[]) && !was.knows_a_light(&lamps(&[2]), &[]) && was.knows_a_light(&lamps(&[1, 2]), &[]));
    assert!(!was.knows(&lamps(&[3]), &[]), "a row whose turn has not come");
    assert!(!was.knows(&lamps(&[7]), &[]), "nobody knows how it burnt this time");
    let as_it_was = |unsure| numbers(was.of_a_light((lamp(9), &lamps(&[1, 2, 3])), unsure));
    assert_eq!(as_it_was(BY_THE_TABLE), [(lamp(1), Some(120)), (lamp(3), None)], "a lamp nobody knows of is not left dark");
    assert_eq!(as_it_was(LEFT_ALONE), [(lamp(1), Some(120))]);
    assert!(was.lights_nothing(&lamps(&[2]), &[]) && !was.lights_nothing(&lamps(&[2, 3]), &[]));
    was.forget(&lamps(&[1]));
    assert!(!was.knows_a_light(&lamps(&[1, 2]), &[]));
    was.takes(&before, &lamps(&[1]), &[]);
    was.stay_dark(&lamps(&[1]), &[]);
    assert!(!was.knows_a_light(&lamps(&[1, 2]), &[]), "the last word about a lamp stands");
}

#[test]
fn a_channel_is_remembered_as_lit_or_dark() {
    let (mut before, mut was, none) = (AsItWas::default(), AsItWas::default(), LampSet::default());
    let sight = Sight { lit_channels: vec![5], unknown_channels: vec![7], ..Sight::default() };
    before.keeps_channels(&[5, 6, 7], &sight);
    let kept = before.clone();
    before.keeps_channels(&[5], &Sight::default());
    assert_eq!(before, kept, "a channel is kept once");
    before.keeps_channels(&[6], &Sight { lit_channels: vec![6], ..Sight::default() });
    was.takes(&before, &none, &[6, 7]);
    assert_eq!([5, 6].map(|number| was.channel(number)), [None, Some(Was::Dark)], "only those of the row");
    was.takes(&before, &none, &[5, 6, 7]);
    assert_eq!([5, 6, 7].map(|number| was.channel(number)), [Some(Was::Lit(None)), Some(Was::Dark), None]);
    assert!(was.knows(&none, &[6]) && was.knows_a_light(&none, &[5]) && !was.knows_a_light(&none, &[6]));
    let as_it_was = |number, unsure| was.of_a_light((RoomTarget::Channel(number), &none), unsure).len();
    assert_eq!([5, 6, 7].map(|number| as_it_was(number, BY_THE_TABLE)), [1, 0, 1]);
    assert_eq!([5, 6, 7].map(|number| as_it_was(number, LEFT_ALONE)), [1, 0, 0]);
    assert!(was.lights_nothing(&none, &[6]) && !was.lights_nothing(&none, &[5, 6]));
    was.stay_dark(&none, &[5]);
    assert!(!was.knows_a_light(&none, &[5, 6]));
    was.forget_channel(6);
    assert_eq!(was.channel(6), None);
    was.forget_everything();
    assert_eq!(was, AsItWas::default());
}

#[test]
fn a_pass_moves_the_rows_of_its_direction_and_on_the_way_back_those_it_put_out() {
    let rows = [
        MasterRow { off: MasterOff::LeaveAlone, ..room(HALL) },
        room(BATH),
        MasterRow { on: MasterOn::LeaveAlone, ..room(KITCHEN) },
    ];
    let stages = saved(&house(), FLOOR, "Floor", &rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
    let moved = |pass: &MasterPass| pass.stages_it_moves().map(|stage| stage.place).collect::<Vec<_>>();
    let lights = MasterPass::lighting(FLOOR, stages.clone(), stages.lit_in_turn(&[DARK, DARK, DARK]), 0);
    assert_eq!(moved(&lights), [Place::Room(HALL), Place::Room(BATH)]);
    let turns = stages.out_in_turn(&[LIT, LIT, LIT], false);
    let mut dark = MasterPass::going_dark(FLOOR, stages, (turns, false), 0);
    assert_eq!(moved(&dark), [Place::Room(BATH), Place::Room(KITCHEN)]);
    assert_eq!(told(&mut dark, 0), [(Place::Room(BATH), Act::Out)]);
    assert_eq!(moved(&dark.turned_back(NOTHING_TAKEN, 0)), [Place::Room(BATH)]);
}

#[test]
fn a_room_at_its_night_light_is_on_the_way_until_it_goes_out() {
    let rows = [MasterRow { off: MasterOff::NightLightFirst { seconds: 20 }, ..room(HALL) }, room(BATH)];
    let stages = saved(&house(), FLOOR, "Floor", &rows).expect("a master").stages_of(FLOOR, &world()).expect("its stages");
    let turns = stages.out_in_turn(&[LIT, LIT], false);
    let mut pass = MasterPass::going_dark(FLOOR, stages.clone(), (turns, false), 0);
    let on_the_way = |pass: &MasterPass| pass.stages_on_the_way().map(|stage| stage.place).collect::<Vec<_>>();
    assert_eq!(on_the_way(&pass), []);
    told(&mut pass, 19_999);
    assert_eq!(on_the_way(&pass), [Place::Room(HALL)]);
    assert_eq!(on_the_way(&pass.clone().turned_back(NOTHING_TAKEN, 0)), [Place::Room(BATH), Place::Room(HALL)], "and what was put out waits to come back");
    let mut left = pass.clone();
    left.leave(|stage| stage.place == Place::Room(HALL));
    told(&mut pass, 20_000);
    assert_eq!((on_the_way(&pass), on_the_way(&left)), (vec![], vec![]));
    let mut lights = MasterPass::lighting(FLOOR, stages.clone(), stages.lit_in_turn(&[DARK, DARK]), 0);
    told(&mut lights, 0);
    assert_eq!(on_the_way(&lights), [Place::Room(HALL)]);
}

#[test]
fn a_row_taken_over_is_on_the_way_and_comes_back_though_its_turn_never_came() {
    let act = |stage: &Stage| if stage.place == Place::Room(BATH) { Some(Act::Light) } else { Some(Act::Back) };
    let stages = three_rooms();
    let turns = stages.out_in_turn(&[LIT, DARK, LIT], false);
    let mut pass = MasterPass::going_dark(FLOOR, stages, (turns, false), 0);
    assert_eq!(told(&mut pass, 0), [(Place::Room(HALL), Act::Out)]);
    let not_taken = pass.clone();
    pass.takes_over(|stage| stage.place != Place::Room(HALL));
    let on_the_way = |pass: &MasterPass| pass.stages_on_the_way().map(|stage| stage.place).collect::<Vec<_>>();
    assert_eq!((on_the_way(&not_taken), on_the_way(&pass)), (vec![], vec![Place::Room(KITCHEN)]));
    let back = [(Place::Room(KITCHEN), Act::Back), (Place::Room(BATH), Act::Light), (Place::Room(HALL), Act::Back)];
    assert_eq!(told(&mut pass.clone().turned_back(act, 0), 60_000), back);
    assert_eq!(told(&mut not_taken.turned_back(act, 0), 60_000), back[2..]);
    assert_eq!(told(&mut pass.clone().turned_back(NOTHING_TAKEN, 0), 60_000), back[2..]);
    let mut ends = pass.clone();
    ends.only_ends_the_night_lights();
    assert_eq!(on_the_way(&ends), [Place::Room(KITCHEN)]);
    pass.leave(|stage| stage.place == Place::Room(BATH));
    assert_eq!(told(&mut pass.turned_back(act, 0), 60_000), [back[0], back[2]], "a row somebody else moved is left");
}

#[test]
fn a_pass_that_comes_back_ends_nothing_when_another_begins() {
    let mut dark = going_dark();
    told(&mut dark, 0);
    let mut back = dark.turned_back(NOTHING_TAKEN, 0);
    back.only_ends_the_night_lights();
    assert!(back.is_over());
}

#[test]
fn a_memory_is_filled_with_another_where_it_knows_nothing() {
    let (mut was, mut before) = (AsItWas::default(), AsItWas::default());
    was.keeps(&lamps(&[1, 2]), &lit(&[1]), &[at(1, 120)]);
    was.keeps_channels(&[5], &Sight::default());
    before.keeps(&lamps(&[1, 2, 3]), &lit(&[1, 2, 3]), &[at(1, 20), at(2, 20), at(3, 90)]);
    before.keeps_channels(&[5, 6], &Sight { lit_channels: vec![5, 6], ..Sight::default() });
    let filled = was.or(&before);
    assert_eq!((filled.levels(&lamps(&[1, 2, 3])).lamps, filled.dark_lamps()), (vec![at(1, 120), at(3, 90)], lamps(&[2])));
    assert_eq!([5, 6].map(|number| filled.channel(number)), [Some(Was::Dark), Some(Was::Lit(None))]);
}

#[test]
fn a_light_by_the_table_is_told_the_level_of_the_room_that_holds_it() {
    let the_group = RoomTarget::Group { adapter_id: 0, id: THE_GROUP };
    let mut hall = room_with("Hall", &[the_group, lamp(1)]);
    (hall.rows[0].usual, hall.rows[0].night, hall.rows[1].night) = (Some(150), Some(30), Some(10));
    let rooms = Rooms::default().with(HALL, hall, &world()).expect("a room");
    let rooms = rooms.with(BATH, room_with("Bath", &[lamp(2)]), &world()).expect("a room");
    let told = |target, night: &[u8]| numbers(rooms.lit_by_the_table(target, (&world(), night.iter().copied().collect())));
    assert_eq!((told(lamp(1), &[]), told(lamp(1), &[HALL])), (vec![(lamp(1), Some(200))], vec![(lamp(1), Some(10))]));
    assert_eq!((told(lamp(6), &[]), told(lamp(6), &[HALL])), (vec![(lamp(6), Some(150))], vec![(lamp(6), Some(30))]));
    assert_eq!((told(the_group, &[BATH]), told(the_group, &[HALL])), (vec![(the_group, Some(150))], vec![(the_group, Some(30))]));
    assert_eq!((told(lamp(2), &[HALL]), told(lamp(2), &[BATH])), (vec![(lamp(2), Some(200))], vec![]), "an empty night stays dark");
    assert_eq!(told(lamp(9), &[HALL, BATH]), [(lamp(9), None)], "a light of no room has a level of its own");
}

#[test]
fn a_group_whose_lamps_stand_in_several_rows_is_lit_lamp_by_lamp() {
    let the_group = RoomTarget::Group { adapter_id: 0, id: THE_GROUP };
    let mut hall = room_with("Hall", &[lamp(6), RoomTarget::Channel(5)]);
    (hall.rows[0].night, hall.rows[1].usual) = (None, Some(70));
    let rooms = Rooms::default().with(HALL, hall, &world()).expect("a room");
    let told = |target, night: &[u8]| numbers(rooms.lit_by_the_table(target, (&world(), night.iter().copied().collect())));
    assert_eq!(told(the_group, &[]), [(lamp(6), Some(200)), (lamp(7), None)]);
    assert_eq!(told(the_group, &[HALL]), [(lamp(7), None)]);
    let channel = RoomTarget::Channel;
    assert_eq!((told(channel(5), &[]), told(channel(5), &[HALL])), (vec![(channel(5), Some(70))], vec![]));
    assert_eq!(told(channel(6), &[]), [(channel(6), None)]);
}

#[test]
fn a_silent_light_does_not_decide_the_way() {
    let garden = Stage { place: Place::Light(lamp(40)), lamps: lamps(&[40]), channels: Vec::new(), ..three_rooms().0[0].clone() };
    let seen = |sight: &Sight| garden.now(None, sight, false).glow;
    assert_eq!(seen(&lit(&[40])), Glow::Lit);
    assert_eq!(seen(&Sight { silent: lamps(&[40]), ..lit(&[40]) }), Glow::Dark);
}

#[test]
fn nothing_is_worth_remembering_when_no_light_is_known_to_burn() {
    let stages = three_rooms();
    assert!(stages.puts_a_light_out(&[DARK, LIT, DARK]));
    assert!(!stages.puts_a_light_out(&[DARK, UNKNOWN, DARK]));
    let left = Stages(stages.iter().map(|stage| Stage { off: MasterOff::LeaveAlone, ..stage.clone() }).collect());
    assert!(!left.puts_a_light_out(&[LIT, LIT, LIT]), "what the master leaves alone it does not put out");
    assert!(stages.burns(&[LIT, DARK, DARK]) && !stages.burns(&[UNKNOWN, DARK, DARK]));
}

#[test]
fn a_pass_that_began_no_night_has_none_to_take_back() {
    assert!(going_dark().begun.is_nothing());
    assert!(!Begun { house: false, rooms: RoomSet::one(HALL) }.is_nothing() && !Begun { house: true, rooms: RoomSet::default() }.is_nothing());
}

#[test]
fn a_master_is_lit_while_any_light_it_lights_burns() {
    let rows = [room(HALL), MasterRow { on: MasterOn::LeaveAlone, ..room(BATH) }, light(lamp(9))];
    let rooms = saved(&house(), FLOOR, "Floor", &rows).expect("a floor");
    let stages = rooms.stages_of(FLOOR, &world()).expect("its stages");
    let lights = RoomLight::of_every_room(&rooms, &world());
    let is_lit = |sight: &Sight| stages.are_lit(&lights, sight);
    assert_eq!([&[][..], &[1], &[2], &[9], &[3]].map(|burn| is_lit(&lit(burn))), [false, true, false, true, false].map(Some));
    let unknown = |ids: &[u8]| Sight { unknown: lamps(ids), ..Sight::default() };
    assert_eq!([is_lit(&unknown(&[1])), is_lit(&unknown(&[1, 9]))], [Some(false), None]);
}

#[test]
fn a_master_that_only_puts_out_is_lit_by_what_it_puts_out() {
    let only_out = MasterRow { on: MasterOn::LeaveAlone, ..room(BATH) };
    let rooms = saved(&house(), FLOOR, "Floor", &[only_out]).expect("a floor");
    let stages = rooms.stages_of(FLOOR, &world()).expect("its stages");
    let lights = RoomLight::of_every_room(&rooms, &world());
    assert_eq!([&[2][..], &[1]].map(|burn| stages.are_lit(&lights, &lit(burn))), [Some(true), Some(false)]);
    let left = MasterRow { off: MasterOff::LeaveAlone, on: MasterOn::LeaveAlone, ..light(lamp(9)) };
    let rooms = saved(&house(), FLOOR, "Floor", &[only_out, left]).expect("a floor");
    let stages = rooms.stages_of(FLOOR, &world()).expect("its stages");
    assert_eq!([&[2][..], &[9]].map(|burn| stages.are_lit(&lights, &lit(burn))), [Some(true), Some(false)], "what it never moves tells nothing");
    let rooms = saved(&house(), FLOOR, "Floor", &[left]).expect("a floor");
    let stages = rooms.stages_of(FLOOR, &world()).expect("its stages");
    assert_eq!(stages.are_lit(&lights, &lit(&[9])), Some(false), "a master that moves nothing is dark");
}

struct World(Rooms, Sight);

impl RoomsReadPort for World {
    fn rooms_table(&self) -> Arc<RoomsTable> {
        Arc::new(RoomsTable { rooms: self.0.clone(), trouble: None })
    }

    fn is_choosing_a_key(&self) -> bool {
        false
    }
}

impl RoomLampsReadPort for World {
    fn room_lamps(&self) -> RoomLamps {
        world()
    }
}

impl RoomSightReadPort for World {
    fn sight(&self, channels: &[u8]) -> Sight {
        let lit_channels = self.1.lit_channels.iter().copied().filter(|one| channels.contains(one)).collect();
        Sight { lit_channels, ..self.1.clone() }
    }

    fn slowest_fade_ms(&self, _: &LampSet) -> u32 {
        0
    }

    fn channel(&self, _: u8) -> Option<ClusterRecordRef> {
        None
    }

    fn is_the_wire_ours(&self) -> bool {
        true
    }

    fn levels(&self, _: &LampSet) -> Vec<(RoomLamp, u8)> {
        Vec::new()
    }
}

#[test]
fn a_light_its_neighbour_keeps_burning_does_not_light_the_master_of_its_room() {
    let sources = [LightSource::Room(HALL), LightSource::Light(lamp(1)), LightSource::Light(RoomTarget::Channel(5))];
    for source in sources {
        let mut bath = room_with("Bath", &[lamp(2), lamp(3)]);
        bath.rows[1].with.others = vec![Link { source, when: LinkTime::Always }];
        let rooms = Rooms::default().with(HALL, room_with("Hall", &[lamp(1)]), &world()).expect("a room");
        let rooms = saved(&rooms.with(BATH, bath, &world()).expect("a room"), FLOOR, "Floor", &[room(BATH)]).expect("a floor");
        let told = |sight: Sight| {
            let port = Arc::new(World(rooms.clone(), sight));
            LightOfMasters { rooms: port.clone(), lamps: port.clone(), sight: port }.lit_masters()
        };
        let by_the_source = |others: &[u8]| Sight { lit_channels: vec![5], ..lit(&[&[1], others].concat()) };
        assert_eq!(told(by_the_source(&[3])), [(FLOOR, Some(false))], "{source:?}");
        assert_eq!(told(by_the_source(&[2, 3])), [(FLOOR, Some(true))], "{source:?}");
        assert_eq!(told(lit(&[3])), [(FLOOR, Some(true))], "{source:?} is dark, so the light is of its room");
        assert_eq!(told(Sight { silent: lamps(&[1]), ..lit(&[1, 3]) }), [(FLOOR, Some(true))], "{source:?} does not answer");
    }
}

const CHANNEL: RoomTarget = RoomTarget::Channel(5);

fn told_by_the_floor(rooms: &Rooms, sight: Sight) -> Option<bool> {
    let port = Arc::new(World(rooms.clone(), sight));
    LightOfMasters { rooms: port.clone(), lamps: port.clone(), sight: port }.lit_masters()[0].1
}

#[test]
fn a_light_that_never_comes_on_with_its_room_does_not_light_the_master() {
    let mut hall = room_with("Hall", &[lamp(1), lamp(4)]);
    hall.rows[1].with = ComesOnWith { own: false, others: vec![Link { source: LightSource::Light(lamp(9)), when: LinkTime::Always }] };
    let rooms = saved(&house().with(HALL, hall, &world()).expect("a room"), FLOOR, "Floor", &[room(HALL)]).expect("a floor");
    assert_eq!(told_by_the_floor(&rooms, lit(&[4])), Some(false), "a hand lit it and its neighbour is dark");
    assert_eq!(told_by_the_floor(&rooms, lit(&[1])), Some(true));
}

#[test]
fn a_room_lit_only_by_the_light_of_others_lights_no_neighbour() {
    let mut bath = room_with("Bath", &[lamp(2), lamp(5)]);
    bath.rows[1].with.others = vec![Link { source: LightSource::Room(HALL), when: LinkTime::Always }];
    let rooms = hall_led_by(LightSource::Light(lamp(9))).with(BATH, bath, &world()).expect("a room");
    let rooms = saved(&rooms, FLOOR, "Floor", &[room(BATH)]).expect("a floor");
    assert_eq!(told_by_the_floor(&rooms, lit(&[1, 5])), Some(false), "the hall burns by itself and its neighbour with it");
    assert_eq!(told_by_the_floor(&rooms, lit(&[4, 5])), Some(true), "only the light of others burns in the hall");
}

fn hall_led_by(source: LightSource) -> Rooms {
    let mut hall = room_with("Hall", &[lamp(1), lamp(4)]);
    hall.rows[1].with.others = vec![Link { source, when: LinkTime::Always }];
    house().with(HALL, hall, &world()).expect("a room")
}

#[test]
fn rooms_say_whether_a_channel_has_a_say_in_their_light() {
    let floor = |place| saved(&house(), FLOOR, "Floor", &[room(HALL), place]).expect("a floor");
    let held = house().with(HALL, room_with("Hall", &[lamp(1), CHANNEL]), &world()).expect("a room");
    let with_one = [held, hall_led_by(LightSource::Light(CHANNEL)), floor(light(CHANNEL))];
    assert_eq!(with_one.map(|rooms| rooms.has_a_channel()), [true; 3]);
    let without = [Rooms::default(), house(), hall_led_by(LightSource::Room(BATH)), hall_led_by(LightSource::Light(lamp(9))), floor(light(lamp(9)))];
    assert_eq!(without.map(|rooms| rooms.has_a_channel()), [false; 5]);
}

#[test]
fn only_a_channel_is_looked_at_for_the_light_it_leads() {
    let leads = |rooms: &Rooms| Links::of(rooms, &world()).channels_that_lead();
    assert_eq!(leads(&hall_led_by(LightSource::Light(CHANNEL))), [5]);
    assert_eq!([LightSource::Room(BATH), LightSource::Light(lamp(9))].map(|source| leads(&hall_led_by(source))), [vec![], vec![]]);
}

#[test]
fn a_master_with_a_channel_in_its_list_is_lit_by_it() {
    let rooms = saved(&house(), FLOOR, "Floor", &[light(CHANNEL)]).expect("a floor");
    let told = |sight: Sight| {
        let port = Arc::new(World(rooms.clone(), sight));
        LightOfMasters { rooms: port.clone(), lamps: port.clone(), sight: port }.lit_masters()
    };
    assert_eq!(told(Sight { lit_channels: vec![5], ..Sight::default() }), [(FLOOR, Some(true))]);
    assert_eq!(told(Sight { lit_channels: vec![6], ..Sight::default() }), [(FLOOR, Some(false))]);
}

#[test]
fn a_night_asked_for_by_a_hand_is_not_taken_back_with_the_pass() {
    let begun = Begun { house: true, rooms: [HALL, BATH].into_iter().collect() };
    let of_the_bath = Begun { house: true, rooms: RoomSet::one(BATH) };
    assert!(begun.without(RoomSet::default(), true).is_nothing());
    assert_eq!(begun.without(RoomSet::one(HALL), false), of_the_bath);
    assert_eq!(begun.without(RoomSet::one(KITCHEN), false), begun);
}
