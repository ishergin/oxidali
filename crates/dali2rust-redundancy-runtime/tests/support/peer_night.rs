use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_contracts::msg::{BusCommandPayload, NightAdoptCommand, NightMarks, NightScope};
use dali2rust_domain::rooms::night::{Night, NightCause, NightPlan, NightReadPort, NightReport, Now};
use dali2rust_domain::rooms::{Room, RoomLamps, Rooms};
use dali2rust_views::http::night_state::night_told;

const ELEVEN_IN_THE_EVENING: u32 = 1_380;
const NOW: Now = Now { mono_ms: 0, local_minute: Some(ELEVEN_IN_THE_EVENING) };
const ROOMS: u8 = 3;

pub struct NightHere {
    night: Mutex<Night>,
    waits: AtomicBool,
    pub asked: Mutex<u32>,
}

fn just_started() -> Night {
    let with = |rooms: Rooms, id: u8| rooms.with(id, Room::named(&format!("Room {id}")), &RoomLamps::default()).expect("a room");
    Night::new(NightPlan::of(&(1..=ROOMS).fold(Rooms::default(), with)), 0)
}

impl Default for NightHere {
    fn default() -> Self {
        let mut night = just_started();
        night.on_time(NOW);
        Self { night: Mutex::new(night), waits: AtomicBool::default(), asked: Mutex::default() }
    }
}

impl NightHere {
    pub fn begins(&self, scope: NightScope) {
        self.night.lock().expect("night").begin(scope, NightCause::Screen, NOW);
    }

    pub fn ends(&self, scope: NightScope) {
        self.night.lock().expect("night").end(scope, NightCause::Screen, NOW);
    }

    pub fn restarts(&self) {
        *self.night.lock().expect("night") = just_started();
    }

    pub fn waits(&self) {
        self.waits.store(true, Ordering::Relaxed);
    }

    pub fn is_in(&self) -> NightMarks {
        self.night().told.begun
    }

    pub fn told(&self) -> Vec<u8> {
        *self.asked.lock().expect("asked") += 1;
        serde_json::to_vec(&night_told(self)).expect("the night")
    }

    pub fn hears(&self, command: &BusCommandPayload, leads: bool) {
        let BusCommandPayload::NightAdoptCommand(told) = command else { panic!("not for the night: {command:?}") };
        self.night.lock().expect("night").hear(told, NOW);
        if leads {
            self.peer_was_asked();
        }
    }

    pub fn told_here(&self) -> NightAdoptCommand {
        self.night().told.clone()
    }
}

impl NightReadPort for NightHere {
    fn night(&self) -> Arc<NightReport> {
        Arc::new(self.night.lock().expect("night").report(NOW))
    }

    fn waits_for_the_peer(&self) -> bool {
        self.waits.load(Ordering::Relaxed)
    }

    fn peer_was_asked(&self) {
        self.waits.store(false, Ordering::Relaxed);
    }
}
