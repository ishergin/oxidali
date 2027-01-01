use dali2rust_contracts::msg::KeyAddress;

use super::fade::{lights_of, LampFade};
use super::together::ComesOnWith;
use super::night::{NightClock, NightSettings, OwnNight, RoomSet};
use super::*;

const LAMP: RoomTarget = lamp(5);
const GROUP: RoomTarget = group(3);

const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

const fn group(id: u8) -> RoomTarget {
    RoomTarget::Group { adapter_id: 0, id }
}

fn lit(target: RoomTarget) -> RoomRow {
    RoomRow { target, usual: Some(100), night: Some(1), pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
}

fn room(name: &str, targets: &[RoomTarget]) -> Room {
    Room { rows: targets.iter().copied().map(lit).collect(), ..Room::named(name) }
}

fn world(groups: &[(u8, u64)]) -> RoomLamps {
    let mut adapter = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
    for (group, members) in groups {
        adapter.groups[usize::from(*group)] = *members;
        adapter.in_effect[usize::from(*group)] = *members;
    }
    RoomLamps { adapters: vec![adapter] }
}

fn rooms(lamps: &RoomLamps, rooms: &[(&str, &[RoomTarget])]) -> Rooms {
    (FIRST_ROOM_ID..).zip(rooms).fold(Rooms::default(), |held, (id, (name, targets))| {
        held.with(id, room(name, targets), lamps).expect("the room is taken")
    })
}

const fn at(id: u8) -> RoomLamp {
    RoomLamp { adapter_id: 0, id }
}

#[test]
fn a_room_is_refused_by_the_field_that_is_wrong() {
    let ok = room("зал", &[LAMP, GROUP, RoomTarget::Channel(2)]);
    assert_eq!(ok.check(), Ok(()));
    let wrong = |change: &dyn Fn(&mut Room)| {
        let mut room = ok.clone();
        change(&mut room);
        room.check().expect_err("refused")
    };
    let long = "x".repeat(MAX_ROOM_NAME_BYTES + 1);
    for name in ["", " ", " зал", "зал ", &long] {
        assert_eq!(wrong(&|room| room.name = name.to_owned()), "name", "{name:?}");
    }
    for level in [0, MAX_LEVEL + 1] {
        assert_eq!(wrong(&|room| room.rows[1].usual = Some(level)), "rows[1].usual");
        assert_eq!(wrong(&|room| room.rows[2].night = Some(level)), "rows[2].night");
    }
    for pause_ms in [50, 60_100] {
        assert_eq!(wrong(&|room| room.pause_ms = pause_ms), "pause_ms");
        assert_eq!(wrong(&|room| room.rows[0].pause_ms = Some(pause_ms)), "rows[0].pause_ms");
    }
    for target in [lamp(64), group(16), RoomTarget::Lamp { adapter_id: 8, id: 0 }, RoomTarget::Channel(255), LAMP] {
        assert_eq!(wrong(&|room| room.rows[1].target = target), "rows[1].target", "{target:?}");
    }
}

#[test]
fn the_edges_of_every_range_are_taken() {
    let mut edge = room(&"x".repeat(MAX_ROOM_NAME_BYTES), &[LAMP, GROUP]);
    edge.pause_ms = MAX_ROOM_PAUSE_MS;
    edge.rows[0] = RoomRow { target: lamp(63), usual: Some(1), night: Some(MAX_LEVEL), pause_ms: Some(0), is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() };
    edge.rows[1] = RoomRow { target: group(15), usual: None, night: None, pause_ms: Some(MAX_ROOM_PAUSE_MS), is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() };
    assert_eq!(edge.check(), Ok(()));
}

#[test]
fn a_room_reads_back_from_its_bytes_and_its_revision_follows_them() {
    let one = room("зал", &[LAMP, GROUP]);
    assert_eq!(room_from(&room_bytes(&one)), Some(one.clone()));
    let mut other = one.clone();
    other.rows[0].night = None;
    assert_ne!(one.revision(), other.revision());
    assert_eq!(one.revision(), one.clone().revision());
}

#[test]
fn a_lamp_is_not_taken_from_another_room() {
    let lamps = world(&[(3, 1 << 5 | 1 << 6), (4, 1 << 6)]);
    let held = rooms(&lamps, &[("зал", &[LAMP]), ("кухня", &[lamp(7)])]);
    let taken = |targets: &[RoomTarget]| held.with(2, room("кухня", targets), &lamps).expect_err("refused");
    let by = |row| RoomRefusal::LampTaken { row, lamp: at(5), room: 1 };
    assert_eq!(taken(&[lamp(7), LAMP]), by(1));
    assert_eq!(taken(&[GROUP, lamp(7)]), by(0));
    assert!(held.with(2, room("кухня", &[group(4)]), &lamps).is_ok());

    let grouped = rooms(&lamps, &[("зал", &[GROUP])]);
    let refused = grouped.with(2, room("кухня", &[lamp(6)]), &lamps).expect_err("refused");
    assert_eq!(refused, RoomRefusal::LampTaken { row: 0, lamp: at(6), room: 1 });
}

#[test]
fn a_room_holds_a_lamp_and_the_group_it_is_in() {
    let lamps = world(&[(3, 1 << 5)]);
    let held = rooms(&lamps, &[("зал", &[GROUP])]);
    let both = held.with(1, room("зал", &[GROUP, LAMP]), &lamps).expect("the lamp is its own");
    assert_eq!(Placement::of(&both, &lamps).marks(1, &lit(GROUP)), RowMarks::default());
}

#[test]
fn an_empty_group_and_a_channel_light_one_room() {
    let lamps = world(&[]);
    for target in [GROUP, RoomTarget::Channel(2)] {
        let held = rooms(&lamps, &[("зал", &[target])]);
        let refused = held.with(2, room("кухня", &[LAMP, target]), &lamps).expect_err("refused");
        assert_eq!(refused, RoomRefusal::LightTaken { row: 1, room: 1 });
    }
}

#[test]
fn a_lamp_that_came_into_two_groups_stays_where_it_was() {
    let before = world(&[(3, 1 << 5)]);
    let kitchen_first = rooms(&before, &[("кухня", &[group(4)]), ("зал", &[GROUP])]);
    let after = world(&[(3, 1 << 5), (4, 1 << 5 | 1 << 6)]);
    let placement = Placement::of(&kitchen_first, &after);
    assert_eq!(placement.room_of(at(5)), Some(2));
    assert_eq!(placement.room_of(at(6)), Some(1));
    assert_eq!(placement.marks(1, &lit(group(4))).elsewhere, [(at(5), 2)]);
    assert_eq!(placement.marks(2, &lit(GROUP)), RowMarks::default());

    let resaved = kitchen_first.with(1, room("кухня", &[group(4)]), &after).expect("its rows are not new");
    assert_eq!(Placement::of(&resaved, &after).room_of(at(5)), Some(2), "a save takes nothing over");
}

#[test]
fn a_lamp_of_a_deleted_room_stays_with_the_room_it_went_to() {
    let before = rooms(&world(&[]), &[("прихожая", &[group(6)]), ("зал", &[GROUP]), ("кухня", &[group(4)])]);
    let in_two = world(&[(3, 1 << 5), (4, 1 << 5)]);
    let without = before.without(2, &in_two);
    let in_the_first_too = world(&[(4, 1 << 5), (6, 1 << 5)]);
    assert_eq!(Placement::of(&without, &in_the_first_too).room_of(at(5)), Some(3));
}

#[test]
fn a_lamp_new_to_both_groups_goes_to_the_first_room() {
    let held = rooms(&world(&[]), &[("кухня", &[group(4)]), ("зал", &[GROUP])]);
    let after = world(&[(3, 1 << 5), (4, 1 << 5)]);
    assert_eq!(Placement::of(&held, &after).room_of(at(5)), Some(1));
}

#[test]
fn the_own_row_of_a_lamp_beats_the_group_that_held_it_before() {
    let before = world(&[]);
    let held = rooms(&before, &[("кухня", &[GROUP]), ("зал", &[LAMP])]);
    let after = world(&[(3, 1 << 5)]);
    let placement = Placement::of(&held, &after);
    assert_eq!(placement.room_of(at(5)), Some(2));
    assert_eq!(placement.marks(1, &lit(GROUP)).elsewhere, [(at(5), 2)]);
    assert!(placement.lamps_of(1).iter().next().is_none());
}

#[test]
fn a_room_left_by_a_lamp_forgets_it() {
    let lamps = world(&[(3, 1 << 5), (4, 0)]);
    let held = rooms(&lamps, &[("зал", &[GROUP]), ("кухня", &[group(4)])]);
    let moved = world(&[(4, 1 << 5)]);
    let resaved = held.with(1, room("гостиная", &[GROUP]), &moved).expect("taken");
    let back = world(&[(3, 1 << 5), (4, 1 << 5)]);
    assert_eq!(Placement::of(&resaved, &back).room_of(at(5)), Some(2));
}

#[test]
fn an_unknown_lamp_is_refused_when_it_comes_and_marked_when_it_goes() {
    let lamps = world(&[]);
    let held = rooms(&lamps, &[("зал", &[LAMP, lamp(6)])]);
    let forgotten = RoomLamps { adapters: vec![AdapterLamps { known: !(1 << 5), ..AdapterLamps::default() }] };
    let marks = |target| Placement::of(&held, &forgotten).marks(1, &lit(target)).missing;
    assert!(marks(LAMP));
    assert!(!marks(lamp(6)));
    assert!(held.with(1, room("гостиная", &[LAMP, lamp(6)]), &forgotten).is_ok(), "the other rows stay editable");

    let refused = held.with(2, room("кухня", &[lamp(7), LAMP]), &forgotten).expect_err("refused");
    assert_eq!(refused, RoomRefusal::LightUnknown { row: 1 });
    let no_adapter = RoomTarget::Group { adapter_id: 1, id: 0 };
    assert_eq!(held.with(2, room("кухня", &[no_adapter]), &lamps).expect_err("refused"), RoomRefusal::LightUnknown { row: 0 });
}

#[test]
fn a_name_is_worn_by_one_room() {
    let lamps = world(&[]);
    let held = rooms(&lamps, &[("зал", &[]), ("кухня", &[])]);
    assert_eq!(held.with(2, room("зал", &[]), &lamps).expect_err("refused"), RoomRefusal::NameTaken { room: 1 });
    assert!(held.with(1, room("зал", &[LAMP]), &lamps).is_ok(), "its own name");
}

#[test]
fn the_table_ends_at_its_limits() {
    let lamps = world(&[]);
    let mut full = Rooms::default();
    for id in FIRST_ROOM_ID..=LAST_ROOM_ID {
        assert_eq!(full.free_id(|_| false), Ok(id));
        full = full.with(id, room(&format!("room {id}"), &[]), &lamps).expect("fits");
    }
    assert_eq!(full.free_id(|_| false), Err(RoomRefusal::TooManyRooms));
    assert_eq!(full.with(LAST_ROOM_ID + 1, room("one more", &[]), &lamps).expect_err("refused"), RoomRefusal::TooManyRooms);
    assert_eq!(full.without(7, &lamps).free_id(|_| false), Ok(7));
    assert_eq!(full.without(7, &lamps).free_id(|id| id == 7), Err(RoomRefusal::TooManyRooms), "a key still leads there");

    let two = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }; 3] };
    let of = |adapter_id: u8, count: u8| -> Vec<RoomTarget> { (0..count).map(|id| RoomTarget::Lamp { adapter_id, id }).collect() };
    let held = rooms(&two, &[("one", &of(0, 64)), ("two", &of(1, 64))]);
    assert_eq!(held.with(3, room("three", &of(2, 1)), &two).expect_err("refused"), RoomRefusal::TooManyRows);
    let shorter = held.with(2, room("two", &of(1, 63)), &two).expect("fewer rows");
    assert!(shorter.with(3, room("three", &of(2, 1)), &two).is_ok());
}

#[test]
fn a_save_names_the_room_it_saw() {
    let lamps = world(&[]);
    let held = rooms(&lamps, &[("зал", &[LAMP])]);
    let seen = held.room(1).map(Room::revision);
    assert_eq!(held.check_seen(1, seen), Ok(()));
    assert_eq!(held.check_seen(1, seen.map(|revision| revision ^ 1)), Err(RoomRefusal::Stale));
    assert_eq!(held.check_seen(1, None), Err(RoomRefusal::Stale));
    assert_eq!(held.check_seen(2, None), Ok(()));
    assert_eq!(held.check_seen(2, seen), Err(RoomRefusal::Unknown));
}

#[test]
fn a_stored_table_is_judged_without_the_registry() {
    let lamps = world(&[(3, 1 << 5)]);
    let held = rooms(&lamps, &[("зал", &[GROUP]), ("кухня", &[lamp(6)])]).held().to_vec();
    assert!(Rooms::from_held(held.clone(), NightSettings::default()).is_ok());
    let spoilt = |change: &dyn Fn(&mut Vec<HeldRoom>)| {
        let mut held = held.clone();
        change(&mut held);
        Rooms::from_held(held, NightSettings::default()).expect_err("refused")
    };
    assert_eq!(spoilt(&|held| held.swap(0, 1)), "rooms[1].id");
    assert_eq!(spoilt(&|held| held[1].id = LAST_ROOM_ID + 1), "rooms[1].id");
    assert_eq!(spoilt(&|held| held[0].id = 0), "rooms[0].id");
    assert_eq!(spoilt(&|held| held[1].room.rows[0].usual = Some(0)), "rooms[1].rows[0].usual");
    assert_eq!(spoilt(&|held| held[1].room.name = "зал".to_owned()), "room_name_taken");
    assert_eq!(spoilt(&|held| held[1].room.rows[0].target = GROUP), "room_light_taken");
}

const fn by_itself(takes_along: RoomSet) -> NightBegins {
    NightBegins::ByItself(OwnNight { key: None, clock: None, dark_minutes: None, takes_along })
}

fn with_night(rooms: &Rooms, id: u8, night: NightBegins) -> Result<Rooms, RoomRefusal> {
    let room = rooms.room(id).cloned().unwrap_or_else(|| Room::named("new"));
    rooms.with(id, Room { night, ..room }, &world(&[]))
}

#[test]
fn a_room_takes_along_only_rooms_whose_night_comes_with_the_house() {
    let three = rooms(&world(&[]), &[("спальня", &[lamp(1)]), ("коридор", &[lamp(2)]), ("детская", &[lamp(3)])]);
    let leads = with_night(&three, 1, by_itself(RoomSet::one(2))).expect("a led corridor");
    let nursery = with_night(&leads, 3, by_itself(RoomSet::one(2))).expect("two may lead one");
    for room in [1, 3, 4] {
        assert_eq!(with_night(&nursery, 1, by_itself(RoomSet::one(room))), Err(RoomRefusal::CannotTakeAlong { room }));
    }
    assert_eq!(with_night(&nursery, 2, by_itself(RoomSet::default())), Err(RoomRefusal::IsTakenAlong { by: 1 }));
    let refusals = [RoomRefusal::CannotTakeAlong { room: 1 }, RoomRefusal::IsTakenAlong { by: 1 }];
    assert_eq!(refusals.map(|refusal| refusal.field()), [Some("night.takes_along".to_owned()), Some("night.begins".to_owned())]);
}

#[test]
fn a_deleted_room_is_taken_along_by_nobody() {
    let two = rooms(&world(&[]), &[("спальня", &[lamp(1)]), ("коридор", &[lamp(2)])]);
    let leads = with_night(&two, 1, by_itself(RoomSet::one(2))).expect("a led corridor");
    let left = leads.without(2, &world(&[]));
    assert_eq!(left.room(1).map(|room| room.night), Some(by_itself(RoomSet::default())));
    assert_eq!(leads.with_night(NightSettings::default()).room(1), leads.room(1));
}

#[test]
fn the_night_of_a_room_is_refused_by_the_field_that_is_wrong() {
    let wrong = |own: OwnNight| Room { night: NightBegins::ByItself(own), ..Room::named("спальня") }.check();
    let key = KeyAddress { registry_adapter_id: 0, short_address: 1, instance_number: 2, gesture: u8::MAX };
    let clock = NightClock { until_weekday: 1440, ..NightClock::default() };
    assert_eq!(wrong(OwnNight::default()), Ok(()));
    assert_eq!(wrong(OwnNight { key: Some(key), ..OwnNight::default() }), Err("night.key".to_owned()));
    assert_eq!(wrong(OwnNight { clock: Some(clock), ..OwnNight::default() }), Err("night.hours.until_weekday".to_owned()));
    for minutes in [0, 31] {
        assert_eq!(wrong(OwnNight { dark_minutes: Some(minutes), ..OwnNight::default() }), Err("night.dark_minutes".to_owned()));
    }
}

#[test]
fn the_fade_of_a_room_goes_to_its_own_lamps_once_and_in_the_order_of_its_rows() {
    let table = rooms(&world(&[]), &[("зал", &[lamp(2)]), ("кухня", &[RoomTarget::Channel(4), lamp(7), GROUP, RoomTarget::Channel(1)])]);
    let lamps = world(&[(3, 1 << 7 | 1 << 5 | 1 << 2)]);
    let lights = |id| lights_of(&table, &lamps, id);
    assert_eq!(lights(FIRST_ROOM_ID), Some((vec![at(2)], vec![])));
    assert_eq!(lights(FIRST_ROOM_ID + 1), Some((vec![at(7), at(5)], vec![4, 1])), "lamp 2 is held by the other room");
    assert_eq!(lights(FIRST_ROOM_ID + 2), None);
}

#[test]
fn a_gear_has_an_extended_fade_time_by_its_answer_or_by_its_version() {
    let of = |version, extended_fade_time_ms| {
        LampFade { lamp: at(1), short_address: Some(1), fade_time_ms: None, extended_fade_time_ms, version, fade_rate: None }
            .has_extended_fade_time()
    };
    let (edition_one, edition_two) = (Some(1), Some(2 << 2));
    assert_eq!([of(None, None), of(edition_one, None), of(edition_two, None)], [None, Some(false), Some(true)]);
    assert_eq!([of(None, Some(0)), of(edition_one, Some(0))], [Some(true); 2]);
}
