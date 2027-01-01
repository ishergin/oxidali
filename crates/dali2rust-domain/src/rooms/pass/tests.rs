use crate::rooms::presence::Glow;
use crate::rooms::together::{ComesOnWith, LightSource, Link, LinkTime};
use super::super::{AdapterLamps, Room, RoomLamp, FIRST_ROOM_ID};
use super::*;

const SECOND: u16 = 1_000;

const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

const fn group(id: u8) -> RoomTarget {
    RoomTarget::Group { adapter_id: 0, id }
}

fn row(target: RoomTarget, usual: Option<u8>) -> RoomRow {
    RoomRow { target, usual, night: Some(1), pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
}

fn world(groups: &[(u8, &[u8])]) -> RoomLamps {
    let mut adapter = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
    for (id, members) in groups {
        adapter.groups[usize::from(*id)] = members.iter().fold(0, |all, lamp| all | 1 << lamp);
    }
    adapter.in_effect = adapter.groups;
    RoomLamps { adapters: vec![adapter] }
}

fn set(lamps: &[u8]) -> LampSet {
    lamps.iter().fold(LampSet::default(), |all, id| all.or(&world(&[]).lit_by(lamp(*id))))
}

fn seen(lit: &[u8]) -> Sight {
    Sight { lit: set(lit), ..Sight::default() }
}

fn room_of(rows: Vec<RoomRow>) -> Room {
    Room { pause_ms: SECOND, rows, ..Room::named("Hall") }
}

fn light(room: Room, lamps: &RoomLamps) -> RoomLight {
    let rooms = Rooms::default().with(FIRST_ROOM_ID, room, lamps).expect("the room is taken");
    RoomLight::of(&rooms, FIRST_ROOM_ID, lamps).expect("the room is there")
}

fn three_lamps() -> Room {
    room_of(vec![row(lamp(1), Some(10)), row(lamp(2), Some(20)), row(lamp(3), Some(30))])
}

fn told(commands: &[TimedCommand]) -> Vec<(u32, RoomTarget, Option<u8>)> {
    commands.iter().map(|one| (one.after_ms, one.target, one.level.and_then(Brightness::known))).collect()
}

fn on(light: &RoomLight, lit: &[u8]) -> Vec<(u32, RoomTarget, Option<u8>)> {
    told(&light.turned_on(Column::Usual, &seen(lit)))
}

fn off(light: &RoomLight, lit: &[u8]) -> Vec<(u32, RoomTarget, Option<u8>)> {
    told(&light.turned_off(&seen(lit)))
}

#[test]
fn a_dark_room_lights_down_the_list_and_goes_dark_up_it() {
    let room = light(three_lamps(), &world(&[]));
    assert_eq!(on(&room, &[]), [(0, lamp(1), Some(10)), (1_000, lamp(2), Some(20)), (2_000, lamp(3), Some(30))]);
    assert_eq!(off(&room, &[1, 2, 3]), [(0, lamp(3), None), (1_000, lamp(2), None), (2_000, lamp(1), None)]);
    let same = light(Room { off_order: OffOrder::Same, ..three_lamps() }, &world(&[]));
    assert_eq!(off(&same, &[1, 2, 3]), [(0, lamp(1), None), (1_000, lamp(2), None), (2_000, lamp(3), None)]);
}

#[test]
fn a_pause_of_a_row_belongs_to_the_gap_below_it_in_both_directions() {
    for (own, expected) in [(Some(0), 0), (Some(5_000), 5_000), (None, 1_000)] {
        let mut room = three_lamps();
        room.rows[0].pause_ms = own;
        let room = light(room, &world(&[]));
        assert_eq!(on(&room, &[]).iter().map(|one| one.0).collect::<Vec<_>>(), [0, expected, expected + 1_000]);
        assert_eq!(off(&room, &[1, 2, 3]).iter().map(|one| one.0).collect::<Vec<_>>(), [0, 1_000, 1_000 + expected]);
    }
}

#[test]
fn a_row_with_nothing_to_do_is_passed_over_with_its_pause() {
    let mut room = three_lamps();
    room.rows[0].pause_ms = Some(300);
    room.rows[1] = RoomRow { usual: None, pause_ms: Some(7_000), ..room.rows[1].clone() };
    let room = light(room, &world(&[]));
    assert_eq!(on(&room, &[]), [(0, lamp(1), Some(10)), (300, lamp(3), Some(30))]);
    assert_eq!(off(&room, &[1, 3]), [(0, lamp(3), None), (300, lamp(1), None)]);
}

#[test]
fn a_lit_lamp_takes_its_level_at_once_and_one_that_stays_off_goes_first() {
    let mut room = three_lamps();
    room.rows[2].usual = None;
    let room = light(room, &world(&[]));
    assert_eq!(on(&room, &[2, 3]), [(0, lamp(3), None), (0, lamp(2), Some(20)), (0, lamp(1), Some(10))]);
    assert_eq!(on(&room, &[1]), [(0, lamp(1), Some(10)), (0, lamp(2), Some(20))]);
    let nobody_knows = Sight { unknown: set(&[3]), ..Sight::default() };
    let lit = [(0, lamp(3), None), (0, lamp(1), Some(10)), (1_000, lamp(2), Some(20))];
    assert_eq!(told(&room.turned_on(Column::Usual, &nobody_knows)), lit, "it may be lit, and the table wants it dark");
}

#[test]
fn a_group_is_one_command_unless_a_lamp_of_it_has_a_row_of_its_own() {
    let lamps = world(&[(3, &[4, 5, 6])]);
    let whole = light(room_of(vec![row(lamp(1), Some(10)), row(group(3), Some(50))]), &lamps);
    assert_eq!(on(&whole, &[]), [(0, lamp(1), Some(10)), (1_000, group(3), Some(50))]);
    assert_eq!(off(&whole, &[5]), [(0, group(3), None)]);
    let apart = light(room_of(vec![row(group(3), Some(50)), row(lamp(5), Some(90))]), &lamps);
    assert_eq!(on(&apart, &[]), [(0, lamp(4), Some(50)), (0, lamp(6), Some(50)), (1_000, lamp(5), Some(90))]);
}

#[test]
fn the_lit_lamps_of_a_group_do_not_wait_for_its_turn() {
    let room = light(room_of(vec![row(lamp(1), Some(10)), row(group(3), Some(50))]), &world(&[(3, &[4, 5])]));
    assert_eq!(on(&room, &[4]), [(0, lamp(4), Some(50)), (0, lamp(1), Some(10)), (1_000, group(3), Some(50))]);
    let first = light(room_of(vec![row(group(3), Some(50)), row(lamp(1), Some(10))]), &world(&[(3, &[4, 5])]));
    assert_eq!(on(&first, &[4]), [(0, group(3), Some(50)), (1_000, lamp(1), Some(10))]);
}

#[test]
fn a_lamp_of_two_groups_of_the_room_is_moved_by_the_first() {
    let room = light(room_of(vec![row(group(3), Some(50)), row(group(4), Some(60))]), &world(&[(3, &[4, 5]), (4, &[5, 6])]));
    assert_eq!(on(&room, &[]), [(0, group(3), Some(50)), (1_000, lamp(6), Some(60))]);
}

#[test]
fn a_group_the_gear_does_not_hold_yet_is_told_lamp_by_lamp_and_an_empty_one_not_at_all() {
    let rows = || room_of(vec![row(lamp(1), Some(10)), row(group(3), Some(50))]);
    let mut lamps = world(&[(3, &[4, 5])]);
    for held in [0b01_0000u64, 0b111_0000, 0] {
        lamps.adapters[0].in_effect[3] = held;
        let room = light(rows(), &lamps);
        assert_eq!(on(&room, &[]), [(0, lamp(1), Some(10)), (1_000, lamp(4), Some(50)), (1_000, lamp(5), Some(50))]);
        assert_eq!(room.lit_targets(&seen(&[4])), [lamp(4)]);
    }
    let empty = light(rows(), &world(&[(3, &[])]));
    assert_eq!(on(&empty, &[]), [(0, lamp(1), Some(10))]);
    assert_eq!(told(&empty.turned_off_in_any_case(&seen(&[]))), [(0, lamp(1), None)]);
}

#[test]
fn a_lamp_nobody_knows_the_state_of_is_dark_for_the_direction_and_lit_for_going_off() {
    let room = light(three_lamps(), &world(&[]));
    let sight = Sight { unknown: set(&[2]), ..Sight::default() };
    assert!(!room.is_lit(&sight));
    assert_eq!(told(&room.turned_off(&sight)), [(0, lamp(2), None)]);
    assert!(room.is_lit(&seen(&[2])));
    assert!(!room.is_lit(&seen(&[9])), "a lamp of no row says nothing about the room");
}

#[test]
fn going_off_in_any_case_reaches_the_lamps_believed_dark_with_the_last_step() {
    let room = light(three_lamps(), &world(&[]));
    let told_off = |lit: &[u8]| told(&room.turned_off_in_any_case(&seen(lit)));
    assert_eq!(told_off(&[]), [(0, lamp(3), None), (0, lamp(2), None), (0, lamp(1), None)]);
    assert_eq!(told_off(&[1, 3]), [(0, lamp(3), None), (1_000, lamp(1), None), (1_000, lamp(2), None)]);
}

#[test]
fn a_channel_is_one_light_and_a_lamp_that_is_gone_is_none() {
    let channel = RoomTarget::Channel(2);
    let mut lamps = world(&[]);
    let rows = vec![row(channel, Some(70)), row(lamp(1), Some(10)), row(lamp(2), Some(20))];
    let rooms = Rooms::default().with(FIRST_ROOM_ID, room_of(rows), &lamps).expect("the room is taken");
    lamps.adapters[0].known = !(1 << 1);
    let room = RoomLight::of(&rooms, FIRST_ROOM_ID, &lamps).expect("the room is there");
    assert_eq!(on(&room, &[]), [(0, channel, Some(70)), (1_000, lamp(2), Some(20))]);
    let sight = Sight { lit_channels: vec![2], ..Sight::default() };
    assert!(room.is_lit(&sight));
    assert_eq!(told(&room.turned_off(&sight)), [(0, channel, None)]);
    assert_eq!(told(&room.turned_on(Column::Night, &sight)), [(0, channel, Some(1)), (0, lamp(2), Some(1))]);
}

#[test]
fn a_lamp_held_by_another_room_is_not_moved() {
    let lamps = world(&[(3, &[4])]);
    let rooms = Rooms::default().with(1, room_of(vec![row(group(3), Some(50))]), &lamps).expect("the first room");
    let bath = Room { name: "Bath".to_owned(), ..room_of(vec![row(lamp(5), Some(90))]) };
    let rooms = rooms.with(2, bath, &lamps).expect("the second room");
    let moved_later = world(&[(3, &[4, 5])]);
    let hall = RoomLight::of(&rooms, 1, &moved_later).expect("the room is there");
    assert_eq!(on(&hall, &[]), [(0, lamp(4), Some(50))]);
    assert_eq!(set(&[5]).iter().collect::<Vec<_>>(), [RoomLamp { adapter_id: 0, id: 5 }]);
}

fn with_a_nightlight() -> Room {
    let rows = vec![row(lamp(1), Some(10)), RoomRow { is_nightlight: true, ..row(lamp(2), None) }, row(lamp(3), Some(30))];
    room_of(rows)
}

#[test]
fn an_empty_night_column_leaves_the_usual_one_in_force() {
    let mut room = three_lamps();
    assert_eq!([true, false].map(|night| light(room.clone(), &world(&[])).column_in_force(night)), [Column::Night, Column::Usual]);
    room.rows.iter_mut().for_each(|row| row.night = None);
    assert_eq!(light(room, &world(&[])).column_in_force(true), Column::Usual);
}

#[test]
fn a_nightlight_and_a_lamp_that_does_not_answer_do_not_put_the_night_off() {
    let hall = light(with_a_nightlight(), &world(&[]));
    assert!(hall.puts_the_night_off(&seen(&[1])));
    assert!(!hall.puts_the_night_off(&seen(&[2])), "the nightlight");
    assert!(!hall.puts_the_night_off(&seen(&[9])), "a lamp of no room");
    assert!(!hall.puts_the_night_off(&Sight { unknown: set(&[1, 3]), ..Sight::default() }), "nobody knows whether it is lit");
    assert!(!hall.puts_the_night_off(&Sight { silent: set(&[1]), ..seen(&[1]) }), "it was lit when it stopped answering");
    assert!(hall.puts_the_night_off(&Sight { silent: set(&[1]), ..seen(&[1, 3]) }));
    assert_eq!(hall.lamps_of_the_night(), set(&[1, 3]));
    let channel = light(room_of(vec![row(RoomTarget::Channel(4), Some(10))]), &world(&[]));
    assert!(channel.puts_the_night_off(&Sight { lit_channels: vec![4], ..Sight::default() }));
}

#[test]
fn a_good_night_puts_the_whole_room_out_at_once_and_leaves_its_nightlight() {
    let hall = light(with_a_nightlight(), &world(&[]));
    assert_eq!(told(&hall.turned_off_for_the_night(&seen(&[1, 2, 3]))), [(0, lamp(3), None), (0, lamp(1), None)]);
    assert_eq!(told(&hall.turned_off_for_the_night(&seen(&[1]))), [(0, lamp(1), None), (0, lamp(3), None)], "the lit ones go first");
}

#[test]
fn every_room_is_placed_as_it_is_alone() {
    let lamps = world(&[(3, &[1, 2])]);
    let rooms = Rooms::default().with(1, room_of(vec![row(group(3), Some(5))]), &lamps).expect("a room");
    let rooms = rooms.with(2, Room { name: "Bath".to_owned(), ..room_of(vec![row(lamp(4), Some(5))]) }, &lamps).expect("another");
    let alone = [1, 2].map(|id| (id, RoomLight::of(&rooms, id, &lamps).expect("the room")));
    assert_eq!(RoomLight::of_every_room(&rooms, &lamps), alone);
}

#[test]
fn a_sensor_does_not_put_out_what_a_neighbour_asked_for() {
    let rows = vec![row(lamp(1), Some(10)), row(lamp(2), None), row(lamp(3), None)];
    let by = |target| if target == lamp(2) { HeldBy::Neighbours } else { HeldBy::ItsRoom };
    let room = light(room_of(rows), &world(&[])).held(by);
    let by_a_sensor = told(&room.turned_on_by_a_sensor(Column::Usual, &seen(&[2, 3])));
    assert_eq!(by_a_sensor, [(0, lamp(3), None), (0, lamp(1), Some(10))]);
    assert_eq!(on(&room, &[2, 3]), [(0, lamp(2), None), (0, lamp(3), None), (0, lamp(1), Some(10))]);
}

#[test]
fn what_a_neighbour_lit_turns_the_key_only_when_the_whole_room_burns() {
    let of_neighbours = |ids: &'static [u8]| {
        let by = move |target| if ids.iter().any(|id| target == lamp(*id)) { HeldBy::Neighbours } else { HeldBy::ItsRoom };
        light(three_lamps(), &world(&[])).held(by)
    };
    let is_on = |room: &RoomLight, lit: &[u8]| room.is_on(Column::Usual, &seen(lit));
    assert!(is_on(&of_neighbours(&[2]), &[1]) && !is_on(&of_neighbours(&[2]), &[2]));
    assert!(is_on(&of_neighbours(&[1, 2, 3]), &[1, 2, 3]) && !is_on(&of_neighbours(&[1, 2, 3]), &[1, 2]));
    let no_night = room_of(vec![RoomRow { night: None, ..row(lamp(1), Some(10)) }]);
    let no_night = light(no_night, &world(&[])).held(|_| HeldBy::Neighbours);
    assert!(!no_night.is_on(Column::Night, &seen(&[1])), "an empty column is not a lit one");
}

#[test]
fn a_room_leaves_out_the_rows_it_does_not_lead() {
    let others = vec![Link { source: LightSource::Light(lamp(9)), when: LinkTime::Always }];
    let not_led = RoomRow { with: ComesOnWith { own: false, others }, ..row(lamp(2), Some(20)) };
    let room = light(room_of(vec![row(lamp(1), Some(10)), not_led]), &world(&[]));
    assert_eq!(on(&room.that_its_room_leads(), &[]), [(0, lamp(1), Some(10))]);
}

#[test]
fn a_light_nobody_is_sure_of_makes_the_source_unknown_only_where_it_decides() {
    let room = light(three_lamps(), &world(&[]));
    let glow = |lit: &[u8]| room.glow_as_a_source(&seen(lit), |target| target == lamp(2));
    assert_eq!([glow(&[2]), glow(&[1, 2]), glow(&[])], [Glow::Unknown, Glow::Lit, Glow::Dark]);
}

#[test]
fn a_row_is_among_the_lit_ones_by_its_name_or_by_a_lamp_of_it() {
    let room = light(room_of(vec![row(group(3), Some(10))]), &world(&[(3, &[6, 7])]));
    let is_among = |target| room.is_the_row_among(group(3), &[target]);
    assert!(is_among(group(3)) && is_among(lamp(7)) && !is_among(lamp(9)));
}

#[test]
fn a_room_shows_the_way_with_its_night_column_and_puts_nothing_out() {
    let dark_at_night = RoomRow { night: None, ..row(lamp(2), Some(20)) };
    let nightlight = |id, night| RoomRow { is_nightlight: true, night, ..row(lamp(id), None) };
    let rows = vec![row(lamp(1), Some(10)), dark_at_night, nightlight(3, Some(5)), nightlight(4, Some(6)), nightlight(5, None)];
    let hall = light(room_of(rows), &world(&[]));
    let shown = |light: &RoomLight, lit| light.lit_to_show_the_way(&seen(lit)).iter().map(|one| (one.target, one.level.and_then(Brightness::known))).collect::<Vec<_>>();
    assert_eq!(shown(&hall, &[1, 2, 3, 4]), [(lamp(1), Some(1)), (lamp(3), Some(5)), (lamp(4), Some(6))], "lamp 2 burns on");
    assert_eq!(hall.nightlights_dark_yet(&seen(&[1, 3])), [lamp(4)]);
    let asked = hall.held(|target| if target == lamp(1) { HeldBy::Both } else { HeldBy::ItsRoom });
    assert_eq!(shown(&asked, &[1, 2, 3, 4]), [(lamp(3), Some(5)), (lamp(4), Some(6))], "a neighbour keeps its light");
}

#[test]
fn a_master_puts_out_the_nightlights_it_lit_and_no_others() {
    let nightlight = |id| RoomRow { is_nightlight: true, ..row(lamp(id), None) };
    let hall = light(room_of(vec![row(lamp(1), Some(10)), row(lamp(2), Some(20)), nightlight(3), nightlight(4)]), &world(&[]));
    let out = |light: &RoomLight, lit, its: &[RoomTarget], in_any_case| {
        light.turned_off_by_a_master(&seen(lit), its, in_any_case).iter().map(|one| one.target).collect::<Vec<_>>()
    };
    assert_eq!(out(&hall, &[1, 3, 4], &[], false), [lamp(1)]);
    assert_eq!(out(&hall, &[1, 3, 4], &[lamp(4)], false), [lamp(4), lamp(1)]);
    assert_eq!(out(&hall, &[1, 3], &[lamp(4)], true), [lamp(1), lamp(4), lamp(2)], "the dark ones after the lit");
    let asked = hall.held(|target| if target == lamp(1) { HeldBy::Both } else { HeldBy::ItsRoom });
    assert_eq!((out(&asked, &[1, 2], &[], false), out(&asked, &[1, 2], &[], true)), (vec![lamp(2)], vec![lamp(2)]));
}
