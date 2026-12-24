use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::write_slice;

use super::super::withheld_slices::HeldSlices;
use super::moved_records_tests::{a_button_with_an_action, cut_after, PANELS, WRITES_OF_A_BUTTON};
use super::replacements::tests::intent;
use super::tests::{booted, button, scanned, store_with, NEW, OLD};
use super::*;
use crate::test_support::ProbeStore;

const BURNT: u8 = 8;
const NEWCOMER: u8 = 9;

fn a_replacement_on_its_way() -> RegistryStore {
    let store = a_button_with_an_action();
    store.apply_button_read(NEW, Some(button(NEWCOMER)));
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), Ok(()));
    store
}

fn found_at_home(store: &RegistryStore) {
    store.apply_button_read(OLD, Some(button(NEWCOMER)));
}

fn listed(store: &RegistryStore) -> Vec<DeviceKey> {
    let inner = store.read_inner();
    let mut devices: Vec<DeviceKey> = inner.input_devices.keys().copied().collect();
    devices.sort_unstable();
    devices
}

fn rows(store: &RegistryStore) -> Vec<DeviceKey> {
    let inner = store.read_inner();
    inner.buttons.devices().collect()
}

#[test]
fn a_replacement_cut_by_a_power_loss_is_whole_or_not_begun_after_the_boot() {
    for writes in 0..=WRITES_OF_A_BUTTON {
        let (_, flash) = cut_after(writes, &a_replacement_on_its_way(), found_at_home);
        let rebooted = booted(&flash);
        let at_home = rebooted.input_device_button(OLD.0, OLD.1);
        let expected = if at_home == Some(button(NEWCOMER)) { vec![OLD] } else { vec![OLD, NEW] };
        assert_eq!(listed(&rebooted), expected, "cut after {writes}: {at_home:?}");
        assert_eq!(rows(&rebooted), expected, "cut after {writes}");
        found_at_home(&rebooted);
        assert_eq!((listed(&rebooted), rows(&rebooted)), (vec![OLD], vec![OLD]), "cut after {writes}");
    }
}

#[test]
fn a_device_a_scan_finds_where_the_newcomer_stood_is_no_leftover_of_the_replacement() {
    let store = a_replacement_on_its_way();
    found_at_home(&store);
    scanned(&store, NEW);
    let flash = ProbeStore::default();
    store.flush_dirty_slices(&flash);
    assert_eq!(listed(&booted(&flash)), [OLD, NEW]);
}

fn stored_with_a_row_of_no_device() -> ProbeStore {
    let flash = ProbeStore::default();
    let both = store_with(&[OLD, NEW]);
    both.apply_button_read(OLD, Some(button(BURNT)));
    both.apply_button_read(NEW, Some(button(NEWCOMER)));
    both.flush_dirty_slices(&flash);
    let one = ProbeStore::default();
    store_with(&[OLD]).flush_dirty_slices(&one);
    write_slice(&flash, PANELS, &one.load(PANELS).expect("a stored bank"));
    flash
}

#[test]
fn a_stored_button_without_its_device_is_dropped_at_the_boot_and_from_the_flash() {
    let flash = stored_with_a_row_of_no_device();
    let store = booted(&flash);
    assert_eq!(rows(&store), [OLD]);
    store.flush_dirty_slices(&flash);
    let again = booted(&flash);
    assert!(!again.dirty.unflushed(SliceKey::Buttons), "nothing is left to drop");
    assert_eq!(rows(&again), [OLD]);
}

#[test]
fn a_stored_button_waits_for_the_device_list_that_was_not_read() {
    let flash = stored_with_a_row_of_no_device();
    flash.fail_reads_of(Some(PANELS));
    let store = booted(&flash);
    assert_eq!(rows(&store), [OLD, NEW]);
    store.hydrate_counts_of(&flash, 1, HeldSlices::read_after_writing(&[SliceKey::Buttons]));
    assert_eq!(rows(&store), [OLD, NEW], "read again alone, the devices still wait");
    flash.fail_reads_of(None);
    store.hydrate_from_store(&flash, 1);
    assert_eq!(rows(&store), [OLD]);
}

#[test]
fn a_stored_button_outlives_a_device_list_of_another_version() {
    let flash = stored_with_a_row_of_no_device();
    write_slice(&flash, PANELS, &[0xFF]);
    assert_eq!(rows(&booted(&flash)), [OLD, NEW]);
}
