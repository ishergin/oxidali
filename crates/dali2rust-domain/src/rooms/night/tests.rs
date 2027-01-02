use dali2rust_contracts::msg::NightScope;

use super::*;
use crate::rooms::{Room, RoomLamps, Rooms};

const DAY: u32 = 24 * 60;
const A_DAY_MS: u64 = 24 * 60 * 60_000;
const MONDAY: u32 = 4;
const TUESDAY: u32 = 5;
const WEDNESDAY: u32 = 6;
const FRIDAY: u32 = 8;
const SATURDAY: u32 = 9;
const HALL: u8 = 1;
const CORRIDOR: u8 = 2;
const BEDROOM: u8 = 3;
const NURSERY: u8 = 4;
const EVERYWHERE: [u8; 4] = [HALL, CORRIDOR, BEDROOM, NURSERY];
const NOWHERE: [u8; 0] = [];
const BEDSIDE: KeyAddress = KeyAddress { registry_adapter_id: 0, short_address: 1, instance_number: 2, gesture: 0 };

const fn hm(hour: u16, minute: u16) -> u16 {
    hour * 60 + minute
}

fn set(rooms: &[u8]) -> RoomSet {
    rooms.iter().copied().collect()
}

fn only(rooms: &[u8]) -> NightScope {
    NightScope::Rooms(set(rooms).mask())
}

fn by_itself(takes_along: &[u8]) -> OwnNight {
    OwnNight { key: Some(BEDSIDE), takes_along: set(takes_along), ..OwnNight::default() }
}

fn rooms_of(own: &[(u8, OwnNight)]) -> Rooms {
    let with = |rooms: Rooms, id: u8, night: NightBegins| {
        let room = Room { night, ..Room::named(&format!("room {id}")) };
        rooms.with(id, room, &RoomLamps::default()).expect("a room")
    };
    let four = EVERYWHERE.into_iter().fold(Rooms::default(), |rooms, id| with(rooms, id, NightBegins::WithTheHouse));
    own.iter().fold(four, |rooms, (id, own)| with(rooms, *id, NightBegins::ByItself(*own)))
}

struct House {
    night: Night,
    lit: RoomSet,
    now: Now,
}

impl House {
    fn new(rooms: &Rooms, day: u32, at: u16) -> Self {
        let now = Now { mono_ms: 5_000, local_minute: Some(day * DAY + u32::from(at)) };
        let mut house = Self { night: Night::new(NightPlan::of(rooms), now.mono_ms), lit: RoomSet::default(), now };
        house.night.on_time(now);
        house
    }

    fn without_a_clock(rooms: &Rooms) -> Self {
        let now = Now { mono_ms: 5_000, local_minute: None };
        Self { night: Night::new(NightPlan::of(rooms), now.mono_ms), lit: RoomSet::default(), now }
    }

    fn usual(day: u32, at: u16) -> Self {
        Self::new(&rooms_of(&[]), day, at)
    }

    fn pass(&mut self, minutes: u32) {
        for _ in 0..minutes {
            self.now.mono_ms += 60_000;
            self.now.local_minute = self.now.local_minute.map(|minute| minute + 1);
            self.night.on_time(self.now);
        }
    }

    fn comes(&mut self, day: u32, at: u16) {
        let left = (day * DAY + u32::from(at)).checked_sub(self.now.local_minute.expect("a clock"));
        self.pass(left.expect("the time is ahead"));
    }

    fn lights(&mut self, rooms: &[u8]) {
        self.lit = self.lit.or(set(rooms));
        self.night.see((self.lit, RoomSet::default()), self.now.mono_ms);
    }

    fn goes_out(&mut self, rooms: &[u8]) {
        self.lit = self.lit.without(set(rooms));
        self.night.see((self.lit, RoomSet::default()), self.now.mono_ms);
    }

    fn goes_out_unseen(&mut self, rooms: &[u8]) {
        self.night.see((self.lit.without(set(rooms)), set(rooms)), self.now.mono_ms);
    }

    fn goes_out_by_its_key(&mut self, room: u8) {
        self.night.put_out_by_its_key((room, self.lit.contains(room)), self.now.mono_ms);
        self.goes_out(&[room]);
    }

    fn touches(&mut self, room: u8) {
        self.night.touched(set(&[room]), self.now.mono_ms);
    }

    fn begins(&mut self, within: NightScope) {
        self.night.begin(within, NightCause::Screen, self.now);
    }

    fn begins_by_a_master(&mut self, within: NightScope) -> Begun {
        self.night.begin_where_it_is_evening(within, NightCause::Screen, self.now)
    }

    fn takes_back(&mut self, begun: Begun) {
        self.night.take_back(begun, NightCause::Screen, self.now);
    }

    fn ends(&mut self, within: NightScope) {
        self.night.end(within, NightCause::Screen, self.now);
    }

    fn follows(&mut self, rooms: &Rooms) {
        self.night.follow(NightPlan::of(rooms), self.now.mono_ms);
    }

    fn is_told(&mut self, day: u32, at: u16) {
        self.now.local_minute = Some(day * DAY + u32::from(at));
        self.night.on_time(self.now);
    }

    fn found(&self) -> Vec<u8> {
        RoomSet::from_mask(self.night.report(self.now).news().found).iter().collect()
    }

    fn at_night(&self) -> Vec<u8> {
        self.night.rooms().iter().collect()
    }

    fn cause(&self) -> Option<NightCause> {
        self.night.view(self.now).house.begun.map(|begun| begun.by)
    }

    fn asleep(day: u32) -> Self {
        let mut house = Self::usual(day, hm(22, 40));
        house.lights(&[HALL]);
        house.goes_out(&[HALL]);
        house.pass(3);
        assert_eq!(house.at_night(), EVERYWHERE);
        house
    }
}

#[test]
fn night_comes_when_the_last_lamp_has_been_out_for_three_minutes() {
    let mut house = House::usual(MONDAY, hm(22, 30));
    house.lights(&[HALL, CORRIDOR]);
    house.goes_out(&[HALL]);
    house.pass(10);
    assert_eq!(house.at_night(), NOWHERE, "a lamp is still lit");
    house.goes_out(&[CORRIDOR]);
    house.pass(2);
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Dark)));
    assert!(house.night.is_everywhere());
}

#[test]
fn night_waits_as_many_dark_minutes_as_the_settings_say() {
    let ten = NightSettings { dark_minutes: 10, ..NightSettings::default() };
    let mut house = House::new(&rooms_of(&[]).with_night(ten), MONDAY, hm(23, 0));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(9);
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn light_within_the_dark_minutes_starts_the_count_again() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(2);
    house.lights(&[HALL]);
    house.pass(5);
    assert_eq!(house.at_night(), NOWHERE);
    house.goes_out(&[HALL]);
    house.pass(2);
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_house_that_was_dark_since_before_the_evening_keeps_the_usual_light() {
    let mut house = House::usual(MONDAY, hm(20, 0));
    house.lights(&[HALL]);
    house.comes(MONDAY, hm(21, 0));
    house.goes_out(&[HALL]);
    house.comes(MONDAY, hm(23, 30));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn going_out_within_the_hour_before_counts_from_the_start_of_the_evening() {
    for (minute, comes) in [(29, false), (30, true), (40, true)] {
        let mut house = House::usual(MONDAY, hm(20, 0));
        house.lights(&[HALL]);
        house.comes(MONDAY, hm(21, minute));
        house.goes_out(&[HALL]);
        house.pass(1);
        assert_eq!(house.night.view(house.now).house.comes_at.is_some(), comes, "told at 21:{minute}");
        house.comes(MONDAY, hm(22, 29));
        assert_eq!(house.at_night(), NOWHERE);
        house.pass(1);
        assert_eq!(!house.at_night().is_empty(), comes, "put out at 21:{minute}");
    }
}

#[test]
fn at_the_latest_hour_night_comes_with_a_lamp_lit_once_the_keys_rest() {
    let mut house = House::usual(MONDAY, hm(22, 0));
    house.lights(&[HALL]);
    house.comes(TUESDAY, hm(0, 59));
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Late)));
}

#[test]
fn a_key_pressed_late_puts_the_night_off_by_the_quiet_minutes() {
    for quiet_minutes in [10, 60] {
        let settings = NightSettings { quiet_minutes, ..NightSettings::default() };
        let mut house = House::new(&rooms_of(&[]).with_night(settings), MONDAY, hm(22, 0));
        house.lights(&[HALL]);
        house.comes(TUESDAY, hm(0, 55));
        house.touches(HALL);
        house.pass(u32::from(quiet_minutes) - 1);
        assert_eq!(house.at_night(), NOWHERE, "{quiet_minutes}");
        house.pass(1);
        assert_eq!(house.at_night(), EVERYWHERE, "{quiet_minutes}");
    }
}

#[test]
fn night_ends_at_seven_on_a_weekday_and_at_nine_on_a_weekend() {
    for (evening, morning, at) in [(MONDAY, TUESDAY, 7), (FRIDAY, SATURDAY, 9)] {
        let mut house = House::asleep(evening);
        house.lights(&[HALL]);
        house.comes(morning, hm(at - 1, 59));
        assert_eq!(house.at_night(), EVERYWHERE);
        house.pass(1);
        assert_eq!((house.at_night(), house.cause()), (NOWHERE.to_vec(), None));
        house.goes_out(&[HALL]);
        house.comes(morning, hm(22, 29));
        assert_eq!(house.at_night(), NOWHERE, "one night a day");
    }
}

#[test]
fn light_in_the_middle_of_the_night_does_not_end_it() {
    let mut house = House::asleep(MONDAY);
    for _ in 0..2 {
        house.pass(90);
        house.lights(&[CORRIDOR]);
        house.touches(CORRIDOR);
        house.pass(6);
        assert_eq!(house.at_night(), EVERYWHERE);
        house.goes_out(&[CORRIDOR]);
    }
}

#[test]
fn a_night_ended_before_four_comes_back_with_the_last_lamp() {
    let mut house = House::asleep(MONDAY);
    house.comes(TUESDAY, hm(2, 0));
    house.lights(&[HALL]);
    house.ends(NightScope::House);
    assert_eq!(house.night.view(house.now).house_ended, Some(Turned { at: house.now.local_minute, by: NightCause::Screen }));
    house.pass(200);
    assert_eq!(house.at_night(), NOWHERE, "it does not come back by the hour");
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Dark)));
    assert_eq!(house.night.view(house.now).house_ended, None);
}

#[test]
fn a_dark_house_within_night_was_ended_waits_for_another_going_out() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(2);
    house.ends(NightScope::House);
    house.pass(240);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_night_ended_after_four_does_not_come_back_until_the_evening() {
    for (at, comes_back) in [(hm(3, 59), true), (hm(4, 0), false), (hm(5, 0), false)] {
        let mut house = House::asleep(MONDAY);
        house.comes(TUESDAY, at);
        house.lights(&[HALL]);
        house.ends(NightScope::House);
        house.goes_out(&[HALL]);
        house.pass(10);
        assert_eq!(!house.at_night().is_empty(), comes_back, "ended at {at}");
        assert_eq!(house.night.view(house.now).house.is_over, !comes_back);
        house.comes(TUESDAY, hm(22, 40));
        house.lights(&[HALL]);
        house.goes_out(&[HALL]);
        house.pass(3);
        assert_eq!(house.at_night(), EVERYWHERE, "the next evening is a new one");
    }
}

#[test]
fn a_night_begun_by_hand_in_the_daytime_lasts_until_the_morning() {
    let mut house = House::usual(MONDAY, hm(15, 0));
    house.begins(NightScope::House);
    assert!(house.night.is_everywhere());
    house.comes(TUESDAY, hm(6, 59));
    assert_eq!(house.at_night(), EVERYWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn without_a_clock_night_comes_only_by_hand() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    let mut night = Night::new(NightPlan::of(&rooms_of(&[])), 0);
    house.now.local_minute = None;
    assert_eq!(house.night.view(house.now).house.until, None);
    std::mem::swap(&mut house.night, &mut night);
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(600);
    assert_eq!(house.at_night(), NOWHERE);
    house.begins(NightScope::House);
    house.pass(600);
    assert_eq!(house.at_night(), EVERYWHERE);
    house.now.local_minute = Some(TUESDAY * DAY + u32::from(hm(1, 30)));
    house.pass(1);
    assert_eq!(house.cause(), Some(NightCause::Screen), "the clock does not begin it anew");
    house.comes(TUESDAY, hm(7, 0));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_night_begun_without_a_clock_ends_when_the_time_comes_after_its_morning() {
    for (within, hours_till_told, told, stays) in [
        (NightScope::House, 10, hm(9, 0), &NOWHERE[..]),
        (NightScope::House, 2, hm(9, 0), &EVERYWHERE[..]),
        (NightScope::House, 10, hm(6, 0), &EVERYWHERE[..]),
        (only(&[HALL]), 10, hm(9, 0), &NOWHERE[..]),
        (only(&[HALL]), 2, hm(9, 0), &[HALL][..]),
        (NightScope::RoomAndItsOwn(BEDROOM), 10, hm(9, 0), &NOWHERE[..]),
        (NightScope::RoomAndItsOwn(BEDROOM), 2, hm(9, 0), &[CORRIDOR, BEDROOM][..]),
    ] {
        let mut house = House::without_a_clock(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]));
        house.pass(5);
        house.begins(within);
        house.pass(hours_till_told * 60);
        house.is_told(TUESDAY, told);
        assert_eq!(house.at_night(), stays, "{within:?} begun {hours_till_told} h before {told}");
    }
}

#[test]
fn of_two_rooms_begun_without_a_clock_only_the_one_whose_morning_passed_wakes() {
    let mut house = House::without_a_clock(&rooms_of(&[]));
    house.begins(only(&[HALL]));
    house.pass(8 * 60);
    house.begins(only(&[NURSERY]));
    house.pass(60);
    house.is_told(TUESDAY, hm(9, 0));
    assert_eq!(house.at_night(), [NURSERY]);
    house.comes(WEDNESDAY, hm(7, 0));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn the_last_good_night_without_a_clock_is_the_one_that_counts() {
    for (first, again, hours_between) in [(NightScope::House, NightScope::House, 24), (only(&[HALL]), NightScope::House, 8)] {
        let mut house = House::without_a_clock(&rooms_of(&[]));
        house.begins(first);
        house.pass(hours_between * 60);
        house.begins(again);
        house.pass(60);
        house.is_told(TUESDAY, hm(9, 0));
        assert_eq!(house.at_night(), EVERYWHERE, "{first:?} and again {hours_between} h later");
    }
}

#[test]
fn a_morning_that_passed_without_a_clock_leaves_the_evening_to_bring_the_night() {
    let mut house = House::without_a_clock(&rooms_of(&[(BEDROOM, by_itself(&[]))]));
    house.begins(NightScope::House);
    house.pass(24 * 60);
    house.is_told(TUESDAY, hm(23, 30));
    assert_eq!(house.at_night(), NOWHERE);
    house.comes(WEDNESDAY, hm(1, 0));
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Late)));
}

#[test]
fn a_room_put_to_night_again_after_the_morning_stays_and_one_added_to_the_night_wakes_with_it() {
    let mut house = House::without_a_clock(&rooms_of(&[]));
    house.follows(&Rooms::default().with(HALL, Room::named("hall"), &RoomLamps::default()).expect("a room"));
    house.begins(NightScope::House);
    house.follows(&rooms_of(&[]));
    assert_eq!(house.at_night(), EVERYWHERE);
    house.pass(9 * 60);
    house.begins(only(&[NURSERY]));
    house.pass(60);
    house.is_told(TUESDAY, hm(9, 0));
    assert_eq!((house.at_night(), house.night.is_the_house_at_night()), (vec![NURSERY], false));
}

#[test]
fn a_night_ended_by_hand_before_the_time_came_is_over_for_the_first_reading_too() {
    for (hours_at_night, minute) in [(26, hm(1, 30)), (10, hm(9, 0))] {
        let mut house = House::without_a_clock(&rooms_of(&[]));
        house.begins(NightScope::House);
        house.pass(hours_at_night * 60);
        house.lights(&[HALL]);
        house.ends(NightScope::House);
        house.pass(5);
        house.is_told(TUESDAY, minute);
        let was_it_ended = house.night.view(house.now).house_ended.is_some();
        assert_eq!((house.at_night(), house.cause(), was_it_ended), (NOWHERE.to_vec(), None, true), "{hours_at_night} h");
    }
}

#[test]
fn a_room_removed_and_made_again_is_at_night_since_the_night_of_the_house() {
    let mut house = House::without_a_clock(&rooms_of(&[]));
    house.begins(only(&[HALL]));
    house.follows(&Rooms::default().with(NURSERY, Room::named("nursery"), &RoomLamps::default()).expect("a room"));
    house.pass(8 * 60);
    house.begins(NightScope::House);
    house.follows(&rooms_of(&[]));
    house.pass(60);
    house.is_told(TUESDAY, hm(9, 0));
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_night_the_other_controller_told_is_not_dated_by_our_own_good_night() {
    let told = House::asleep(MONDAY).night.told();
    let mut house = House::without_a_clock(&rooms_of(&[]));
    house.begins(NightScope::House);
    house.pass(10 * 60);
    house.night.hear(&told, house.now);
    house.is_told(TUESDAY, hm(9, 0));
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_master_pressed_before_the_clock_is_set_leaves_the_night_of_a_restart() {
    for within in [only(&EVERYWHERE), NightScope::House] {
        let mut house = House::without_a_clock(&rooms_of(&[]));
        assert!(house.begins_by_a_master(within).is_nothing());
        house.is_told(TUESDAY, hm(2, 0));
        assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Restart)), "{within:?}");
    }
}

#[test]
fn a_restart_takes_the_night_for_granted_only_after_the_latest_hour() {
    for (at, cause) in [(hm(2, 0), Some(NightCause::Restart)), (hm(23, 30), None), (hm(8, 0), None), (hm(1, 0), Some(NightCause::Restart))] {
        assert_eq!(House::usual(TUESDAY, at).cause(), cause, "restarted at {at}");
    }
    let early = NightClock { not_before: hm(20, 30), at_latest: hm(21, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(early), ..OwnNight::default() };
    let house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(22, 0));
    assert_eq!(house.at_night(), [NURSERY]);
}

#[test]
fn a_clock_set_back_neither_skips_nor_repeats_the_night() {
    let mut house = House::asleep(FRIDAY);
    house.comes(SATURDAY, hm(3, 0));
    house.now.local_minute = Some(SATURDAY * DAY + u32::from(hm(2, 0)));
    house.comes(SATURDAY, hm(8, 59));
    assert_eq!(house.at_night(), EVERYWHERE);
    house.pass(2);
    assert_eq!(house.at_night(), NOWHERE);
    house.now.local_minute = Some(SATURDAY * DAY + u32::from(hm(8, 0)));
    house.pass(90);
    assert_eq!(house.at_night(), NOWHERE, "the same morning once more");
}

#[test]
fn a_clock_set_forward_over_the_morning_ends_the_night() {
    let mut house = House::asleep(MONDAY);
    house.now.local_minute = Some(TUESDAY * DAY + u32::from(hm(12, 0)));
    house.pass(1);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_night_that_came_by_a_wrong_clock_ends_when_the_clock_is_right() {
    let afternoon = Some(MONDAY * DAY + u32::from(hm(14, 0)));
    let mut house = House::asleep(MONDAY);
    house.now.local_minute = afternoon;
    house.pass(1);
    assert_eq!(house.at_night(), NOWHERE);
    house.begins(NightScope::House);
    house.now.local_minute = afternoon;
    house.pass(1);
    assert_eq!(house.at_night(), EVERYWHERE, "one begun by hand stays");
}

#[test]
fn a_bedroom_put_out_by_its_key_brings_the_night_to_itself_and_its_own() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR, NURSERY]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL, CORRIDOR, BEDROOM]);
    house.goes_out_by_its_key(BEDROOM);
    house.pass(2);
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM, NURSERY]);
    assert_eq!((house.cause(), house.night.is_everywhere()), (None, false));
}

#[test]
fn a_bedroom_put_out_by_anything_else_stays_usual() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL, BEDROOM]);
    house.goes_out(&[BEDROOM]);
    house.pass(30);
    assert_eq!(house.at_night(), NOWHERE);
    house.lights(&[BEDROOM]);
    house.night.put_out_by_its_key((BEDROOM, true), house.now.mono_ms);
    house.night.moved_otherwise(BEDROOM);
    house.goes_out(&[BEDROOM]);
    house.pass(30);
    assert_eq!(house.at_night(), NOWHERE, "the key has lit it since");
    house.goes_out_by_its_key(HALL);
    house.lights(&[HALL]);
    house.pass(30);
    assert_eq!(house.at_night(), NOWHERE, "a room that goes with the house has no key of its own");
}

#[test]
fn a_room_nobody_saw_lit_counts_as_gone_out_when_its_lamps_went_out() {
    let mut house = House::usual(0, hm(22, 40));
    house.goes_out_unseen(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_bedroom_nobody_saw_lit_still_goes_dark_by_its_key() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[]))]), 0, hm(22, 40));
    house.lights(&[HALL]);
    house.night.put_out_by_its_key((BEDROOM, true), house.now.mono_ms);
    house.night.see((set(&[HALL, BEDROOM]), set(&[])), house.now.mono_ms);
    house.night.see((set(&[HALL]), set(&[])), house.now.mono_ms);
    house.pass(3);
    assert_eq!(house.at_night(), [BEDROOM]);
}

#[test]
fn the_key_of_a_dark_bedroom_counts_from_the_press() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL]);
    house.goes_out_by_its_key(BEDROOM);
    house.pass(3);
    assert_eq!(house.at_night(), [BEDROOM]);
}

#[test]
fn a_bedroom_goes_by_its_own_hours_and_the_rest_by_the_common_ones() {
    let clock = NightClock { not_before: hm(20, 0), at_latest: hm(21, 0), until_weekday: hm(6, 0), until_weekend: hm(10, 0) };
    let own = OwnNight { clock: Some(clock), dark_minutes: Some(5), ..OwnNight::default() };
    let mut house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(20, 0));
    house.lights(&[HALL, NURSERY]);
    house.goes_out_by_its_key(NURSERY);
    house.pass(4);
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), [NURSERY]);
    house.goes_out(&[HALL]);
    house.comes(TUESDAY, hm(1, 0));
    assert_eq!(house.at_night(), EVERYWHERE);
    house.comes(TUESDAY, hm(6, 0));
    assert_eq!(house.at_night(), [HALL, CORRIDOR, BEDROOM]);
    house.comes(TUESDAY, hm(7, 0));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn the_latest_hour_of_a_bedroom_waits_only_for_its_own_keys() {
    let clock = NightClock { at_latest: hm(23, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(clock), ..OwnNight::default() };
    let mut house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(20, 0));
    house.lights(&[NURSERY]);
    house.comes(MONDAY, hm(22, 50));
    house.touches(HALL);
    house.comes(MONDAY, hm(23, 0));
    assert_eq!(house.at_night(), [NURSERY]);
}

#[test]
fn a_key_of_the_bedroom_puts_its_latest_hour_off() {
    let clock = NightClock { at_latest: hm(23, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(clock), ..OwnNight::default() };
    let mut house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(20, 0));
    house.lights(&[NURSERY]);
    house.comes(MONDAY, hm(22, 50));
    house.touches(NURSERY);
    house.comes(MONDAY, hm(23, 49));
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!(house.at_night(), [NURSERY]);
}

#[test]
fn a_leader_takes_its_rooms_along_in_its_own_evening_after_a_late_good_morning() {
    let clock = NightClock { not_before: hm(20, 30), at_latest: hm(21, 0), until_weekday: hm(6, 0), until_weekend: hm(8, 0) };
    let own = OwnNight { clock: Some(clock), ..by_itself(&[CORRIDOR]) };
    let mut house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.comes(TUESDAY, hm(6, 30));
    house.ends(NightScope::House);
    assert_eq!(house.at_night(), NOWHERE);
    house.lights(&[HALL, NURSERY]);
    house.comes(TUESDAY, hm(20, 40));
    house.touches(NURSERY);
    house.goes_out_by_its_key(NURSERY);
    house.pass(3);
    assert_eq!(house.at_night(), [CORRIDOR, NURSERY]);
}

#[test]
fn an_hour_moved_after_a_night_was_ended_does_not_bring_it_back() {
    for (ended_on, at) in [(MONDAY, hm(23, 10)), (TUESDAY, hm(5, 0))] {
        let mut house = House::asleep(MONDAY);
        house.comes(ended_on, at);
        house.ends(NightScope::House);
        let clock = NightClock { not_before: hm(23, 0), ..NightClock::default() };
        house.follows(&rooms_of(&[]).with_night(NightSettings { clock, ..NightSettings::default() }));
        house.comes(TUESDAY, hm(6, 59));
        assert_eq!(house.at_night(), NOWHERE, "ended at {at}");
    }
}

#[test]
fn an_edit_at_the_edge_of_the_evening_leaves_it_a_new_one() {
    let mut house = House::asleep(MONDAY);
    house.comes(TUESDAY, hm(5, 0));
    house.ends(NightScope::House);
    house.comes(TUESDAY, hm(22, 29));
    house.lights(&[HALL]);
    house.follows(&rooms_of(&[]));
    house.pass(1);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn the_latest_hour_brings_the_night_the_next_evening_too() {
    let mut house = House::asleep(MONDAY);
    house.comes(TUESDAY, hm(22, 0));
    house.lights(&[HALL]);
    house.comes(WEDNESDAY, hm(0, 59));
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Late)));
}

#[test]
fn an_edit_of_the_rooms_neither_ends_a_night_nor_lengthens_it() {
    let mut house = House::usual(FRIDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.comes(SATURDAY, hm(8, 30));
    house.follows(&rooms_of(&[]));
    assert_eq!(house.night.view(house.now).house.until, Some(SATURDAY * DAY + u32::from(hm(9, 0))));
    house.pass(1);
    assert_eq!(house.at_night(), EVERYWHERE);
    let clock = NightClock { until_weekend: hm(8, 0), ..NightClock::default() };
    house.follows(&rooms_of(&[]).with_night(NightSettings { clock, ..NightSettings::default() }));
    house.pass(1);
    assert_eq!(house.at_night(), NOWHERE, "its morning is behind by the new hours");
}

#[test]
fn a_clock_set_back_before_the_evening_brings_the_night_in_its_time() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
    house.is_told(MONDAY, hm(22, 10));
    assert_eq!(house.at_night(), NOWHERE, "the bedroom got its night from the house");
    house.comes(MONDAY, hm(22, 29));
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(1);
    assert_eq!((house.at_night(), house.cause()), (EVERYWHERE.to_vec(), Some(NightCause::Dark)));
}

#[test]
fn a_bedroom_that_went_dark_by_itself_comes_back_too_when_the_clock_was_set_back() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL, BEDROOM]);
    house.goes_out_by_its_key(BEDROOM);
    house.pass(3);
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM]);
    house.is_told(MONDAY, hm(22, 0));
    assert_eq!((house.at_night(), house.night.told().usual_till_evening), (NOWHERE.to_vec(), 0));
    house.comes(MONDAY, hm(22, 30));
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM]);
}

#[test]
fn a_clock_set_back_starts_no_count_while_a_lamp_is_lit() {
    let mut house = House::asleep(MONDAY);
    house.lights(&[HALL]);
    house.is_told(MONDAY, hm(22, 0));
    house.comes(MONDAY, hm(23, 30));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_clock_set_back_starts_no_count_in_a_bedroom_put_out_otherwise_than_by_its_key() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(22, 40));
    house.lights(&[HALL, BEDROOM]);
    house.goes_out_by_its_key(BEDROOM);
    house.pass(3);
    house.lights(&[BEDROOM]);
    house.night.moved_otherwise(BEDROOM);
    house.goes_out(&[BEDROOM]);
    house.is_told(MONDAY, hm(22, 0));
    house.comes(MONDAY, hm(23, 30));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_room_ended_by_hand_stays_usual_at_the_latest_hour_of_a_night_begun_before_the_evening() {
    let mut house = House::usual(MONDAY, hm(22, 0));
    house.begins(NightScope::House);
    house.comes(MONDAY, hm(23, 0));
    house.ends(only(&[HALL]));
    house.lights(&[HALL]);
    house.comes(TUESDAY, hm(1, 30));
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM, NURSERY]);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_table_that_leaves_a_lit_room_out_starts_no_count() {
    let mut house = House::usual(MONDAY, hm(22, 40));
    house.lights(&[HALL]);
    house.night.only_these_were_lit(RoomSet::default());
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn the_morning_of_the_house_leaves_the_bedroom_and_its_own_at_night() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    assert_eq!(house.at_night(), EVERYWHERE);
    house.ends(NightScope::House);
    assert_eq!((house.at_night(), house.cause()), (vec![CORRIDOR, BEDROOM], None));
    house.ends(NightScope::RoomAndItsOwn(BEDROOM));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn the_morning_of_a_bedroom_keeps_the_corridor_that_somebody_else_leads() {
    let own = [(BEDROOM, by_itself(&[CORRIDOR])), (NURSERY, by_itself(&[CORRIDOR]))];
    let mut house = House::new(&rooms_of(&own), MONDAY, hm(23, 0));
    house.lights(&[HALL, BEDROOM, NURSERY]);
    house.goes_out_by_its_key(BEDROOM);
    house.pass(3);
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM], "from the first of the two");
    house.goes_out_by_its_key(NURSERY);
    house.pass(3);
    house.ends(NightScope::RoomAndItsOwn(BEDROOM));
    assert_eq!(house.at_night(), [CORRIDOR, NURSERY], "till the last of the two");
    house.ends(NightScope::RoomAndItsOwn(NURSERY));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn the_morning_of_a_bedroom_leaves_the_night_of_the_house() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.ends(NightScope::RoomAndItsOwn(BEDROOM));
    assert_eq!(house.at_night(), [HALL, CORRIDOR, NURSERY]);
    assert_eq!((house.cause(), house.night.is_everywhere()), (Some(NightCause::Screen), false));
}

#[test]
fn a_bedroom_within_morning_came_stays_usual_while_the_house_goes_dark_again() {
    let clock = NightClock { until_weekday: hm(6, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(clock), ..OwnNight::default() };
    let mut house = House::new(&rooms_of(&[(NURSERY, own)]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.comes(TUESDAY, hm(6, 0));
    house.lights(&[NURSERY]);
    house.goes_out(&[NURSERY]);
    house.pass(3);
    assert_eq!(house.at_night(), [HALL, CORRIDOR, BEDROOM]);
    house.comes(TUESDAY, hm(22, 40));
    house.begins(NightScope::House);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn rooms_named_one_by_one_turn_alone() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(23, 0));
    house.begins(only(&[BEDROOM]));
    assert_eq!(house.at_night(), [BEDROOM], "no led room comes along");
    house.begins(NightScope::House);
    house.ends(only(&[HALL, CORRIDOR]));
    assert_eq!((house.at_night(), house.cause()), (vec![BEDROOM, NURSERY], Some(NightCause::Screen)));
    house.ends(only(&[NURSERY]));
    assert_eq!((house.at_night(), house.cause()), (vec![BEDROOM], None), "no room that goes with the house is left");
}

#[test]
fn a_room_ended_alone_after_four_stays_usual_when_the_house_goes_dark() {
    let mut house = House::asleep(MONDAY);
    house.comes(TUESDAY, hm(5, 0));
    house.ends(only(&[HALL]));
    house.lights(&[CORRIDOR]);
    house.goes_out(&[CORRIDOR]);
    house.pass(3);
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM, NURSERY]);
    assert_eq!(RoomSet::from_mask(house.night.told().usual_till_evening), set(&[HALL]));
    house.comes(TUESDAY, hm(22, 30));
    assert_eq!(house.night.told().usual_till_evening, 0);
}

#[test]
fn a_room_ended_alone_before_four_returns_with_the_last_lamp() {
    let mut house = House::asleep(MONDAY);
    house.lights(&[HALL]);
    house.ends(only(&[HALL]));
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM, NURSERY]);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_room_added_at_night_is_at_night_and_a_deleted_one_is_gone() {
    let rooms = rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]);
    let mut house = House::new(&rooms, MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    let fewer = rooms.without(CORRIDOR, &RoomLamps::default());
    house.follows(&fewer);
    assert_eq!(house.at_night(), [HALL, BEDROOM, NURSERY]);
    house.follows(&rooms);
    assert_eq!(house.at_night(), EVERYWHERE);
    house.comes(TUESDAY, hm(7, 0));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn changed_hours_move_the_end_of_a_running_night() {
    for (until, still) in [(hm(6, 30), false), (hm(8, 0), true)] {
        let mut house = House::asleep(MONDAY);
        let clock = NightClock { until_weekday: until, ..NightClock::default() };
        let changed = rooms_of(&[]).with_night(NightSettings { clock, ..NightSettings::default() });
        house.follows(&changed);
        house.comes(TUESDAY, hm(7, 30));
        assert_eq!(!house.at_night().is_empty(), still, "until {until}");
    }
}

#[test]
fn a_house_without_rooms_has_no_night_of_its_own() {
    let mut house = House::new(&Rooms::default(), MONDAY, hm(22, 0));
    house.comes(TUESDAY, hm(3, 0));
    assert!(!house.night.is_everywhere());
    house.begins(NightScope::House);
    assert_eq!((house.night.is_everywhere(), house.cause()), (false, None));
    house.follows(&rooms_of(&[]));
    assert_eq!(house.at_night(), NOWHERE);
    house.begins(NightScope::House);
    house.follows(&Rooms::default());
    house.follows(&rooms_of(&[]));
    assert_eq!(house.at_night(), NOWHERE, "it went with the last room");
}

#[test]
fn a_first_room_made_after_the_latest_hour_is_not_at_night() {
    let mut night = Night::new(NightPlan::of(&Rooms::default()), 0);
    night.starts_without_rooms();
    let mut house = House { night, lit: RoomSet::default(), now: Now { mono_ms: 0, local_minute: Some(TUESDAY * DAY + u32::from(hm(1, 30))) } };
    house.follows(&rooms_of(&[]));
    house.pass(1);
    assert_eq!(house.at_night(), NOWHERE);
}

fn without_rooms_since_yesterday() -> House {
    let mut night = Night::new(NightPlan::of(&Rooms::default()), 0);
    night.starts_without_rooms();
    House { night, lit: RoomSet::default(), now: Now { mono_ms: A_DAY_MS, local_minute: Some(TUESDAY * DAY + u32::from(hm(1, 30))) } }
}

#[test]
fn the_first_room_made_at_night_waits_for_the_evening_however_long_the_controller_had_run() {
    let mut house = without_rooms_since_yesterday();
    house.follows(&rooms_of(&[(BEDROOM, by_itself(&[]))]));
    house.comes(TUESDAY, hm(6, 59));
    assert_eq!(house.at_night(), NOWHERE);
    house.comes(WEDNESDAY, hm(0, 59));
    assert_eq!(house.at_night(), NOWHERE);
    house.comes(WEDNESDAY, hm(1, 0));
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_room_made_at_night_after_the_last_one_was_deleted_waits_for_the_evening_too() {
    let mut house = House::usual(MONDAY, hm(12, 0));
    house.follows(&Rooms::default());
    house.now = Now { mono_ms: house.now.mono_ms + A_DAY_MS, local_minute: Some(TUESDAY * DAY + u32::from(hm(1, 30))) };
    house.follows(&rooms_of(&[]));
    house.comes(TUESDAY, hm(6, 59));
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_first_room_put_out_at_night_is_at_night_after_its_dark_minutes() {
    let mut house = without_rooms_since_yesterday();
    house.follows(&rooms_of(&[]));
    house.pass(1);
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.cause(), Some(NightCause::Dark));
}

#[test]
fn a_clock_that_names_an_unknown_night_is_news_and_the_minutes_after_it_are_not() {
    let mut night = Night::new(NightPlan::of(&rooms_of(&[])), 0);
    let at = |mono_ms, local_minute| Now { mono_ms, local_minute };
    let unknown = night.report(at(0, None));
    let noon = MONDAY * DAY + u32::from(hm(12, 0));
    night.on_time(at(1, Some(noon)));
    let known = night.report(at(1, Some(noon)));
    assert!(!unknown.says_the_same(&known), "{known:?}");
    night.on_time(at(2, Some(noon + 1)));
    assert!(known.says_the_same(&night.report(at(2, Some(noon + 1)))));
}

#[test]
fn news_names_the_rooms_at_night_and_the_ones_awake() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    house.begins(only(&[HALL, BEDROOM]));
    let news = house.night.report(house.now).news();
    let (rooms, awake) = (set(&[HALL, BEDROOM]).mask(), set(&[CORRIDOR, NURSERY]).mask());
    assert_eq!(news, NightChangedEvent { rooms, everywhere: false, awake, found: 0 });
    house.begins(NightScope::House);
    let news = house.night.report(house.now).news();
    assert_eq!(news, NightChangedEvent { rooms: set(&EVERYWHERE).mask(), everywhere: true, awake: 0, found: 0 });
}

#[test]
fn a_night_is_found_after_a_restart_and_begun_anew_once_it_was_ended() {
    let mut house = House::usual(TUESDAY, hm(2, 0));
    assert_eq!(house.found(), EVERYWHERE);
    house.ends(only(&[HALL]));
    assert_eq!(house.found(), [CORRIDOR, BEDROOM, NURSERY]);
    house.begins(only(&[HALL]));
    assert_eq!(house.found(), [CORRIDOR, BEDROOM, NURSERY], "the hall went to sleep before our eyes");
    house.comes(TUESDAY, hm(7, 0));
    assert_eq!(house.found(), NOWHERE);
    house.comes(TUESDAY, hm(23, 0));
    house.begins(NightScope::House);
    assert_eq!((house.at_night(), house.found()), (EVERYWHERE.to_vec(), NOWHERE.to_vec()));
}

#[test]
fn a_controller_finds_the_night_of_the_first_answer_and_hears_the_later_ones_begin() {
    let now = Now { mono_ms: 5_000, local_minute: Some(TUESDAY * DAY + u32::from(hm(2, 0))) };
    let started = || House { night: Night::new(NightPlan::of(&rooms_of(&[])), 0), lit: RoomSet::default(), now };
    let (told, awake) = (House::asleep(MONDAY).night.told(), House::usual(MONDAY, hm(12, 0)).night.told());
    let mut standby = started();
    standby.night.hear(&awake, now);
    standby.night.hear(&told, now);
    assert_eq!((standby.at_night(), standby.found()), (EVERYWHERE.to_vec(), NOWHERE.to_vec()));
    let mut restarted = started();
    restarted.night.hear(&told, now);
    assert_eq!(restarted.found(), EVERYWHERE);
    let mut returned = started();
    returned.begins(only(&[HALL]));
    returned.night.find(&told, now);
    assert_eq!((returned.at_night(), returned.found()), (EVERYWHERE.to_vec(), vec![CORRIDOR, BEDROOM, NURSERY]));
    returned.night.hear(&awake, now);
    returned.night.hear(&told, now);
    assert_eq!(returned.found(), NOWHERE);
}

#[test]
fn a_house_everybody_left_is_left_for_the_other_controller_unless_it_heard_a_key_itself() {
    let mut first = House::usual(MONDAY, hm(12, 0));
    let awake = first.night.told();
    first.night.leave_the_house(true);
    let told = first.night.told();
    assert_eq!((awake.is_left, told.is_left), (false, true));
    let mut listens = House::usual(MONDAY, hm(12, 0));
    listens.night.leave_the_house(false);
    listens.night.hear(&told, listens.now);
    assert!(listens.night.is_the_house_left(), "the one that leads knows better");
    let mut returned = House::usual(MONDAY, hm(12, 0));
    returned.night.find(&told, returned.now);
    assert!(returned.night.is_the_house_left());
    let mut pressed = House::usual(MONDAY, hm(12, 0));
    pressed.night.leave_the_house(false);
    pressed.night.find(&told, pressed.now);
    assert!(!pressed.night.is_the_house_left(), "a key was pressed while it asked");
}

#[test]
fn a_room_made_in_the_night_of_the_house_is_found_at_night() {
    let rooms = rooms_of(&[]);
    let mut house = House::new(&rooms.without(CORRIDOR, &RoomLamps::default()), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.follows(&rooms);
    assert_eq!((house.at_night(), house.found()), (EVERYWHERE.to_vec(), vec![CORRIDOR]));
    house.follows(&rooms.without(CORRIDOR, &RoomLamps::default()));
    assert_eq!(house.found(), NOWHERE);
}

#[test]
fn a_night_the_peer_began_is_not_taken_for_one_that_came_by_itself() {
    let mut first = House::asleep(MONDAY);
    let nowhere = House::usual(MONDAY, hm(12, 0)).night.told();
    first.ends(NightScope::House);
    first.begins(NightScope::House);
    let mut second = House::asleep(MONDAY);
    second.night.end(NightScope::House, NightCause::Screen, second.now);
    let mut third = House::asleep(MONDAY);
    third.night.hear(&nowhere, third.now);
    third.now.local_minute = Some(TUESDAY * DAY + u32::from(hm(21, 30)));
    third.night.hear(&first.night.told(), third.now);
    third.pass(1);
    assert_eq!(third.at_night(), EVERYWHERE);
    second.night.hear(&first.night.told(), second.now);
    let view = second.night.view(second.now);
    assert_eq!((view.house.begun.is_some(), view.house_ended), (true, None));
}

#[test]
fn the_other_controller_goes_on_with_the_night_it_was_told_of() {
    let rooms = rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]);
    let mut first = House::new(&rooms, MONDAY, hm(23, 0));
    first.begins(NightScope::House);
    first.ends(only(&[HALL]));
    let mut second = House { night: Night::new(NightPlan::of(&rooms), 0), lit: RoomSet::default(), now: first.now };
    second.night.hear(&first.night.told(), second.now);
    assert_eq!((second.night.told(), second.at_night()), (first.night.told(), vec![CORRIDOR, BEDROOM, NURSERY]));
    assert_eq!(second.cause(), Some(NightCause::OtherController));
    second.pass(180);
    assert_eq!(second.at_night(), [CORRIDOR, BEDROOM, NURSERY], "it does not begin anew at the latest hour");
    second.comes(TUESDAY, hm(7, 0));
    assert_eq!(second.at_night(), NOWHERE);
}

#[test]
fn the_other_controller_keeps_a_night_that_was_ended_by_hand() {
    for (at, comes_back) in [(hm(2, 0), true), (hm(5, 0), false)] {
        let mut first = House::asleep(MONDAY);
        first.comes(TUESDAY, at);
        first.ends(NightScope::House);
        let mut second = House { night: Night::new(NightPlan::of(&rooms_of(&[])), 0), lit: RoomSet::default(), now: first.now };
        second.night.hear(&first.night.told(), second.now);
        second.pass(30);
        assert_eq!(second.at_night(), NOWHERE, "ended at {at}");
        second.lights(&[HALL]);
        second.goes_out(&[HALL]);
        second.pass(3);
        assert_eq!(!second.at_night().is_empty(), comes_back, "ended at {at}");
    }
}

#[test]
fn a_view_says_since_when_until_when_and_when_it_comes() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[CORRIDOR]))]), MONDAY, hm(22, 50));
    let minute = |day: u32, at: u16| Some(day * DAY + u32::from(at));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(1);
    let waits = house.night.view(house.now);
    assert_eq!((waits.house.dark_since, waits.house.comes_at), (minute(MONDAY, hm(22, 50)), minute(MONDAY, hm(22, 53))));
    assert_eq!((waits.house.begun, waits.is_everywhere), (None, false));
    house.pass(2);
    let night = house.night.view(house.now);
    let begun = Some(Turned { at: minute(MONDAY, hm(22, 53)), by: NightCause::Dark });
    assert_eq!((night.house.begun, night.house.until, night.house.comes_at), (begun, minute(TUESDAY, hm(7, 0)), None));
    assert!(night.rooms.iter().all(|(_, room)| room.begun == begun && room.until == minute(TUESDAY, hm(7, 0))));
}

#[test]
fn a_view_tells_the_return_of_the_night_only_where_a_room_is_to_return() {
    let comes_at = |ended: u16| {
        let mut house = House::asleep(MONDAY);
        house.comes(TUESDAY, ended);
        house.lights(&[HALL, CORRIDOR]);
        house.ends(only(&[HALL]));
        house.goes_out(&[HALL, CORRIDOR]);
        house.pass(1);
        house.night.view(house.now).house.comes_at
    };
    assert_eq!(comes_at(hm(2, 0)), Some(TUESDAY * DAY + u32::from(hm(2, 3))));
    assert_eq!(comes_at(hm(5, 0)), None, "the hall keeps the usual light until the evening");
}

#[test]
fn a_room_that_was_awake_since_the_morning_tells_its_night_within_the_hour_before_the_evening() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[]))]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    let bedroom = |house: &House| house.night.view(house.now).rooms.iter().find(|(id, _)| *id == BEDROOM).map(|(_, room)| *room).expect("the bedroom");
    house.comes(TUESDAY, hm(6, 59));
    house.lights(&[BEDROOM]);
    house.pass(1);
    assert!(!bedroom(&house).is_over, "the morning ended it, and nobody took it back");
    house.comes(TUESDAY, hm(22, 10));
    house.goes_out_by_its_key(BEDROOM);
    house.pass(1);
    let evening = TUESDAY * DAY + u32::from(hm(22, 30));
    assert_eq!((bedroom(&house).comes_at, bedroom(&house).is_over), (Some(evening), false));
    house.comes(TUESDAY, hm(22, 30));
    assert!(house.at_night().contains(&BEDROOM));
}

#[test]
fn a_house_ended_late_is_over_until_the_morning_and_tells_its_night_the_next_evening() {
    let mut house = House::asleep(MONDAY);
    house.comes(TUESDAY, hm(5, 0));
    house.ends(NightScope::House);
    let over = |house: &House| {
        let view = house.night.view(house.now);
        (view.house.is_over, view.rooms.iter().all(|(_, room)| room.is_over))
    };
    assert_eq!(over(&house), (true, true));
    house.comes(TUESDAY, hm(6, 59));
    assert_eq!(over(&house), (true, true));
    house.pass(1);
    assert_eq!(over(&house), (false, false));
    house.comes(TUESDAY, hm(22, 10));
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    assert_eq!(house.night.view(house.now).house.comes_at, None, "it is not read yet");
    house.pass(1);
    assert_eq!(house.night.view(house.now).house.comes_at, Some(TUESDAY * DAY + u32::from(hm(22, 30))));
}

#[test]
fn a_house_ended_late_tells_no_return_though_a_room_by_itself_may_still_fall_asleep() {
    let mut house = House::new(&rooms_of(&[(BEDROOM, by_itself(&[]))]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.comes(TUESDAY, hm(2, 0));
    house.ends(only(&[BEDROOM]));
    house.comes(TUESDAY, hm(5, 0));
    house.ends(NightScope::House);
    house.lights(&[HALL, BEDROOM]);
    house.goes_out_by_its_key(BEDROOM);
    house.goes_out(&[HALL]);
    house.pass(1);
    let view = house.night.view(house.now);
    let (_, bedroom) = view.rooms.iter().find(|(id, _)| *id == BEDROOM).expect("the bedroom");
    assert_eq!((view.house.comes_at, view.house.latest_at, view.house.is_over), (None, None, true));
    assert_eq!((bedroom.comes_at, bedroom.is_over), (Some(TUESDAY * DAY + u32::from(hm(5, 3))), false));
}

#[test]
fn a_room_is_over_only_until_the_morning_of_the_hours_it_lives_by() {
    let late = NightClock { until_weekday: hm(10, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(late), ..by_itself(&[]) };
    let mut house = House::new(&rooms_of(&[(BEDROOM, own)]), MONDAY, hm(23, 0));
    house.begins(NightScope::House);
    house.comes(TUESDAY, hm(5, 0));
    house.ends(NightScope::House);
    let is_over = |house: &House| house.night.view(house.now).rooms.iter().any(|(id, room)| *id == HALL && room.is_over);
    assert!(is_over(&house));
    house.comes(TUESDAY, hm(8, 0));
    assert_eq!((house.at_night(), is_over(&house)), (vec![BEDROOM], false));
}

#[test]
fn a_view_tells_the_latest_hour_only_while_it_can_bring_the_night() {
    let latest_at = |house: &House| house.night.view(house.now).house.latest_at;
    let at = |hour: u16, minute: u16| Some(TUESDAY * DAY + u32::from(hm(hour, minute)));
    let mut house = House::usual(MONDAY, hm(13, 0));
    assert_eq!(latest_at(&house), at(1, 0));
    house.begins(NightScope::House);
    assert_eq!(latest_at(&house), None, "every room is at night");
    house.pass(60);
    house.ends(NightScope::House);
    assert_eq!(latest_at(&house), at(1, 0), "what ended before the evening does not hold it up");
    house.comes(TUESDAY, hm(0, 50));
    house.touches(HALL);
    assert_eq!(latest_at(&house), at(1, 50));
    house.comes(TUESDAY, hm(1, 49));
    assert_eq!((latest_at(&house), house.at_night()), (at(1, 50), NOWHERE.to_vec()));
    house.pass(1);
    assert_eq!(house.at_night(), EVERYWHERE);
    house.ends(NightScope::House);
    assert_eq!(latest_at(&house), None, "only the last lamp brings back a night that was ended");
}

#[test]
fn a_view_promises_no_night_past_the_morning() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    house.lights(&[HALL]);
    for hour in 1..=6 {
        house.comes(TUESDAY, hm(hour, 0) - 30);
        house.touches(HALL);
        house.comes(TUESDAY, hm(hour, 0));
        house.touches(HALL);
    }
    house.comes(TUESDAY, hm(6, 57));
    house.goes_out(&[HALL]);
    house.night.on_time(house.now);
    let view = house.night.view(house.now).house;
    assert_eq!((view.dark_since.is_some(), view.comes_at, view.latest_at), (true, None, None));
    assert_eq!(house.at_night(), NOWHERE);
    house.pass(3);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_room_ended_in_a_house_put_to_the_night_before_the_evening_is_promised_no_latest_hour() {
    let mut house = House::usual(MONDAY, hm(22, 0));
    house.begins(NightScope::House);
    house.ends(only(&[HALL]));
    assert_eq!(house.night.view(house.now).house.latest_at, None);
    house.comes(TUESDAY, hm(1, 30));
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM, NURSERY]);
}

#[test]
fn a_led_room_is_at_night_until_the_later_of_the_house_and_its_leader() {
    let late = NightClock { until_weekday: hm(8, 0), ..NightClock::default() };
    let own = OwnNight { clock: Some(late), ..by_itself(&[CORRIDOR]) };
    let mut house = House::new(&rooms_of(&[(BEDROOM, own)]), MONDAY, hm(23, 0));
    let until = |house: &House| house.night.view(house.now).rooms.iter().find(|(id, _)| *id == CORRIDOR).and_then(|(_, room)| room.until);
    house.begins(NightScope::House);
    assert_eq!(until(&house), Some(TUESDAY * DAY + u32::from(hm(8, 0))));
    house.comes(TUESDAY, hm(7, 0));
    assert_eq!(house.at_night(), [CORRIDOR, BEDROOM]);
    house.comes(TUESDAY, hm(8, 0));
    assert_eq!(house.at_night(), NOWHERE);
    assert_eq!(until(&house), Some(WEDNESDAY * DAY + u32::from(hm(7, 0))));
}

#[test]
fn hours_out_of_order_are_refused_by_the_field_that_is_wrong() {
    let of = |not_before, at_latest, until_weekday, until_weekend| NightClock { not_before, at_latest, until_weekday, until_weekend };
    let taken = [
        NightClock::default(),
        of(hm(22, 0), hm(23, 59), hm(7, 0), hm(9, 0)),
        of(hm(0, 30), hm(2, 0), hm(7, 0), hm(9, 0)),
        of(hm(8, 0), hm(9, 0), hm(16, 0), hm(17, 0)),
        of(hm(22, 0), hm(22, 0), hm(7, 0), hm(7, 0)),
    ];
    assert!(taken.iter().all(|clock| clock.check().is_ok()));
    let refused = [
        (of(1440, 60, 420, 540), "not_before"),
        (of(1350, 1440, 420, 540), "at_latest"),
        (of(1350, 60, 1440, 540), "until_weekday"),
        (of(1350, 60, 420, 1440), "until_weekend"),
        (of(hm(22, 0), hm(1, 0), hm(22, 0), hm(9, 0)), "until_weekday"),
        (of(hm(22, 0), hm(1, 0), hm(7, 0), hm(22, 0)), "until_weekend"),
        (of(hm(22, 0), hm(1, 0), hm(7, 0), hm(23, 0)), "until_weekend"),
        (of(hm(22, 0), hm(7, 0), hm(7, 0), hm(9, 0)), "at_latest"),
        (of(hm(22, 0), hm(21, 0), hm(7, 0), hm(9, 0)), "at_latest"),
    ];
    for (clock, field) in refused {
        assert_eq!(clock.check(), Err(field), "{clock:?}");
    }
    let minutes = |dark_minutes, quiet_minutes| NightSettings { dark_minutes, quiet_minutes, ..NightSettings::default() }.check();
    assert_eq!([minutes(1, 10), minutes(30, 240)], [Ok(()); 2]);
    assert_eq!([minutes(0, 60), minutes(31, 60)], [Err("dark_minutes"); 2]);
    assert_eq!([minutes(3, 9), minutes(3, 241)], [Err("quiet_minutes"); 2]);
}

#[test]
fn a_master_begins_the_night_of_the_house_in_its_evening_alone_and_takes_it_back_whole() {
    let mut house = House::usual(MONDAY, hm(22, 29));
    assert!(house.begins_by_a_master(NightScope::House).is_nothing());
    house.pass(1);
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    let begun = house.begins_by_a_master(NightScope::House);
    assert_eq!(begun, Begun { house: true, rooms: set(&EVERYWHERE) });
    assert!(house.begins_by_a_master(NightScope::House).is_nothing(), "it is night already");
    house.takes_back(begun);
    assert_eq!((house.at_night(), house.night.is_the_house_at_night()), (NOWHERE.to_vec(), false));
    house.pass(30);
    assert_eq!(house.at_night(), NOWHERE, "a night taken back waits for another going out");
    house.lights(&[HALL]);
    house.goes_out(&[HALL]);
    house.pass(3);
    assert_eq!(house.at_night(), EVERYWHERE);
}

#[test]
fn a_night_a_master_took_back_after_four_does_not_return_before_the_evening() {
    let mut house = House::asleep(MONDAY);
    house.lights(&[HALL]);
    house.ends(NightScope::House);
    house.comes(TUESDAY, hm(5, 0));
    let begun = house.begins_by_a_master(NightScope::House);
    assert!(begun.house, "the night may still begin");
    house.takes_back(begun);
    house.goes_out(&[HALL]);
    house.pass(30);
    assert_eq!(house.at_night(), NOWHERE);
}

#[test]
fn a_master_takes_back_only_the_night_it_began() {
    let mut house = House::usual(MONDAY, hm(23, 0));
    house.begins(only(&[HALL]));
    let begun = house.begins_by_a_master(only(&[HALL, BEDROOM]));
    assert_eq!(begun, Begun { house: false, rooms: set(&[BEDROOM]) });
    house.takes_back(begun);
    assert_eq!(house.at_night(), [HALL]);
}

#[test]
fn a_master_begins_the_night_in_each_room_by_the_evening_that_room_goes_by() {
    let clock = |not_before| Some(NightClock { not_before, at_latest: hm(23, 50), ..NightClock::default() });
    let (early, late) = (OwnNight { clock: clock(hm(20, 0)), ..by_itself(&[CORRIDOR]) }, OwnNight { clock: clock(hm(23, 0)), ..OwnNight::default() });
    let rooms = rooms_of(&[(NURSERY, early), (BEDROOM, late)]);
    for (at, expected) in [(hm(19, 0), &[][..]), (hm(21, 0), &[CORRIDOR, NURSERY][..]), (hm(22, 40), &[HALL, CORRIDOR, NURSERY][..]), (hm(23, 10), &EVERYWHERE[..])] {
        let mut house = House::new(&rooms, MONDAY, at);
        house.begins_by_a_master(only(&EVERYWHERE));
        assert_eq!(house.at_night(), expected, "at {at}");
    }
}
