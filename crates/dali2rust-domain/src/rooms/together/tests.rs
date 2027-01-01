use super::*;
use crate::rooms::night::NightSettings;
use crate::rooms::{AdapterLamps, HeldRoom, FIRST_ROOM_ID, LAST_ROOM_ID};

const HALL: u8 = FIRST_ROOM_ID;
const BALCONY: u8 = FIRST_ROOM_ID + 1;
const THE_GROUP: u8 = 3;

pub(super) const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

const fn group(id: u8) -> RoomTarget {
    RoomTarget::Group { adapter_id: 0, id }
}

pub(super) fn world() -> RoomLamps {
    let mut adapter = AdapterLamps { known: (1 << 30) - 1, ..AdapterLamps::default() };
    adapter.groups[usize::from(THE_GROUP)] = 0b1100_0000;
    adapter.in_effect[usize::from(THE_GROUP)] = 0b1100_0000;
    RoomLamps { adapters: vec![adapter] }
}

pub(super) fn alone(target: RoomTarget) -> RoomRow {
    RoomRow { target, usual: Some(200), night: Some(20), pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
}

pub(super) fn led(target: RoomTarget, links: &[(LightSource, LinkTime)]) -> RoomRow {
    let others = links.iter().map(|(source, when)| Link { source: *source, when: *when }).collect();
    RoomRow { with: ComesOnWith { own: true, others }, ..alone(target) }
}

fn always(target: RoomTarget, source: LightSource) -> RoomRow {
    led(target, &[(source, LinkTime::Always)])
}

pub(super) fn room(name: &str, rows: Vec<RoomRow>) -> Room {
    Room { rows, ..Room::named(name) }
}

fn hall_and(balcony: Vec<RoomRow>) -> Result<Rooms, RoomRefusal> {
    let hall = Rooms::default().with(HALL, room("Hall", vec![alone(lamp(1)), alone(lamp(2))]), &world())?;
    hall.with(BALCONY, room("Balcony", balcony), &world())
}

#[test]
fn a_light_takes_four_sources_each_of_them_once() {
    let rooms = |count: u8| (0..count).map(|at| (LightSource::Room(10 + at), LinkTime::Always)).collect::<Vec<_>>();
    assert_eq!(led(lamp(5), &rooms(4)).with.check(), Ok(()));
    assert_eq!(led(lamp(5), &rooms(5)).with.check(), Err("comes_on_with.others".to_owned()));
    let twice = [(LightSource::Room(3), LinkTime::Always), (LightSource::Room(3), LinkTime::AtNight)];
    assert_eq!(led(lamp(5), &twice).with.check(), Err("comes_on_with.others[1].source".to_owned()));
    for wrong in [LightSource::Room(0), LightSource::Room(LAST_ROOM_ID + 1), LightSource::Light(lamp(64)), LightSource::Light(RoomTarget::Channel(u8::MAX))] {
        let balcony = room("Balcony", vec![alone(lamp(4)), always(lamp(5), wrong)]);
        assert_eq!(balcony.check(), Err("rows[1].comes_on_with.others[0].source".to_owned()), "{wrong:?}");
    }
}

#[test]
fn a_source_has_to_be_there_and_to_be_another_light() {
    let refused = |source: LightSource| hall_and(vec![alone(lamp(4)), always(lamp(5), source)]).expect_err("refused");
    let (unknown, cannot_lead) = (RoomRefusal::SourceUnknown { row: 1, link: 0 }, RoomRefusal::SourceCannotLead { row: 1, link: 0 });
    assert_eq!(refused(LightSource::Room(9)), unknown);
    assert_eq!(refused(LightSource::Light(lamp(40))), unknown);
    assert_eq!(refused(LightSource::Room(BALCONY)), cannot_lead);
    assert_eq!(refused(LightSource::Light(lamp(5))), cannot_lead);
    assert_eq!(cannot_lead.field(), Some("rows[1].comes_on_with.others[0].source".to_owned()));
    for source in [LightSource::Room(HALL), LightSource::Light(lamp(4)), LightSource::Light(group(THE_GROUP)), LightSource::Light(RoomTarget::Channel(2))] {
        hall_and(vec![alone(lamp(4)), always(lamp(5), source)]).expect("a source of its own");
    }
}

#[test]
fn a_group_leads_a_light_by_its_other_lamps() {
    let of_the_group = |target| hall_and(vec![always(target, LightSource::Light(group(THE_GROUP)))]);
    let rooms = of_the_group(lamp(6)).expect("lamp 7 is left to lead");
    let lamps = world();
    assert_eq!(Links::of(&rooms, &lamps).lamps_that_lead(group(THE_GROUP)), lamps.lit_by(lamp(7)));
    assert_eq!(of_the_group(group(THE_GROUP)).expect_err("nobody is left"), RoomRefusal::SourceCannotLead { row: 0, link: 0 });
}

#[test]
fn a_light_that_others_lead_leads_nobody() {
    let source = LightSource::Light(lamp(5));
    let chain = hall_and(vec![always(lamp(5), LightSource::Room(HALL)), always(lamp(6), source)]);
    assert_eq!(chain.expect_err("a chain"), RoomRefusal::SourceCannotLead { row: 1, link: 0 });
    let channel = RoomTarget::Channel(2);
    let chain = hall_and(vec![always(channel, LightSource::Room(HALL)), always(lamp(6), LightSource::Light(channel))]);
    assert_eq!(chain.expect_err("a chain of a channel"), RoomRefusal::SourceCannotLead { row: 1, link: 0 });
    let led_by_a_lamp = hall_and(vec![always(lamp(5), LightSource::Light(lamp(1)))]).expect("led by a lamp of the hall");
    let hall = room("Hall", vec![alone(lamp(2)), always(lamp(1), LightSource::Room(BALCONY))]);
    let refusal = led_by_a_lamp.with(HALL, hall, &world()).expect_err("the lamp already leads the balcony");
    assert_eq!(refusal, RoomRefusal::LeadsAnother { row: 1, room: BALCONY });
    assert_eq!(refusal.field(), Some("rows[1].comes_on_with.others".to_owned()));
}

#[test]
fn a_refusal_names_the_row_that_leads_and_not_the_first_new_one() {
    let rooms = hall_and(vec![always(lamp(5), LightSource::Light(lamp(2)))]).expect("led by the second lamp of the hall");
    let hall = room("Hall", vec![always(lamp(1), LightSource::Light(lamp(9))), always(lamp(2), LightSource::Light(lamp(9)))]);
    assert_eq!(rooms.with(HALL, hall, &world()).expect_err("lamp 2 leads"), RoomRefusal::LeadsAnother { row: 1, room: BALCONY });
    let rooms = hall_and(vec![always(lamp(5), LightSource::Light(RoomTarget::Channel(2)))]).expect("led by a channel");
    let hall = room("Hall", vec![always(lamp(1), LightSource::Light(lamp(9))), always(RoomTarget::Channel(2), LightSource::Light(lamp(9)))]);
    assert_eq!(rooms.with(HALL, hall, &world()).expect_err("the channel leads"), RoomRefusal::LeadsAnother { row: 1, room: BALCONY });
    let rooms = hall_and(vec![always(lamp(5), LightSource::Light(group(THE_GROUP)))]).expect("led by a group");
    let hall = |targets: &[RoomTarget]| room("Hall", targets.iter().map(|target| always(*target, LightSource::Light(lamp(9)))).collect());
    let rooms = rooms.with(HALL, hall(&[lamp(6)]), &world()).expect("the other lamp of the group still leads");
    let both = rooms.with(HALL, hall(&[lamp(6), lamp(7)]), &world()).expect_err("the group has no lamp left to lead");
    assert_eq!(both, RoomRefusal::LeadsAnother { row: 1, room: BALCONY }, "the row that took the last of them");
}

#[test]
fn a_link_that_was_broken_before_does_not_hold_a_save() {
    let hall = |target| room("Hall", vec![always(target, LightSource::Light(lamp(9)))]);
    let balcony = room("Balcony", vec![always(lamp(5), LightSource::Light(lamp(6)))]);
    let held = [(HALL, hall(lamp(6))), (BALCONY, balcony)].map(|(id, room)| HeldRoom { id, room, lamps: LampSet::default() });
    let of_old = Rooms::from_held(held.into(), NightSettings::default()).expect("a table of old");
    of_old.with(HALL, hall(group(THE_GROUP)), &world()).expect("lamp 6 led nobody before either");
}

#[test]
fn two_rooms_may_lead_a_light_of_each_other() {
    let balcony = hall_and(vec![always(lamp(5), LightSource::Room(HALL))]).expect("the balcony follows the hall");
    let hall = room("Hall", vec![alone(lamp(1)), always(lamp(2), LightSource::Room(BALCONY))]);
    balcony.with(HALL, hall, &world()).expect("and the hall the balcony");
}

#[test]
fn what_stopped_leading_is_kept_and_named() {
    let rooms = hall_and(vec![always(lamp(5), LightSource::Room(HALL)), always(lamp(6), LightSource::Light(lamp(9)))]).expect("both lead");
    let mut lamps = world();
    lamps.adapters[0].known &= !(1 << 9);
    let state = |rooms: &Rooms, source| Links::of(rooms, &lamps).state(BALCONY, source);
    assert_eq!(state(&rooms, LightSource::Light(lamp(9))), LinkState::Missing);
    assert_eq!(state(&rooms, LightSource::Room(HALL)), LinkState::Works);
    let hall = room("Hall", vec![alone(lamp(1)), always(lamp(2), LightSource::Room(BALCONY))]);
    let balcony = room("Balcony", vec![always(lamp(6), LightSource::Light(lamp(2)))]);
    let held = [(HALL, hall), (BALCONY, balcony)].map(|(id, room)| HeldRoom { id, room, lamps: LampSet::default() });
    let of_old = Rooms::from_held(held.into(), NightSettings::default()).expect("a table of old");
    assert_eq!(state(&of_old, LightSource::Light(lamp(2))), LinkState::CannotLead, "it comes on with others itself by now");
    let renamed = Room { name: "Loggia".into(), ..rooms.room(BALCONY).expect("the balcony").clone() };
    rooms.with(BALCONY, renamed, &lamps).expect("a source that is gone does not hold a save");
}

#[test]
fn a_deleted_room_leads_nobody_and_the_other_sources_stay() {
    let sources = [(LightSource::Room(HALL), LinkTime::Always), (LightSource::Light(lamp(9)), LinkTime::AtNight)];
    let rooms = hall_and(vec![led(lamp(5), &sources)]).expect("two sources");
    let left = rooms.without(HALL, &world());
    let row = &left.room(BALCONY).expect("the balcony").rows[0];
    assert_eq!(row.with.others, vec![Link { source: LightSource::Light(lamp(9)), when: LinkTime::AtNight }]);
}

#[test]
fn a_house_holds_sixty_four_links() {
    let sources: Vec<_> = (26..30).map(|id| (LightSource::Light(lamp(id)), LinkTime::Always)).collect();
    let full = |rows: u8| hall_and((4..4 + rows).map(|id| led(lamp(id), &sources)).collect());
    full(16).expect("sixty-four links");
    let one_more = (4..20).map(|id| led(lamp(id), &sources)).chain([always(lamp(20), LightSource::Light(lamp(26)))]).collect();
    assert_eq!(hall_and(one_more).expect_err("one link more"), RoomRefusal::TooManyLinks);
    let table = |rows: u8| {
        let rows = (4..4 + rows).map(|id| led(lamp(id), &sources)).collect();
        Rooms::from_held(vec![HeldRoom { id: BALCONY, room: room("Balcony", rows), lamps: LampSet::default() }], NightSettings::default())
    };
    assert!(table(16).is_ok());
    assert_eq!(table(17), Err("room_links_limit_reached".to_owned()));
}
