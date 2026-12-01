use dali2rust_contracts::msg::{
    ClusterPlacementEntity as Entity, ClusterPlacementSetting as Setting, ClusterPlacementUpdateCommand, ErrorCode,
    VirtualLampConfigUpdateCommand,
};
use dali2rust_domain::registry::ClusterLampReadPort;
use dali2rust_platform::slice_store::SliceKey;

use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
use super::super::virtual_lamps::VlRecord;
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
    assert!(!store.read_inner().cluster_legacy_accept_single_lamps, "the flag is carried once and cleared");
    assert!(store.dirty.take_cluster_settings_dirty(), "the cleared flag is written back");
    assert!(store.dirty.take_cluster_placement_dirty(), "the carried placement is written");
    assert_eq!(store.carry_accept_single_lamps(), Carry::Nothing, "a second carry changes nothing");
}

#[test]
fn the_earlier_flag_on_a_node_without_lamps_is_spent_and_a_lamp_made_later_is_not_shared() {
    let store = store_with_lamps(&[]);
    store.write_inner().cluster_legacy_accept_single_lamps = true;
    assert_eq!(store.carry_accept_single_lamps(), Carry::Carried, "the flag is spent with no lamp to carry it to");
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
