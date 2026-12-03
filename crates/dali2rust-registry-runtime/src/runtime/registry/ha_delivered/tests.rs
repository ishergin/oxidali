use dali2rust_contracts::msg::{
    ClusterPlacementSetting as Setting, ClusterPlacementUpdateCommand, VirtualLampConfigUpdateCommand,
};
use dali2rust_domain::registry::{cluster_tag, HaPublishReadPort, HomeAssistantSettingsReadPort};

use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
use super::super::virtual_lamps::VlRecord;
use crate::test_support::ProbeStore;
use super::*;

const HOME: &str = "home";

fn store_in_cluster(name: &str, lamps: &[(u8, u8)]) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(2);
    let mut inner = store.write_inner();
    inner.cluster_settings.0.enabled = true;
    inner.cluster_settings.0.cluster_name = name.to_owned();
    for key in lamps {
        inner.lamps.insert(*key, VlRecord::default());
    }
    drop(inner);
    store
}

fn place(store: &RegistryStore, adapter_id: u8, entity: Entity, on: bool) {
    let command = ClusterPlacementUpdateCommand { adapter_id, entity, setting: Setting::HaDevice, on };
    store.apply_cluster_placement(&command).expect("placed");
}

fn moved(store: &RegistryStore, adapter_id: u8, entity: Entity, home: HaHome) -> bool {
    store.apply_ha_device_moved(&HomeAssistantDeviceMovedCommand { adapter_id, entity, home: Some(home), identity: identity(store) }).expect("recorded")
}

fn identity(store: &RegistryStore) -> u32 {
    store.home_assistant_settings_view().delivery_identity()
}

fn cluster(name: &str) -> HaHome {
    HaHome::Cluster { tag: cluster_tag(name) }
}

#[test]
fn an_entity_without_a_record_is_unknown_and_moves_even_to_the_controller() {
    let store = store_in_cluster(HOME, &[(0, 1)]);
    for entity in [Entity::Lamp(1), Entity::Group(15), Entity::SceneSelect, Entity::InputDevice(63)] {
        let view = store.ha_placement(0, entity);
        assert_eq!((&view.wanted, view.delivered), (&None, None), "{entity:?}");
        assert!(view.moves(), "{entity:?}: the other unit may have delivered it under the cluster");
        assert!(moved(&store, 0, entity, HaHome::Controller));
        assert_eq!(store.ha_placement(0, entity), HaPlacementView::on_controller(), "{entity:?}");
    }
}

#[test]
fn a_placed_entity_wants_the_cluster_device_until_its_move_is_recorded() {
    let store = store_in_cluster(HOME, &[]);
    place(&store, 0, Entity::Group(3), true);
    let view = store.ha_placement(0, Entity::Group(3));
    assert_eq!(view.wanted, Some(ClusterIdentity::named(HOME)));
    assert!(view.moves());
    assert!(moved(&store, 0, Entity::Group(3), cluster(HOME)));
    assert!(store.dirty.take_ha_delivered_dirty());
    assert!(!store.ha_placement(0, Entity::Group(3)).moves());
    assert!(!moved(&store, 0, Entity::Group(3), cluster(HOME)), "a repeated record changes nothing");
    assert!(!store.dirty.take_ha_delivered_dirty());
    assert_eq!(store.ha_placement(1, Entity::Group(3)).delivered, None, "another adapter is its own");
}

#[test]
fn a_node_whose_cluster_is_off_or_unnamed_wants_the_controller_whatever_is_placed() {
    let store = store_in_cluster(HOME, &[]);
    place(&store, 0, Entity::SceneSelect, true);
    store.write_inner().cluster_settings.0.enabled = false;
    assert_eq!(store.ha_placement(0, Entity::SceneSelect).wanted, None);
    let store = store_in_cluster("", &[]);
    place(&store, 0, Entity::SceneSelect, true);
    assert_eq!(store.ha_placement(0, Entity::SceneSelect).wanted, None, "an enabled node without a name has no device");
    assert!(store.ha_on_cluster(0, Entity::SceneSelect), "the setting itself stays as stored");
}

#[test]
fn a_lamp_is_wanted_on_the_cluster_only_while_it_exists() {
    let store = store_in_cluster(HOME, &[(0, 5)]);
    place(&store, 0, Entity::Lamp(5), true);
    assert!(store.ha_placement(0, Entity::Lamp(5)).wanted.is_some());
    store.write_inner().lamps.remove(&(0, 5));
    assert_eq!(store.ha_placement(0, Entity::Lamp(5)).wanted, None);
}

#[test]
fn a_renamed_cluster_leaves_every_entity_delivered_under_the_old_name_to_move() {
    let store = store_in_cluster(HOME, &[(0, 1), (0, 2)]);
    for lamp in [1, 2] {
        place(&store, 0, Entity::Lamp(lamp), true);
        moved(&store, 0, Entity::Lamp(lamp), cluster(HOME));
    }
    store.write_inner().cluster_settings.0.cluster_name = "flat".to_owned();
    assert!(store.ha_placement(0, Entity::Lamp(1)).moves());
    moved(&store, 0, Entity::Lamp(1), cluster("flat"));
    assert_eq!(store.ha_placement(0, Entity::Lamp(1)).delivered, Some(cluster("flat")));
    let behind = store.ha_placement(0, Entity::Lamp(2));
    assert_eq!(behind.delivered, None, "delivered under a cluster whose name is no longer kept");
    assert!(behind.moves());
    store.write_inner().cluster_settings.0.cluster_name = HOME.to_owned();
    assert!(store.ha_placement(0, Entity::Lamp(2)).moves(), "the old name back does not claim the entity is home");
}

#[test]
fn a_move_back_to_the_controller_is_recorded_as_the_controller() {
    let store = store_in_cluster(HOME, &[]);
    place(&store, 0, Entity::InputDevice(7), true);
    moved(&store, 0, Entity::InputDevice(7), cluster(HOME));
    place(&store, 0, Entity::InputDevice(7), false);
    assert!(store.ha_placement(0, Entity::InputDevice(7)).moves());
    moved(&store, 0, Entity::InputDevice(7), HaHome::Controller);
    assert_eq!(store.ha_placement(0, Entity::InputDevice(7)), HaPlacementView::on_controller());
    let row = store.read_inner().ha_delivered.rows[&0];
    assert_eq!(row.cluster, PersistableHaEntities::default());
    assert_eq!(row.controller.input_devices, 1 << 7);
}

#[test]
fn a_record_that_names_no_single_entity_is_refused() {
    let store = store_in_cluster(HOME, &[]);
    for entity in [Entity::NewEntities, Entity::Group(16), Entity::Lamp(64), Entity::InputDevice(64)] {
        let body = HomeAssistantDeviceMovedCommand { adapter_id: 0, entity, home: Some(cluster(HOME)), identity: identity(&store) };
        assert_eq!(store.apply_ha_device_moved(&body), Err((ErrorCode::InvalidValue, ENTITY_REFUSED)), "{entity:?}");
    }
    assert!(!store.dirty.take_ha_delivered_dirty());
}

fn encoded(slice: &PersistableHaDeliveredSlice) -> Vec<u8> {
    encode_persistence_blob(&PersistenceEnvelope { version: HA_DELIVERED_SLICE_VERSION, data: slice }).expect("encode")
}

#[test]
fn what_was_delivered_survives_a_restart_including_the_entities_left_under_an_old_name() {
    let store = store_in_cluster(HOME, &[]);
    moved(&store, 1, Entity::Group(2), cluster(HOME));
    moved(&store, 1, Entity::SceneSelect, cluster("flat"));
    moved(&store, 1, Entity::Lamp(9), HaHome::Controller);
    let slices = ProbeStore::default();
    store.flush_dirty_slices(&slices);
    let restarted = store_in_cluster("flat", &[]);
    restarted.hydrate_from_store(&slices, 2);
    assert_eq!(persistable_snapshot(&restarted.read_inner()), persistable_snapshot(&store.read_inner()));
    assert_eq!(restarted.ha_placement(1, Entity::Group(2)).delivered, None);
    assert_eq!(restarted.ha_placement(1, Entity::SceneSelect).delivered, Some(cluster("flat")));
    assert_eq!(restarted.ha_placement(1, Entity::Lamp(9)).delivered, Some(HaHome::Controller));
    moved(&store, 1, Entity::Lamp(9), HaHome::Controller);
    moved(&store, 1, Entity::SceneSelect, cluster("flat"));
    store.flush_dirty_slices(&slices);
    let writes = slices.written().iter().filter(|key| **key == SliceKey::HaDelivered).count();
    assert_eq!(writes, 1, "a record that changes no placement writes nothing");
}

#[test]
fn a_move_that_begins_makes_the_entity_unknown() {
    let store = store_in_cluster(HOME, &[]);
    moved(&store, 0, Entity::Group(4), cluster(HOME));
    store.dirty.take_ha_delivered_dirty();
    let begun = HomeAssistantDeviceMovedCommand { adapter_id: 0, entity: Entity::Group(4), home: None, identity: identity(&store) };
    assert_eq!(store.apply_ha_device_moved(&begun), Ok(true));
    assert_eq!(store.ha_placement(0, Entity::Group(4)).delivered, None, "a lost proof leaves it unknown, never trusted");
    assert!(store.dirty.take_ha_delivered_dirty());
    assert_eq!(store.apply_ha_device_moved(&begun), Ok(false), "already unknown");
}

#[test]
fn a_role_changed_while_the_slice_was_unread_is_not_undone_by_its_late_read() {
    let before = store_in_cluster(HOME, &[]);
    moved(&before, 0, Entity::SceneSelect, cluster(HOME));
    let slices = ProbeStore::default();
    before.flush_dirty_slices(&slices);
    let store = store_in_cluster(HOME, &[]);
    store.dirty.withheld.settle(SliceKey::HaDelivered, true);
    store.forget_ha_delivered_on_role_change(true);
    store.hydrate_from_store(&slices, 2);
    assert_eq!(store.ha_placement(0, Entity::SceneSelect).delivered, None, "the stored record predates the change of role");
    store.dirty.withheld.settle(SliceKey::HaDelivered, false);
    store.flush_dirty_slices(&slices);
    let restarted = store_in_cluster(HOME, &[]);
    restarted.hydrate_from_store(&slices, 2);
    assert_eq!(restarted.ha_placement(0, Entity::SceneSelect).delivered, None, "and the forgetting reached flash");
}

#[test]
fn a_change_of_role_forgets_what_this_unit_delivered() {
    let store = store_in_cluster(HOME, &[]);
    moved(&store, 0, Entity::Group(2), HaHome::Controller);
    moved(&store, 0, Entity::SceneSelect, cluster(HOME));
    store.dirty.take_ha_delivered_dirty();
    store.forget_ha_delivered_on_role_change(false);
    assert!(!store.dirty.take_ha_delivered_dirty(), "the same role keeps the record");
    assert_eq!(store.ha_placement(0, Entity::Group(2)).delivered, Some(HaHome::Controller));
    store.forget_ha_delivered_on_role_change(true);
    assert!(store.dirty.take_ha_delivered_dirty());
    for entity in [Entity::Group(2), Entity::SceneSelect] {
        assert_eq!(store.ha_placement(0, entity).delivered, None, "{entity:?}: the other unit published while this one stood by");
    }
    store.forget_ha_delivered_on_role_change(true);
    assert!(!store.dirty.take_ha_delivered_dirty(), "nothing known, nothing written");
}

#[test]
fn a_stored_slice_with_a_bit_in_both_maps_or_a_repeated_adapter_is_refused() {
    let entities = PersistableHaEntities { groups: 1, ..PersistableHaEntities::default() };
    let row = PersistableHaDeliveredRow { adapter_id: 0, controller: entities, cluster: entities };
    let both = PersistableHaDeliveredSlice { identity: 0, cluster_tag: 1, adapters: vec![row] };
    assert!(decode_ha_delivered(&encoded(&both)).is_err());
    let row = PersistableHaDeliveredRow { adapter_id: 0, controller: PersistableHaEntities::default(), cluster: entities };
    let twice = PersistableHaDeliveredSlice { identity: 0, cluster_tag: 1, adapters: vec![row.clone(), row.clone()] };
    assert!(decode_ha_delivered(&encoded(&twice)).is_err());
    let beyond = PersistableHaDeliveredRow { adapter_id: u8::try_from(MAX_DIRTY_ADAPTERS).expect("fits"), ..row.clone() };
    let beyond = PersistableHaDeliveredSlice { identity: 0, cluster_tag: 1, adapters: vec![beyond] };
    assert!(decode_ha_delivered(&encoded(&beyond)).is_err());
    let once = PersistableHaDeliveredSlice { identity: 0, cluster_tag: 1, adapters: vec![row] };
    assert!(decode_ha_delivered(&encoded(&once)).is_ok());
}

#[test]
fn an_unread_slice_the_placement_depends_on_holds_every_entity() {
    let store = store_in_cluster(HOME, &[]);
    for key in HOLDING_SLICES {
        store.dirty.withheld.settle(key, true);
        assert!(store.ha_placement(0, Entity::SceneSelect).held, "{key:?}");
        store.dirty.withheld.settle(key, false);
        assert!(!store.ha_placement(0, Entity::SceneSelect).held, "{key:?}");
    }
}

#[test]
fn the_default_places_a_lamp_born_after_it_and_moves_no_lamp_that_existed() {
    let store = store_in_cluster(HOME, &[(0, 1)]);
    place(&store, 0, Entity::NewEntities, true);
    store.dirty.take_cluster_placement_dirty();
    assert!(!store.ha_on_cluster(0, Entity::Lamp(1)), "an existing lamp keeps its place");
    store.apply_virtual_lamp_config_patch(0, 2, VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED, None, true);
    assert!(store.ha_on_cluster(0, Entity::Lamp(2)), "a lamp born after the default takes it");
    assert!(store.dirty.take_cluster_placement_dirty());
    place(&store, 0, Entity::NewEntities, false);
    assert!(store.ha_on_cluster(0, Entity::Lamp(2)), "a later default moves nothing that exists");
    store.apply_virtual_lamp_config_patch(0, 2, VirtualLampConfigUpdateCommand::PATCH_HA_ENTITY_ENABLED, None, false);
    assert!(store.ha_on_cluster(0, Entity::Lamp(2)), "an edit is not a birth");
}

fn restarted_from(slices: &ProbeStore, redundant: bool) -> RegistryStore {
    let store = store_in_cluster(HOME, &[]);
    store.write_inner().redundancy_settings.enabled = redundant;
    store.hydrate_from_store(slices, 2);
    store
}

#[test]
fn a_unit_of_a_redundant_pair_trusts_no_record_it_carried_across_a_start() {
    let before = store_in_cluster(HOME, &[]);
    moved(&before, 0, Entity::Lamp(1), HaHome::Controller);
    moved(&before, 0, Entity::Group(2), HaHome::Controller);
    let slices = ProbeStore::default();
    before.flush_dirty_slices(&slices);
    let alone = restarted_from(&slices, false);
    assert_eq!(alone.ha_placement(0, Entity::Lamp(1)).delivered, Some(HaHome::Controller), "a unit without a peer trusts its record");
    let paired = restarted_from(&slices, true);
    assert_eq!(paired.ha_placement(0, Entity::Lamp(1)).delivered, None, "the peer may have moved it while this unit was off");
    moved(&paired, 0, Entity::Lamp(1), HaHome::Controller);
    assert_eq!(paired.ha_placement(0, Entity::Lamp(1)).delivered, Some(HaHome::Controller), "what it delivered since the start");
    assert_eq!(paired.ha_placement(0, Entity::Group(2)).delivered, None, "the carried record is dropped, not trusted again");
    paired.flush_dirty_slices(&slices);
    assert_eq!(restarted_from(&slices, false).ha_placement(0, Entity::Group(2)).delivered, None, "and its dropping reached flash");
}

#[test]
fn a_reload_after_an_import_leaves_what_a_redundant_unit_delivered_since_its_start() {
    let slices = ProbeStore::default();
    store_in_cluster(HOME, &[]).flush_dirty_slices(&slices);
    let paired = restarted_from(&slices, true);
    moved(&paired, 0, Entity::Lamp(1), HaHome::Controller);
    paired.flush_dirty_slices(&slices);
    paired.hydrate_from_store(&slices, 2);
    assert_eq!(paired.ha_placement(0, Entity::Lamp(1)).delivered, Some(HaHome::Controller), "a reload is not a start");
    moved(&paired, 0, Entity::Group(2), HaHome::Controller);
    assert_eq!(paired.ha_placement(0, Entity::Lamp(1)).delivered, Some(HaHome::Controller), "and the next record drops nothing");
}

#[test]
fn a_redundancy_setting_still_unread_holds_the_bridge() {
    let store = store_in_cluster(HOME, &[]);
    store.dirty.withheld.settle(SliceKey::RedundancySettings, true);
    assert!(store.ha_placement(0, Entity::SceneSelect).held);
    store.dirty.withheld.settle(SliceKey::RedundancySettings, false);
    assert!(!store.ha_placement(0, Entity::SceneSelect).held);
}

#[test]
fn a_record_made_under_another_controller_id_prefix_or_broker_is_unknown() {
    let changes: [fn(&mut Inner); 4] = [
        |inner| inner.home_assistant_settings.controller_id = "ctl2".to_owned(),
        |inner| inner.home_assistant_settings.discovery_prefix = "ha2".to_owned(),
        |inner| inner.home_assistant_settings.broker_host = "10.0.0.9".to_owned(),
        |inner| inner.home_assistant_settings.broker_port = 1884,
    ];
    for (field, change) in changes.iter().enumerate() {
        let store = store_in_cluster(HOME, &[]);
        let first = store.read_inner().home_assistant_settings.clone();
        moved(&store, 0, Entity::Lamp(1), cluster(HOME));
        change(&mut store.write_inner());
        assert_eq!(store.ha_placement(0, Entity::Lamp(1)).delivered, None, "field {field}: nothing was delivered there");
        moved(&store, 0, Entity::Lamp(1), HaHome::Controller);
        store.write_inner().home_assistant_settings = first;
        assert_eq!(store.ha_placement(0, Entity::Lamp(1)).delivered, None, "field {field}: the old record may be stale");
    }
}
