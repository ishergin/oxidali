use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_contracts::msg::{BusCommandPayload, NightAdoptCommand, NightMarks, NightScope};
use dali2rust_domain::rooms::night::{NightCause, NightReadPort, NightReport, Now};
use dali2rust_test_support::night::ELEVEN_IN_THE_EVENING;
use dali2rust_test_support::HeldNight;
use dali2rust_views::http::night_state::night_told;

const ROOMS: [&str; 3] = ["Hall", "Bedroom", "Bathroom"];

pub struct NightHere {
    held: Mutex<Arc<HeldNight>>,
    waits: AtomicBool,
    pub asked: Mutex<u32>,
}

impl Default for NightHere {
    fn default() -> Self {
        Self { held: Mutex::new(Arc::new(HeldNight::in_the_evening(&ROOMS))), waits: AtomicBool::default(), asked: Mutex::default() }
    }
}

impl NightHere {
    fn held(&self) -> Arc<HeldNight> {
        Arc::clone(&self.held.lock().expect("night"))
    }

    pub fn begins(&self, scope: NightScope) {
        self.held().turned(true, scope, NightCause::Screen);
    }

    pub fn ends(&self, scope: NightScope) {
        self.held().turned(false, scope, NightCause::Screen);
    }

    pub fn restarts(&self) {
        *self.held.lock().expect("night") = Arc::new(HeldNight::just_started(&ROOMS));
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
        self.held().change(|night, now| night.hear(told, Now { local_minute: Some(ELEVEN_IN_THE_EVENING), ..now }));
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
        self.held().night()
    }

    fn waits_for_the_peer(&self) -> bool {
        self.waits.load(Ordering::Relaxed)
    }

    fn peer_was_asked(&self) {
        self.waits.store(false, Ordering::Relaxed);
    }
}
