use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use dali2rust_platform::slice_store::SliceKey;

#[derive(Debug, Default)]
pub(crate) struct EditMarks {
    by_a_user: AtomicBool,
    keys: Mutex<Vec<SliceKey>>,
}

impl EditMarks {
    fn keys(&self) -> MutexGuard<'_, Vec<SliceKey>> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn work_by_a_user(&self, by_a_user: bool) {
        self.by_a_user.store(by_a_user, Ordering::Release);
    }

    pub(crate) fn note(&self, key: SliceKey) {
        if self.by_a_user.load(Ordering::Acquire) {
            self.add(key);
        }
    }

    pub(crate) fn add(&self, key: SliceKey) {
        let mut keys = self.keys();
        if !keys.contains(&key.family()) {
            keys.push(key.family());
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.keys().is_empty()
    }

    pub(crate) fn holds(&self, key: SliceKey) -> bool {
        self.keys().contains(&key.family())
    }

    pub(crate) fn keep(&self, pending: impl Fn(SliceKey) -> bool) {
        self.keys().retain(|key| pending(*key));
    }
}
