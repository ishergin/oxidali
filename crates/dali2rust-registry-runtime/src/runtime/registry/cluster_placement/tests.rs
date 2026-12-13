use dali2rust_contracts::msg::{
    ClusterPlacementEntity as Entity, ClusterPlacementSetting as Setting, ClusterPlacementUpdateCommand, ErrorCode,
    VirtualLampConfigUpdateCommand,
};
use dali2rust_domain::registry::{ClusterLampReadPort, HaPlacementReadPort};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};

use super::super::import_stage::StagedSlice;
use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
use super::super::virtual_lamps::VlRecord;
use crate::test_support::ProbeStore;
use super::*;

fn store_with_lamps(lamps: &[(u8, u8)]) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(2);
    let mut inner = store.write_inner();
    for key in lamps {
        inner.lamps.insert(*key, VlRecord::default());
    }
    drop(inner);
    store
}

fn command(adapter_id: u8, entity: Entity, setting: Setting, on: bool) -> ClusterPlacementUpdateCommand {
    ClusterPlacementUpdateCommand { adapter_id, entity, setting, on }
}

fn share(store: &RegistryStore, adapter_id: u8, lamp: u8, on: bool) -> Result<PlacementApplied, (ErrorCode, &'static str)> {
    store.apply_cluster_placement(&command(adapter_id, Entity::Lamp(lamp), Setting::ClusterLamp, on))
}

fn encoded(slice: &PersistableClusterPlacementSlice) -> Vec<u8> {
    encode_persistence_blob(&PersistenceEnvelope { version: CLUSTER_PLACEMENT_SLICE_VERSION, data: slice })
        .expect("encode")
}

#[test]
fn a_lamp_becomes_a_cluster_lamp_once_and_only_that_lamp_is_shared() {
    let store = store_with_lamps(&[(0, 1), (0, 2), (1, 1)]);
    assert_eq!(share(&store, 0, 1, true).expect("applied").lamp, Some(1));
    assert!(store.dirty.take_cluster_placement_dirty());
    assert_eq!(share(&store, 0, 1, true).expect("applied").lamp, None, "an unchanged flag announces nothing");
    assert!(!store.dirty.take_cluster_placement_dirty());
    assert_eq!(store.cluster_shared_lamps(0), 1 << 1);
    assert_eq!(store.cluster_shared_lamps(1), 0);
    assert!(store.cluster_lamp_info(0, 1).expect("info").shared);
    assert!(!store.cluster_lamp_info(0, 2).expect("info").shared);
    assert!(store.virtual_lamp_view_internal(0, 1).cluster_lamp);
    assert!(!store.virtual_lamp_view_internal(1, 1).cluster_lamp);
}

#[test]
fn a_lamp_that_does_not_exist_and_a_setting_that_does_not_fit_are_refused() {
    let store = store_with_lamps(&[(0, 1)]);
    assert_eq!(share(&store, 0, 9, true).err(), Some((ErrorCode::NotFound, "not_found")));
    let group = command(0, Entity::Group(3), Setting::ClusterLamp, true);
    assert_eq!(store.apply_cluster_placement(&group).err(), Some((ErrorCode::InvalidValue, PLACEMENT_REFUSED)));
    let group = command(0, Entity::Group(16), Setting::HaDevice, true);
    assert_eq!(store.apply_cluster_placement(&group).err(), Some((ErrorCode::InvalidValue, PLACEMENT_REFUSED)));
    assert!(!store.dirty.take_cluster_placement_dirty());
    assert_eq!(store.read_inner().cluster_placement, ClusterPlacement::default(), "a refusal leaves no row behind");
}

#[test]
fn a_deleted_lamp_takes_its_flag_with_it() {
    let store = store_with_lamps(&[(0, 4)]);
    share(&store, 0, 4, true).expect("applied");
    store.dirty.take_cluster_placement_dirty();
    assert!(store.apply_virtual_lamp_delete(0, 4));
    assert!(store.dirty.take_cluster_placement_dirty());
    store.write_inner().lamps.insert((0, 4), VlRecord::default());
    assert_eq!(store.cluster_shared_lamps(0), 0, "a lamp made again under the same number starts unshared");
}

#[test]
fn every_setting_round_trips_through_the_slice() {
    let store = store_with_lamps(&[(0, 1), (1, 63)]);
    share(&store, 1, 63, true).expect("lamp");
    for (adapter_id, entity) in
        [(0, Entity::Lamp(1)), (0, Entity::Group(15)), (0, Entity::SceneSelect), (1, Entity::InputDevice(63)), (0, Entity::NewEntities)]
    {
        store.apply_cluster_placement(&command(adapter_id, entity, Setting::HaDevice, true)).expect("ha device");
    }
    let slice = persistable_snapshot(&store.read_inner());
    assert_eq!(slice.adapters.len(), 2);
    assert!(slice.ha_cluster_new_entities);
    let decoded = decode_cluster_placement(&encoded(&slice)).expect("decodes");
    assert_eq!(decoded, slice);
    let fresh = store_with_lamps(&[(0, 1), (1, 63)]);
    hydrate_cluster_placement_inner(&mut fresh.write_inner(), &decoded);
    assert_eq!(fresh.read_inner().cluster_placement, store.read_inner().cluster_placement);
    assert_eq!(fresh.cluster_shared_lamps(1), 1 << 63);
}

#[test]
fn a_slice_naming_an_adapter_twice_or_out_of_range_does_not_decode() {
    let row = |adapter_id| PersistableClusterPlacementRow {
        adapter_id,
        cluster_lamps: 1,
        ha_cluster_lamps: 0,
        ha_cluster_groups: 0,
        ha_cluster_scene_select: false,
        ha_cluster_input_devices: 0,
    };
    let twice = PersistableClusterPlacementSlice { adapters: vec![row(0), row(0)], ha_cluster_new_entities: false };
    assert!(decode_cluster_placement(&encoded(&twice)).is_err());
    let beyond = u8::try_from(MAX_DIRTY_ADAPTERS).expect("adapters");
    let outside = PersistableClusterPlacementSlice { adapters: vec![row(beyond)], ha_cluster_new_entities: false };
    assert!(decode_cluster_placement(&encoded(&outside)).is_err());
}

#[test]
fn the_earlier_node_wide_flag_shares_every_existing_lamp_and_nothing_else() {
    let store = store_with_lamps(&[(0, 1), (0, 5), (1, 2)]);
    assert_eq!(store.carry_accept_single_lamps(), Carry::Nothing, "without the flag nothing is carried");
    store.write_inner().cluster_legacy_accept_single_lamps = true;
    assert_eq!(store.carry_accept_single_lamps(), Carry::Carried);
    assert_eq!(store.cluster_shared_lamps(0), (1 << 1) | (1 << 5));
    assert_eq!(store.cluster_shared_lamps(1), 1 << 2);
    assert_eq!(store.read_inner().cluster_placement.cluster_lamps(0), (1 << 1) | (1 << 5));
    assert!(store.read_inner().cluster_legacy_accept_single_lamps, "the flag stays until its placement is written");
    assert!(!store.dirty.take_cluster_settings_dirty());
    assert!(store.dirty.take_cluster_placement_dirty(), "the carried placement is written");
    store.spend_accept_single_lamps();
    assert!(!store.read_inner().cluster_legacy_accept_single_lamps);
    assert!(store.dirty.take_cluster_settings_dirty(), "the spent flag is written back");
    assert_eq!(store.carry_accept_single_lamps(), Carry::Nothing, "a spent flag carries nothing");
}

#[test]
fn the_earlier_flag_on_a_node_without_lamps_is_spent_and_a_lamp_made_later_is_not_shared() {
    let store = store_with_lamps(&[]);
    store.write_inner().cluster_legacy_accept_single_lamps = true;
    assert_eq!(store.carry_accept_single_lamps(), Carry::Carried, "the flag is carried with no lamp to carry it to");
    store.spend_accept_single_lamps();
    store.apply_virtual_lamp_config_patch(0, 4, VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED, None, false);
    assert_eq!(store.carry_accept_single_lamps(), Carry::Nothing);
    assert_eq!(store.cluster_shared_lamps(0), 0);
}

#[test]
fn the_earlier_flag_waits_while_a_virtual_lamp_slice_is_unread() {
    let store = store_with_lamps(&[(0, 1)]);
    store.write_inner().cluster_legacy_accept_single_lamps = true;
    store.dirty.withheld.settle(SliceKey::VirtualLamps { adapter_id: 1 }, true);
    assert_eq!(store.carry_accept_single_lamps(), Carry::Waiting);
    assert!(store.read_inner().cluster_legacy_accept_single_lamps, "the flag is kept for a start that reads every lamp");
    assert_eq!(store.cluster_shared_lamps(0), 0);
    assert!(!store.dirty.take_cluster_settings_dirty());
    store.dirty.withheld.settle(SliceKey::VirtualLamps { adapter_id: 1 }, false);
    assert_eq!(store.carry_accept_single_lamps(), Carry::Carried);
    assert_eq!(store.cluster_shared_lamps(0), 1 << 1);
}

#[test]
fn a_lamp_edited_while_its_slice_is_unread_keeps_its_stored_flag() {
    let store = store_with_lamps(&[(0, 3)]);
    assert!(share(&store, 0, 3, true).is_ok());
    store.write_inner().lamps.remove(&(0, 3));
    store.dirty.withheld.settle(SliceKey::VirtualLamps { adapter_id: 0 }, true);
    store.apply_virtual_lamp_config_patch(0, 3, VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED, None, false);
    assert_eq!(store.read_inner().cluster_placement.cluster_lamps(0), 1 << 3);
    assert!(is_cluster_lamp(&store.read_inner(), 0, 3));
}

#[test]
fn an_input_device_found_while_its_bank_is_unread_keeps_its_stored_placement() {
    const PANEL: u8 = 5;
    let found = dali2rust_contracts::msg::Dali103ScanProgressEvent {
        registry_adapter_id: 0,
        short_address: PANEL,
        presence_unproven: false,
        instance_count: 1,
        device_capabilities: None,
        device_status: None,
        version_number: None,
    };
    let store = store_with_lamps(&[]);
    assert!(store.apply_cluster_placement(&command(0, Entity::InputDevice(PANEL), Setting::HaDevice, true)).is_ok());
    store.dirty.withheld.settle(SliceKey::InputDevices { bank: 0 }, true);
    assert!(store.apply_input_scan_progress(&found, 1));
    assert!(store.ha_on_cluster(0, Entity::InputDevice(PANEL)), "an unread bank may hold this device already");
    store.write_inner().input_devices.clear();
    store.dirty.withheld.settle(SliceKey::InputDevices { bank: 0 }, false);
    assert!(store.apply_input_scan_progress(&found, 2));
    assert!(!store.ha_on_cluster(0, Entity::InputDevice(PANEL)), "a device born with its bank read takes the default");
}

#[test]
fn a_lamp_made_again_where_a_stale_flag_was_left_is_not_a_cluster_lamp() {
    let store = store_with_lamps(&[(0, 3)]);
    assert!(share(&store, 0, 3, true).is_ok());
    store.write_inner().lamps.remove(&(0, 3));
    assert!(!is_cluster_lamp(&store.read_inner(), 0, 3), "a flag without its lamp is not read");
    store.apply_virtual_lamp_config_patch(0, 3, VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED, None, false);
    assert!(!is_cluster_lamp(&store.read_inner(), 0, 3), "the new record starts without the flag");
    assert_eq!(store.read_inner().cluster_placement.cluster_lamps(0), 0);
}

#[test]
fn a_reloaded_placement_announces_every_lamp_it_may_have_moved() {
    let store = store_with_lamps(&[(0, 1), (0, 9), (1, 3)]);
    let watch = store.watch_reload(&[SliceKey::ClusterPlacement], 2);
    let replaced = store.replaced_entities(watch);
    assert_eq!((replaced.lamps_of(0), replaced.lamps_of(1)), ((1 << 1) | (1 << 9), 1 << 3));
}

fn upgraded_slices(lamps: &[(u8, u8)]) -> ProbeStore {
    let slices = ProbeStore::default();
    let earlier = store_with_lamps(lamps);
    earlier.write_inner().cluster_legacy_accept_single_lamps = true;
    (0..2).for_each(|adapter_id| earlier.dirty.mark_virtual_lamps_dirty(adapter_id));
    earlier.dirty.mark_cluster_settings_dirty();
    earlier.flush_dirty_slices(&slices);
    assert!(!slices.written().contains(&SliceKey::ClusterPlacement), "an earlier firmware has no placement");
    slices
}

fn boot(slices: &ProbeStore) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(2);
    store.hydrate_from_store(slices, 2);
    store
}

fn shared(store: &RegistryStore) -> (u64, u64) {
    (store.cluster_shared_lamps(0), store.cluster_shared_lamps(1))
}

#[test]
fn the_earlier_flag_is_spent_only_once_the_placement_it_became_is_written() {
    let slices = upgraded_slices(&[(0, 1), (1, 2)]);
    let first = boot(&slices);
    assert_eq!(shared(&first), (1 << 1, 1 << 2));
    slices.refuse_writes_to(Some(SliceKey::ClusterPlacement));
    first.dirty.mark_cluster_settings_dirty();
    first.flush_dirty_slices(&slices);
    assert!(slices.written().contains(&SliceKey::ClusterSettings));

    let second = boot(&slices);
    assert_eq!(shared(&second), (1 << 1, 1 << 2), "a failed placement write keeps the flag for the next start");
    slices.refuse_writes_to(None);
    let before = slices.written().len();
    second.flush_dirty_slices(&slices);
    assert_eq!(placement_then_settings(&slices, before), Some(true), "the spent flag is written after its placement");

    let third = boot(&slices);
    assert_eq!(shared(&third), (1 << 1, 1 << 2), "the written placement holds");
    assert!(!third.read_inner().cluster_legacy_accept_single_lamps);
}

fn placement_then_settings(slices: &ProbeStore, from: usize) -> Option<bool> {
    let written = slices.written().split_off(from);
    let at = |key| written.iter().position(|written| *written == key);
    Some(at(SliceKey::ClusterPlacement)? < at(SliceKey::ClusterSettings)?)
}

fn store_bytes(slices: &ProbeStore, key: SliceKey, bytes: &[u8]) {
    let mut session = slices.inner.begin_write(key).expect("a session");
    session.append(bytes).expect("appended");
    session.commit().expect("committed");
}

#[test]
fn a_placement_slot_that_does_not_decode_carries_the_earlier_flag_like_a_missing_one() {
    let slices = upgraded_slices(&[(0, 1), (1, 2)]);
    let row = PersistableClusterPlacementRow {
        adapter_id: 0,
        cluster_lamps: 0,
        ha_cluster_lamps: 0,
        ha_cluster_groups: 0,
        ha_cluster_scene_select: false,
        ha_cluster_input_devices: 0,
    };
    let twice = PersistableClusterPlacementSlice { adapters: vec![row.clone(), row], ha_cluster_new_entities: false };
    store_bytes(&slices, SliceKey::ClusterPlacement, &encoded(&twice));
    let store = boot(&slices);
    assert_eq!(shared(&store), (1 << 1, 1 << 2));
    assert!(store.read_inner().cluster_legacy_accept_single_lamps, "spent only once the placement is written");
}

fn passive(slices: &ProbeStore, pulls: bool) {
    let passive = RegistryStore::with_adapter_count(2);
    {
        let mut g = passive.write_inner();
        g.dali_settings.application_active = false;
        g.redundancy_settings.enabled = pulls;
        g.redundancy_settings.peer_url = "http://peer".to_string();
    }
    passive.dirty.mark_dali_settings_dirty();
    passive.dirty.mark_redundancy_settings_dirty();
    passive.flush_dirty_slices(slices);
}

fn settings_written_by_flush(store: &RegistryStore, slices: &ProbeStore) -> bool {
    let before = slices.written().len();
    store.flush_dirty_slices(slices);
    slices.written().split_off(before).contains(&SliceKey::ClusterSettings)
}

#[test]
fn a_standby_that_finds_a_placement_stored_does_not_rewrite_the_settings_it_pulled() {
    let slices = upgraded_slices(&[(0, 1)]);
    passive(&slices, true);
    store_bytes(&slices, SliceKey::ClusterPlacement, &encoded(&PersistableClusterPlacementSlice::default()));
    let store = boot(&slices);
    assert_eq!(shared(&store), (0, 0), "a stored placement is not carried over");
    assert!(!store.read_inner().cluster_legacy_accept_single_lamps);
    assert!(!settings_written_by_flush(&store, &slices), "a pulled copy of the settings is not rewritten");
}

#[test]
fn a_passive_node_that_pulls_from_no_peer_writes_the_earlier_flag_off() {
    let slices = upgraded_slices(&[(0, 1)]);
    passive(&slices, false);
    store_bytes(&slices, SliceKey::ClusterPlacement, &encoded(&PersistableClusterPlacementSlice::default()));
    let store = boot(&slices);
    assert!(settings_written_by_flush(&store, &slices), "settings nobody pulls are its own to write");
    assert!(!boot(&slices).read_inner().cluster_legacy_accept_single_lamps);
}

#[test]
fn cluster_settings_read_after_a_stored_placement_write_the_earlier_flag_off() {
    let slices = upgraded_slices(&[(0, 1)]);
    store_bytes(&slices, SliceKey::ClusterPlacement, &encoded(&PersistableClusterPlacementSlice::default()));
    slices.fail_reads_of(Some(SliceKey::ClusterSettings));
    let store = boot(&slices);
    slices.fail_reads_of(None);
    read_held_again(&store, &slices);
    assert_eq!(shared(&store), (0, 0), "a stored placement is not carried over");
    assert!(!store.read_inner().cluster_legacy_accept_single_lamps);
    assert!(settings_written_by_flush(&store, &slices), "the flag read late is written off");
}

#[test]
fn an_active_node_that_finds_a_placement_stored_writes_the_earlier_flag_off_so_a_lost_slot_carries_nothing() {
    let slices = upgraded_slices(&[(0, 1), (1, 2)]);
    let first = boot(&slices);
    slices.refuse_writes_to(Some(SliceKey::ClusterSettings));
    first.flush_dirty_slices(&slices);
    assert!(slices.written().contains(&SliceKey::ClusterPlacement));
    slices.refuse_writes_to(None);

    let second = boot(&slices);
    assert!(settings_written_by_flush(&second, &slices), "the flag left on flash is written off");
    assert!(second.apply_cluster_placement(&command(0, Entity::Lamp(1), Setting::ClusterLamp, false)).is_ok());
    second.flush_dirty_slices(&slices);

    let row = PersistableClusterPlacementRow {
        adapter_id: 1,
        cluster_lamps: 1 << 2,
        ha_cluster_lamps: 0,
        ha_cluster_groups: 0,
        ha_cluster_scene_select: false,
        ha_cluster_input_devices: 0,
    };
    let twice = PersistableClusterPlacementSlice { adapters: vec![row.clone(), row], ha_cluster_new_entities: false };
    store_bytes(&slices, SliceKey::ClusterPlacement, &encoded(&twice));
    let third = boot(&slices);
    assert_eq!(shared(&third), (0, 0), "a lost placement does not carry the spent flag over the operator's choice");
}

fn read_held_again(store: &RegistryStore, slices: &ProbeStore) {
    let (held, snapshot) = store.held_snapshot(slices, 2).expect("a held slice");
    store.hydrate_counts_of(&snapshot, 2, held);
}

#[test]
fn a_placement_written_while_the_earlier_flag_waits_is_held_back_until_the_flag_is_carried() {
    for unread in [SliceKey::VirtualLamps { adapter_id: 1 }, SliceKey::ClusterSettings] {
        let label = unread.label();
        let slices = upgraded_slices(&[(0, 1), (0, 2), (1, 2)]);
        slices.fail_reads_of(Some(unread));
        let store = boot(&slices);
        assert_eq!(store.cluster_shared_lamps(0), 0, "carried while {label} is unread");
        assert!(share(&store, 0, 1, true).is_ok());
        store.flush_dirty_slices(&slices);
        assert!(!slices.written().contains(&SliceKey::ClusterPlacement), "written while {label} is unread");

        slices.fail_reads_of(None);
        read_held_again(&store, &slices);
        assert_eq!(shared(&store), ((1 << 1) | (1 << 2), 1 << 2), "{label}");
        let before = slices.written().len();
        store.flush_dirty_slices(&slices);
        assert_eq!(placement_then_settings(&slices, before), Some(true), "{label}: the spent flag was written");
        let rebooted = boot(&slices);
        assert_eq!(shared(&rebooted), ((1 << 1) | (1 << 2), 1 << 2), "{label}");
    }
}

#[test]
fn a_carried_flag_whose_placement_is_not_yet_written_survives_a_held_re_read() {
    for unread in [SliceKey::ClusterSettings, SliceKey::Groups { adapter_id: 0 }] {
        let label = unread.label();
        let slices = upgraded_slices(&[(0, 1)]);
        slices.fail_reads_of(Some(unread));
        let store = boot(&slices);
        slices.fail_reads_of(None);
        slices.refuse_writes_to(Some(SliceKey::ClusterPlacement));
        read_held_again(&store, &slices);
        store.flush_dirty_slices(&slices);
        assert!(store.read_inner().cluster_legacy_accept_single_lamps, "{label}: spent before its placement");
        assert_eq!(shared(&boot(&slices)), (1 << 1, 0), "{label}: the next start carries it again");
    }
}

#[test]
fn imported_settings_that_were_not_reloaded_carry_the_earlier_flag_when_read_again() {
    let slices = ProbeStore::default();
    let earlier = store_with_lamps(&[(0, 1)]);
    earlier.dirty.mark_virtual_lamps_dirty(0);
    earlier.flush_dirty_slices(&slices);
    let store = boot(&slices);
    let flagged = upgraded_slices(&[(0, 1)]).load(SliceKey::ClusterSettings).expect("settings with the flag");
    store.write_staged(&slices, &[StagedSlice { key: SliceKey::ClusterSettings, bytes: flagged }]).expect("written");
    store.withhold_until_read(&[SliceKey::ClusterSettings], 2);
    read_held_again(&store, &slices);
    assert_eq!(shared(&store), (1 << 1, 0), "the flag is carried onto the lamp, not spent");
}
