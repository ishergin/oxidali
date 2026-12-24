use dali2rust_contracts::msg::{ButtonAnswer, ButtonCounters, Dali103ButtonStatusReadEvent, BUTTON_COUNTERS};

use super::super::tests::{button, scanned, store_with, store_with_a_button, NEW, OLD};
use super::super::{hydrate_buttons_inner, persistable_snapshot, DeviceKey};
use super::*;

const READ_AT_MS: u64 = 60_000;
const COUNTERS: ButtonCounters = [7; BUTTON_COUNTERS];
const HELD: Option<ButtonStatisticsCopy> = Some(ButtonStatisticsCopy { read_at_ms: READ_AT_MS, counters: Some(COUNTERS) });

fn read(store: &RegistryStore, (registry_adapter_id, short_address): DeviceKey, counters: Option<ButtonCounters>) -> bool {
    let read = Dali103ButtonStatisticsReadEvent { registry_adapter_id, short_address, counters };
    store.apply_button_statistics(&read, READ_AT_MS)
}

fn counted() -> RegistryStore {
    let store = store_with_a_button(OLD);
    assert!(read(&store, OLD, Some(COUNTERS)));
    store
}

fn held(store: &RegistryStore, key: DeviceKey) -> Option<ButtonStatisticsCopy> {
    store.button_statistics(key.0, key.1)
}

#[test]
fn counters_are_held_with_the_time_they_were_read_and_only_for_a_button() {
    let store = store_with_a_button(OLD);
    scanned(&store, NEW);
    assert_eq!(held(&store, OLD), None);
    assert!(read(&store, OLD, Some(COUNTERS)));
    assert_eq!(held(&store, OLD), HELD);
    assert!(!read(&store, NEW, Some(COUNTERS)), "no button is known there");
    assert!(read(&store, OLD, None));
    assert_eq!(held(&store, OLD), Some(ButtonStatisticsCopy { read_at_ms: READ_AT_MS, counters: None }));
}

#[test]
fn counters_belong_to_the_button_and_not_to_its_address() {
    let store = counted();
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(held(&store, OLD), HELD, "the same button was scanned again");
    store.apply_button_read(OLD, Some(button(9)));
    assert_eq!(held(&store, OLD), None, "another button answers there");
}

#[test]
fn a_silence_and_an_imported_record_keep_the_counters() {
    let store = counted();
    let silence = Dali103ButtonStatusReadEvent {
        registry_adapter_id: OLD.0, short_address: OLD.1, answer: ButtonAnswer::Silence, controllers_group: None,
    };
    store.apply_button_status(&silence, READ_AT_MS);
    let slice = persistable_snapshot(&store.read_inner());
    hydrate_buttons_inner(&mut store.write_inner(), &slice);
    assert_eq!(held(&store, OLD), HELD);
    let mut other = slice.clone();
    other.buttons[0].serial = button(9).identity.serial;
    hydrate_buttons_inner(&mut store.write_inner(), &other);
    assert_eq!(held(&store, OLD), None);
}

#[test]
fn counters_write_no_flash_and_do_not_outlive_a_restart_of_the_controller() {
    let store = store_with(&[OLD]);
    store.apply_button_read(OLD, Some(button(8)));
    store.dirty.take_buttons_dirty();
    read(&store, OLD, Some(COUNTERS));
    assert!(!store.dirty.take_buttons_dirty());
    assert_eq!(persistable_snapshot(&store.read_inner()), persistable_snapshot(&store_with_a_button(OLD).read_inner()));
}
