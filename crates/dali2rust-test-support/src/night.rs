use std::sync::{Arc, Mutex, MutexGuard};

use dali2rust_contracts::msg::NightScope;
use dali2rust_domain::rooms::masters::{Master, MasterLightReadPort, MasterRow, MasterTarget, LitMaster, FIRST_MASTER_ID};
use dali2rust_domain::rooms::night::{Night, NightCause, NightPlan, NightReadPort, NightReport, Now};
use dali2rust_domain::rooms::sensors::RoomSensor;
use dali2rust_domain::rooms::{Room, RoomLamps, RoomTarget, Rooms, RoomsReadPort, RoomsTable, RoomsTrouble, FIRST_ROOM_ID};

pub const ELEVEN_IN_THE_EVENING: u32 = 1_380;

const NO_CLOCK_YET: Now = Now { mono_ms: 0, local_minute: None };

struct Held {
    table: Arc<RoomsTable>,
    night: Night,
    now: Now,
    lit: Vec<LitMaster>,
    light_was_asked: u32,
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
        Self(Mutex::new(Held { table, night, now: NO_CLOCK_YET, lit: Vec::new(), light_was_asked: 0 }))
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

    pub fn masters_are(&self, told: &[(&str, Option<bool>)]) {
        let hall = rooms_named(&["Hall"]);
        let with = |rooms: Rooms, (id, (name, _)): (u8, &(&str, Option<bool>))| {
            let master = Master { rows: vec![MasterRow::of(MasterTarget::Room(FIRST_ROOM_ID))], ..Master::named(name) };
            rooms.with_master(id, master, &RoomLamps::default()).expect("a master")
        };
        let rooms = (FIRST_MASTER_ID..).zip(told).fold(hall, with);
        let mut held = self.held();
        held.night.follow(NightPlan::of(&rooms), 0);
        held.table = Arc::new(RoomsTable { rooms, trouble: None });
        held.lit = (FIRST_MASTER_ID..).zip(told.iter().map(|(_, is_lit)| *is_lit)).collect();
    }

    pub fn masters_are_lit(&self, told: &[Option<bool>]) {
        self.held().lit = (FIRST_MASTER_ID..).zip(told.iter().copied()).collect();
    }

    #[must_use]
    pub fn light_was_asked(&self) -> u32 {
        self.held().light_was_asked
    }

    pub fn master_leads_a_channel(&self, number: u8) {
        let master = Master { rows: vec![MasterRow::of(MasterTarget::Light(RoomTarget::Channel(number)))], ..Master::named("Channel") };
        let rooms = rooms_named(&["Hall"]).with_master(FIRST_MASTER_ID, master, &RoomLamps::default()).expect("a master");
        let mut held = self.held();
        held.table = Arc::new(RoomsTable { rooms, trouble: None });
        held.lit = vec![(FIRST_MASTER_ID, Some(false))];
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

impl MasterLightReadPort for HeldNight {
    fn lit_masters(&self) -> Vec<LitMaster> {
        let mut held = self.held();
        held.light_was_asked += 1;
        held.lit.clone()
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
