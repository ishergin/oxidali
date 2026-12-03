use std::collections::BTreeMap;

use dali2rust_contracts::msg::{ClusterPlacementEntity as Entity, ErrorCode, HaHome, HomeAssistantDeviceMovedCommand};
use dali2rust_domain::registry::{
    ha_delivery_identity, ClusterIdentity, HaPlacementReadPort, HaPlacementView, GROUP_COUNT,
};
use dali2rust_platform::slice_store::{SliceKey, StoreError};

use super::persistence_slices::{
    decode_versioned_slice, PersistableHaDeliveredRow, PersistableHaDeliveredSlice, PersistableHaEntities,
    HA_DELIVERED_SLICE_VERSION,
};
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};

const ENTITY_REFUSED: &str = "ha_entity_invalid";

const ENTITY_ADDRESSES: u32 = u64::BITS;

const HOLDING_SLICES: [SliceKey; 4] =
    [SliceKey::ClusterSettings, SliceKey::ClusterPlacement, SliceKey::HaDelivered, SliceKey::RedundancySettings];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Row {
    controller: PersistableHaEntities,
    cluster: PersistableHaEntities,
}

impl Row {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HaDelivered {
    identity: u32,
    tag: u32,
    rows: BTreeMap<u8, Row>,
    forgotten: bool,
    carried: bool,
    read: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reading {
    identity: u32,
    distrust_carried: bool,
}

impl Reading {
    fn of(inner: &Inner) -> Self {
        let settings = &inner.home_assistant_settings;
        let identity = ha_delivery_identity(
            &settings.controller_id,
            &settings.discovery_prefix,
            &settings.broker_host,
            settings.broker_port,
        );
        Self { identity, distrust_carried: inner.redundancy_settings.enabled }
    }
}

fn address_bit(address: u8) -> u64 {
    1u64.checked_shl(u32::from(address)).unwrap_or(0)
}

fn holds(entities: &PersistableHaEntities, entity: Entity) -> bool {
    match entity {
        Entity::Lamp(lamp) => entities.lamps & address_bit(lamp) != 0,
        Entity::Group(group) => group < GROUP_COUNT && entities.groups & (1u16 << group) != 0,
        Entity::SceneSelect => entities.scene_select,
        Entity::InputDevice(address) => entities.input_devices & address_bit(address) != 0,
        Entity::NewEntities => false,
    }
}

fn mark(entities: &mut PersistableHaEntities, entity: Entity, on: bool) {
    let set = |word: u64, bit: u64| if on { word | bit } else { word & !bit };
    match entity {
        Entity::Lamp(lamp) => entities.lamps = set(entities.lamps, address_bit(lamp)),
        Entity::Group(group) => {
            let bit = 1u16 << group;
            entities.groups = if on { entities.groups | bit } else { entities.groups & !bit };
        }
        Entity::SceneSelect => entities.scene_select = on,
        Entity::InputDevice(address) => entities.input_devices = set(entities.input_devices, address_bit(address)),
        Entity::NewEntities => {}
    }
}

fn names_one_entity(entity: Entity) -> bool {
    match entity {
        Entity::Lamp(address) | Entity::InputDevice(address) => u32::from(address) < ENTITY_ADDRESSES,
        Entity::Group(group) => group < GROUP_COUNT,
        Entity::SceneSelect => true,
        Entity::NewEntities => false,
    }
}

impl HaDelivered {
    fn trusted(&self, reading: Reading) -> bool {
        self.identity == reading.identity && !(self.carried && reading.distrust_carried)
    }

    pub(crate) fn delivered(&self, adapter_id: u8, entity: Entity, reading: Reading) -> Option<HaHome> {
        if !self.trusted(reading) {
            return None;
        }
        let row = self.rows.get(&adapter_id)?;
        if holds(&row.cluster, entity) {
            return Some(HaHome::Cluster { tag: self.tag });
        }
        holds(&row.controller, entity).then_some(HaHome::Controller)
    }

    fn retag(&mut self, tag: u32) {
        if tag == self.tag {
            return;
        }
        for row in self.rows.values_mut() {
            row.cluster = PersistableHaEntities::default();
        }
        self.tag = tag;
    }

    fn record(&mut self, adapter_id: u8, entity: Entity, home: Option<HaHome>, reading: Reading) -> bool {
        self.read = true;
        let before = self.clone();
        if !self.trusted(reading) {
            self.rows.clear();
            self.carried = false;
            self.identity = reading.identity;
        }
        if let Some(HaHome::Cluster { tag }) = home {
            self.retag(tag);
        }
        let row = self.rows.entry(adapter_id).or_default();
        mark(&mut row.controller, entity, home == Some(HaHome::Controller));
        mark(&mut row.cluster, entity, matches!(home, Some(HaHome::Cluster { .. })));
        self.rows.retain(|_, row| !row.is_empty());
        *self != before
    }

    fn forget(&mut self) -> bool {
        let changed = !self.rows.is_empty() || !self.forgotten;
        self.rows.clear();
        self.forgotten = true;
        self.carried = false;
        changed
    }
}

fn cluster_device(inner: &Inner) -> Option<ClusterIdentity> {
    let settings = &inner.cluster_settings.0;
    (settings.enabled && !settings.cluster_name.is_empty()).then(|| ClusterIdentity::named(&settings.cluster_name))
}

fn on_cluster(inner: &Inner, adapter_id: u8, entity: Entity) -> bool {
    let exists = match entity {
        Entity::Lamp(lamp) => inner.lamps.contains_key(&(adapter_id, lamp)),
        Entity::Group(_) | Entity::SceneSelect | Entity::InputDevice(_) | Entity::NewEntities => true,
    };
    exists && inner.cluster_placement.ha_on_cluster(adapter_id, entity)
}

pub(crate) fn placement_view(inner: &Inner, adapter_id: u8, entity: Entity, held: bool) -> HaPlacementView {
    let wanted = if on_cluster(inner, adapter_id, entity) { cluster_device(inner) } else { None };
    HaPlacementView { wanted, delivered: inner.ha_delivered.delivered(adapter_id, entity, Reading::of(inner)), held }
}

impl RegistryStore {
    fn ha_placement_held(&self) -> bool {
        let held = self.dirty.held();
        HOLDING_SLICES.iter().any(|key| held.holds(*key))
    }

    pub(crate) fn ha_placement_view(&self, adapter_id: u8, entity: Entity) -> HaPlacementView {
        let held = self.ha_placement_held();
        placement_view(&self.read_inner(), adapter_id, entity, held)
    }

    pub(crate) fn apply_ha_device_moved(&self, body: &HomeAssistantDeviceMovedCommand) -> Result<bool, (ErrorCode, &'static str)> {
        if !names_one_entity(body.entity) {
            return Err((ErrorCode::InvalidValue, ENTITY_REFUSED));
        }
        let mut inner = self.write_inner();
        let reading = Reading { identity: body.identity, ..Reading::of(&inner) };
        let changed = inner.ha_delivered.record(body.adapter_id, body.entity, body.home, reading);
        drop(inner);
        if changed {
            self.dirty.mark_ha_delivered_dirty();
        }
        Ok(changed)
    }

    pub(crate) fn forget_ha_delivered_on_role_change(&self, moved: bool) {
        if moved && self.write_inner().ha_delivered.forget() {
            self.dirty.mark_ha_delivered_dirty();
        }
    }
}

impl HaPlacementReadPort for RegistryStore {
    fn ha_on_cluster(&self, adapter_id: u8, entity: Entity) -> bool {
        self.read_inner().cluster_placement.ha_on_cluster(adapter_id, entity)
    }

    fn ha_cluster_device(&self) -> Option<ClusterIdentity> {
        cluster_device(&self.read_inner())
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableHaDeliveredSlice {
    let delivered = &inner.ha_delivered;
    PersistableHaDeliveredSlice {
        identity: delivered.identity,
        cluster_tag: delivered.tag,
        adapters: delivered
            .rows
            .iter()
            .map(|(adapter_id, row)| PersistableHaDeliveredRow {
                adapter_id: *adapter_id,
                controller: row.controller,
                cluster: row.cluster,
            })
            .collect(),
    }
}

fn overlaps(row: &Row) -> bool {
    let (a, b) = (&row.controller, &row.cluster);
    a.lamps & b.lamps != 0 || a.groups & b.groups != 0 || (a.scene_select && b.scene_select) || a.input_devices & b.input_devices != 0
}

fn stored_delivered(slice: &PersistableHaDeliveredSlice) -> Option<HaDelivered> {
    let mut rows = BTreeMap::new();
    for stored in &slice.adapters {
        let row = Row { controller: stored.controller, cluster: stored.cluster };
        let fits = usize::from(stored.adapter_id) < MAX_DIRTY_ADAPTERS;
        if !fits || overlaps(&row) || rows.insert(stored.adapter_id, row).is_some() {
            return None;
        }
    }
    rows.retain(|_, row: &mut Row| !row.is_empty());
    Some(HaDelivered { identity: slice.identity, tag: slice.cluster_tag, rows, forgotten: false, carried: true, read: true })
}

pub(crate) fn decode_ha_delivered(bytes: &[u8]) -> Result<PersistableHaDeliveredSlice, StoreError> {
    let slice: PersistableHaDeliveredSlice =
        decode_versioned_slice(bytes, HA_DELIVERED_SLICE_VERSION).map_err(|e| StoreError::Backend(e.to_string()))?;
    stored_delivered(&slice)
        .map(|_| slice.clone())
        .ok_or_else(|| StoreError::Backend("ha delivered refused: adapter rows".to_string()))
}

pub(crate) fn hydrate_ha_delivered_inner(inner: &mut Inner, slice: &PersistableHaDeliveredSlice) {
    if inner.ha_delivered.forgotten || inner.ha_delivered.read {
        return;
    }
    inner.ha_delivered = stored_delivered(slice).unwrap_or_default();
    inner.ha_delivered.read = true;
}

#[cfg(test)]
mod tests;
