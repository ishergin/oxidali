use super::super::{Room, RoomLamps, RoomRow, RoomTarget, Rooms};
use super::*;
use crate::rooms::together::ComesOnWith;
use crate::rooms::{AdapterLamps, FIRST_ROOM_ID};

const GROUP: RoomTarget = RoomTarget::Group { adapter_id: 0, id: 3 };
const CHANNEL: u8 = 7;
const NIGHTLIGHT: u8 = 8;

const fn at(id: u8) -> RoomLamp {
    RoomLamp { adapter_id: 0, id }
}

const fn target(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

fn row(target: RoomTarget, (usual, night): (Option<u8>, Option<u8>)) -> RoomRow {
    RoomRow { target, usual, night, pause_ms: None, is_nightlight: target == self::target(NIGHTLIGHT), with: ComesOnWith::default() }
}

fn hall() -> RoomLight {
    let mut adapter = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
    adapter.groups[3] = 1 << 4 | 1 << 5;
    adapter.in_effect = adapter.groups;
    let lamps = RoomLamps { adapters: vec![adapter] };
    let rows = vec![
        row(target(1), (Some(200), Some(90))),
        row(GROUP, (Some(180), None)),
        row(target(NIGHTLIGHT), (None, Some(40))),
        row(RoomTarget::Channel(CHANNEL), (Some(150), None)),
    ];
    let rooms = Rooms::default().with(FIRST_ROOM_ID, Room { rows, pause_ms: 1_000, ..Room::named("Hall") }, &lamps);
    RoomLight::of(&rooms.expect("the room is taken"), FIRST_ROOM_ID, &lamps).expect("the room is there")
}

fn seen(lit: &[u8]) -> Sight {
    Sight { lit: lit.iter().map(|id| at(*id)).collect(), lit_channels: vec![CHANNEL], ..Sight::default() }
}

fn told(levels: &Levels) -> Vec<(u32, RoomTarget, Option<u8>)> {
    hall().lit_at(levels).iter().map(|one| (one.after_ms, one.target, one.level)).collect()
}

fn of_lamps(lamps: &[(u8, u8)]) -> Levels {
    Levels { lamps: lamps.iter().map(|(id, level)| (at(*id), *level)).collect(), channels: Vec::new() }
}

#[test]
fn half_the_light_is_as_many_steps_down_for_every_lamp_and_never_dark() {
    let halved = Levels { channels: vec![(CHANNEL, 150)], ..of_lamps(&[(1, 200), (4, 26), (5, 10), (6, 1)]) }.halved();
    assert_eq!(halved, of_lamps(&[(1, 175), (4, 1), (5, 1)]), "a lamp as dark as it goes and a channel are told nothing");
}

#[test]
fn only_what_is_lit_and_known_is_dimmed_and_the_nightlight_when_it_is_the_sensors() {
    let known = [(at(1), 120), (at(4), 60), (at(NIGHTLIGHT), 40), (at(9), 200)];
    assert_eq!(hall().known_levels(&seen(&[1, 5, NIGHTLIGHT, 9]), &known, false), of_lamps(&[(1, 120)]));
    assert_eq!(hall().known_levels(&seen(&[1, NIGHTLIGHT]), &known, true), of_lamps(&[(1, 120), (NIGHTLIGHT, 40)]));
}

#[test]
fn a_lamp_whose_level_nobody_knows_comes_back_by_the_table() {
    let by_the_table = |column| hall().levels_by_the_table(&seen(&[1, 4]), column, false);
    let channels = vec![(CHANNEL, 150)];
    assert_eq!(by_the_table(Column::Usual), Levels { channels: channels.clone(), ..of_lamps(&[(1, 200), (4, 180)]) });
    let at_night = Levels { channels, ..of_lamps(&[(1, 90), (4, 180)]) };
    assert_eq!(by_the_table(Column::Night), at_night, "a row without a night has its usual level");
    let known = of_lamps(&[(1, 33)]).or(by_the_table(Column::Usual));
    assert_eq!(known.lamps, of_lamps(&[(1, 33), (4, 180)]).lamps, "what was seen goes first");
    let in_the_dark = Sight { lit_channels: Vec::new(), ..seen(&[1]) };
    assert_eq!(hall().levels_by_the_table(&in_the_dark, Column::Usual, false), of_lamps(&[(1, 200)]), "a dark channel had no light");
}

#[test]
fn a_group_is_one_command_only_when_all_of_it_had_one_level() {
    assert_eq!(told(&of_lamps(&[(4, 70), (5, 70), (1, 30)])), [(0, target(1), Some(30)), (0, GROUP, Some(70))]);
    assert_eq!(told(&of_lamps(&[(4, 70), (5, 71)])), [(0, target(4), Some(70)), (0, target(5), Some(71))]);
    assert_eq!(told(&of_lamps(&[(5, 70)])), [(0, target(5), Some(70))]);
    let channel = Levels { channels: vec![(CHANNEL, 150), (9, 10)], ..Levels::default() };
    assert_eq!(told(&channel), [(0, RoomTarget::Channel(CHANNEL), Some(150))]);
}

#[test]
fn levels_of_some_lamps_leave_the_others_out() {
    let levels = of_lamps(&[(1, 30), (4, 70)]);
    assert_eq!(levels.of(&LampSet::one(at(4))), of_lamps(&[(4, 70)]));
    assert!(levels.of(&LampSet::one(at(5))).is_empty());
    assert_eq!(levels.lamp_set(), [at(1), at(4)].into_iter().collect());
}
