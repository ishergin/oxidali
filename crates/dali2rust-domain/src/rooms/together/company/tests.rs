use super::super::tests::{alone, lamp, led, room, world};
use super::super::{ComesOnWith, LinkTime};
use super::*;
use crate::rooms::night::NightSettings;
use crate::rooms::{HeldRoom, Room, RoomRow, FIRST_ROOM_ID};

const HALL: u8 = FIRST_ROOM_ID;
const BALCONY: u8 = FIRST_ROOM_ID + 1;
const CORRIDOR: u8 = FIRST_ROOM_ID + 2;
const START: u64 = 1_000_000;
const SECOND: u64 = 1_000;
const MINUTE: u64 = 60 * SECOND;
const SHARED: u8 = 5;
const NEXT_TO_IT: u8 = 4;
const OF_THE_HALL: u8 = 1;
const OF_THE_CORRIDOR: u8 = 3;

struct House {
    rooms: Rooms,
    company: Company,
    sight: Sight,
    as_read: Option<Sight>,
    nights: RoomSet,
    sun: Option<bool>,
    now_ms: u64,
}

fn lamps(ids: &[u8]) -> LampSet {
    ids.iter().map(|id| crate::rooms::RoomLamp { adapter_id: 0, id: *id }).collect()
}

fn from(source: LightSource, when: LinkTime) -> RoomRow {
    led(lamp(SHARED), &[(source, when)])
}

impl House {
    fn with(shared: RoomRow) -> Self {
        let table = [
            (HALL, room("Hall", vec![alone(lamp(OF_THE_HALL)), alone(lamp(2))])),
            (CORRIDOR, room("Corridor", vec![alone(lamp(OF_THE_CORRIDOR))])),
            (BALCONY, room("Balcony", vec![alone(lamp(NEXT_TO_IT)), shared])),
        ];
        let mut house = Self::of(table.into_iter().fold(Rooms::default(), |rooms, (id, room)| rooms.with(id, room, &world()).expect("a room")));
        assert_eq!(house.look(), Vec::<String>::new(), "the first look moves nothing");
        house
    }

    fn of(rooms: Rooms) -> Self {
        let mut company = Company::default();
        company.follow(&rooms);
        company.runs();
        Self { rooms, company, sight: Sight::default(), as_read: None, nights: RoomSet::default(), sun: Some(true), now_ms: START }
    }

    fn saves(&mut self, id: u8, room: Room) {
        self.rooms = self.rooms.with(id, room, &world()).expect("saved");
        self.company.follow(&self.rooms);
    }

    fn led_by_the_hall(when: LinkTime) -> Self {
        Self::with(from(LightSource::Room(HALL), when))
    }

    fn look(&mut self) -> Vec<String> {
        let lights = self.company.marked(RoomLight::of_every_room(&self.rooms, &world()));
        let look = Look {
            rooms: &self.rooms,
            lamps: &world(),
            sight: &self.sight,
            as_read: self.as_read.as_ref().unwrap_or(&self.sight),
            nights: self.nights,
            is_the_sun_down: self.sun,
            now_ms: self.now_ms,
        };
        let commands: Vec<TimedCommand> = self.company.look(&look, lights).into_iter().flat_map(|order| order.commands).collect();
        for command in &commands {
            let told = world().lit_by(command.target);
            self.sight.lit = if command.level.is_some() { self.sight.lit.or(&told) } else { self.sight.lit.without(&told) };
        }
        let told = |command: &TimedCommand| {
            let light = match command.target {
                RoomTarget::Lamp { id, .. } => id.to_string(),
                RoomTarget::Group { id, .. } => format!("group {id}"),
                RoomTarget::Channel(number) => format!("channel {number}"),
            };
            command.level.map_or(format!("{light} off"), |level| format!("{light} on {}", level.in_silence()))
        };
        commands.iter().map(told).collect()
    }

    fn lights(&mut self, ids: &[u8]) -> Vec<String> {
        self.company.were_moved(&lamps(ids), true);
        self.sight.unknown = self.sight.unknown.without(&lamps(ids));
        self.sight.lit = self.sight.lit.or(&lamps(ids));
        self.look()
    }

    fn goes_out(&mut self, ids: &[u8]) -> Vec<String> {
        self.company.were_moved(&lamps(ids), false);
        self.sight.unknown = self.sight.unknown.without(&lamps(ids));
        self.sight.lit = self.sight.lit.without(&lamps(ids));
        self.look()
    }

    fn later(&mut self, ms: u64) -> Vec<String> {
        self.now_ms += ms;
        self.look()
    }

    fn own_key_lights(&mut self) {
        let light = self.light();
        self.company.is_moved_by(BALCONY, MovedBy::Hand);
        self.company.is_lit_by_its_room(BALCONY, &light, &[lamp(NEXT_TO_IT), lamp(SHARED)]);
    }

    fn own_key_puts_out(&mut self) -> Vec<String> {
        self.company.is_moved_by(BALCONY, MovedBy::Hand);
        self.company.is_put_out_by_its_room(BALCONY, self.now_ms);
        self.goes_out(&[NEXT_TO_IT, SHARED])
    }

    fn light(&self) -> RoomLight {
        RoomLight::of(&self.rooms, BALCONY, &world()).expect("the balcony")
    }

    fn held_by(&self) -> HeldBy {
        self.company.held_by(BALCONY, lamp(SHARED))
    }

    fn is_asked_for(&self) -> bool {
        self.company.is_asked_for(BALCONY, lamp(SHARED))
    }

    fn others_move(&mut self, ids: &[u8], is_lit: bool) {
        let lights = RoomLight::of_every_room(&self.rooms, &world());
        self.company.are_moved_by_others((&lamps(ids), is_lit), &lights, self.now_ms);
    }
}

#[test]
fn a_light_comes_on_with_its_source_and_goes_out_with_it() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.lights(&[2]), [""; 0]);
    assert_eq!(house.goes_out(&[2]), [""; 0], "the hall still has a light");
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
}

#[test]
fn a_light_going_out_is_its_neighbours_until_it_is_dark() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.goes_out(&[OF_THE_HALL]);
    house.sight.lit = lamps(&[SHARED]);
    house.look();
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    house.sight.lit = lamps(&[]);
    house.look();
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
}

#[test]
fn a_lamp_a_group_and_a_channel_lead_as_a_room_does() {
    let mut house = House::with(from(LightSource::Light(lamp(2)), LinkTime::Always));
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0], "another lamp of the hall");
    assert_eq!(house.lights(&[2]), ["5 on 200"]);
    assert_eq!(house.goes_out(&[2]), ["5 off"]);
    let mut house = House::with(from(LightSource::Light(RoomTarget::Group { adapter_id: 0, id: 3 }), LinkTime::Always));
    assert_eq!(house.lights(&[6]), ["5 on 200"]);
    assert_eq!(house.goes_out(&[6]), ["5 off"]);
    let mut house = House::with(from(LightSource::Light(RoomTarget::Channel(2)), LinkTime::Always));
    assert_eq!(house.company.channels(), [2]);
    house.sight.lit_channels = vec![2];
    assert_eq!(house.look(), ["5 on 200"]);
    house.sight.lit_channels = Vec::new();
    assert_eq!(house.look(), ["5 off"]);
}

fn led_by_two() -> House {
    House::with(led(lamp(SHARED), &[(LightSource::Room(HALL), LinkTime::Always), (LightSource::Room(CORRIDOR), LinkTime::Always)]))
}

#[test]
fn a_light_goes_out_when_the_last_that_asked_does() {
    let mut house = led_by_two();
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.lights(&[OF_THE_CORRIDOR]), [""; 0]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.goes_out(&[OF_THE_CORRIDOR]), ["5 off"]);
    let mut house = led_by_two();
    assert_eq!(house.lights(&[OF_THE_HALL, OF_THE_CORRIDOR]), ["5 on 200"], "asked by both at once, told once");
}

#[test]
fn a_light_its_own_room_lit_stays_when_the_source_goes_out() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0], "it is lit already");
    assert_eq!(house.held_by(), HeldBy::Both);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[SHARED]);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0], "nobody knows who lit it: it is of its room");
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.own_key_lights();
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0], "its room lit it after the hall did");
}

#[test]
fn a_light_its_own_sensors_left_goes_out_with_the_source() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.lights(&[OF_THE_HALL]);
    house.company.is_left_by_its_sensors(BALCONY, false);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_master_that_puts_the_light_out_keeps_the_sensors_of_the_source_away_as_a_hand_does() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.company.is_put_out_by_a_master(BALCONY, house.now_ms);
    house.goes_out(&[NEXT_TO_IT, SHARED]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    house.goes_out(&[OF_THE_HALL]);
    house.later(COMPANY_STAYS_MS);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
}

#[test]
fn a_master_takes_a_light_of_two_from_its_room_and_leaves_a_nightlight_to_it() {
    for (is_nightlight, held_by) in [(false, HeldBy::Neighbours), (true, HeldBy::Both)] {
        let mut house = House::with(RoomRow { is_nightlight, ..from(LightSource::Room(HALL), LinkTime::Always) });
        house.lights(&[OF_THE_HALL]);
        house.own_key_lights();
        house.lights(&[NEXT_TO_IT, SHARED]);
        assert_eq!(house.held_by(), HeldBy::Both);
        house.company.is_put_out_by_a_master(BALCONY, house.now_ms);
        assert_eq!(house.held_by(), held_by);
    }
}

#[test]
fn a_hand_puts_the_light_out_until_the_source_comes_on_again() {
    let mut house = House::led_by_the_hall(LinkTime::AfterSunset);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.own_key_puts_out(), [""; 0]);
    assert_eq!(house.later(MINUTE), [""; 0]);
    house.sun = Some(false);
    house.look();
    house.sun = Some(true);
    assert_eq!(house.look(), [""; 0], "the sunset does not undo a hand");
    house.goes_out(&[OF_THE_HALL]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
}

#[test]
fn others_put_the_light_out_as_a_hand_does() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.others_move(&[SHARED], false);
    house.goes_out(&[SHARED]);
    assert_eq!(house.lights(&[SHARED]), [""; 0]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0], "whoever lit it anew keeps it");
}

#[test]
fn a_light_read_dark_is_nobodys() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.look();
    house.sight.lit = lamps(&[OF_THE_HALL]);
    house.look();
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
}

#[test]
fn a_command_not_yet_read_back_keeps_who_asked() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.sight.lit = lamps(&[OF_THE_HALL]);
    house.look();
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    house.sight.lit = lamps(&[OF_THE_HALL, SHARED]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

fn moved_by(house: &mut House, room: u8, by: MovedBy) {
    house.company.is_moved_by(room, by);
}

#[test]
fn a_source_put_out_by_its_sensors_leaves_the_light_for_ten_minutes() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS - 1), [""; 0]);
    assert_eq!(house.later(1), ["5 off"]);
}

#[test]
fn a_source_that_comes_back_in_the_ten_minutes_keeps_the_light() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.goes_out(&[OF_THE_HALL]);
    house.later(5 * MINUTE);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0]);
    moved_by(&mut house, HALL, MovedBy::Hand);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_key_that_only_puts_out_ends_the_ten_minutes_at_once() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.company.wants_no_more(HALL, MovedBy::Hand, house.now_ms);
    assert_eq!(house.look(), [""; 0], "the hall is still lit");
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.goes_out(&[OF_THE_HALL]);
    house.company.wants_no_more(CORRIDOR, MovedBy::Hand, house.now_ms);
    assert_eq!(house.look(), [""; 0], "a key of another room");
    house.company.wants_no_more(HALL, MovedBy::Hand, house.now_ms);
    assert_eq!(house.look(), ["5 off"]);
}

#[test]
fn a_sensor_of_the_source_lights_nothing_for_ten_minutes_after_a_hand_put_it_out() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_puts_out();
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.now_ms += COMPANY_STAYS_MS - 1;
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.later(MINUTE), [""; 0], "what was refused does not come later");
    house.goes_out(&[OF_THE_HALL]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_puts_out();
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"], "a key of the hall is a hand too");
}

fn at_night() -> House {
    let mut house = House::led_by_the_hall(LinkTime::AtNight);
    house.nights = RoomSet::one(BALCONY);
    house
}

#[test]
fn a_light_of_the_night_asks_the_night_of_its_own_room_and_stays_for_ten_minutes() {
    let mut house = House::led_by_the_hall(LinkTime::AtNight);
    house.nights = RoomSet::one(HALL);
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0], "the balcony has no night yet");
    house.nights = RoomSet::one(BALCONY);
    assert_eq!(house.look(), [""; 0], "the beginning of the night lights nothing");
    let mut house = at_night();
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 20"], "by the column of the night");
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    house.company.wants_no_more(HALL, MovedBy::Hand, house.now_ms);
    assert_eq!(house.later(COMPANY_STAYS_MS - 1), [""; 0]);
    assert_eq!(house.later(1), ["5 off"]);
}

#[test]
fn a_morning_that_comes_while_the_source_burns_changes_nothing() {
    let mut house = at_night();
    house.lights(&[OF_THE_HALL]);
    house.nights = RoomSet::default();
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["5 off"]);
}

#[test]
fn a_good_night_of_the_source_puts_the_light_out_at_once() {
    let mut house = at_night();
    house.lights(&[OF_THE_HALL]);
    moved_by(&mut house, HALL, MovedBy::GoodNight);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_good_night_lets_go_of_everything_but_a_nightlight() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.company.goes_dark_for_the_night(CORRIDOR, house.now_ms);
    assert!(house.is_asked_for(), "the night of another room");
    house.company.goes_dark_for_the_night(BALCONY, house.now_ms);
    house.goes_out(&[SHARED]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    let nightlight = RoomRow { is_nightlight: true, ..from(LightSource::Room(HALL), LinkTime::Always) };
    let mut house = House::with(nightlight);
    house.lights(&[OF_THE_HALL]);
    house.company.goes_dark_for_the_night(WHOLE_HOUSE, house.now_ms);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_light_after_sunset_waits_for_the_sun() {
    let by_day = || {
        let mut house = House::led_by_the_hall(LinkTime::AfterSunset);
        house.sun = Some(false);
        house
    };
    let mut house = by_day();
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    house.sun = Some(true);
    assert_eq!(house.look(), ["5 on 200"], "the sun went down over a lit hall");
    house.sun = Some(false);
    assert_eq!(house.look(), [""; 0], "and the sunrise puts nothing out");
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    let mut house = by_day();
    house.look();
    house.sun = Some(true);
    assert_eq!(house.look(), [""; 0], "the hall is dark");
    house.sun = None;
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"], "a sun nobody knows does not leave people in the dark");
}

#[test]
fn a_clock_set_over_a_lit_source_is_no_sunset() {
    let mut house = House::led_by_the_hall(LinkTime::AfterSunset);
    house.sun = Some(false);
    house.look();
    house.lights(&[OF_THE_HALL]);
    house.sun = None;
    house.look();
    house.company.starts_anew();
    house.look();
    house.sun = Some(true);
    assert_eq!(house.look(), [""; 0]);
}

#[test]
fn a_dark_cell_keeps_the_light_dark() {
    let mut row = from(LightSource::Room(HALL), LinkTime::Always);
    row.night = None;
    let mut house = House::with(row);
    house.nights = RoomSet::one(BALCONY);
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    house.goes_out(&[OF_THE_HALL]);
    house.lights(&[SHARED]);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.held_by(), HeldBy::Both, "what burns already is asked for all the same");
}

fn restarted(when: LinkTime, unknown: &[u8]) -> House {
    let mut house = House::led_by_the_hall(when);
    house.company.starts_anew();
    house.sight.unknown = lamps(unknown);
    assert_eq!(house.look(), [""; 0]);
    house
}

#[test]
fn a_controller_that_starts_takes_what_it_reads_as_it_is() {
    let mut house = restarted(LinkTime::Always, &[1, 2, SHARED]);
    house.sight = Sight { lit: lamps(&[OF_THE_HALL, SHARED]), ..Sight::default() };
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    let mut house = restarted(LinkTime::Always, &[1, 2, SHARED]);
    house.sight = Sight { lit: lamps(&[SHARED]), ..Sight::default() };
    assert_eq!(house.look(), [""; 0], "a hall read dark puts out nothing");
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
}

#[test]
fn a_command_to_a_source_nobody_has_read_counts() {
    let mut house = restarted(LinkTime::Always, &[1, 2, SHARED]);
    assert_eq!(house.goes_out(&[1, 2]), ["5 off"]);
    let mut house = restarted(LinkTime::Always, &[1, 2, SHARED]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    let mut house = restarted(LinkTime::AtNight, &[1, 2, SHARED]);
    house.nights = RoomSet::one(BALCONY);
    assert_eq!(house.goes_out(&[1, 2]), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["5 off"]);
    let mut house = restarted(LinkTime::AtNight, &[1, 2, SHARED]);
    house.goes_out(&[1, 2]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0], "by day the hall does not count");
}

fn not_led_by_its_room() -> RoomRow {
    let row = from(LightSource::Room(HALL), LinkTime::Always);
    RoomRow { with: ComesOnWith { own: false, ..row.with }, ..row }
}

#[test]
fn a_light_left_burning_by_nobody_goes_out_in_ten_minutes_after_a_start() {
    let mut house = House::with(not_led_by_its_room());
    house.company.starts_anew();
    house.sight.lit = lamps(&[SHARED]);
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS - 1), [""; 0]);
    assert_eq!(house.later(1), ["5 off"]);
    let mut house = House::with(not_led_by_its_room());
    house.lights(&[SHARED]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0], "somebody lit it by hand");
}

#[test]
fn a_key_of_a_room_does_not_touch_a_light_it_does_not_lead() {
    let mut house = House::with(not_led_by_its_room());
    house.lights(&[OF_THE_HALL]);
    house.company.is_put_out_by_its_room(BALCONY, house.now_ms);
    assert!(house.is_asked_for());
    house.own_key_lights();
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    house.company.goes_dark_for_the_night(BALCONY, house.now_ms);
    house.goes_out(&[SHARED]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom, "the night takes it as well");
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
}

#[test]
fn a_light_asked_for_on_its_way_out_is_told_to_burn_on() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.company.is_put_out_by_its_room(BALCONY, house.now_ms);
    assert_eq!(house.goes_out(&[NEXT_TO_IT]), [""; 0], "its own turn has not come");
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    house.sight.lit = lamps(&[SHARED]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"], "told off and not yet dark");
}

#[test]
fn a_light_its_key_lit_again_on_its_way_out_is_the_rooms() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.company.is_put_out_by_its_room(BALCONY, house.now_ms);
    house.own_key_lights();
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::Both);
}

#[test]
fn a_table_saved_meanwhile_keeps_who_asked_for_what_is_still_there() {
    let mut house = led_by_two();
    house.lights(&[OF_THE_HALL]);
    let swapped = led(lamp(SHARED), &[(LightSource::Room(CORRIDOR), LinkTime::Always), (LightSource::Room(HALL), LinkTime::AtNight)]);
    house.saves(BALCONY, room("Balcony", vec![swapped]));
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    house.saves(BALCONY, room("Balcony", vec![alone(lamp(SHARED))]));
    assert_eq!((house.held_by(), house.company.is_empty()), (HeldBy::ItsRoom, true));
}

#[test]
fn a_room_lit_only_by_a_neighbour_leads_nobody() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    let hall = room("Hall", vec![alone(lamp(OF_THE_HALL)), led(lamp(2), &[(LightSource::Room(BALCONY), LinkTime::Always)])]);
    house.saves(HALL, hall);
    house.look();
    assert_eq!(house.lights(&[NEXT_TO_IT]), ["2 on 200"]);
    assert_eq!(house.look(), [""; 0], "lamp 2 burns for the balcony, the hall is not lit");
    assert_eq!(house.goes_out(&[NEXT_TO_IT]), ["2 off"]);
}

#[test]
fn a_source_that_lost_its_power_is_a_dark_one() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.sight.silent = lamps(&[OF_THE_HALL]);
    assert_eq!(house.look(), ["5 off"]);
    let mut house = House::with(from(LightSource::Light(lamp(2)), LinkTime::Always));
    house.lights(&[2]);
    house.sight.silent = lamps(&[2]);
    assert_eq!(house.look(), ["5 off"], "a lamp as well as a room");
}

#[test]
fn a_light_put_out_while_its_neighbours_asked_is_theirs_until_it_is_read_dark() {
    for goes_out in [Company::is_put_out_by_its_room, Company::goes_dark_for_the_night] {
        let mut house = House::led_by_the_hall(LinkTime::Always);
        house.lights(&[OF_THE_HALL]);
        house.look();
        goes_out(&mut house.company, BALCONY, house.now_ms);
        assert_eq!(house.held_by(), HeldBy::Neighbours, "told off and not sent yet");
        house.as_read = Some(house.sight.clone());
        house.sight.lit = lamps(&[OF_THE_HALL]);
        house.look();
        assert_eq!(house.held_by(), HeldBy::Neighbours, "sent and not read back yet");
        house.as_read = None;
        house.look();
        assert_eq!(house.held_by(), HeldBy::ItsRoom);
    }
}

#[test]
fn a_light_that_could_not_be_put_out_is_its_rooms() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.goes_out(&[OF_THE_HALL]);
    house.sight.lit = lamps(&[SHARED]);
    let lights = RoomLight::of_every_room(&house.rooms, &world());
    house.company.were_not_told(&lamps(&[NEXT_TO_IT]), &lights);
    assert_eq!(house.held_by(), HeldBy::Neighbours, "another lamp");
    house.company.were_not_told(&lamps(&[SHARED]), &lights);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
}

#[test]
fn a_key_makes_its_rooms_only_what_it_lights() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    let light = house.light();
    house.company.is_lit_by_its_room(BALCONY, &light, &[lamp(NEXT_TO_IT)]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.held_by(), HeldBy::Neighbours);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_light_told_to_burn_and_not_yet_lit_is_told_off_all_the_same() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.sight.lit = lamps(&[OF_THE_HALL]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_nightlight_its_sensors_leave_burning_stays_its_rooms() {
    for (minds_nightlights, held_by) in [(false, HeldBy::Both), (true, HeldBy::Neighbours)] {
        let mut house = House::with(RoomRow { is_nightlight: true, ..from(LightSource::Room(HALL), LinkTime::Always) });
        house.own_key_lights();
        house.lights(&[SHARED, OF_THE_HALL]);
        house.company.is_left_by_its_sensors(BALCONY, minds_nightlights);
        assert_eq!(house.held_by(), held_by);
    }
}

#[test]
fn a_good_night_of_the_source_ends_the_ten_minutes_at_once() {
    let mut house = at_night();
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    house.company.wants_no_more(CORRIDOR, MovedBy::GoodNight, house.now_ms);
    assert_eq!(house.look(), [""; 0]);
    house.company.wants_no_more(HALL, MovedBy::GoodNight, house.now_ms);
    assert_eq!(house.look(), ["5 off"]);
}

#[test]
fn a_light_read_after_its_sources_goes_out_in_ten_minutes_all_the_same() {
    let start = || {
        let mut house = House::with(not_led_by_its_room());
        house.company.starts_anew();
        house.sight.unknown = lamps(&[SHARED]);
        assert_eq!(house.look(), [""; 0]);
        house
    };
    let mut house = start();
    house.sight = Sight { lit: lamps(&[SHARED]), ..Sight::default() };
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["5 off"]);
    let mut house = start();
    house.lights(&[SHARED]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0], "somebody has lit it since the start");
}

#[test]
fn a_table_saved_over_a_burning_light_moves_nothing() {
    let mut house = House::with(alone(lamp(SHARED)));
    house.lights(&[SHARED]);
    house.saves(BALCONY, room("Balcony", vec![not_led_by_its_room()]));
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0]);
}

#[test]
fn a_source_taken_away_leaves_the_light_to_its_room() {
    let mut house = led_by_two();
    house.lights(&[OF_THE_HALL]);
    house.saves(BALCONY, room("Balcony", vec![from(LightSource::Room(CORRIDOR), LinkTime::Always)]));
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
}

#[test]
fn a_light_its_room_leads_no_more_goes_out_with_the_source() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[SHARED, OF_THE_HALL]);
    house.saves(BALCONY, room("Balcony", vec![not_led_by_its_room()]));
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    house.look();
    house.lights(&[SHARED]);
    house.lights(&[OF_THE_HALL]);
    house.saves(HALL, room("Hall", vec![alone(lamp(OF_THE_HALL))]));
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0], "a hand lit it, and no save takes that back");
}

fn hall_led_by_the_corridor(balcony: RoomRow) -> House {
    let mut house = House::with(balcony);
    house.saves(HALL, room("Hall", vec![alone(lamp(OF_THE_HALL)), led(lamp(2), &[(LightSource::Room(CORRIDOR), LinkTime::Always)])]));
    house.look();
    house.company.starts_anew();
    house
}

#[test]
fn a_room_lit_by_a_neighbour_before_the_start_does_not_put_out_the_light_of_another() {
    let mut house = hall_led_by_the_corridor(from(LightSource::Room(HALL), LinkTime::Always));
    house.sight.lit = lamps(&[OF_THE_CORRIDOR, 2, SHARED]);
    for _ in 0..3 {
        assert_eq!(house.look(), [""; 0]);
    }
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    let mut house = hall_led_by_the_corridor(from(LightSource::Room(HALL), LinkTime::Always));
    house.sight.unknown = lamps(&[OF_THE_CORRIDOR, SHARED]);
    assert_eq!(house.lights(&[2]), ["5 on 200"], "a command says whose the light is");
}

#[test]
fn two_lights_that_lead_each_other_go_out_in_ten_minutes_after_a_start() {
    let mut house = House::with(not_led_by_its_room());
    let of_the_hall = led(lamp(2), &[(LightSource::Room(BALCONY), LinkTime::Always)]);
    let with = ComesOnWith { own: false, ..of_the_hall.with.clone() };
    house.saves(HALL, room("Hall", vec![alone(lamp(OF_THE_HALL)), RoomRow { with, ..of_the_hall }]));
    house.company.starts_anew();
    house.sight.lit = lamps(&[2, SHARED]);
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["2 off", "5 off"]);
}

#[test]
fn a_channel_that_comes_on_with_others_itself_leads_nobody() {
    const CHANNEL: u8 = 2;
    let source = LightSource::Light(RoomTarget::Channel(CHANNEL));
    let of_the_hall = led(RoomTarget::Channel(CHANNEL), &[(LightSource::Room(CORRIDOR), LinkTime::Always)]);
    let held = [(HALL, room("Hall", vec![of_the_hall])), (BALCONY, room("Balcony", vec![from(source, LinkTime::Always)]))];
    let corridor = HeldRoom { id: CORRIDOR, room: room("Corridor", vec![alone(lamp(OF_THE_CORRIDOR))]), lamps: LampSet::default() };
    let table = held.into_iter().map(|(id, room)| HeldRoom { id, room, lamps: LampSet::default() }).chain([corridor]).collect();
    let mut house = House::of(Rooms::from_held(table, NightSettings::default()).expect("a table of old"));
    house.look();
    house.sight.lit_channels = vec![CHANNEL];
    assert_eq!(house.look(), [""; 0]);
}

#[test]
fn a_light_is_asked_for_while_a_neighbour_wants_it() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    assert!(!house.is_asked_for());
    house.lights(&[OF_THE_HALL]);
    assert!(house.is_asked_for() && !house.company.is_asked_for(HALL, lamp(SHARED)));
    house.own_key_puts_out();
    assert!(!house.is_asked_for());
}

#[test]
fn a_sunset_lights_only_what_waits_for_it() {
    let mut house = House::led_by_the_hall(LinkTime::AtNight);
    house.sun = Some(false);
    house.lights(&[OF_THE_HALL]);
    house.nights = RoomSet::one(BALCONY);
    house.look();
    house.sun = Some(true);
    assert_eq!(house.look(), [""; 0], "the night began over a lit hall, and the sunset is no other way in");
    let mut house = House::led_by_the_hall(LinkTime::AfterSunset);
    house.company.starts_anew();
    house.sight.lit = lamps(&[OF_THE_HALL]);
    for _ in 0..3 {
        assert_eq!(house.look(), [""; 0], "a start after the sunset takes a dark light as it is");
    }
    let mut house = House::led_by_the_hall(LinkTime::AfterSunset);
    house.sun = Some(false);
    house.lights(&[OF_THE_HALL]);
    house.sun = None;
    assert_eq!(house.look(), [""; 0]);
    house.sun = Some(true);
    assert_eq!(house.look(), ["5 on 200"], "a clock lost for a while hides no sunset");
}

#[test]
fn ten_minutes_that_began_at_night_are_not_counted_anew_by_day() {
    let mut house = at_night();
    house.lights(&[OF_THE_HALL]);
    house.goes_out(&[OF_THE_HALL]);
    house.nights = RoomSet::default();
    house.now_ms += 3 * MINUTE;
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
    house.now_ms += 3 * MINUTE;
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS - 6 * MINUTE), ["5 off"]);
}

#[test]
fn a_link_saved_with_another_time_goes_by_the_new_one() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.saves(BALCONY, room("Balcony", vec![from(LightSource::Room(HALL), LinkTime::AtNight)]));
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0]);
}

#[test]
fn a_light_found_lit_out_of_its_time_is_its_rooms() {
    let mut house = restarted(LinkTime::AtNight, &[1, 2, SHARED]);
    house.sight = Sight { lit: lamps(&[OF_THE_HALL, SHARED]), ..Sight::default() };
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    house.goes_out(&[OF_THE_HALL]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0]);
}

#[test]
fn a_light_told_to_come_on_is_asked_for_until_it_was_read_lit() {
    let is_not_lit_yet = |house: &mut House| {
        house.as_read = Some(Sight::default());
        house.look();
        house.sight.lit = lamps(&[OF_THE_HALL]);
        house.look();
        house.is_asked_for()
    };
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.as_read = Some(Sight::default());
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert!(is_not_lit_yet(&mut house));
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.look();
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    house.as_read = Some(Sight { lit: lamps(&[SHARED]), ..Sight::default() });
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"], "it was read lit before, and that is another time");
    assert!(is_not_lit_yet(&mut house));
}

#[test]
fn a_room_that_takes_the_place_of_another_is_moved_by_nobody_yet() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.rooms = house.rooms.without(HALL, &world());
    house.company.follow(&house.rooms);
    house.saves(HALL, room("Den", vec![alone(lamp(OF_THE_HALL))]));
    house.saves(BALCONY, room("Balcony", vec![from(LightSource::Room(HALL), LinkTime::Always)]));
    house.look();
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn what_was_commanded_and_by_whom_before_the_start_counts_no_more() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.company.were_moved(&lamps(&[OF_THE_HALL]), true);
    house.company.starts_anew();
    house.sight.lit = lamps(&[OF_THE_HALL]);
    assert_eq!(house.look(), [""; 0]);
    house.goes_out(&[OF_THE_HALL]);
    assert_eq!(house.lights(&[OF_THE_HALL]), ["5 on 200"]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn only_the_last_command_since_the_last_look_counts() {
    let mut house = restarted(LinkTime::Always, &[1, 2, SHARED]);
    house.company.were_moved(&lamps(&[OF_THE_HALL]), true);
    house.company.were_moved(&lamps(&[OF_THE_HALL]), false);
    house.sight = Sight { lit: lamps(&[OF_THE_HALL]), ..Sight::default() };
    assert_eq!(house.look(), [""; 0], "lit and put out before anybody looked");
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_CORRIDOR]);
    house.saves(BALCONY, room("Balcony", vec![from(LightSource::Room(CORRIDOR), LinkTime::Always)]));
    assert_eq!(house.look(), [""; 0], "the corridor came on before the light was led by it");
}

#[test]
fn others_who_move_a_source_are_a_hand() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.others_move(&[OF_THE_HALL], true);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
}

#[test]
fn a_group_is_put_out_by_others_only_whole() {
    let group = RoomTarget::Group { adapter_id: 0, id: 3 };
    let mut house = House::with(led(group, &[(LightSource::Room(HALL), LinkTime::Always)]));
    assert_eq!(house.lights(&[OF_THE_HALL]), ["group 3 on 200"]);
    house.others_move(&[6], false);
    assert!(house.company.is_asked_for(BALCONY, group));
    house.others_move(&[6, 7], false);
    assert!(!house.company.is_asked_for(BALCONY, group));
}

#[test]
fn a_command_to_a_light_a_neighbour_lit_is_none_to_its_room() {
    let mut house = hall_led_by_the_corridor(from(LightSource::Room(HALL), LinkTime::Always));
    house.sight.unknown = lamps(&[OF_THE_HALL]);
    house.look();
    assert_eq!(house.lights(&[OF_THE_CORRIDOR]), ["2 on 200"]);
    house.company.were_moved(&lamps(&[2]), true);
    house.sight.unknown = lamps(&[]);
    house.sight.lit = house.sight.lit.or(&lamps(&[OF_THE_HALL]));
    assert_eq!(house.look(), [""; 0], "the lamp of the hall itself was only found lit");
}

#[test]
fn a_lamp_that_leads_is_moved_by_whoever_moves_its_room() {
    let mut house = House::with(from(LightSource::Light(lamp(OF_THE_HALL)), LinkTime::Always));
    house.lights(&[OF_THE_HALL]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["5 off"]);
}

#[test]
fn a_source_put_out_before_it_was_seen_does_not_touch_a_dark_light() {
    let mut house = restarted(LinkTime::Always, &[1, 2]);
    assert_eq!(house.goes_out(&[1, 2]), [""; 0]);
}

#[test]
fn a_light_its_room_lit_and_puts_out_is_the_rooms_on_its_way() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.company.is_put_out_by_its_room(BALCONY, house.now_ms);
    assert_eq!(house.held_by(), HeldBy::ItsRoom);
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.goes_out(&[OF_THE_HALL]), ["5 off"]);
    house.own_key_lights();
    assert_eq!(house.held_by(), HeldBy::ItsRoom, "lit again before it was dark");
}

#[test]
fn a_light_its_key_lit_over_an_old_reading_stays_the_rooms() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.lights(&[OF_THE_HALL]);
    house.look();
    house.as_read = Some(Sight { lit: lamps(&[OF_THE_HALL]), ..Sight::default() });
    house.own_key_lights();
    house.look();
    assert_eq!(house.held_by(), HeldBy::Both);
}

#[test]
fn a_light_that_went_dark_and_was_lit_by_others_burns_on_when_asked_for() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    house.own_key_puts_out();
    house.look();
    house.lights(&[SHARED]);
    assert_eq!(house.lights(&[OF_THE_HALL]), [""; 0], "it is not told another level");
    assert_eq!(house.held_by(), HeldBy::Both);
}

#[test]
fn a_key_that_lights_the_room_lets_the_sensors_of_the_source_ask_again() {
    let mut house = House::led_by_the_hall(LinkTime::Always);
    house.own_key_puts_out();
    house.own_key_lights();
    house.lights(&[NEXT_TO_IT, SHARED]);
    moved_by(&mut house, HALL, MovedBy::Sensors);
    house.lights(&[OF_THE_HALL]);
    assert_eq!(house.held_by(), HeldBy::Both);
}

#[test]
fn a_controller_that_has_just_started_counts_only_what_nobody_has_touched() {
    let found_lit = || {
        let mut house = House::of(House::with(not_led_by_its_room()).rooms);
        house.sight.lit = lamps(&[SHARED]);
        house
    };
    let mut house = found_lit();
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), ["5 off"]);
    let mut house = found_lit();
    house.company.were_moved(&lamps(&[SHARED]), false);
    assert_eq!(house.look(), [""; 0]);
    assert_eq!(house.later(COMPANY_STAYS_MS), [""; 0], "somebody has put it out, though it still reads lit");
}
