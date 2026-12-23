use std::sync::Arc;

use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_bsp::slice_store_raw::{layout_sectors, mount_package_region, RawPartitionSliceStore};
use dali2rust_platform::slice_store::SliceStore;

pub fn mount_persistence_store() -> Option<Arc<dyn SliceStore>> {
    match RawPartitionSliceStore::mount() {
        Ok(store) => {
            log::info!(
                "persistence: raw slice store on `storage` ({} sectors reserved)",
                layout_sectors()
            );
            Some(Arc::new(store))
        }
        Err(e) => {
            log::error!("persistence: slice store unavailable ({e}) — registry stays in memory");
            None
        }
    }
}

pub fn mount_button_firmware_region() -> Option<Arc<dyn RawFlash>> {
    match mount_package_region() {
        Ok(region) => Some(Arc::new(region)),
        Err(e) => {
            log::error!("button firmware: no room for a package on `storage` ({e})");
            None
        }
    }
}
