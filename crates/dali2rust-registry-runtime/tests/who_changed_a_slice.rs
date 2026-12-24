mod support;

use std::sync::Arc;

use dali2rust_bus::BusId;
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{fixed_text_64, DeviceType, Origin, VirtualLampConfigUpdateCommand};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::VirtualLampReadPort;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::{temp_slice_store, wait_until, FailingSliceWrite};
use support::{
    publish_cmd, seed_physical_via_discovery, spawn_registry_stack_with, RegistryStackOptions, RegistryTestStack,
    CONFIRMATION_DEADLINE,
};

const LAMPS: SliceKey = SliceKey::VirtualLamps { adapter_id: 0 };
const DEVICES: SliceKey = SliceKey::PhysicalDeviceBank { adapter_id: 0, bank: 0 };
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

#[test]
fn a_device_found_on_the_wire_is_no_change_of_a_user_and_a_name_is() {
    let stack = stack_that_never_saves(DEVICES, "who-changed-devices");
    seed_physical_via_discovery(&stack.publisher, 70, SHORT, DeviceType::Dt8Color, &stack.store);
    name_the_lamp(&stack, "Hall");
    wait_until(|| stack.store.virtual_lamp_view(0, 1).name == "Hall", CONFIRMATION_DEADLINE);
    assert!(!stack.store.a_user_changed(DEVICES), "the scan found it");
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
