use std::time::Duration;

use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};

const WRITE_ATTEMPTS: u32 = 10;
const WRITE_RETRY: Duration = Duration::from_millis(50);

pub fn write_slice(slices: &dyn SliceStore, key: SliceKey, bytes: &[u8]) -> Result<(), StoreError> {
    let mut session = begin_write_when_free(slices, key)?;
    session.append(bytes)?;
    session.commit()
}

fn begin_write_when_free(slices: &dyn SliceStore, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
    for _ in 1..WRITE_ATTEMPTS {
        match slices.begin_write(key) {
            // sleep-ok: bounded back-off while another writer holds the slot
            Err(StoreError::Deferred) => std::thread::sleep(WRITE_RETRY),
            other => return other,
        }
    }
    slices.begin_write(key)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;
    use crate::slice_store_files::InMemorySliceStore;

    const KEY: SliceKey = SliceKey::Rules { bank: 0 };

    struct BusyFor {
        inner: InMemorySliceStore,
        refusals: AtomicU32,
    }

    impl SliceStore for BusyFor {
        fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
            self.inner.load(key)
        }

        fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
            let left = self.refusals.load(Ordering::Relaxed);
            if left > 0 {
                self.refusals.store(left - 1, Ordering::Relaxed);
                return Err(StoreError::Deferred);
            }
            self.inner.begin_write(key)
        }
    }

    #[test]
    fn a_write_waits_out_another_writer_of_its_slot() {
        let busy = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(2) };
        write_slice(&busy, KEY, b"rule").expect("written once the slot is free");
        assert_eq!(busy.load(KEY).expect("written"), b"rule");

        let stuck = BusyFor { inner: InMemorySliceStore::new(), refusals: AtomicU32::new(WRITE_ATTEMPTS) };
        assert!(matches!(write_slice(&stuck, KEY, b"rule"), Err(StoreError::Deferred)));
    }
}
