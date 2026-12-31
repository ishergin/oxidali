use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use dali2rust_domain::rooms::night::{Night, NightReadPort, NightReport, Now};
use dali2rust_domain::rooms::presence::ToldLast;
use dali2rust_domain::rooms::{RoomsReadPort, RoomsTable};

#[derive(Debug)]
pub struct RoomsStore {
    table: RwLock<Arc<RoomsTable>>,
    is_choosing_a_key: AtomicBool,
    night: RwLock<Arc<NightReport>>,
    waits_for_the_peer: AtomicBool,
    told_last: RwLock<Vec<(u8, Vec<ToldLast>)>>,
}

impl Default for RoomsStore {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomsStore {
    #[must_use]
    pub fn new() -> Self {
        Self::that_waits_for_the_peer(false)
    }

    #[must_use]
    pub fn that_waits_for_the_peer(waits_for_the_peer: bool) -> Self {
        let night = Night::default().report(Now { mono_ms: 0, local_minute: None });
        Self {
            table: RwLock::default(),
            is_choosing_a_key: AtomicBool::new(false),
            night: RwLock::new(Arc::new(night)),
            waits_for_the_peer: AtomicBool::new(waits_for_the_peer),
            told_last: RwLock::default(),
        }
    }

    pub(crate) fn replace_night(&self, night: NightReport) {
        *self.night.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(night);
    }

    pub(crate) fn replace(&self, table: RoomsTable) {
        *self.table.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(table);
    }

    #[must_use]
    pub fn told_last(&self, room: u8) -> Vec<ToldLast> {
        let held = self.told_last.read().unwrap_or_else(PoisonError::into_inner);
        held.iter().find(|(id, _)| *id == room).map(|(_, told)| told.clone()).unwrap_or_default()
    }

    pub(crate) fn replace_told_last(&self, told_last: Vec<(u8, Vec<ToldLast>)>) {
        *self.told_last.write().unwrap_or_else(PoisonError::into_inner) = told_last;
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

impl NightReadPort for RoomsStore {
    fn night(&self) -> Arc<NightReport> {
        Arc::clone(&self.night.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn waits_for_the_peer(&self) -> bool {
        self.waits_for_the_peer.load(Ordering::Acquire)
    }

    fn peer_was_asked(&self) {
        self.waits_for_the_peer.store(false, Ordering::Release);
    }
}
