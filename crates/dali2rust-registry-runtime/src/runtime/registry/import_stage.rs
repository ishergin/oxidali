use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use dali2rust_platform::slice_store::SliceKey;

use dali2rust_contracts::msg::CONFIG_WRITE_TTL_MS;

use super::device_references::Device;
use super::store::RegistryStore;

pub const IMPORT_STAGE_MAX_AGE: Duration = Duration::from_millis(CONFIG_WRITE_TTL_MS as u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedSlice {
    pub key: SliceKey,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStageRefusal {
    Busy,
}

pub type StoredVersion = (usize, u32);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TakenImport {
    pub(crate) slices: Vec<StagedSlice>,
    pub(crate) over: Vec<(SliceKey, Option<StoredVersion>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyRefusal {
    Unreadable,
    DeviceUnknown,
    DeviceInUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusedCopy {
    pub key: SliceKey,
    pub version: StoredVersion,
    pub why: CopyRefusal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WaitingCopy {
    pub(crate) copy: RefusedCopy,
    pub(crate) names: Vec<Device>,
}

#[derive(Default)]
pub(crate) struct RefusedCopies(Mutex<Vec<WaitingCopy>>);

impl RefusedCopies {
    fn lock(&self) -> MutexGuard<'_, Vec<WaitingCopy>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn judged(&self, offered: &[(SliceKey, StoredVersion)], refused: Vec<WaitingCopy>) {
        let mut held = self.lock();
        held.retain(|waiting| !offered.iter().any(|(key, _)| *key == waiting.copy.key));
        held.extend(refused);
    }

    pub(crate) fn bring(&self, slice: SliceKey, device: Device) -> bool {
        let brings = |waiting: &WaitingCopy| waiting.copy.key.family() == slice.family() && waiting.names.contains(&device);
        self.lock().iter().any(brings)
    }
}

struct PendingImport {
    workflow: u64,
    import: TakenImport,
    staged_at: Instant,
}

#[derive(Default)]
pub(crate) struct ImportStage(Mutex<Option<PendingImport>>);

impl ImportStage {
    fn lock(&self) -> MutexGuard<'_, Option<PendingImport>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl RegistryStore {
    pub fn stage_import(
        &self,
        workflow: u64,
        slices: Vec<StagedSlice>,
    ) -> Result<(), ImportStageRefusal> {
        self.stage_import_over(workflow, slices, Vec::new())
    }

    pub fn stage_import_over(
        &self,
        workflow: u64,
        slices: Vec<StagedSlice>,
        over: Vec<(SliceKey, Option<StoredVersion>)>,
    ) -> Result<(), ImportStageRefusal> {
        let mut stage = self.import_stage.lock();
        if stage
            .as_ref()
            .is_some_and(|pending| pending.staged_at.elapsed() < IMPORT_STAGE_MAX_AGE)
        {
            return Err(ImportStageRefusal::Busy);
        }
        *stage = Some(PendingImport {
            workflow,
            import: TakenImport { slices, over },
            staged_at: Instant::now(),
        });
        Ok(())
    }

    pub fn refused_copies(&self) -> Vec<RefusedCopy> {
        self.refused_copies.lock().iter().map(|waiting| waiting.copy).collect()
    }

    pub fn keep_refused_copies(&self, offered: impl Fn(&RefusedCopy) -> bool) {
        self.refused_copies.lock().retain(|waiting| offered(&waiting.copy));
    }

    pub fn discard_import(&self, workflow: u64) {
        let mut stage = self.import_stage.lock();
        if stage.as_ref().is_some_and(|pending| pending.workflow == workflow) {
            *stage = None;
        }
    }

    pub(crate) fn take_import(&self, workflow: u64) -> Option<TakenImport> {
        let mut stage = self.import_stage.lock();
        if stage.as_ref().is_none_or(|pending| pending.workflow != workflow) {
            return None;
        }
        stage
            .take()
            .filter(|pending| pending.staged_at.elapsed() < IMPORT_STAGE_MAX_AGE)
            .map(|pending| pending.import)
    }

    pub(crate) fn import_staged_for(&self, workflow: u64) -> bool {
        self.import_stage.lock().as_ref().is_some_and(|pending| {
            pending.workflow == workflow && pending.staged_at.elapsed() < IMPORT_STAGE_MAX_AGE
        })
    }

    pub(crate) fn evict_stale_import(&self) {
        let mut stage = self.import_stage.lock();
        if stage
            .as_ref()
            .is_some_and(|pending| pending.staged_at.elapsed() >= IMPORT_STAGE_MAX_AGE)
        {
            *stage = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged() -> Vec<StagedSlice> {
        vec![StagedSlice {
            key: SliceKey::PollerSettings,
            bytes: vec![1, 2, 3],
        }]
    }

    #[test]
    fn a_second_import_is_refused_while_the_first_waits_for_its_commit() {
        let store = RegistryStore::with_adapter_count(1);
        store.stage_import(7, staged()).expect("first stage");
        assert_eq!(store.stage_import(8, staged()), Err(ImportStageRefusal::Busy));
        assert_eq!(store.take_import(8), None, "a commit takes only its own stage");
        assert_eq!(store.take_import(7).map(|taken| taken.slices), Some(staged()));
        store.stage_import(8, staged()).expect("the stage is free once taken");
    }

    #[test]
    fn a_stage_nobody_commits_gives_way_once_it_is_stale() {
        let store = RegistryStore::with_adapter_count(1);
        let age = |store: &RegistryStore| {
            if let Some(pending) = store.import_stage.lock().as_mut() {
                pending.staged_at = Instant::now().checked_sub(IMPORT_STAGE_MAX_AGE).expect("clock");
            }
        };
        store.stage_import(7, staged()).expect("stage");
        age(&store);
        store.stage_import(8, staged()).expect("a stale stage gives way to a new import");
        age(&store);
        assert_eq!(store.take_import(8), None, "a commit after the operation's TTL finds no stage");
        store.stage_import(9, staged()).expect("stage");
        age(&store);
        store.evict_stale_import();
        assert!(store.import_stage.lock().is_none(), "the idle turn drops a stale stage");
    }

    #[test]
    fn a_refused_publish_frees_only_its_own_stage() {
        let store = RegistryStore::with_adapter_count(1);
        store.stage_import(7, staged()).expect("stage");
        store.discard_import(8);
        assert_eq!(store.stage_import(9, staged()), Err(ImportStageRefusal::Busy));
        store.discard_import(7);
        store.stage_import(9, staged()).expect("the stage is free once discarded");
    }
}
