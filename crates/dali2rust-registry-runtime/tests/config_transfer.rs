mod support;

use std::sync::Arc;

use dali2rust_bsp::log_ring::host_logger;
use dali2rust_bus::BusId;
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    fixed_text_32, BusEventPayload, DisplaySettingsUpdateCommand, ErrorCode, OperationWorkerSignal,
    OperationWorkerSignalEvent, Origin, PollerSettingsUpdateCommand, RegistrySliceReloadCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{DisplaySettingsReadPort, PollerSettingsReadPort};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_registry_runtime::{
    encode_persistence_blob, slice_key_from_name, PersistablePollerSettingsSlice,
    PersistenceEnvelope, RegistryStore, StagedSlice, POLLER_SETTINGS_SLICE_VERSION,
};
use dali2rust_test_support::{recv_event_matching, temp_slice_store, wait_until, write_slice, FailingSliceWrite, UnreadableSlices};
use support::{
    publish_cmd, spawn_registry_stack_with, RegistryStackOptions, RegistryTestStack,
    CONFIRMATION_DEADLINE,
};

const ADAPTERS: u8 = 1;
const GROWN_TAIL_BYTES: usize = 1;
const SOURCE_INTERVAL_MS: u32 = 9_000;

fn store_with_poller_settings(
    label: &str,
) -> (
    RegistryStore,
    dali2rust_bsp::slice_store_files::FileSliceStore,
) {
    let slices = temp_slice_store(label);
    let envelope = PersistenceEnvelope::new(
        POLLER_SETTINGS_SLICE_VERSION,
        PersistablePollerSettingsSlice {
            enabled: true,
            interval_ms: SOURCE_INTERVAL_MS,
            attribute_groups_mask: 1,
            include_dt8_color: false,
            skip_unbound_virtual_lamps: true,
            include_energy: false,
            include_diagnostics: false,
            power_cycle_watch: false,
            button_watch: true,
        },
    );
    let bytes = encode_persistence_blob(&envelope).expect("encode poller slice");
    write_slice(&slices, SliceKey::PollerSettings, &bytes);
    let store = RegistryStore::with_adapter_count(ADAPTERS);
    let report = store.hydrate_from_store(&slices, ADAPTERS);
    assert!(report.errors.iter().count() == 0, "{:?}", report.errors);
    (store, slices)
}

#[test]
fn an_exported_slice_is_the_bytes_the_next_boot_would_hydrate() {
    let (store, slices) = store_with_poller_settings("transfer-export");
    let exported = store
        .export_slice(&slices, SliceKey::PollerSettings)
        .expect("poller settings exported");
    assert!(!exported.is_empty());
    assert_eq!(exported, slices_load(&slices, SliceKey::PollerSettings));
}

#[test]
fn an_import_is_written_and_reloaded_by_the_worker_and_closes_its_operation() {
    let (source, source_slices) = store_with_poller_settings("transfer-source");
    let exported = source
        .export_slice(&source_slices, SliceKey::PollerSettings)
        .expect("exported");
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-target"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });

    let signal = import(&stack, IMPORT_WORKFLOW, &exported);
    assert_eq!(signal.signal, OperationWorkerSignal::WorkerSucceeded, "{signal:?}");
    assert_eq!(stack.store.poller_settings_view().interval_ms, SOURCE_INTERVAL_MS);
    assert_eq!(slices_load(target_slices.as_ref(), SliceKey::PollerSettings), exported);
}

#[test]
fn a_slice_that_does_not_decode_is_refused_without_a_write() {
    let (source, source_slices) = store_with_poller_settings("transfer-broken-source");
    let stored = source
        .export_slice(&source_slices, SliceKey::PollerSettings)
        .expect("exported");
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-broken"));
    write_slice(target_slices.as_ref(), SliceKey::PollerSettings, &stored);
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });

    let truncated = &stored[..stored.len() - GROWN_TAIL_BYTES - 1];
    for (workflow, broken) in [(IMPORT_WORKFLOW, &b"not a persistence envelope"[..]), (IMPORT_WORKFLOW + 1, truncated)] {
        let signal = import(&stack, workflow, broken);
        assert_eq!(signal.signal, OperationWorkerSignal::WorkerFailed);
        let error = signal.error.as_ref().expect("a refusal names its cause");
        assert_eq!((error.code, error.message.as_str()), (ErrorCode::InvalidValue, "invalid_slice"));
        assert_eq!(slices_load(target_slices.as_ref(), SliceKey::PollerSettings), stored);
    }
}

#[test]
fn a_pass_writes_the_slices_that_decode_and_refuses_the_one_that_does_not() {
    let (source, source_slices) = store_with_poller_settings("transfer-partial-source");
    let exported = source
        .export_slice(&source_slices, SliceKey::PollerSettings)
        .expect("exported");
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-partial"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });
    let staged = vec![
        StagedSlice { key: SliceKey::Policies, bytes: b"not a persistence envelope".to_vec() },
        StagedSlice { key: SliceKey::PollerSettings, bytes: exported.clone() },
    ];
    stack.store.stage_import(IMPORT_WORKFLOW, staged).expect("stage");

    let signal = commit(&stack, IMPORT_WORKFLOW);
    let error = signal.error.as_ref().expect("the refused slice is named");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::InvalidValue, "invalid_slice"));
    assert_eq!(slices_load(target_slices.as_ref(), SliceKey::PollerSettings), exported);
    assert!(target_slices.load(SliceKey::Policies).is_err(), "the broken slice was not written");
    assert_eq!(stack.store.poller_settings_view().interval_ms, SOURCE_INTERVAL_MS);
}

#[test]
fn an_import_that_meets_another_writer_of_its_slot_is_busy_not_failed() {
    let (source, source_slices) = store_with_poller_settings("transfer-busy-source");
    let exported = source
        .export_slice(&source_slices, SliceKey::PollerSettings)
        .expect("exported");
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-busy"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });

    let other_writer = target_slices.begin_write(SliceKey::PollerSettings).expect("claim");
    let signal = import(&stack, IMPORT_WORKFLOW, &exported);
    drop(other_writer);
    let error = signal.error.as_ref().expect("a busy slot names its cause");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::OperationFailed, "flash_busy"));
}

#[test]
fn a_copy_compared_with_a_version_the_flash_no_longer_holds_is_refused_and_one_compared_with_it_lands() {
    let (source, source_slices) = store_with_poller_settings("transfer-compared-source");
    let exported = source.export_slice(&source_slices, SliceKey::PollerSettings).expect("exported");
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-compared"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });
    let compared = stack.store.stored_version(target_slices.as_ref(), SliceKey::PollerSettings);
    assert_eq!(compared, None);
    write_slice(target_slices.as_ref(), SliceKey::PollerSettings, b"written since");
    let land = |workflow: u64, over| {
        let staged = vec![StagedSlice { key: SliceKey::PollerSettings, bytes: exported.clone() }];
        stack.store.stage_import_over(workflow, staged, vec![(SliceKey::PollerSettings, over)]).expect("stage");
        commit(&stack, workflow)
    };

    let refused = land(IMPORT_WORKFLOW, compared);
    let error = refused.error.as_ref().expect("a refusal names its cause");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::Conflict, "changed_since_compared"));
    assert_eq!(slices_load(target_slices.as_ref(), SliceKey::PollerSettings), b"written since");

    let held = stack.store.stored_version(target_slices.as_ref(), SliceKey::PollerSettings);
    assert_eq!(land(IMPORT_WORKFLOW + 1, held).signal, OperationWorkerSignal::WorkerSucceeded);
    assert_eq!(slices_load(target_slices.as_ref(), SliceKey::PollerSettings), exported);
}

#[test]
fn a_commit_with_nothing_staged_under_its_workflow_writes_nothing() {
    let target_slices: Arc<dyn SliceStore> = Arc::new(temp_slice_store("transfer-unstaged"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&target_slices)),
        ..RegistryStackOptions::default()
    });
    stack
        .store
        .stage_import(IMPORT_WORKFLOW + 1, vec![StagedSlice { key: SliceKey::PollerSettings, bytes: vec![1] }])
        .expect("stage");

    let signal = commit(&stack, IMPORT_WORKFLOW);
    let error = signal.error.as_ref().expect("a refusal names its cause");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::InvalidValue, "import_no_stage"));
    assert!(target_slices.load(SliceKey::PollerSettings).is_err());
}

const LOCAL_SCREENSAVER_S: u32 = 777;
const FLASHED_SCREENSAVER_S: u32 = 30;

fn set_screensaver(stack: &RegistryTestStack, correlation: u64, seconds: u32) {
    publish_cmd(
        &stack.publisher,
        command_envelope(
            SOURCE_ID_UNSPECIFIED,
            correlation,
            BusId::default().0,
            Some(Origin::Api),
            DisplaySettingsUpdateCommand {
                patch_mask: DisplaySettingsUpdateCommand::PATCH_SCREENSAVER_TIMEOUT_S,
                enabled: true,
                i2c_address: 0,
                upside_down: false,
                screensaver_timeout_s: seconds,
                pages_mask: 0,
            },
        ),
    );
}

fn stack_over_failing_writes(label: &str) -> (RegistryTestStack, Arc<FailingSliceWrite>) {
    let failing = Arc::new(FailingSliceWrite::over(Arc::new(temp_slice_store(label))));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&failing) as Arc<dyn SliceStore>),
        ..RegistryStackOptions::default()
    });
    (stack, failing)
}

fn exported_poller_settings(label: &str) -> Vec<u8> {
    let (source, source_slices) = store_with_poller_settings(label);
    source.export_slice(&source_slices, SliceKey::PollerSettings).expect("exported")
}

#[test]
fn an_import_keeps_an_unsaved_change_of_a_slice_it_does_not_write() {
    let exported = exported_poller_settings("transfer-unflushed-source");
    let (stack, failing) = stack_over_failing_writes("transfer-unflushed");
    set_screensaver(&stack, IMPORT_WORKFLOW + 6, FLASHED_SCREENSAVER_S);
    wait_until(|| failing.load(SliceKey::DisplaySettings).is_ok(), CONFIRMATION_DEADLINE);
    failing.fail_every_write_of(SliceKey::DisplaySettings);
    set_screensaver(&stack, IMPORT_WORKFLOW + 7, LOCAL_SCREENSAVER_S);
    wait_until(
        || stack.store.display_settings_view().screensaver_timeout_s == LOCAL_SCREENSAVER_S,
        CONFIRMATION_DEADLINE,
    );

    let signal = import(&stack, IMPORT_WORKFLOW, &exported);
    assert_eq!(signal.signal, OperationWorkerSignal::WorkerSucceeded, "a stuck display slice blocked: {signal:?}");
    assert_eq!(slices_load(failing.as_ref(), SliceKey::PollerSettings), exported);
    assert_eq!(stack.store.poller_settings_view().interval_ms, SOURCE_INTERVAL_MS);
    assert_eq!(
        stack.store.display_settings_view().screensaver_timeout_s,
        LOCAL_SCREENSAVER_S,
        "the import re-read the old display slice over an unsaved change"
    );
}

const FLASHED_INTERVAL_MS: u32 = 4_000;
const LOCAL_INTERVAL_MS: u32 = 6_000;

fn set_poll_interval(stack: &RegistryTestStack, correlation: u64, interval_ms: u32) {
    let patch = PollerSettingsUpdateCommand {
        patch_mask: PollerSettingsUpdateCommand::PATCH_INTERVAL_MS,
        enabled: true,
        interval_ms,
        attribute_groups_mask: 0,
        include_dt8_color: false,
        include_energy: false,
        include_diagnostics: false,
        power_cycle_watch: false,
        button_watch: true,
        skip_unbound_virtual_lamps: false,
    };
    let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation, BusId::default().0, Some(Origin::Api), patch);
    publish_cmd(&stack.publisher, envelope);
}

#[test]
fn an_import_does_not_roll_back_an_unsaved_change_of_a_slice_it_writes() {
    let exported = exported_poller_settings("transfer-own-unflushed-source");
    let (stack, failing) = stack_over_failing_writes("transfer-own-unflushed");
    set_poll_interval(&stack, IMPORT_WORKFLOW + 6, FLASHED_INTERVAL_MS);
    wait_until(|| failing.load(SliceKey::PollerSettings).is_ok(), CONFIRMATION_DEADLINE);
    let flashed = slices_load(failing.as_ref(), SliceKey::PollerSettings);
    failing.fail_every_write_of(SliceKey::PollerSettings);
    set_poll_interval(&stack, IMPORT_WORKFLOW + 7, LOCAL_INTERVAL_MS);
    wait_until(|| stack.store.poller_settings_view().interval_ms == LOCAL_INTERVAL_MS, CONFIRMATION_DEADLINE);

    let signal = import(&stack, IMPORT_WORKFLOW, &exported);
    assert_eq!(stack.store.poller_settings_view().interval_ms, LOCAL_INTERVAL_MS, "{signal:?}");
    let error = signal.error.as_ref().expect("the refusal names its cause");
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::OperationFailed, "unsaved_changes"));
    assert_eq!(slices_load(failing.as_ref(), SliceKey::PollerSettings), flashed, "nothing was written");
    assert!(
        stack.store.stage_import(IMPORT_WORKFLOW + 2, Vec::new()).is_ok(),
        "the refused import gave its slot back, so a retry is not busy"
    );
}

const IMPORT_WORKFLOW: u64 = 41;

fn import(stack: &RegistryTestStack, workflow: u64, bytes: &[u8]) -> OperationWorkerSignalEvent {
    stack
        .store
        .stage_import(workflow, vec![StagedSlice { key: SliceKey::PollerSettings, bytes: bytes.to_vec() }])
        .expect("stage");
    commit(stack, workflow)
}

fn commit(stack: &RegistryTestStack, workflow: u64) -> OperationWorkerSignalEvent {
    publish_cmd(
        &stack.publisher,
        command_envelope(
            SOURCE_ID_UNSPECIFIED,
            workflow,
            BusId::default().0,
            Some(Origin::Api),
            RegistrySliceReloadCommand { slice_name: fixed_text_32("poller_settings") },
        ),
    );
    let event = recv_event_matching(&stack.ev_rx, CONFIRMATION_DEADLINE, |payload| {
        matches!(payload, BusEventPayload::OperationWorkerSignalEvent(s) if s.workflow_correlation_id == workflow)
    });
    let BusEventPayload::OperationWorkerSignalEvent(signal) = &event.payload else {
        unreachable!("matched above");
    };
    signal.clone()
}

#[test]
fn a_slice_the_transfer_may_not_carry_has_no_key() {
    assert_eq!(slice_key_from_name("dali_settings", ADAPTERS), None);
    assert_eq!(slice_key_from_name("redundancy_settings", ADAPTERS), None);
    assert!(slice_key_from_name("home_assistant_settings", ADAPTERS).is_some());
    assert!(slice_key_from_name("settings", ADAPTERS).is_some());
    assert!(slice_key_from_name("poller_settings", ADAPTERS).is_some());
}

#[test]
fn a_manifest_says_which_slices_are_stored_and_which_are_simply_absent() {
    let (store, slices) = store_with_poller_settings("transfer-manifest");
    let rows = store.slice_manifest(&slices, ADAPTERS);
    let poller = rows
        .iter()
        .find(|r| r.name == "poller_settings")
        .expect("poller row");
    assert!(poller.bytes.is_some_and(|n| n > 0));
    assert!(
        rows.iter().any(|r| r.bytes.is_none()),
        "a fresh controller stores almost nothing; the manifest must say so"
    );
}

#[test]
fn a_slice_that_does_not_read_is_named_when_the_manifest_lists_it_as_absent() {
    const EXPORTS_TO_LOG: usize = 1_000;
    let slices = UnreadableSlices::default();
    let store = RegistryStore::with_adapter_count(ADAPTERS);
    write_slice(&slices, SliceKey::PollerSettings, &[1, 2, 3]);
    host_logger::install();
    let line = "poller_settings could not be read and is offered as absent";
    let poller = || {
        let rows = store.slice_manifest(&slices, ADAPTERS);
        rows.iter().find(|row| row.key == SliceKey::PollerSettings).expect("poller row").bytes
    };
    assert_eq!((poller(), host_logger::holds(line)), (Some(3), false));
    slices.fail_reads_of(SliceKey::PollerSettings);
    let named = (0..EXPORTS_TO_LOG).any(|_| {
        assert_eq!(poller(), None);
        host_logger::holds(line)
    });
    assert!(named, "a slice the flash holds left the export unnamed");
    assert!(!host_logger::holds("hcl_schedules could not be read"), "a slice never written is no fault");
}

fn slices_load(slices: &dyn SliceStore, key: SliceKey) -> Vec<u8> {
    slices.load(key).expect("stored slice")
}
