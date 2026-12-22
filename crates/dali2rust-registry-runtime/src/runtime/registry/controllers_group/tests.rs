use dali2rust_contracts::msg::{ButtonAnswer, Dali103ButtonStatusReadEvent, ProbeAudience};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};

use super::super::buttons::tests::{booted, button, held_by_a_standby, scanned, store_with, NEW, OLD};
use super::super::buttons::DeviceKey;
use super::*;
use crate::test_support::{button_watch_patch, ProbeStore};

const ADAPTER: u8 = 0;
const GROUP: u8 = 31;
const OTHER_GROUP: u8 = 30;
const NOW_MS: u64 = 900;
const ARMED: u8 = 0x08;
const DISARMED: u8 = 0x00;

fn heard(store: &RegistryStore, key: DeviceKey, answer: ButtonAnswer, controllers_group: Option<u8>) {
    let read =
        Dali103ButtonStatusReadEvent { registry_adapter_id: key.0, short_address: key.1, answer, controllers_group };
    store.apply_button_status(&read, NOW_MS);
}

fn with_buttons() -> RegistryStore {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(8)));
    store.apply_button_read(NEW, Some(button(9)));
    store
}

fn in_group(group: u8) -> RegistryStore {
    let store = with_buttons();
    heard(&store, OLD, ButtonAnswer::Status(ARMED), Some(group));
    store
}

fn confirmed() -> RegistryStore {
    let store = in_group(GROUP);
    store.confirm_controllers_group(ADAPTER, GROUP);
    store
}

fn audience(store: &RegistryStore) -> ProbeAudience {
    store.controllers_group(ADAPTER).audience()
}

fn armed(store: &RegistryStore) -> Vec<u8> {
    store.controllers_group(ADAPTER).armed().collect()
}

#[test]
fn the_group_s_first_answer_confirms_it_and_is_written_once() {
    let store = in_group(GROUP);
    assert_eq!(audience(&store), ProbeAudience::GroupThenSegment(GROUP));
    store.dirty.take_redundancy_settings_dirty();
    store.confirm_controllers_group(ADAPTER, GROUP);
    assert_eq!(audience(&store), ProbeAudience::Group(GROUP));
    assert!(store.dirty.take_redundancy_settings_dirty());
    store.confirm_controllers_group(ADAPTER, GROUP);
    assert!(!store.dirty.take_redundancy_settings_dirty(), "a repeat writes no flash");
}

#[test]
fn an_answer_from_a_group_that_is_no_longer_ours_confirms_nothing() {
    let store = in_group(GROUP);
    store.dirty.take_redundancy_settings_dirty();
    store.confirm_controllers_group(ADAPTER, OTHER_GROUP);
    store.confirm_controllers_group(ADAPTER + 1, GROUP);
    store.confirm_controllers_group(u8::MAX, GROUP);
    assert_eq!(audience(&store), ProbeAudience::GroupThenSegment(GROUP));
    let without_a_number = with_buttons();
    without_a_number.confirm_controllers_group(ADAPTER, GROUP);
    assert_eq!(audience(&without_a_number), ProbeAudience::Segment);
    assert!(!without_a_number.controllers_group(ADAPTER).confirmed, "nothing to confirm");
    assert!(!store.dirty.take_redundancy_settings_dirty());
}

#[test]
fn one_adapter_s_confirmation_is_not_another_s() {
    let store = confirmed();
    let elsewhere = (ADAPTER + 1, OLD.1);
    scanned(&store, elsewhere);
    store.apply_button_read(elsewhere, Some(button(7)));
    heard(&store, elsewhere, ButtonAnswer::Status(ARMED), Some(GROUP));
    assert_eq!(store.controllers_group(ADAPTER + 1).audience(), ProbeAudience::GroupThenSegment(GROUP));
    store.confirm_controllers_group(ADAPTER + 1, GROUP);
    assert_eq!(store.controllers_group(ADAPTER + 1).audience(), ProbeAudience::Group(GROUP));
    assert_eq!(audience(&store), ProbeAudience::Group(GROUP));
}

#[test]
fn the_confirmation_is_kept_across_a_restart() {
    let slices = ProbeStore::default();
    confirmed().flush_dirty_slices(&slices);
    let restarted = booted(&slices);
    assert_eq!(audience(&restarted), ProbeAudience::Group(GROUP));
    assert!(!restarted.dirty.take_redundancy_settings_dirty());
}

#[test]
fn a_restart_before_the_group_answered_has_nothing_to_forget() {
    let slices = ProbeStore::default();
    in_group(GROUP).flush_dirty_slices(&slices);
    let restarted = booted(&slices);
    assert_eq!(audience(&restarted), ProbeAudience::GroupThenSegment(GROUP));
    assert!(!restarted.dirty.take_redundancy_settings_dirty(), "and writes no flash");
}

#[test]
fn a_peer_s_other_number_resets_the_confirmation_and_the_same_number_keeps_it() {
    let same = held_by_a_standby(&in_group(GROUP), confirmed());
    assert_eq!(audience(&same), ProbeAudience::Group(GROUP));
    let standby = confirmed();
    standby.dirty.take_redundancy_settings_dirty();
    let moved = held_by_a_standby(&in_group(OTHER_GROUP), standby);
    assert_eq!(audience(&moved), ProbeAudience::GroupThenSegment(OTHER_GROUP));
    assert!(moved.dirty.take_redundancy_settings_dirty(), "the reset outlives a restart");
    let back = held_by_a_standby(&in_group(GROUP), moved);
    assert_eq!(audience(&back), ProbeAudience::GroupThenSegment(GROUP), "an old answer proves nothing again");
}

#[test]
fn a_probe_during_a_reload_does_not_trust_the_answer_of_another_number() {
    let store = in_group(GROUP);
    store.write_inner().redundancy_settings.confirmed_groups[0] = Some(OTHER_GROUP);
    assert_eq!(audience(&store), ProbeAudience::GroupThenSegment(GROUP));
}

#[test]
fn a_confirmation_whose_number_was_lost_is_forgotten() {
    let slices = ProbeStore::default();
    let before = confirmed();
    before.dirty.take_buttons_dirty();
    before.flush_dirty_slices(&slices);
    assert!(slices.load(SliceKey::Buttons).is_err(), "the number is nowhere");
    let restarted = booted(&slices);
    assert_eq!(audience(&restarted), ProbeAudience::Segment);
    assert!(restarted.dirty.take_redundancy_settings_dirty());
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(audience(&restarted), ProbeAudience::GroupThenSegment(GROUP), "the number returned, its proof did not");
}

#[test]
fn a_number_that_only_was_not_read_yet_keeps_its_confirmation() {
    let slices = ProbeStore::default();
    confirmed().flush_dirty_slices(&slices);
    slices.fail_reads_of(Some(SliceKey::Buttons));
    let restarted = booted(&slices);
    assert_eq!(audience(&restarted), ProbeAudience::Segment);
    slices.fail_reads_of(None);
    read_held_slices(&restarted, &slices);
    assert_eq!(audience(&restarted), ProbeAudience::Group(GROUP));
    assert!(!restarted.dirty.take_redundancy_settings_dirty(), "nothing was forgotten meanwhile");
}

#[test]
fn a_late_read_that_brings_another_number_forgets_the_confirmation() {
    let slices = ProbeStore::default();
    confirmed().flush_dirty_slices(&slices);
    in_group(OTHER_GROUP).flush_dirty_slices(&slices);
    slices.fail_reads_of(Some(SliceKey::Buttons));
    let restarted = booted(&slices);
    slices.fail_reads_of(None);
    read_held_slices(&restarted, &slices);
    assert_eq!(audience(&restarted), ProbeAudience::GroupThenSegment(OTHER_GROUP));
}

fn read_held_slices(store: &RegistryStore, slices: &ProbeStore) {
    let (held, snapshot) = store.held_snapshot(slices, 1).expect("a held slice");
    store.hydrate_counts_of(&snapshot, 1, held);
}

#[test]
fn stored_rows_no_adapter_or_group_can_have_are_dropped() {
    let row = |adapter_id, group| PersistableControllersGroup { adapter_id, group };
    let last = u8::try_from(MAX_DIRTY_ADAPTERS - 1).expect("few adapters");
    let rows = [row(0, 32), row(last, 0), row(last + 1, 3), row(u8::MAX, GROUP)];
    let restored = restored_confirmed_groups(&rows);
    assert_eq!(restored[0], None, "there is no device group 32");
    assert_eq!(restored[usize::from(last)], Some(0));
    assert_eq!(persistable_confirmed_groups(&restored).len(), 1);
}

#[test]
fn a_button_may_act_while_its_controller_is_enabled_or_nobody_has_read_it() {
    let store = with_buttons();
    assert_eq!(armed(&store), [OLD.1, NEW.1], "enabled from the factory, and nobody read otherwise");
    heard(&store, OLD, ButtonAnswer::Status(DISARMED), None);
    assert_eq!(armed(&store), [NEW.1]);
    heard(&store, OLD, ButtonAnswer::Status(ARMED), None);
    assert_eq!(armed(&store), [OLD.1, NEW.1]);
    assert_eq!(store.controllers_group(ADAPTER + 1).armed_buttons, 0, "another segment's buttons");
}

#[test]
fn a_button_that_is_gone_or_forgotten_does_not_answer_the_segment() {
    let store = in_group(GROUP);
    for expected in [vec![OLD.1, NEW.1], vec![OLD.1, NEW.1], vec![NEW.1]] {
        heard(&store, OLD, ButtonAnswer::Silence, None);
        assert_eq!(armed(&store), expected);
    }
    store.forget_input_device(NEW.0, NEW.1);
    assert_eq!(armed(&store), [] as [u8; 0]);
}

#[test]
fn the_button_watch_switch_changes_neither_the_audience_nor_the_warning() {
    let store = confirmed();
    let before = store.controllers_group(ADAPTER);
    store.apply_poller_settings_from_command(&button_watch_patch(false));
    assert_eq!(store.controllers_group(ADAPTER), before);
}

mod membership;
