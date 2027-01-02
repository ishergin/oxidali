use std::sync::Arc;

use dali2rust_bsp::slice_write::write_slice;
use dali2rust_contracts::msg::ErrorCode;
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};
use dali2rust_platform::wall_clock::{is_a_timezone, WallClock};
use serde::{Deserialize, Serialize};

use super::store::RegistryStore;

const SETTINGS_SLICE_VERSION: u32 = 1;

type Refused = (ErrorCode, &'static str);

const INVALID_ZONE: Refused = (ErrorCode::InvalidValue, "invalid_timezone");
const FLASH_BUSY: Refused = (ErrorCode::StoreFailed, "flash_busy");
const STORE_FAILED: Refused = (ErrorCode::StoreFailed, "store_failed");

#[derive(Serialize, Deserialize)]
struct ControllerSettingsSlice {
    version: u32,
    timezone: String,
}

fn decode(bytes: &[u8]) -> Result<String, String> {
    let slice = postcard::from_bytes::<ControllerSettingsSlice>(bytes).map_err(|e| e.to_string())?;
    if slice.version == SETTINGS_SLICE_VERSION {
        Ok(slice.timezone)
    } else {
        Err(format!("settings slice v{}", slice.version))
    }
}

pub fn validate_settings_slice(bytes: &[u8]) -> Result<(), String> {
    decode(bytes).map(drop)
}

pub fn hydrate_timezone(clock: &dyn WallClock, slices: &dyn SliceStore) {
    let Ok(bytes) = slices.load(SliceKey::ControllerSettings) else {
        return;
    };
    match decode(&bytes) {
        Ok(timezone) => {
            if let Err(e) = clock.set_timezone(&timezone) {
                log::warn!("time: stored timezone {timezone:?} rejected: {e:?}");
            }
        }
        Err(e) => log::warn!("time: settings slice ignored: {e}"),
    }
}

fn store_timezone(slices: &dyn SliceStore, timezone: &str) -> Result<(), Refused> {
    if !flash_gate::writable_now() {
        return Err(FLASH_BUSY);
    }
    let slice = ControllerSettingsSlice { version: SETTINGS_SLICE_VERSION, timezone: timezone.to_string() };
    let encoded = postcard::to_allocvec(&slice).map_err(|e| StoreError::Backend(e.to_string()));
    let written = encoded.and_then(|bytes| write_slice(slices, SliceKey::ControllerSettings, &bytes));
    written.map_err(|e| match e {
        StoreError::Deferred => FLASH_BUSY,
        other => {
            log::warn!("time: timezone persist failed: {other}");
            STORE_FAILED
        }
    })
}

impl RegistryStore {
    pub fn install_wall_clock(&self, clock: Arc<dyn WallClock>) {
        let _ = self.wall_clock.set(clock);
    }

    pub(crate) fn change_timezone(&self, slices: Option<&dyn SliceStore>, timezone: &str) -> Result<(), Refused> {
        let clock = self.wall_clock.get().filter(|_| is_a_timezone(timezone)).ok_or(INVALID_ZONE)?;
        if clock.timezone() == timezone {
            return Ok(());
        }
        slices.map_or(Ok(()), |slices| store_timezone(slices, timezone))?;
        clock.set_timezone(timezone).map_err(|_| INVALID_ZONE)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_bsp::slice_store_files::InMemorySliceStore;
    use dali2rust_bsp::wall_clock::SystemWallClock;

    use super::*;

    fn store_with_a_clock() -> (RegistryStore, Arc<SystemWallClock>) {
        let (store, clock) = (RegistryStore::with_adapter_count(1), Arc::new(SystemWallClock::new()));
        store.install_wall_clock(Arc::clone(&clock) as _);
        (store, clock)
    }

    #[test]
    fn the_zone_round_trips_through_the_store() {
        let slices = InMemorySliceStore::new();
        let (store, clock) = store_with_a_clock();
        store.change_timezone(Some(&slices), "MSK-3").expect("the gate is free");
        assert_eq!(clock.timezone(), "MSK-3");
        let after_a_restart = SystemWallClock::new();
        assert_eq!(after_a_restart.timezone(), "UTC0");
        hydrate_timezone(&after_a_restart, &slices);
        assert_eq!(after_a_restart.timezone(), "MSK-3");
    }

    #[test]
    fn a_string_that_is_no_zone_changes_nothing() {
        let slices = InMemorySliceStore::new();
        let (store, clock) = store_with_a_clock();
        for wrong in ["", "UTC\0", &"X".repeat(65)] {
            assert_eq!(store.change_timezone(Some(&slices), wrong), Err(INVALID_ZONE), "{wrong:?}");
        }
        assert_eq!(clock.timezone(), "UTC0");
        assert!(matches!(slices.load(SliceKey::ControllerSettings), Err(StoreError::Missing)));
    }

    #[test]
    fn a_controller_without_persistence_keeps_the_zone_until_it_restarts() {
        let (store, clock) = store_with_a_clock();
        store.change_timezone(None, "MSK-3").expect("nothing to write");
        assert_eq!(clock.timezone(), "MSK-3");
    }

    #[test]
    fn a_settings_slice_of_another_version_is_ignored() {
        let newer = ControllerSettingsSlice { version: SETTINGS_SLICE_VERSION + 1, timezone: "MSK-3".into() };
        let bytes = postcard::to_allocvec(&newer).expect("encoded");
        assert!(validate_settings_slice(&bytes).is_err());
        let (slices, clock) = (InMemorySliceStore::new(), SystemWallClock::new());
        write_slice(&slices, SliceKey::ControllerSettings, &bytes).expect("written");
        hydrate_timezone(&clock, &slices);
        assert_eq!(clock.timezone(), "UTC0");
    }
}
