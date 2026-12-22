use dali2rust_contracts::msg::ButtonPortMode;
use dali2rust_domain::dali::dev103::instance_type::{ABSOLUTE_INPUT, PUSH_BUTTON};

use super::super::super::input_devices::InstanceReadback;
use super::super::tests::{button, scanned, store_with_a_button, NEW, OLD};
use super::*;

const SCHEME: u8 = 2;
const SCANNED_AT_MS: u64 = 500;

fn four_keys(store: &RegistryStore) -> ButtonReadout {
    store.apply_button_read(OLD, Some(ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button(8) }));
    for number in 0..4 {
        let read = InstanceReadback {
            instance_type: Some(PUSH_BUTTON),
            event_scheme: Some(SCHEME),
            ..InstanceReadback::default()
        };
        store.apply_instance_readback(OLD.0, OLD.1, number, &read, SCANNED_AT_MS);
    }
    store.input_device_button(OLD.0, OLD.1).expect("a button")
}

fn turn_into(store: &RegistryStore, mode: ButtonPortMode) {
    store.apply_button_read(OLD, Some(ButtonReadout { port_mode: Some(mode), ..button(8) }));
}

fn instances(store: &RegistryStore) -> Vec<(u8, Option<u8>, Option<u8>)> {
    let detail = store.input_device_detail(OLD.0, OLD.1).expect("a scanned device");
    detail.instances.iter().map(|i| (i.instance_number, i.instance_type, i.event_scheme.value)).collect()
}

#[test]
fn settings_with_another_port_mode_list_the_keys_anew_and_forget_what_was_set_on_them() {
    let store = store_with_a_button(OLD);
    let before = four_keys(&store);
    turn_into(&store, ButtonPortMode::EncoderAndTwoKeys);
    let revision = store.input_devices_revision();
    store.dirty.take_input_devices_dirty();
    assert!(store.relist_button(OLD, &before, Relisted::BySettings));
    let listed = [(0, Some(ABSOLUTE_INPUT), None), (1, Some(PUSH_BUTTON), None), (2, Some(PUSH_BUTTON), None)];
    assert_eq!(instances(&store), listed);
    assert_eq!(store.input_device_detail(OLD.0, OLD.1).expect("a device").summary.instance_count, 3);
    assert!(store.input_devices_revision() > revision);
    assert!(store.dirty.take_input_devices_dirty());
}

#[test]
fn a_scan_that_found_the_new_port_mode_keeps_what_it_has_just_read() {
    let store = store_with_a_button(OLD);
    let before = four_keys(&store);
    turn_into(&store, ButtonPortMode::EncoderAndTwoKeys);
    assert!(store.relist_button(OLD, &before, Relisted::ByTheScan));
    assert_eq!(instances(&store), [0, 1, 2].map(|number| (number, Some(PUSH_BUTTON), Some(SCHEME))));
}

#[test]
fn the_same_port_mode_an_unknown_one_and_another_button_list_nothing_anew() {
    let store = store_with_a_button(OLD);
    let before = four_keys(&store);
    let held = instances(&store);
    assert!(!store.relist_button(OLD, &before, Relisted::BySettings), "the same mode");
    turn_into(&store, ButtonPortMode::EncoderWithPushAndKey);
    let unknown = ButtonReadout { port_mode: None, ..before };
    assert!(!store.relist_button(OLD, &unknown, Relisted::BySettings), "the old mode was never read");
    let replaced = ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button(9) };
    assert!(!store.relist_button(OLD, &replaced, Relisted::BySettings), "another button took the address");
    scanned(&store, NEW);
    assert!(!store.relist_button(NEW, &before, Relisted::BySettings), "no button there");
    assert_eq!(instances(&store), held);
}
