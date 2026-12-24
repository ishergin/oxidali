mod support;

use std::sync::Arc;

use dali2rust_bus::BusId;
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    fixed_text_32, fixed_text_64, BusEventPayload, DaliAddressingCompletedEvent, DaliDeviceReplacedEvent,
    DaliDiscoveryScanReconciledEvent, Dali103ScanProgressEvent, DeviceType, Origin, VirtualLampBindCommand,
    VirtualLampConfigUpdateCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::VirtualLampReadPort;
use dali2rust_registry_runtime::DISCOVERY_EVICT_MISS_THRESHOLD;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::{temp_slice_store, wait_until, FailingSliceWrite};
use support::{
    publish_cmd, publish_event, seed_physical_via_discovery, spawn_registry_stack_with, RegistryStackOptions, RegistryTestStack,
    CONFIRMATION_DEADLINE,
};

const LAMPS: SliceKey = SliceKey::VirtualLamps { adapter_id: 0 };
const DEVICES: SliceKey = SliceKey::PhysicalDeviceBank { adapter_id: 0, bank: 0 };
const PANELS: SliceKey = SliceKey::InputDevices { bank: 0 };
const SHORT: u8 = 3;

fn stack_that_never_saves(key: SliceKey, label: &str) -> RegistryTestStack {
    let failing = FailingSliceWrite::over(Arc::new(temp_slice_store(label)));
    failing.fail_every_write_of(key);
    spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::new(failing) as Arc<dyn SliceStore>),
        ..RegistryStackOptions::default()
    })
}

fn name_the_lamp(stack: &RegistryTestStack, name: &str) {
    let command = VirtualLampConfigUpdateCommand {
        adapter_id: 0,
        virtual_lamp_id: 1,
        patch_mask: VirtualLampConfigUpdateCommand::PATCH_NAME,
        name: fixed_text_64(name),
        ha_entity_enabled: false,
    };
    let origin = Some(Origin::Api);
    publish_cmd(&stack.publisher, command_envelope(SOURCE_ID_UNSPECIFIED, 90, BusId::default().0, origin, command));
}

fn stack_that_saves_until_told(label: &str) -> (RegistryTestStack, Arc<FailingSliceWrite>) {
    let failing = Arc::new(FailingSliceWrite::over(Arc::new(temp_slice_store(label))));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&failing) as Arc<dyn SliceStore>),
        ..RegistryStackOptions::default()
    });
    (stack, failing)
}

fn find_the_panel(stack: &RegistryTestStack, instance_count: u8) {
    let progress = Dali103ScanProgressEvent {
        registry_adapter_id: 0,
        short_address: SHORT,
        instance_count,
        device_capabilities: None,
        device_status: None,
        version_number: None,
        presence_unproven: false,
    };
    publish_event(&stack.publisher, event_envelope(SOURCE_ID_UNSPECIFIED, 80, BusId::default().0, Some(Origin::Internal), progress));
    wait_until(
        || stack.store.input_device_summaries(0).iter().any(|panel| panel.instance_count == instance_count),
        CONFIRMATION_DEADLINE,
    );
}

fn find_the_lamp(stack: &RegistryTestStack) {
    seed_physical_via_discovery(&stack.publisher, 70, SHORT, DeviceType::Dt8Color, &stack.store);
}

type Find = fn(&RegistryTestStack, u8);

#[test]
fn a_record_found_again_is_no_change_of_a_user() {
    let finds: [(SliceKey, Find); 2] = [(DEVICES, |stack, _| find_the_lamp(stack)), (PANELS, find_the_panel)];
    for (key, find) in finds {
        let (stack, flash) = stack_that_saves_until_told("who-changed-found-again");
        find(&stack, 2);
        wait_until(|| flash.load(key).is_ok() && !stack.store.a_user_changed(key), CONFIRMATION_DEADLINE);
        flash.fail_every_write_of(key);
        find(&stack, 3);
        name_the_lamp(&stack, "Hall");
        wait_until(|| stack.store.virtual_lamp_view(0, 1).name == "Hall", CONFIRMATION_DEADLINE);
        assert!(!stack.store.a_user_changed(key), "{key:?}");
    }
}

#[test]
fn a_record_a_scan_created_is_a_change_until_it_is_saved() {
    let stack = stack_that_never_saves(DEVICES, "who-changed-devices");
    find_the_lamp(&stack);
    wait_until(|| stack.store.a_user_changed(DEVICES), CONFIRMATION_DEADLINE);

    let stack = stack_that_never_saves(PANELS, "who-changed-panels");
    find_the_panel(&stack, 2);
    wait_until(|| stack.store.a_user_changed(PANELS), CONFIRMATION_DEADLINE);
}

#[test]
fn a_change_of_a_user_stays_one_until_it_is_saved() {
    let stack = stack_that_never_saves(LAMPS, "who-changed-lamps");
    name_the_lamp(&stack, "Hall");
    wait_until(|| stack.store.a_user_changed(LAMPS), CONFIRMATION_DEADLINE);
    seed_physical_via_discovery(&stack.publisher, 71, SHORT, DeviceType::Dt8Color, &stack.store);
    assert!(stack.store.a_user_changed(LAMPS), "an event after it does not take the mark away");
}

#[test]
fn a_saved_change_leaves_no_mark_for_the_next_write() {
    let saved = Arc::new(temp_slice_store("who-changed-saved"));
    let stack = spawn_registry_stack_with(RegistryStackOptions {
        slices: Some(Arc::clone(&saved) as Arc<dyn SliceStore>),
        ..RegistryStackOptions::default()
    });
    name_the_lamp(&stack, "Hall");
    wait_until(|| saved.load(LAMPS).is_ok(), CONFIRMATION_DEADLINE);
    wait_until(|| !stack.store.a_user_changed(LAMPS), CONFIRMATION_DEADLINE);
}

const REPLACEMENT: u8 = 9;

type Happens = fn() -> BusEventPayload;

fn bound_and_saved(label: &str) -> (RegistryTestStack, Arc<FailingSliceWrite>) {
    let (stack, flash) = stack_that_saves_until_told(label);
    find_the_lamp(&stack);
    seed_physical_via_discovery(&stack.publisher, 72, REPLACEMENT, DeviceType::Dt8Color, &stack.store);
    let bind = VirtualLampBindCommand { adapter_id: 0, virtual_lamp_id: 1, physical_short_address: SHORT };
    publish_cmd(&stack.publisher, command_envelope(SOURCE_ID_UNSPECIFIED, 91, BusId::default().0, Some(Origin::Api), bind));
    wait_until(|| stack.store.virtual_lamp_view(0, 1).binding_short == Some(SHORT), CONFIRMATION_DEADLINE);
    let changed = |key| stack.store.a_user_changed(key);
    wait_until(|| flash.load(LAMPS).is_ok() && !changed(LAMPS) && !changed(DEVICES), CONFIRMATION_DEADLINE);
    (stack, flash)
}

fn evicts() -> BusEventPayload {
    DaliDiscoveryScanReconciledEvent { registry_adapter_id: 0, confirmed_mask: 1 << REPLACEMENT }.into()
}

fn moves() -> BusEventPayload {
    let free = REPLACEMENT + 1;
    DaliAddressingCompletedEvent {
        registry_adapter_id: 0,
        old_short_address: SHORT,
        new_short_address: free,
        operation_key: fixed_text_32(""),
        error: None,
    }
    .into()
}

fn replaces() -> BusEventPayload {
    DaliDeviceReplacedEvent {
        registry_adapter_id: 0,
        failed_short_address: SHORT,
        replacement_short_address: REPLACEMENT,
        restored_metadata_and_overrides: true,
        operation_key: fixed_text_32(""),
        error: None,
    }
    .into()
}

#[test]
fn a_lamp_evicted_moved_or_replaced_is_a_change_of_everything_that_named_it() {
    let table: [(Happens, SliceKey, u8); 5] = [
        (evicts, DEVICES, DISCOVERY_EVICT_MISS_THRESHOLD),
        (evicts, LAMPS, DISCOVERY_EVICT_MISS_THRESHOLD),
        (moves, DEVICES, 1),
        (moves, LAMPS, 1),
        (replaces, DEVICES, 1),
    ];
    for (event, key, times) in table {
        let (stack, flash) = bound_and_saved("who-changed-moved-lamp");
        flash.fail_every_write_of(key);
        for _ in 0..times {
            assert!(!stack.store.a_user_changed(key));
            publish_event(&stack.publisher, event_envelope(SOURCE_ID_UNSPECIFIED, 80, BusId::default().0, Some(Origin::Internal), event()));
        }
        wait_until(|| stack.store.a_user_changed(key), CONFIRMATION_DEADLINE);
    }
}
