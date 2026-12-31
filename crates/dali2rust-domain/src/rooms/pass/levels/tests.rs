use super::super::{Room, RoomLamps, RoomRow, RoomTarget, Rooms};
use super::super::HeldBy;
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
    RoomRow { target, usual, night, pause_ms: None, is_nightlight: target == self::target(NIGHTLIGHT), is_by_hcl: false, with: ComesOnWith::default() }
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
    hall().lit_at(levels).iter().map(|one| (one.after_ms, one.target, one.level.and_then(Brightness::known))).collect()
}

fn of_lamps(lamps: &[(u8, u8)]) -> Levels {
    Levels::known(lamps.iter().map(|(id, level)| (at(*id), *level)))
}

#[test]
fn half_the_light_is_as_many_steps_down_for_every_lamp_and_never_dark() {
    let halved = Levels { channels: vec![(CHANNEL, 150)], ..of_lamps(&[(1, 200), (4, 26), (5, 10), (6, 1)]) }.halved();
    assert_eq!(halved, of_lamps(&[(1, 175), (4, 1), (5, 1)]), "a lamp as dark as it goes and a channel are told nothing");
}

#[test]
fn only_what_is_lit_and_known_is_dimmed_and_the_nightlight_when_it_is_the_sensors() {
    let known = of_lamps(&[(1, 120), (4, 60), (NIGHTLIGHT, 40), (9, 200)]);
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

fn as_before(before: &AsItWas, sight: &Sight, unsure: Unsure) -> Vec<(RoomTarget, Option<u8>)> {
    hall().put_back(before, sight, unsure).iter().map(|one| (one.target, one.level.and_then(Brightness::known))).collect()
}

fn burnt(lit: &[u8], levels: &[(u8, u8)]) -> AsItWas {
    let mut before = AsItWas::default();
    before.keeps(&hall().lamps(), &seen(lit), &of_lamps(levels).lamps);
    before.keeps_channels(&[CHANNEL], &seen(lit));
    before
}

#[test]
fn a_room_put_back_burns_as_it_did_and_what_was_lit_since_goes_out() {
    let before = burnt(&[1], &[(1, 120)]);
    let usual = Unsure::ByTheTable(Column::Usual);
    let burns = Sight { unknown: [at(5)].into_iter().collect(), ..seen(&[1, 4]) };
    let lit = [(target(1), Some(120)), (RoomTarget::Channel(CHANNEL), Some(150))];
    let out = [(GROUP, None)];
    assert_eq!(as_before(&before, &burns, usual), [&out[..], &lit[..]].concat(), "one that may burn goes out too");
    assert_eq!(as_before(&before, &seen(&[]), usual), lit, "a dark lamp is told nothing");
}

#[test]
fn of_a_group_put_back_only_the_lamps_that_were_dark_go_out() {
    let before = burnt(&[1, 5], &[(1, 120), (5, 60)]);
    let told = as_before(&before, &seen(&[1, 4, 5]), Unsure::LeftAlone(Column::Usual));
    assert_eq!(told, [(target(4), None), (target(1), Some(120)), (target(5), Some(60)), (RoomTarget::Channel(CHANNEL), Some(150))]);
}

#[test]
fn a_sensor_puts_a_nightlight_out_only_when_it_is_asked_to() {
    let told = |with_nightlights| hall().turned_off_by_a_sensor(&seen(&[1, NIGHTLIGHT]), with_nightlights).iter().map(|one| one.target).collect::<Vec<_>>();
    let without = [target(1), RoomTarget::Channel(CHANNEL)];
    assert_eq!(told(false).iter().filter(|one| !without.contains(one)).count(), 0);
    assert!(told(true).contains(&target(NIGHTLIGHT)) && told(true).len() == without.len() + 1);
}

#[test]
fn a_room_put_back_leaves_a_neighbour_its_light() {
    let before = burnt(&[1], &[(1, 120)]);
    let held = hall().held(|target| if target == GROUP { HeldBy::Neighbours } else { HeldBy::ItsRoom });
    let told = held.put_back(&before, &seen(&[4, 5]), Unsure::LeftAlone(Column::Usual));
    assert!(told.iter().all(|one| one.target != GROUP), "{told:?}");
    let told = held.put_back(&burnt(&[1, 4, 5], &[(1, 120), (4, 90), (5, 90)]), &seen(&[4, 5]), Unsure::ByTheTable(Column::Usual));
    assert!(told.iter().all(|one| one.target != GROUP), "{told:?}");
    assert!(told.iter().any(|one| one.target == target(1) && one.level == Some(Brightness::Level(120))), "{told:?}");
}

#[test]
fn a_channel_that_was_dark_goes_out_when_the_room_is_put_back() {
    let mut before = AsItWas::default();
    before.keeps(&hall().lamps(), &seen(&[]), &[]);
    before.keeps_channels(&[CHANNEL], &Sight::default());
    let unknown = Sight { lit_channels: Vec::new(), unknown_channels: vec![CHANNEL], ..seen(&[]) };
    for burns in [seen(&[]), unknown] {
        assert_eq!(as_before(&before, &burns, Unsure::LeftAlone(Column::Usual)), [(RoomTarget::Channel(CHANNEL), None)]);
    }
    assert_eq!(as_before(&before, &Sight::default(), Unsure::LeftAlone(Column::Usual)), []);
}

#[test]
fn what_nobody_knew_comes_back_by_the_column_or_is_left_alone() {
    let unknown = Sight { unknown: hall().lamps(), unknown_channels: vec![CHANNEL], ..Sight::default() };
    let mut before = AsItWas::default();
    before.keeps(&hall().lamps(), &unknown, &[]);
    before.keeps_channels(&[CHANNEL], &unknown);
    let by = |unsure| as_before(&before, &Sight::default(), unsure);
    let channel = (RoomTarget::Channel(CHANNEL), Some(150));
    assert_eq!(by(Unsure::ByTheTable(Column::Usual)), [(target(1), Some(200)), (GROUP, Some(180)), channel]);
    assert_eq!(by(Unsure::ByTheTable(Column::Night)), [(target(1), Some(90))], "an empty night stays dark");
    assert_eq!(by(Unsure::LeftAlone(Column::Usual)), []);
}

#[test]
fn what_burnt_at_a_level_nobody_read_comes_back_in_the_column_of_the_hour() {
    let before = burnt(&[1, 4, 5], &[]);
    let by = |unsure| as_before(&before, &Sight { lit_channels: Vec::new(), ..seen(&[]) }, unsure);
    let channel = (RoomTarget::Channel(CHANNEL), Some(150));
    for unsure in [Unsure::ByTheTable, Unsure::LeftAlone] {
        assert_eq!(by(unsure(Column::Usual)), [(target(1), Some(200)), (GROUP, Some(180)), channel]);
        assert_eq!(by(unsure(Column::Night)), [(target(1), Some(90)), (GROUP, Some(180)), channel], "it burnt though its night is empty");
    }
}

#[test]
fn levels_of_what_is_dark_leave_out_what_burns() {
    let levels = Levels { channels: vec![(CHANNEL, 150), (9, 10)], ..of_lamps(&[(1, 30), (4, 70)]) };
    assert_eq!(levels.of_the_dark(&seen(&[4])), Levels { channels: vec![(9, 10)], ..of_lamps(&[(1, 30)]) });
}
