use std::sync::{Arc, Mutex, MutexGuard};

use dali2rust_contracts::msg::NightScope;
use dali2rust_domain::rooms::night::{Night, NightCause, NightPlan, NightReadPort, NightReport, Now};
use dali2rust_domain::rooms::sensors::RoomSensor;
use dali2rust_domain::rooms::{Room, RoomLamps, Rooms, RoomsReadPort, RoomsTable, RoomsTrouble, FIRST_ROOM_ID};

pub const ELEVEN_IN_THE_EVENING: u32 = 1_380;

const NO_CLOCK_YET: Now = Now { mono_ms: 0, local_minute: None };

struct Held {
    table: Arc<RoomsTable>,
    night: Night,
    now: Now,
}

pub struct HeldNight(Mutex<Held>);

fn rooms_named(names: &[&str]) -> Rooms {
    let with = |rooms: Rooms, (id, name): (u8, &&str)| rooms.with(id, Room::named(name), &RoomLamps::default()).expect("a room");
    (FIRST_ROOM_ID..).zip(names).fold(Rooms::default(), with)
}

impl HeldNight {
    #[must_use]
    pub fn just_started(names: &[&str]) -> Self {
        let rooms = rooms_named(names);
        let night = Night::new(NightPlan::of(&rooms), 0);
        let table = Arc::new(RoomsTable { rooms, trouble: None });
        Self(Mutex::new(Held { table, night, now: NO_CLOCK_YET }))
    }

    #[must_use]
    pub fn in_the_evening(names: &[&str]) -> Self {
        let night = Self::just_started(names);
        night.clock_says(ELEVEN_IN_THE_EVENING);
        night
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().expect("night")
    }

    pub fn clock_says(&self, local_minute: u32) {
        let mut held = self.held();
        held.now.local_minute = Some(local_minute);
        let now = held.now;
        held.night.on_time(now);
        if held.table.rooms.held().is_empty() {
            held.night.starts_without_rooms();
        }
    }

    pub fn rooms_are(&self, names: &[&str]) {
        let mut held = self.held();
        let rooms = rooms_named(names);
        held.night.follow(NightPlan::of(&rooms), 0);
        held.table = Arc::new(RoomsTable { rooms, trouble: None });
    }

    pub fn room_listens_to(&self, sensors: Vec<RoomSensor>) {
        let room = Room::named("Hall").sensed_by(sensors, None);
        let rooms = Rooms::default().with(FIRST_ROOM_ID, room, &RoomLamps::default()).expect("a room");
        self.held().table = Arc::new(RoomsTable { rooms, trouble: None });
    }

    pub fn rooms_are_lost(&self, trouble: RoomsTrouble) {
        self.rooms_are(&[]);
        self.held().table = Arc::new(RoomsTable { rooms: Rooms::default(), trouble: Some(trouble) });
    }

    pub fn turned(&self, begins: bool, scope: NightScope, by: NightCause) {
        let mut held = self.held();
        let now = held.now;
        if begins { held.night.begin(scope, by, now) } else { held.night.end(scope, by, now) }
    }

    pub fn change(&self, change: impl FnOnce(&mut Night, Now)) {
        let mut held = self.held();
        let now = held.now;
        change(&mut held.night, now);
    }
}

impl Default for HeldNight {
    fn default() -> Self {
        Self::in_the_evening(&[])
    }
}

impl RoomsReadPort for HeldNight {
    fn rooms_table(&self) -> Arc<RoomsTable> {
        Arc::clone(&self.held().table)
    }

    fn is_choosing_a_key(&self) -> bool {
        false
    }
}

impl NightReadPort for HeldNight {
    fn night(&self) -> Arc<NightReport> {
        let held = self.held();
        Arc::new(held.night.report(held.now))
    }

    fn waits_for_the_peer(&self) -> bool {
        false
    }

    fn peer_was_asked(&self) {}
}
