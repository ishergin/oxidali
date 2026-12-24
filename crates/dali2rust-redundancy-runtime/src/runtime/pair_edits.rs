use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use dali2rust_domain::registry::RedundancySettingsView;
use dali2rust_platform::flash_gate;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};
use dali2rust_views::http::config_transfer::SliceVersion;
use dali2rust_views::http::redundancy_state::not_taken;
use serde::{Deserialize, Serialize};

use super::peer_wake::should_wake;
use super::replication::{should_pull, SliceDigest};

pub const PAIR_EDITS_SLICE_VERSION: u32 = 1;

pub const BASES_PER_EDIT: usize = 4;

pub trait OwnWritesPort: Send + Sync {
    fn stands_by(&self) -> bool;
    fn writes_in_the_lead(&self) -> bool;
    fn a_user_changed(&self, key: SliceKey) -> bool;
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredEdits {
    version: u32,
    edits: Vec<StoredEdit>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredEdit {
    name: String,
    base: Vec<SliceVersion>,
}

#[derive(Debug, Default)]
struct Row {
    base: Vec<SliceVersion>,
    edited: bool,
    served: Vec<SliceVersion>,
    survived_a_restart: bool,
}

impl Row {
    fn descend_from(&mut self, version: SliceVersion) -> bool {
        if self.base.contains(&version) {
            return false;
        }
        if self.base.len() >= BASES_PER_EDIT {
            self.base.remove(1);
        }
        self.base.push(version);
        true
    }

    fn edit_over(&mut self, held: Option<SliceVersion>) -> bool {
        let mut fetched = std::mem::take(&mut self.served);
        if std::mem::take(&mut self.survived_a_restart) {
            fetched.extend(held);
        }
        let first = !std::mem::replace(&mut self.edited, true);
        fetched.into_iter().fold(first, |moved, version| self.descend_from(version) || moved)
    }

    fn descends_from(&self, version: &SliceVersion) -> bool {
        self.base.contains(version) || self.served.contains(version)
    }
}

#[derive(Debug)]
pub(crate) struct Landing {
    pub name: String,
    pub version: SliceVersion,
    pub over_a_change_of_ours: bool,
}

#[derive(Debug, Default)]
struct Rows {
    by_name: BTreeMap<String, Row>,
    landing: Vec<Landing>,
    overruled: Vec<String>,
    unsaved: bool,
    held_up_by: Option<&'static str>,
}

#[derive(Default)]
pub struct PairEdits {
    store: Option<Arc<dyn SliceStore>>,
    writes: OnceLock<Arc<dyn OwnWritesPort>>,
    rows: Mutex<Rows>,
    conflicts: AtomicU32,
}

fn only_a_user_writes(key: SliceKey) -> bool {
    matches!(key, SliceKey::Rules { .. } | SliceKey::ControllerSettings)
}

fn stored_rows(store: &dyn SliceStore) -> BTreeMap<String, Row> {
    let stored = match store.load(SliceKey::PairEdits) {
        Ok(bytes) => postcard::from_bytes::<StoredEdits>(&bytes).ok().filter(|s| s.version == PAIR_EDITS_SLICE_VERSION),
        Err(StoreError::Missing) => return BTreeMap::new(),
        Err(_) => None,
    };
    let Some(stored) = stored else {
        log::error!("replication: what this unit changed in the lead cannot be read");
        return BTreeMap::new();
    };
    let row = |base| Row { base, edited: true, served: Vec::new(), survived_a_restart: true };
    stored.edits.into_iter().map(|edit| (edit.name, row(edit.base))).collect()
}

impl PairEdits {
    #[must_use]
    pub fn open(store: Arc<dyn SliceStore>) -> Self {
        let rows = Rows { by_name: stored_rows(store.as_ref()), ..Rows::default() };
        Self { store: Some(store), rows: Mutex::new(rows), ..Self::default() }
    }

    pub fn follow(&self, writes: Arc<dyn OwnWritesPort>) {
        let _ = self.writes.set(writes);
    }

    fn rows(&self) -> MutexGuard<'_, Rows> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, rows: &mut Rows) {
        let edited = rows.by_name.iter().filter(|(_, row)| row.edited);
        let edits = edited.map(|(name, row)| StoredEdit { name: name.clone(), base: row.base.clone() }).collect();
        let stored = StoredEdits { version: PAIR_EDITS_SLICE_VERSION, edits };
        let written = match self.store.as_ref() {
            Some(_) if flash_gate::firmware_write_open() => Err(StoreError::Deferred),
            Some(store) => write(store.as_ref(), &stored),
            None => Ok(()),
        };
        rows.unsaved = written.is_err();
        if let Err(e) = written {
            log::warn!("replication: what this unit changed in the lead is not saved: {e}");
        }
    }

    pub fn save_what_was_not(&self) {
        let mut rows = self.rows();
        if rows.unsaved {
            self.save(&mut rows);
        }
    }

    pub(crate) fn before_own_write(&self, key: SliceKey, next: SliceVersion, stored: impl Fn() -> Option<SliceVersion>) {
        let Some(writes) = self.writes.get() else {
            return;
        };
        let held = stored();
        if held == Some(next) {
            return;
        }
        let edit = only_a_user_writes(key) || (writes.a_user_changed(key) && writes.writes_in_the_lead());
        let mut rows = self.rows();
        if edit && !writes.stands_by() {
            rows.by_name.remove(&key.label());
            return;
        }
        let row = rows.by_name.entry(key.label()).or_default();
        if !row.edited {
            let _first = held.map(|held| row.descend_from(held));
        }
        if (edit || row.edited) && row.edit_over(held) {
            self.save(&mut rows);
        }
    }

    pub(crate) fn expect(&self, landing: Vec<Landing>) {
        self.rows().landing = landing;
    }

    pub(crate) fn lands(&self, name: &str, version: SliceVersion) -> bool {
        self.rows().landing.iter().any(|landing| landing.name == name && landing.version == version)
    }

    pub(crate) fn landed(&self, name: &str) {
        let mut rows = self.rows();
        let named = rows.landing.iter().position(|landing| landing.name == name);
        let landing = named.map(|at| rows.landing.swap_remove(at));
        let edited = rows.by_name.remove(name).is_some_and(|row| row.edited);
        if !edited && !landing.is_some_and(|landing| landing.over_a_change_of_ours) {
            return;
        }
        log::warn!("replication: {name} was changed on both controllers, and the peer's version stays");
        self.conflicts.fetch_add(1, Ordering::Relaxed);
        if !rows.overruled.iter().any(|known| known == name) {
            rows.overruled.push(name.to_string());
        }
        self.save(&mut rows);
    }

    pub fn note_served(&self, name: &str, bytes: &[u8]) {
        let version = SliceVersion::of(bytes);
        if let Some(row) = self.rows().by_name.get_mut(name) {
            if !row.descends_from(&version) && row.served.len() < BASES_PER_EDIT {
                row.served.push(version);
            }
        }
    }

    #[must_use]
    pub fn base_of(&self, name: &str) -> Option<Vec<SliceVersion>> {
        let rows = self.rows();
        let row = rows.by_name.get(name).filter(|row| row.edited)?;
        Some(row.base.iter().chain(&row.served).copied().collect())
    }

    pub(crate) fn was_made_on(&self, name: &str, version: &SliceVersion) -> bool {
        self.rows().by_name.get(name).is_some_and(|row| row.descends_from(version))
    }

    #[must_use]
    pub fn observed_over(&self, name: &str) -> Option<Vec<SliceVersion>> {
        self.rows().by_name.get(name).filter(|row| !row.edited).map(|row| row.base.clone())
    }

    #[must_use]
    pub fn pending(&self) -> Vec<String> {
        self.rows().by_name.iter().filter(|(_, row)| row.edited).map(|(name, _)| name.clone()).collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.rows().by_name.values().any(|row| row.edited)
    }

    pub(crate) fn forget_what_both_hold(&self, peer: &[SliceDigest], local: &[SliceDigest]) {
        let same = |name: &String| {
            let version = |rows: &[SliceDigest]| rows.iter().find(|row| row.name == *name).and_then(SliceDigest::version);
            version(peer).is_some() && version(peer) == version(local)
        };
        self.forget(|name, _| same(name));
    }

    pub(crate) fn forget_edits(&self) {
        self.forget(|_, row| row.edited);
    }

    fn forget(&self, settled: impl Fn(&String, &Row) -> bool) {
        let mut rows = self.rows();
        let edited = |rows: &Rows| rows.by_name.values().filter(|row| row.edited).count();
        let before = edited(&rows);
        rows.by_name.retain(|name, row| !settled(name, row));
        if edited(&rows) != before {
            self.save(&mut rows);
        }
    }

    pub(crate) fn held_up_by(&self, reason: Option<&'static str>) {
        self.rows().held_up_by = reason;
    }

    #[must_use]
    pub fn not_taken(&self, settings: &RedundancySettingsView, active: bool) -> Option<&'static str> {
        if self.is_empty() {
            return None;
        }
        if should_wake(settings.enabled, active, &settings.peer_url) {
            return Some(not_taken::LEADING);
        }
        if !should_pull(settings.enabled, active, &settings.peer_url) {
            return Some(not_taken::NOT_PAIRED);
        }
        Some(self.rows().held_up_by.unwrap_or(not_taken::WAITING))
    }

    #[must_use]
    pub fn conflicts(&self) -> (u32, Vec<String>) {
        (self.conflicts.load(Ordering::Relaxed), self.rows().overruled.clone())
    }
}

fn write(store: &dyn SliceStore, stored: &StoredEdits) -> Result<(), StoreError> {
    let bytes = postcard::to_allocvec(stored).map_err(|e| StoreError::Backend(e.to_string()))?;
    let mut session = store.begin_write(SliceKey::PairEdits)?;
    if let Err(e) = session.append(&bytes) {
        session.abort();
        return Err(e);
    }
    session.commit()
}

#[cfg(test)]
mod tests {
    use dali2rust_bsp::slice_layout::PAIR_EDITS_SLOT_PAYLOAD_BYTES;

    use super::*;

    const ADAPTERS: u8 = 1;
    const LONGEST_SLICE_BYTES: usize = 64 * 1024;

    #[test]
    fn a_change_of_every_slice_with_every_base_fits_its_slot() {
        let version = SliceVersion { bytes: LONGEST_SLICE_BYTES, crc32: u32::MAX };
        let row = |key: SliceKey| StoredEdit { name: key.label(), base: vec![version; BASES_PER_EDIT] };
        let edits = SliceKey::every(ADAPTERS).map(row).collect();
        let stored = StoredEdits { version: PAIR_EDITS_SLICE_VERSION, edits };
        let bytes = postcard::to_allocvec(&stored).expect("encoded").len();
        assert!(bytes <= PAIR_EDITS_SLOT_PAYLOAD_BYTES as usize, "{bytes} B do not fit");
    }

    #[test]
    fn a_row_keeps_its_first_base_and_the_newest_ones() {
        let version = |crc32| SliceVersion { bytes: 1, crc32 };
        let mut row = Row { base: vec![version(0)], ..Row::default() };
        for crc in 1..=5 {
            row.served.push(version(crc));
            assert!(row.edit_over(None));
        }
        assert_eq!(row.base, [0, 3, 4, 5].map(version));
    }
}
