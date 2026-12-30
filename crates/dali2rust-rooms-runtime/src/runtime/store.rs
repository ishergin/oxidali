use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use dali2rust_domain::rooms::{RoomsReadPort, RoomsTable};

#[derive(Debug, Default)]
pub struct RoomsStore {
    table: RwLock<Arc<RoomsTable>>,
    is_choosing_a_key: AtomicBool,
}

impl RoomsStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn replace(&self, table: RoomsTable) {
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(table);
    }

    pub(crate) fn choose_a_key(&self, begins: bool) {
        self.is_choosing_a_key.store(begins, Ordering::Release);
    }
}

impl RoomsReadPort for RoomsStore {
    fn rooms_table(&self) -> Arc<RoomsTable> {
        Arc::clone(&self.table.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn is_choosing_a_key(&self) -> bool {
        self.is_choosing_a_key.load(Ordering::Acquire)
    }
}
