use dali2rust_contracts::msg::ButtonPortMode;
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::registry::RegistryReadPort;
use dali2rust_platform::arbitration::AnswerInputs;

use super::super::super::input_devices::InstanceReadback;
use super::super::super::key_actions::tests::with_an_action;
use super::super::replacements::tests::intent;
use super::super::tests::{booted, button, scanned, store_with, NEW, OLD};
use super::*;
use crate::test_support::ProbeStore;

const AT_MS: u64 = 500;
const SCHEME: u8 = 2;
const FILTER: [u8; 3] = [0x0E, 0, 0];
const GROUP: u8 = 9;
const LONG: u8 = 40;
const BRIGHT: u8 = 77;

fn four_keys(serial: u8) -> dali2rust_contracts::msg::ButtonReadout {
    dali2rust_contracts::msg::ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button(serial) }
}

fn configured(store: &RegistryStore, key: DeviceKey, instance_number: u8) {
    let read = InstanceReadback {
        instance_status: Some(INSTANCE_STATUS_ACTIVE),
        event_scheme: Some(SCHEME),
        event_filter: Some(FILTER),
        instance_groups: [Some(Some(GROUP)), Some(None), None],
        timers: [None, None, Some(LONG), None],
        feedback_active_brightness: Some(BRIGHT),
        ..InstanceReadback::default()
    };
    assert!(store.apply_instance_readback(key.0, key.1, instance_number, &read, AT_MS));
}

fn a_burnt_and_a_new_button() -> RegistryStore {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(four_keys(8)));
    store.apply_button_read(NEW, Some(four_keys(9)));
    assert!(store.patch_input_device_metadata(OLD.0, OLD.1, Some(Some("Hall".to_string())), None, None));
    with_an_action(&store, OLD);
    with_an_action(&store, NEW);
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), Ok(()));
    store
}

fn serial_at(store: &RegistryStore, key: DeviceKey) -> Option<u8> {
    store.input_device_button(key.0, key.1).map(|button| button.identity.serial[7])
}

fn actions_at(store: &RegistryStore, key: DeviceKey) -> usize {
    store.key_actions().into_iter().filter(|(at, _)| at.device() == key).count()
}

#[test]
fn a_copy_carries_what_was_read_and_names_nothing_else() {
    let store = store_with(&[OLD]);
    configured(&store, OLD, 1);
    let copy = store.input_instance_copy(OLD, NEW.1, 1).expect("a listed instance");
    let bits = [
        InstancePatchField::EventScheme,
        InstancePatchField::EventFilter,
        InstancePatchField::InstanceEnabled,
        InstancePatchField::InstanceGroup0,
        InstancePatchField::InstanceGroup1,
        InstancePatchField::TimerRepeat,
    ];
    assert_eq!(copy.configure.patch_mask, bits.into_iter().fold(0, |mask, field| mask | field.bit()));
    assert_eq!((copy.configure.short_address, copy.configure.instance_number), (NEW.1, 1));
    assert_eq!((copy.configure.event_scheme, copy.configure.event_filter), (SCHEME, FILTER));
    assert_eq!(copy.configure.instance_groups, [Some(GROUP), None, None]);
    assert_eq!(copy.configure.timer_multipliers[2], Some(LONG));
    assert!(copy.configure.instance_enabled);
    assert_eq!(copy.feedback.patch_mask, FeedbackPatchField::ActiveBrightness.bit());
    assert_eq!((copy.feedback.short_address, copy.feedback.active_brightness), (NEW.1, BRIGHT));
    assert!(store.input_instance_copy(OLD, NEW.1, 3).is_none());
}

#[test]
fn a_new_button_takes_the_address_and_the_name_and_keeps_its_own_serial_number() {
    let store = a_burnt_and_a_new_button();
    configured(&store, NEW, 1);
    assert_eq!(store.replace_button(OLD, NEW, button(9).identity.serial), [OLD, NEW]);
    assert_eq!((serial_at(&store, OLD), serial_at(&store, NEW)), (Some(9), None));
    let device = store.input_device_detail(OLD.0, OLD.1).expect("the old address");
    assert_eq!(device.summary.name.as_deref(), Some("Hall"));
    assert_eq!(device.instances[0].event_scheme.value, Some(SCHEME));
    assert!(store.input_device_detail(NEW.0, NEW.1).is_none());
    assert_eq!((actions_at(&store, OLD), actions_at(&store, NEW)), (1, 0));
    assert_eq!(store.known_input_short_addresses(OLD.0), 1 << OLD.1);
    let retracted: Vec<DeviceKey> = store.read_inner().retracted_inputs.keys().copied().collect();
    assert_eq!(retracted, [NEW]);
}

#[test]
fn the_unit_on_the_wire_forgets_the_sensors_of_both_addresses_with_the_exchange() {
    const LIGHT_SENSOR: u8 = 4;
    let store = a_burnt_and_a_new_button();
    for key in [OLD, NEW] {
        let sensor = InstanceReadback { instance_type: Some(LIGHT_SENSOR), ..InstanceReadback::default() };
        assert!(store.apply_instance_readback(key.0, key.1, 1, &sensor, 0));
    }
    let sink = std::sync::Arc::new(AnswerInputs::new());
    store.install_bus_unit_sink(std::sync::Arc::clone(&sink));
    let push = InstanceReadback { instance_type: Some(1), ..InstanceReadback::default() };
    assert!(store.apply_instance_readback(NEW.0, NEW.1, 1, &push, 0));
    assert!(sink.is_sensor(OLD.1, 1) && sink.is_sensor(NEW.1, 1));
    store.replace_button(OLD, NEW, button(9).identity.serial);
    assert!(!sink.is_sensor(OLD.1, 1) && !sink.is_sensor(NEW.1, 1));
}

#[test]
fn the_exchange_is_stored_and_a_second_report_of_it_changes_nothing() {
    let slices = ProbeStore::default();
    let store = a_burnt_and_a_new_button();
    store.flush_dirty_slices(&slices);
    store.replace_button(OLD, NEW, button(9).identity.serial);
    store.flush_dirty_slices(&slices);
    let rebooted = booted(&slices);
    assert_eq!((serial_at(&rebooted, OLD), serial_at(&rebooted, NEW)), (Some(9), None));
    assert_eq!((actions_at(&rebooted, OLD), actions_at(&rebooted, NEW)), (1, 0));
    assert_eq!(store.replace_button(OLD, NEW, button(9).identity.serial), []);
    assert_eq!(serial_at(&store, OLD), Some(9));
}

#[test]
fn an_ordinary_panel_replaces_nothing_and_stays_listed() {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(four_keys(8)));
    assert_eq!(store.replace_button(OLD, NEW, button(9).identity.serial), []);
    assert!(store.input_device_detail(NEW.0, NEW.1).is_some());
    assert_eq!(serial_at(&store, OLD), Some(8));
}

#[test]
fn a_reset_button_keeps_its_name_and_forgets_its_actions_and_what_was_set() {
    let store = a_burnt_and_a_new_button();
    configured(&store, OLD, 1);
    assert_eq!(store.reset_button(OLD), [OLD]);
    let device = store.input_device_detail(OLD.0, OLD.1).expect("listed");
    assert_eq!(device.summary.name.as_deref(), Some("Hall"));
    assert_eq!(device.instances.len(), 4);
    assert!(device.instances.iter().all(|instance| instance.event_scheme.value.is_none()));
    assert_eq!((actions_at(&store, OLD), actions_at(&store, NEW)), (0, 1));
    assert!(store.dirty.take_input_devices_dirty());
    scanned(&store, OLD);
    assert_eq!(serial_at(&store, OLD), Some(8));
}
