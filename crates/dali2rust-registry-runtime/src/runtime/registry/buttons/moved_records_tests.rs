use std::sync::atomic::{AtomicUsize, Ordering};

use dali2rust_contracts::msg::ButtonPortMode;
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::registry::RegistryReadPort;
use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession};

use super::super::import_stage::StagedSlice;
use super::super::key_actions::tests::with_an_action;
use super::replacements::tests::intent;
use super::tests::{booted, button, scanned, store_with, NEW, OLD};
use super::*;
use crate::test_support::ProbeStore;

pub(super) const PANELS: SliceKey = SliceKey::InputDevices { bank: 0 };
const OF_A_BUTTON: [SliceKey; 3] = [PANELS, SliceKey::Buttons, SliceKey::KeyActions];

fn all_saved(store: &RegistryStore) {
    store.flush_dirty_slices(&ProbeStore::default());
    store.dirty.settle_edits(1);
    assert_eq!(changed(store), [], "a saved change is a change no more");
}

fn changed(store: &RegistryStore) -> Vec<SliceKey> {
    OF_A_BUTTON.into_iter().filter(|key| store.a_user_changed(*key)).collect()
}

pub(super) fn a_button_with_an_action() -> RegistryStore {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(8)));
    with_an_action(&store, OLD);
    all_saved(&store);
    store
}

#[test]
fn a_button_that_reads_the_same_at_its_address_is_an_observation() {
    let store = a_button_with_an_action();
    store.apply_button_read(OLD, Some(button(8)));
    store.apply_button_read(OLD, Some(ButtonReadout { generation: 9, ..button(8) }));
    assert!(store.dirty.unflushed(SliceKey::Buttons), "the new generation is saved");
    assert_eq!(changed(&store), []);
}

#[test]
fn a_button_that_moved_is_a_change_of_its_record_and_of_its_actions() {
    let store = a_button_with_an_action();
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(changed(&store), [SliceKey::Buttons, SliceKey::KeyActions]);
}

#[test]
fn a_button_that_moved_without_actions_leaves_the_actions_unchanged() {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(8)));
    all_saved(&store);
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(changed(&store), [SliceKey::Buttons]);
}

#[test]
fn another_button_at_the_address_and_a_device_proved_no_button_are_changes() {
    let store = a_button_with_an_action();
    store.apply_button_read(OLD, Some(button(9)));
    assert_eq!(changed(&store), [SliceKey::Buttons, SliceKey::KeyActions]);
    all_saved(&store);
    store.apply_button_read(OLD, None);
    assert_eq!(changed(&store), [SliceKey::Buttons]);
}

#[test]
fn a_replacement_a_scan_finishes_is_a_change_of_everything_it_moves() {
    let store = a_button_with_an_action();
    store.apply_button_read(NEW, Some(button(9)));
    with_an_action(&store, NEW);
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), Ok(()));
    all_saved(&store);
    assert_eq!(store.apply_button_read(OLD, Some(button(9))), [OLD, NEW]);
    assert_eq!(changed(&store), OF_A_BUTTON);
}

#[test]
fn a_replacement_a_scan_calls_off_is_a_change() {
    let store = a_button_with_an_action();
    store.apply_button_read(NEW, Some(button(9)));
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), Ok(()));
    all_saved(&store);
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(store.button_replacing(OLD.0, OLD.1, NEW.1), None);
    assert_eq!(changed(&store), [SliceKey::Buttons]);
}

#[test]
fn keys_listed_anew_for_another_port_mode_are_a_change_and_the_same_mode_is_none() {
    let store = a_button_with_an_action();
    store.write_inner().redundancy_settings.standby_role = true;
    store.follow_the_lead();
    let before = store.input_device_button(OLD.0, OLD.1).expect("a button");
    assert!(!store.relist_button(OLD, &before, Relisted::ByTheScan));
    assert_eq!(changed(&store), []);
    assert_eq!(changed(&with_its_keys_listed_anew(store)), OF_A_BUTTON);
}

fn with_its_keys_listed_anew(store: RegistryStore) -> RegistryStore {
    let before = store.input_device_button(OLD.0, OLD.1).expect("a button");
    store.apply_button_read(OLD, Some(ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button(8) }));
    assert!(store.relist_button(OLD, &before, Relisted::BySettings));
    store
}

#[test]
fn a_primary_that_only_read_another_port_mode_does_not_overrule_the_standby() {
    let store = with_its_keys_listed_anew(a_button_with_an_action());
    assert_eq!(store.key_actions().len(), 0);
    assert_eq!(changed(&store), []);
}

struct PowerCut<'a> {
    flash: &'a ProbeStore,
    writes_left: AtomicUsize,
}

impl SliceStore for PowerCut<'_> {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        self.flash.load(key)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        if !OF_A_BUTTON.contains(&key.family()) {
            return self.flash.begin_write(key);
        }
        let left = self.writes_left.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1));
        left.map_err(|_| StoreError::Backend("no power".into()))?;
        self.flash.begin_write(key)
    }
}

pub(super) const WRITES_OF_A_BUTTON: usize = 2 + SliceKey::INPUT_DEVICE_BANKS as usize;

pub(super) fn cut_after(writes: usize, before: &RegistryStore, change: impl Fn(&RegistryStore)) -> (ProbeStore, ProbeStore) {
    let (was, flash) = (ProbeStore::default(), ProbeStore::default());
    [&was, &flash].into_iter().for_each(|flash| {
        before.dirty.mark_input_devices_dirty();
        before.dirty.mark_buttons_dirty();
        before.dirty.mark_key_actions_dirty();
        before.flush_dirty_slices(flash);
    });
    let store = booted(&flash);
    change(&store);
    store.flush_dirty_slices(&PowerCut { flash: &flash, writes_left: AtomicUsize::new(writes) });
    (was, flash)
}

fn moved_copies(was: &ProbeStore, flash: &ProbeStore) -> Vec<StagedSlice> {
    let row = |key| Some(StagedSlice { key, bytes: flash.load(key).ok().filter(|bytes| was.load(key).ok().as_ref() != Some(bytes))? });
    OF_A_BUTTON.into_iter().filter_map(row).collect()
}

#[test]
fn a_deletion_cut_by_a_power_loss_never_leaves_a_name_of_the_device_that_is_gone() {
    for writes in 0..=WRITES_OF_A_BUTTON {
        let before = a_button_with_an_action();
        let (was, flash) = cut_after(writes, &before, |store| assert!(store.forget_input_device(OLD.0, OLD.1)));
        let rebooted = booted(&flash);
        let inner = rebooted.read_inner();
        let named = inner.buttons.at(OLD).is_some() || inner.key_actions.devices().any(|device| device == OLD);
        assert!(inner.input_devices.contains_key(&OLD) || !named, "cut after {writes}");
        let taken = booted(&was).copies_that_would_dangle(&moved_copies(&was, &flash));
        assert_eq!(taken, [], "the primary takes what is left after {writes}");
    }
}

#[test]
fn a_move_cut_by_a_power_loss_is_finished_by_the_next_scan() {
    for writes in 0..=WRITES_OF_A_BUTTON {
        let before = store_with(&[OLD]);
        before.apply_button_read(OLD, Some(button(8)));
        with_an_action(&before, OLD);
        let found_at_the_new_address = |store: &RegistryStore| {
            scanned(store, NEW);
            store.apply_button_read(NEW, Some(button(8)));
        };
        let (_, flash) = cut_after(writes, &before, found_at_the_new_address);
        let rebooted = booted(&flash);
        found_at_the_new_address(&rebooted);
        assert_eq!(rebooted.input_device_button(NEW.0, NEW.1), Some(button(8)), "cut after {writes}");
        assert_eq!(rebooted.input_device_button(OLD.0, OLD.1), None, "cut after {writes}");
        let at: Vec<DeviceKey> = rebooted.key_actions().into_iter().map(|(at, _)| at.device()).collect();
        assert_eq!(at, [NEW], "cut after {writes}");
    }
}
