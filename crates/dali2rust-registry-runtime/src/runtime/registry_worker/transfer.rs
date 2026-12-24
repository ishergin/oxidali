use std::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_bsp::stack_runner::{RunError, StackRunner};
use dali2rust_bus::{BusId, BusPublisher};
use dali2rust_contracts::msg::{ErrorCode, RegistrySliceReloadCommand};
use dali2rust_contracts::CORRELATION_NONE;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, StoreError};

use crate::runtime::registry::publish::publish_config_write_signal;
use crate::runtime::registry::replaced_slices::ReplacedEntities;
use crate::runtime::registry::transfer::ImportWriteFailure;
use crate::runtime::registry::import_stage::{StagedSlice, TakenImport};
use crate::runtime::registry::{HydrateCounts, RegistryStore};

use super::command_ctx::{CommandCtx, ReloadPorts};
use super::{RegistryCommandCounters, RegistryWorkerDeps, SlicePersistence};

#[inline(never)]
pub(super) fn handle_slice_reload(
    ctx: &CommandCtx<'_>,
    reload: ReloadPorts<'_>,
    body: &RegistrySliceReloadCommand,
) {
    if ctx.check_primary_adapter().is_err() {
        return;
    }
    let imported = import_then_reload(reload.store, reload.persistence, ctx.adapter_count, ctx.corr);
    if let Some(counts) = imported.counts {
        note_reloaded(ctx, body, counts);
    }
    if imported.written {
        ctx.store.queue_announcements(imported.replaced);
        announce_reload(ctx.publisher, ctx.primary_adapter_id, body.slice_name.as_str());
    }
    if let Some((_, why)) = imported.failure {
        log::warn!("registry: import of {} failed: {why}", body.slice_name.as_str());
    }
    if ctx.corr != CORRELATION_NONE {
        publish_config_write_signal(
            ctx.publisher,
            ctx.corr,
            ctx.primary_adapter_id,
            imported.failure,
            ctx.counters,
        );
    }
}

fn note_reloaded(ctx: &CommandCtx<'_>, body: &RegistrySliceReloadCommand, counts: HydrateCounts) {
    log::info!(
        "registry: reload after import of {} — {} loaded, {} defaulted, {} errors",
        body.slice_name.as_str(),
        counts.loaded,
        counts.defaulted,
        counts.errors
    );
    count_reload(ctx.counters);
}

type ImportFailure = (ErrorCode, &'static str);

const PERSISTENCE_DISABLED: ImportFailure = (ErrorCode::Conflict, "persistence_disabled");
const NO_STAGE: ImportFailure = (ErrorCode::InvalidValue, "import_no_stage");
const INVALID_SLICE: ImportFailure = (ErrorCode::InvalidValue, "invalid_slice");
const FLASH_BUSY: ImportFailure = (ErrorCode::OperationFailed, "flash_busy");
const STORE_FAILED: ImportFailure = (ErrorCode::OperationFailed, "store_failed");
const NO_RELOAD_STACK: ImportFailure = (ErrorCode::Conflict, "reload_stack_unavailable");
const RELOAD_JOB_LOST: ImportFailure = (ErrorCode::OperationFailed, "reload_job_lost");
const NOT_RELOADED: ImportFailure = (ErrorCode::OperationFailed, "written_not_reloaded");
const UNSAVED_CHANGES: ImportFailure = (ErrorCode::OperationFailed, "unsaved_changes");
const CHANGED_SINCE_COMPARED: ImportFailure = (ErrorCode::Conflict, "changed_since_compared");

struct Imported {
    written: bool,
    counts: Option<HydrateCounts>,
    failure: Option<ImportFailure>,
    replaced: ReplacedEntities,
}

impl Imported {
    fn refused(failure: ImportFailure) -> Self {
        Self { written: false, counts: None, failure: Some(failure), replaced: Default::default() }
    }
}

struct Written {
    keys: Vec<SliceKey>,
    failure: Option<ImportFailure>,
}

fn import_then_reload(
    store: &Arc<RegistryStore>,
    persistence: Option<&SlicePersistence>,
    adapter_count: u8,
    corr: u64,
) -> Imported {
    let Some(persistence) = persistence else {
        return Imported::refused(PERSISTENCE_DISABLED);
    };
    let written = match validate_and_write(store, persistence, adapter_count, corr) {
        Ok(written) => written,
        Err(failure) => return Imported::refused(failure),
    };
    reload_written(store, persistence, written, adapter_count)
}

fn reload_written(
    store: &Arc<RegistryStore>,
    persistence: &SlicePersistence,
    written: Written,
    adapter_count: u8,
) -> Imported {
    let watch = store.watch_reload(&written.keys, adapter_count);
    let reloaded = reload_on_hydration_stack(store, persistence.slices.as_ref(), &written.keys, adapter_count);
    written.keys.iter().for_each(|key| persistence.foreign.imported(*key));
    let Ok(counts) = reloaded else {
        store.withhold_until_read(&written.keys, adapter_count);
        let failure = Some(NOT_RELOADED);
        return Imported { written: true, counts: None, failure, replaced: Default::default() };
    };
    let replaced = store.replaced_entities(watch);
    Imported { written: true, counts: Some(counts), failure: written.failure, replaced }
}

fn unsaved_local_change(store: &RegistryStore, staged: &[StagedSlice], adapter_count: u8) -> Option<ImportFailure> {
    let keys: Vec<SliceKey> = staged.iter().map(|slice| slice.key).collect();
    if !store.reload_would_drop_unsaved(&keys, adapter_count) {
        return None;
    }
    if dali2rust_platform::flash_gate::firmware_write_open() {
        return Some(FLASH_BUSY);
    }
    Some(UNSAVED_CHANGES)
}

fn validate_and_write(
    store: &Arc<RegistryStore>,
    persistence: &SlicePersistence,
    adapter_count: u8,
    corr: u64,
) -> Result<Written, ImportFailure> {
    let TakenImport { slices, over } = store.take_import(corr).ok_or(NO_STAGE)?;
    let (staged, refused) = validated(store, persistence, slices, corr == CORRELATION_NONE)?;
    if let Some(failure) = unsaved_local_change(store, &staged, adapter_count) {
        return Err(failure);
    }
    if over.iter().any(|(key, compared)| store.stored_version(persistence.slices.as_ref(), *key) != *compared) {
        return Err(CHANGED_SINCE_COMPARED);
    }
    if corr != CORRELATION_NONE {
        staged.iter().for_each(|slice| store.dirty.edits.add(slice.key));
    }
    write_validated(store, persistence, &staged, (refused > 0).then_some(INVALID_SLICE))
}

fn validated(
    store: &Arc<RegistryStore>,
    persistence: &SlicePersistence,
    staged: Vec<StagedSlice>,
    from_the_peer: bool,
) -> Result<(Vec<StagedSlice>, u32), ImportFailure> {
    let (validating, foreign) = (Arc::clone(store), Arc::clone(&persistence.foreign));
    let validate = move || match from_the_peer {
        true => validating.keep_what_fits(staged, foreign.as_ref()),
        false => validating.keep_decodable(staged, foreign.as_ref()),
    };
    let (staged, refused) = import_on_hydration_stack("validate", validate)?;
    if staged.is_empty() {
        return Err(INVALID_SLICE);
    }
    Ok((staged, refused))
}

fn write_validated(
    store: &RegistryStore,
    persistence: &SlicePersistence,
    staged: &[StagedSlice],
    invalid: Option<ImportFailure>,
) -> Result<Written, ImportFailure> {
    let keys = |upto: usize| staged.iter().take(upto).map(|slice| slice.key).collect();
    match store.write_staged(persistence.slices.as_ref(), staged) {
        Ok(()) => Ok(Written { keys: keys(staged.len()), failure: invalid }),
        Err(ImportWriteFailure::FirmwareWriteOpen) => Err(FLASH_BUSY),
        Err(ImportWriteFailure::Store { written: 0, error }) => Err(write_failure(&error)),
        Err(ImportWriteFailure::Store { written, error }) => {
            Ok(Written { keys: keys(written), failure: Some(write_failure(&error)) })
        }
    }
}

fn write_failure(error: &StoreError) -> ImportFailure {
    if matches!(error, StoreError::Deferred) {
        FLASH_BUSY
    } else {
        STORE_FAILED
    }
}

fn count_reload(counters: &RegistryCommandCounters) {
    counters.slice_reloads.fetch_add(1, Ordering::Relaxed);
    counters.config_updates_applied.fetch_add(1, Ordering::Relaxed);
    counters.home_assistant_settings_applied.fetch_add(1, Ordering::Relaxed);
}

fn announce_reload(publisher: &BusPublisher, primary_adapter_id: BusId, slice_name: &str) {
    let ev = dali2rust_contracts::bus::event_envelope(
        dali2rust_contracts::SOURCE_ID_UNSPECIFIED,
        dali2rust_contracts::CORRELATION_NONE,
        primary_adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Registry),
        dali2rust_contracts::msg::RegistrySliceReloadedEvent {
            slice_name: dali2rust_contracts::msg::fixed_text_32(slice_name),
        },
    );
    dali2rust_bus::publish_required(
        publisher,
        dali2rust_bus::BusChannel::Events,
        dali2rust_bus::BusFrame::event(ev),
        &dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS,
        dali2rust_bus::REQUIRED_PUBLISH_UNCAPPED,
        "registry-slice-reloaded",
    );
}

const HELD_SLICES_READ_AGAIN: &str = "held_slices";

pub(super) fn reread_held_slices(deps: &RegistryWorkerDeps) -> Reread {
    let Some(persistence) = deps.persistence.as_ref() else {
        return Reread::NothingHeld;
    };
    let (slices, adapter_count) = (persistence.slices.as_ref(), deps.adapter_count);
    let Some((held, snapshot)) = deps.store.held_snapshot(slices, adapter_count) else {
        return Reread::NothingHeld;
    };
    let waiting = deps.store.unread_slices(adapter_count);
    let watch = deps.store.watch_reload(&[], adapter_count);
    let rereading = Arc::clone(&deps.store);
    let reread = move || rereading.hydrate_counts_of(&snapshot, adapter_count, held);
    match on_hydration_stack("re-read", reread) {
        Ok(counts) => announce_settled(deps, counts, waiting, deps.store.replaced_entities(watch)),
        Err(e) => return Reread::Unrun(e),
    }
    Reread::Ran
}

fn announce_settled(
    deps: &RegistryWorkerDeps,
    counts: HydrateCounts,
    waiting: u32,
    replaced: ReplacedEntities,
) {
    let still = deps.store.unread_slices(deps.adapter_count);
    if still >= waiting {
        return;
    }
    deps.store.queue_announcements(replaced);
    log::info!(
        "registry: held slices read again — {} loaded, {} defaulted, {still} of {waiting} \
         still unread",
        counts.loaded,
        counts.defaulted
    );
    count_reload(&deps.counters.command);
    announce_reload(&deps.publisher, deps.primary_adapter_id, HELD_SLICES_READ_AGAIN);
}

static RELOAD_STACK: dali2rust_bsp::stack_probe::StackLowWater =
    dali2rust_bsp::stack_probe::StackLowWater::new(
        "registry-reload",
        dali2rust_bsp::std_thread_stack::HYDRATION_WORKER,
    );

fn reload_on_hydration_stack(
    store: &Arc<RegistryStore>,
    slices: &dyn SliceStore,
    written: &[SliceKey],
    adapter_count: u8,
) -> Result<HydrateCounts, ImportFailure> {
    let (reading, snapshot) = store.reload_snapshot(slices, written, adapter_count);
    log::info!("registry: reload snapshot holds {} B", snapshot.bytes());
    let hydrating = Arc::clone(store);
    let hydrate = move || hydrating.hydrate_counts_of(&snapshot, adapter_count, reading);
    import_on_hydration_stack("hydrate", hydrate)
}

static HYDRATION: StackRunner = StackRunner::new(
    c"registry-reload",
    dali2rust_bsp::std_thread_stack::HYDRATION_WORKER,
    dali2rust_bsp::esp_thread::StackHome::External,
);

fn on_hydration_stack<T: Send + 'static>(
    note: &'static str,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<T, RunError> {
    HYDRATION.run(move || {
        let value = run();
        RELOAD_STACK.note(note);
        value
    })
}

fn import_on_hydration_stack<T: Send + 'static>(
    note: &'static str,
    run: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ImportFailure> {
    on_hydration_stack(note, run).map_err(|e| {
        log::error!("registry: import {note} failed: {e}");
        match e {
            RunError::Busy | RunError::Unstarted(_) => NO_RELOAD_STACK,
            RunError::Unanswered => RELOAD_JOB_LOST,
        }
    })
}

pub(super) enum Reread {
    NothingHeld,
    Ran,
    Unrun(RunError),
}

#[derive(Default)]
pub(super) struct RereadFailures {
    reported: bool,
}

impl RereadFailures {
    pub(super) fn first<'a>(&mut self, outcome: &'a Reread) -> Option<&'a RunError> {
        let Reread::Unrun(e) = outcome else {
            self.reported = false;
            return None;
        };
        (!std::mem::replace(&mut self.reported, true)).then_some(e)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_bsp::stack_runner::RunError;

    use super::{on_hydration_stack, Reread, RereadFailures};

    #[test]
    fn a_reload_stack_that_cannot_run_is_reported_once_until_a_re_read_runs() {
        let mut failures = RereadFailures::default();
        let unrun = || Reread::Unrun(RunError::Busy);
        assert!(failures.first(&unrun()).is_some(), "the first failure was not reported");
        assert!(failures.first(&unrun()).is_none(), "a repeated failure was reported again");
        assert!(failures.first(&Reread::Ran).is_none());
        assert!(failures.first(&unrun()).is_some(), "a failure after a run was not reported");
        assert!(failures.first(&Reread::NothingHeld).is_none());
        assert!(failures.first(&unrun()).is_some(), "a new held episode was not reported");
    }

    #[test]
    fn the_import_jobs_run_on_one_long_lived_thread_beside_the_registry_worker() {
        let first = on_hydration_stack("test", || std::thread::current().id()).expect("first job");
        let second = on_hydration_stack("test", || std::thread::current().id()).expect("second job");
        assert_eq!(first, second, "each import job spawned a thread of its own");
        assert_ne!(first, std::thread::current().id(), "the import job ran on the registry worker's stack");
    }
}
