use dali2rust_contracts::msg::{fixed_text_64, BusUnitNvmObservedEvent, BusUnitNvmRow, RedundancySettingsUpdateCommand};
use dali2rust_domain::registry::{BusUnitSetter, DaliSettingsReadPort};

use super::*;

const BOTH: u32 = 1 << GROUP | 1 << OTHER_GROUP;
const GROUP_OF_THE_WIRE: u32 = 1 << 5;

fn redundancy(store: &RegistryStore, enabled: bool) {
    store.apply_redundancy_settings_from_command(&RedundancySettingsUpdateCommand {
        patch_mask: RedundancySettingsUpdateCommand::PATCH_ENABLED,
        enabled,
        standby_role: false,
        probe_interval_ms: 0,
        takeover_after_missed: 0,
        boot_listen_ms: 0,
        peer_device_short_address: u8::MAX,
        peer_url: fixed_text_64(""),
    });
}

fn primary() -> RegistryStore {
    let store = in_group(GROUP);
    redundancy(&store, true);
    store
}

fn renumbered(store: RegistryStore) -> RegistryStore {
    held_by_a_standby(&in_group(OTHER_GROUP), store)
}

fn device_groups(store: &RegistryStore) -> u32 {
    store.dali_settings_view().device_groups
}

fn moved_by_the_wire(store: &RegistryStore, device_groups: u32, wire_sequence: u32) {
    let row = store.dali_settings_row();
    let adopted = row.bus_unit_nvm();
    let observed = BusUnitNvmRow { device_groups, ..adopted };
    let evidence =
        BusUnitNvmObservedEvent { adopted, adopted_revision: row.bus_unit_revision, observed, wire_sequence };
    store.apply_bus_unit_evidence(&evidence).expect("newer");
}

#[test]
fn a_primary_given_another_number_stays_where_its_standby_still_asks() {
    let standby = confirmed();
    let primary = renumbered(primary());
    assert_eq!(audience(&primary), ProbeAudience::GroupThenSegment(OTHER_GROUP));
    assert_eq!(audience(&standby), ProbeAudience::Group(GROUP), "nothing told it of the new number yet");
    assert_eq!(device_groups(&primary), BOTH);
    assert_eq!(primary.dali_settings_view().set_by.device_groups, BusUnitSetter::Controller);
}

#[test]
fn without_redundancy_the_replaced_group_is_left_at_once() {
    let single = renumbered(in_group(GROUP));
    assert_eq!(device_groups(&single), 1 << OTHER_GROUP);
}

#[test]
fn switching_redundancy_off_leaves_the_replaced_groups_and_no_other() {
    let store = primary();
    moved_by_the_wire(&store, 1 << GROUP | GROUP_OF_THE_WIRE, 1);
    let store = renumbered(store);
    store.dirty.take_dali_settings_dirty();
    redundancy(&store, true);
    assert_eq!(device_groups(&store), BOTH | GROUP_OF_THE_WIRE);
    assert!(!store.dirty.take_dali_settings_dirty());
    redundancy(&store, false);
    assert_eq!(device_groups(&store), 1 << OTHER_GROUP | GROUP_OF_THE_WIRE);
    assert!(store.dirty.take_dali_settings_dirty());
}

#[test]
fn a_controller_put_out_of_every_group_joins_the_ones_it_had_joined() {
    let store = renumbered(primary());
    moved_by_the_wire(&store, 0, 1);
    assert_eq!(device_groups(&store), BOTH);
    redundancy(&store, false);
    moved_by_the_wire(&store, 0, 2);
    assert_eq!(device_groups(&store), 1 << OTHER_GROUP);
}

#[test]
fn a_restarted_primary_still_knows_which_groups_it_joined() {
    let slices = ProbeStore::default();
    renumbered(primary()).flush_dirty_slices(&slices);
    let restarted = booted(&slices);
    assert_eq!(device_groups(&restarted), BOTH);
    assert!(!restarted.dirty.take_redundancy_settings_dirty(), "a read slice is not written back");
    moved_by_the_wire(&restarted, 0, 1);
    assert_eq!(device_groups(&restarted), BOTH);
    redundancy(&restarted, false);
    assert_eq!(device_groups(&restarted), 1 << OTHER_GROUP);
}

#[test]
fn a_new_number_alone_writes_the_groups_joined_for_the_pair() {
    let store = primary();
    store.dirty.take_redundancy_settings_dirty();
    let store = renumbered(store);
    assert!(store.dirty.take_redundancy_settings_dirty());
    let store = renumbered(store);
    assert!(!store.dirty.take_redundancy_settings_dirty(), "the same number is no news");
}

fn restarted_without(store: &RegistryStore, lost: &[SliceKey]) -> RegistryStore {
    let slices = ProbeStore::default();
    store.flush_dirty_slices(&slices);
    slices.fail_reads_of_each(lost);
    booted(&slices)
}

#[test]
fn a_primary_that_lost_its_number_takes_its_only_group_back() {
    let restarted = restarted_without(&primary(), &[SliceKey::Buttons]);
    assert_eq!(device_groups(&restarted), 1 << GROUP);
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(audience(&restarted), ProbeAudience::GroupThenSegment(GROUP));
    assert_eq!(device_groups(&restarted), 1 << GROUP);
}

#[test]
fn a_group_taken_back_without_a_search_is_left_like_any_other() {
    let restarted = restarted_without(&in_group(GROUP), &[SliceKey::Buttons]);
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(device_groups(&restarted), 1 << GROUP);
    assert_eq!(device_groups(&renumbered(restarted)), 1 << OTHER_GROUP);
}

#[test]
fn a_primary_that_lost_its_number_among_several_groups_stays_in_them_and_searches() {
    let restarted = restarted_without(&renumbered(primary()), &[SliceKey::Buttons]);
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(audience(&restarted), ProbeAudience::Segment, "either could be the number");
    assert_eq!(device_groups(&restarted), BOTH);
    heard(&restarted, OLD, ButtonAnswer::Status(ARMED), Some(29));
    assert_eq!(device_groups(&restarted), BOTH | 1 << 29);
}

#[test]
fn redundancy_switched_off_before_the_number_is_known_settles_with_the_number() {
    let restarted = restarted_without(&renumbered(primary()), &[SliceKey::Buttons]);
    redundancy(&restarted, false);
    assert_eq!(device_groups(&restarted), BOTH);
    restarted.apply_button_read(OLD, Some(button(8)));
    heard(&restarted, OLD, ButtonAnswer::Status(ARMED), Some(OTHER_GROUP));
    assert_eq!(device_groups(&restarted), 1 << OTHER_GROUP);
}

#[test]
fn a_primary_that_lost_its_unit_and_its_number_returns_to_the_groups_it_joined() {
    let restarted = restarted_without(&primary(), &[SliceKey::Buttons, SliceKey::DaliSettings]);
    assert_eq!(device_groups(&restarted), 1 << GROUP);
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(audience(&restarted), ProbeAudience::GroupThenSegment(GROUP));
}

fn renumbered_with_the_pair_unread(stored: &RegistryStore) -> RegistryStore {
    let slices = ProbeStore::default();
    stored.flush_dirty_slices(&slices);
    slices.fail_reads_of(Some(SliceKey::RedundancySettings));
    let restarted = booted(&slices);
    in_group(OTHER_GROUP).flush_dirty_slices(&slices);
    let (reading, snapshot) = restarted.reload_snapshot(&slices, &[SliceKey::Buttons], 1);
    restarted.hydrate_counts_of(&snapshot, 1, reading);
    assert_eq!(device_groups(&restarted), BOTH, "a standby may be asking there");
    slices.fail_reads_of(None);
    read_held_slices(&restarted, &slices);
    restarted
}

#[test]
fn settings_of_the_pair_that_were_not_read_yet_decide_once_they_are() {
    assert_eq!(device_groups(&renumbered_with_the_pair_unread(&primary())), BOTH);
    let single = primary();
    redundancy(&single, false);
    assert_eq!(device_groups(&renumbered_with_the_pair_unread(&single)), 1 << OTHER_GROUP);
}
