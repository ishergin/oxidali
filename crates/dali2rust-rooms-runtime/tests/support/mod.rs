use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_bus::{BusId, CorrelationIdAllocator};
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordRef, KeyAddress, KeyRoom};
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::{LampSet, RoomSightReadPort, Sight};
use dali2rust_platform::clock::Clock;
use dali2rust_rooms_runtime::RoomLightSeams;

#[derive(Default)]
pub struct SeenLight {
    pub sight: Mutex<Sight>,
    pub fade_ms: Mutex<u32>,
    pub is_passive: AtomicBool,
}

impl RoomSightReadPort for SeenLight {
    fn sight(&self, _channels: &[u8]) -> Sight {
        self.sight.lock().expect("sight lock").clone()
    }

    fn slowest_fade_ms(&self, _lamps: &LampSet) -> u32 {
        *self.fade_ms.lock().expect("fade lock")
    }

    fn channel(&self, number: u8) -> Option<ClusterRecordRef> {
        Some(ClusterRecordRef { number, mark: ClusterBirthMark { generation: 1, nonce: 1 } })
    }

    fn is_the_wire_ours(&self) -> bool {
        !self.is_passive.load(Ordering::Relaxed)
    }
}

#[derive(Default)]
pub struct RoomKeys(pub Mutex<Vec<(KeyAddress, KeyRoom)>>);

impl KeyRoomsReadPort for RoomKeys {
    fn key_rooms(&self) -> Vec<(KeyAddress, KeyRoom)> {
        self.0.lock().expect("keys lock").clone()
    }
}

pub fn light_of(keys: Arc<RoomKeys>, sight: Arc<SeenLight>, clock: Arc<dyn Clock>) -> RoomLightSeams {
    RoomLightSeams { keys, sight, clock, correlation: Arc::new(CorrelationIdAllocator::new()), bus_id: BusId(0) }
}
