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

const STRANGER: u8 = 10;

fn all_flushed(store: &RegistryStore) -> ProbeStore {
    let flash = ProbeStore::default();
    store.dirty.mark_buttons_dirty();
    store.dirty.mark_input_devices_dirty();
    store.flush_dirty_slices(&flash);
    flash
}

fn both_stand_after_a_boot_and_a_reload(flash: &ProbeStore, what: &str) {
    let store = booted(flash);
    let before = rows(&store);
    assert_eq!(listed(&store), [OLD, NEW], "{what}: the boot");
    for read in [vec![SliceKey::Buttons, PANELS], vec![SliceKey::Buttons], vec![PANELS]] {
        store.hydrate_counts_of(flash, 1, HeldSlices::read_after_writing(&read));
        assert_eq!((listed(&store), rows(&store)), (vec![OLD, NEW], before.clone()), "{what}: a reload of {read:?}");
    }
}

#[test]
fn another_device_at_the_address_the_newcomer_left_outlives_the_boot_and_every_reload() {
    for (what, found) in [("another button", Some(button(STRANGER))), ("a panel", None)] {
        let store = a_replacement_on_its_way();
        store.apply_button_read(NEW, found);
        found_at_home(&store);
        assert_eq!(listed(&store), [OLD, NEW], "{what}");
        both_stand_after_a_boot_and_a_reload(&all_flushed(&store), what);
    }
}

#[test]
fn another_device_at_the_left_address_outlives_a_cut_replacement() {
    for (what, found) in [("another button", Some(button(STRANGER))), ("a panel", None)] {
        let before = a_replacement_on_its_way();
        before.apply_button_read(NEW, found);
        for writes in 0..=WRITES_OF_A_BUTTON {
            let (_, flash) = cut_after(writes, &before, found_at_home);
            assert_eq!(listed(&booted(&flash)), [OLD, NEW], "{what}, cut after {writes}");
        }
    }
}

#[test]
fn a_device_found_later_at_the_left_address_needs_no_write_of_the_buttons_to_stay() {
    let store = a_replacement_on_its_way();
    found_at_home(&store);
    let flash = all_flushed(&store);
    store.flush_dirty_slices(&flash);
    flash.refuse_writes_to(Some(SliceKey::Buttons));
    scanned(&store, NEW);
    store.flush_dirty_slices(&flash);
    assert_eq!(listed(&booted(&flash)), [OLD, NEW]);
}

#[test]
fn a_device_list_newer_than_the_buttons_loses_nothing_to_a_reload() {
    let cut = cut_after(1, &a_replacement_on_its_way(), found_at_home).1;
    let newer = store_with(&[OLD, NEW]);
    write_slice(&cut, PANELS, &all_flushed(&newer).load(PANELS).expect("a stored bank"));
    let store = store_with(&[OLD, NEW]);
    store.hydrate_counts_of(&cut, 1, HeldSlices::read_after_writing(&[SliceKey::Buttons, PANELS]));
    assert_eq!(listed(&store), [OLD, NEW]);
}

#[test]
fn a_device_heard_at_the_left_address_before_the_list_was_whole_is_no_leftover() {
    type Heard = fn(&RegistryStore);
    let ways: [(&str, Heard); 3] = [
        ("a scan", |store| scanned(store, NEW)),
        ("a power cycle", |store| assert!(store.note_input_device_power_cycle(NEW.0, NEW.1, 1))),
        ("an identity read alone", |store| assert_eq!(store.apply_button_read(NEW, Some(button(STRANGER))), [NEW])),
    ];
    for (way, heard) in ways {
        let (_, flash) = cut_after(1, &a_replacement_on_its_way(), found_at_home);
        flash.fail_reads_of(Some(SliceKey::InputDevices { bank: 1 }));
        let store = booted(&flash);
        assert_eq!(listed(&store), [OLD, NEW], "an unread bank: nothing is settled");
        heard(&store);
        store.flush_dirty_slices(&flash);
        flash.fail_reads_of(None);
        assert_eq!(listed(&booted(&flash)), [OLD, NEW], "{way}");
    }
}

#[test]
fn a_reload_of_the_buttons_alone_drops_no_row_the_device_list_was_never_read_for() {
    let flash = stored_with_a_row_of_no_device();
    write_slice(&flash, PANELS, &[0xFF]);
    let store = booted(&flash);
    store.hydrate_counts_of(&flash, 1, HeldSlices::read_after_writing(&[SliceKey::Buttons]));
    assert_eq!(rows(&store), [OLD, NEW]);
}

fn with_the_mark_in_the_flash() -> (RegistryStore, ProbeStore) {
    let store = a_replacement_on_its_way();
    let flash = all_flushed(&store);
    flash.refuse_writes_to(Some(PANELS));
    found_at_home(&store);
    store.flush_dirty_slices(&flash);
    (store, flash)
}

#[test]
fn a_replacement_stays_unfinished_while_the_device_list_is_not_saved() {
    let (store, flash) = with_the_mark_in_the_flash();
    store.dirty.mark_buttons_dirty();
    store.flush_dirty_slices(&flash);
    assert_eq!(listed(&booted(&flash)), [OLD], "the write of the list was refused");

    let (_, flash) = with_the_mark_in_the_flash();
    flash.refuse_writes_to(None);
    flash.fail_reads_of(Some(SliceKey::InputDevices { bank: 1 }));
    let held = booted(&flash);
    for _ in 0..2 {
        held.dirty.mark_buttons_dirty();
        held.flush_dirty_slices(&flash);
    }
    flash.fail_reads_of(None);
    assert_eq!(listed(&booted(&flash)), [OLD], "a list that was not read is not written");
}

fn offered(store: &RegistryStore, flash: &ProbeStore) -> (Vec<u8>, (Option<usize>, u32)) {
    let bytes = store.export_slice(flash, SliceKey::Buttons).expect("the buttons");
    let row = store.slice_manifest(flash, 1).into_iter().find(|row| row.key == SliceKey::Buttons).expect("a row");
    assert_eq!(store.stored_version(flash, SliceKey::Buttons), Some((bytes.len(), row.crc32)));
    (bytes, (row.bytes, row.crc32))
}

#[test]
fn a_peer_is_offered_the_replacement_as_finished_and_deletes_no_device_after_a_cut_pull() {
    let (store, flash) = with_the_mark_in_the_flash();
    let (bytes, version) = offered(&store, &flash);
    assert_eq!(version, (Some(bytes.len()), dali2rust_platform::http_fetch::crc32(&bytes)));
    let standby = all_flushed(&store_with(&[OLD, NEW]));
    write_slice(&standby, SliceKey::Buttons, &bytes);
    let standing_by = booted(&standby);
    assert_eq!((listed(&standing_by), rows(&standing_by)), (vec![OLD, NEW], vec![OLD]));

    flash.refuse_writes_to(None);
    store.flush_dirty_slices(&flash);
    store.flush_dirty_slices(&flash);
    assert_eq!(flash.load(SliceKey::Buttons).expect("the buttons"), bytes, "saved as it was offered");
    assert_eq!(offered(&store, &flash), (bytes, version), "nothing to pull again");
}
