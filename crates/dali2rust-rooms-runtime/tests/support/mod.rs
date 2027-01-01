use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_bus::{BusId, CorrelationIdAllocator};
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordRef, KeyAddress, KeyRoom};
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::sensors::SunReadPort;
use dali2rust_domain::rooms::{LampSet, RoomLamp, RoomSightReadPort, ScheduleSays, SchedulesSayReadPort, Sight};
use dali2rust_platform::clock::Clock;
use dali2rust_rooms_runtime::RoomLightSeams;
use dali2rust_test_support::WallFollowing;

#[derive(Default)]
pub struct SeenLight {
    pub sight: Mutex<Sight>,
    pub fade_ms: Mutex<u32>,
    pub levels: Mutex<Vec<(RoomLamp, u8)>>,
    pub is_passive: AtomicBool,
    pub turns: AtomicUsize,
    pub looks: AtomicUsize,
    pub asked: Mutex<Vec<u8>>,
}

impl RoomSightReadPort for SeenLight {
    fn sight(&self, channels: &[u8]) -> Sight {
        channels.clone_into(&mut self.asked.lock().expect("asked lock"));
        let seen = self.sight.lock().expect("sight lock").clone();
        self.looks.fetch_add(1, Ordering::Relaxed);
        seen
    }

    fn slowest_fade_ms(&self, _lamps: &LampSet) -> u32 {
        *self.fade_ms.lock().expect("fade lock")
    }

    fn levels(&self, lamps: &LampSet) -> Vec<(RoomLamp, u8)> {
        let held = self.levels.lock().expect("levels lock");
        held.iter().filter(|(lamp, _)| lamps.contains(*lamp)).copied().collect()
    }

    fn channel(&self, number: u8) -> Option<ClusterRecordRef> {
        Some(ClusterRecordRef { number, mark: ClusterBirthMark { generation: 1, nonce: 1 } })
    }

    fn is_the_wire_ours(&self) -> bool {
        self.turns.fetch_add(1, Ordering::Relaxed);
        !self.is_passive.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct Sun {
    pub is_down: Mutex<Option<bool>>,
}

impl SunReadPort for Sun {
    fn is_down(&self) -> Option<bool> {
        *self.is_down.lock().expect("sun lock")
    }
}

#[derive(Default)]
pub struct Said(pub Mutex<Vec<Vec<ScheduleSays>>>);

impl SchedulesSayReadPort for Said {
    fn schedules_say(&self, minutes_ago: u16) -> Vec<ScheduleSays> {
        self.0.lock().expect("said lock").get(usize::from(minutes_ago)).cloned().unwrap_or_default()
    }
}

#[derive(Default)]
pub struct RoomKeys {
    pub held: Mutex<Vec<(KeyAddress, KeyRoom)>>,
    pub leaving: Mutex<Vec<KeyAddress>>,
    pub heard: AtomicUsize,
}

impl KeyRoomsReadPort for RoomKeys {
    fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)> {
        self.held.lock().expect("keys lock").clone()
    }

    fn all_off_keys(&self) -> Vec<KeyAddress> {
        self.heard.fetch_add(1, Ordering::Release);
        self.leaving.lock().expect("keys lock").clone()
    }
}

pub fn light_of(keys: Arc<RoomKeys>, (sight, sun): (Arc<SeenLight>, Arc<Sun>), clock: Arc<dyn Clock>) -> RoomLightSeams {
    let wall = Arc::new(WallFollowing::of(Arc::clone(&clock)));
    RoomLightSeams { keys, sight, clock, wall, sun, says: Arc::new(Said::default()), correlation: Arc::new(CorrelationIdAllocator::new()), bus_id: BusId(0) }
}
