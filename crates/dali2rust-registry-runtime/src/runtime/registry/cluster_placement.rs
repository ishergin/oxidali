use std::collections::BTreeMap;

use dali2rust_contracts::msg::{
    ClusterPlacementEntity as Entity, ClusterPlacementSetting as Setting, ClusterPlacementUpdateCommand, ErrorCode,
};
use dali2rust_domain::registry::{should_pull, GROUP_COUNT};
use dali2rust_platform::slice_store::{SliceKey, StoreError};

use super::groups::VIRTUAL_LAMP_COUNT;
use super::persistence_slices::{
    decode_versioned_slice, PersistableClusterPlacementRow, PersistableClusterPlacementSlice,
    CLUSTER_PLACEMENT_SLICE_VERSION,
};
use super::store::{Inner, RegistryStore, MAX_DIRTY_ADAPTERS};
use super::virtual_lamps::VlRecord;
use super::withheld_slices::CLUSTER_SETTINGS;

const INPUT_DEVICE_ADDRESSES: u8 = 64;

pub(crate) const PLACEMENT_REFUSED: &str = "cluster_placement_invalid";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PlacementRow {
    cluster_lamps: u64,
    ha_lamps: u64,
    ha_groups: u16,
    ha_scene_select: bool,
    ha_input_devices: u64,
}

impl PlacementRow {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClusterPlacement {
    rows: BTreeMap<u8, PlacementRow>,
    ha_new_entities: bool,
}

fn set_bit<T>(word: &mut T, bit: T, on: bool) -> bool
where
    T: Copy + PartialEq + core::ops::BitOr<Output = T> + core::ops::BitAnd<Output = T> + core::ops::Not<Output = T>,
{
    let before = *word;
    *word = if on { before | bit } else { before & !bit };
    *word != before
}

fn set_flag(flag: &mut bool, on: bool) -> bool {
    let changed = *flag != on;
    *flag = on;
    changed
}

fn lamp_bit(lamp: u8) -> u64 {
    1u64.checked_shl(u32::from(lamp)).unwrap_or(0)
}

fn in_range(entity: Entity, setting: Setting) -> bool {
    match entity {
        Entity::Lamp(lamp) => lamp < VIRTUAL_LAMP_COUNT,
        Entity::Group(group) => group < GROUP_COUNT && setting == Setting::HaDevice,
        Entity::InputDevice(address) => address < INPUT_DEVICE_ADDRESSES && setting == Setting::HaDevice,
        Entity::SceneSelect | Entity::NewEntities => setting == Setting::HaDevice,
    }
}

impl ClusterPlacement {
    pub(crate) fn cluster_lamps(&self, adapter_id: u8) -> u64 {
        self.rows.get(&adapter_id).map_or(0, |row| row.cluster_lamps)
    }

    fn apply(&mut self, adapter_id: u8, entity: Entity, setting: Setting, on: bool) -> Option<bool> {
        if !in_range(entity, setting) {
            return None;
        }
        if entity == Entity::NewEntities {
            return Some(set_flag(&mut self.ha_new_entities, on));
        }
        let row = self.rows.entry(adapter_id).or_default();
        let changed = match (entity, setting) {
            (Entity::Lamp(lamp), Setting::ClusterLamp) => set_bit(&mut row.cluster_lamps, lamp_bit(lamp), on),
            (Entity::Lamp(lamp), Setting::HaDevice) => set_bit(&mut row.ha_lamps, lamp_bit(lamp), on),
            (Entity::Group(group), Setting::HaDevice) => set_bit(&mut row.ha_groups, 1u16 << group, on),
            (Entity::SceneSelect, Setting::HaDevice) => set_flag(&mut row.ha_scene_select, on),
            (Entity::InputDevice(address), Setting::HaDevice) => {
                set_bit(&mut row.ha_input_devices, lamp_bit(address), on)
            }
            _ => return None,
        };
        self.rows.retain(|_, row| !row.is_empty());
        Some(changed)
    }

    pub(crate) fn ha_on_cluster(&self, adapter_id: u8, entity: Entity) -> bool {
        if entity == Entity::NewEntities {
            return self.ha_new_entities;
        }
        let Some(row) = self.rows.get(&adapter_id) else {
            return false;
        };
        match entity {
            Entity::Lamp(lamp) => row.ha_lamps & lamp_bit(lamp) != 0,
            Entity::Group(group) => group < GROUP_COUNT && row.ha_groups & (1u16 << group) != 0,
            Entity::SceneSelect => row.ha_scene_select,
            Entity::InputDevice(address) => row.ha_input_devices & lamp_bit(address) != 0,
            Entity::NewEntities => false,
        }
    }

    pub(crate) fn place_born(&mut self, adapter_id: u8, entity: Entity) -> bool {
        let on = self.ha_new_entities;
        self.apply(adapter_id, entity, Setting::HaDevice, on).unwrap_or(false)
    }

    fn forget_lamp(&mut self, adapter_id: u8, lamp: u8) -> bool {
        let Some(row) = self.rows.get_mut(&adapter_id) else {
            return false;
        };
        let changed = set_bit(&mut row.cluster_lamps, lamp_bit(lamp), false)
            | set_bit(&mut row.ha_lamps, lamp_bit(lamp), false);
        self.rows.retain(|_, row| !row.is_empty());
        changed
    }

    fn share(&mut self, adapter_id: u8, lamps: u64) -> bool {
        let row = self.rows.entry(adapter_id).or_default();
        let changed = set_bit(&mut row.cluster_lamps, lamps, true);
        self.rows.retain(|_, row| !row.is_empty());
        changed
    }
}

pub(crate) fn lamps_of(inner: &Inner, adapter_id: u8) -> u64 {
    inner.lamps.keys().filter(|(aid, _)| *aid == adapter_id).fold(0, |mask, (_, lamp)| mask | lamp_bit(*lamp))
}

pub(crate) fn shared_lamps(inner: &Inner, adapter_id: u8) -> u64 {
    inner.cluster_placement.cluster_lamps(adapter_id) & lamps_of(inner, adapter_id)
}

pub(crate) fn is_cluster_lamp(inner: &Inner, adapter_id: u8, lamp: u8) -> bool {
    inner.cluster_placement.cluster_lamps(adapter_id) & lamp_bit(lamp) != 0 && inner.lamps.contains_key(&(adapter_id, lamp))
}

pub(crate) fn lamp_record(inner: &mut Inner, adapter_id: u8, lamp: u8, held: bool) -> (&mut VlRecord, bool) {
    let born = !held && !inner.lamps.contains_key(&(adapter_id, lamp));
    let unplaced = born && inner.cluster_placement.forget_lamp(adapter_id, lamp);
    let placed = born && inner.cluster_placement.place_born(adapter_id, Entity::Lamp(lamp));
    (inner.lamps.entry((adapter_id, lamp)).or_default(), unplaced || placed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carry {
    Nothing,
    Waiting,
    Carried,
}

pub(crate) struct PlacementApplied {
    pub(crate) lamp: Option<u8>,
    pub(crate) changed: bool,
}

impl RegistryStore {
    pub(crate) fn apply_cluster_placement(
        &self,
        body: &ClusterPlacementUpdateCommand,
    ) -> Result<PlacementApplied, (ErrorCode, &'static str)> {
        let mut g = self.write_inner();
        let lamp = match body.entity {
            Entity::Lamp(lamp) => Some(lamp),
            _ => None,
        };
        if lamp.is_some_and(|lamp| !g.lamps.contains_key(&(body.adapter_id, lamp))) {
            return Err((ErrorCode::NotFound, "not_found"));
        }
        let changed = g
            .cluster_placement
            .apply(body.adapter_id, body.entity, body.setting, body.on)
            .ok_or((ErrorCode::InvalidValue, PLACEMENT_REFUSED))?;
        drop(g);
        if changed {
            self.dirty.mark_cluster_placement_dirty();
        }
        Ok(PlacementApplied { lamp: lamp.filter(|_| changed), changed })
    }

    pub(crate) fn lamps_held(&self, adapter_id: u8) -> bool {
        self.dirty.held().holds(SliceKey::VirtualLamps { adapter_id })
    }

    pub(crate) fn input_devices_held(&self) -> bool {
        let held = self.dirty.held();
        (0..SliceKey::INPUT_DEVICE_BANKS).any(|bank| held.holds(SliceKey::InputDevices { bank }))
    }

    pub(crate) fn carry_accept_single_lamps(&self) -> Carry {
        let carry = self.carry_once();
        if carry == Carry::Waiting {
            self.dirty.withheld.settle(SliceKey::ClusterPlacement, true);
        }
        carry
    }

    fn carry_once(&self) -> Carry {
        if self.dirty.withheld.global(CLUSTER_SETTINGS) {
            return Carry::Waiting;
        }
        let mut g = self.write_inner();
        if !g.cluster_legacy_accept_single_lamps {
            return Carry::Nothing;
        }
        if self.dirty.withheld.virtual_lamps() != 0 {
            return Carry::Waiting;
        }
        share_every_lamp(&mut g);
        drop(g);
        self.dirty.mark_cluster_placement_dirty();
        Carry::Carried
    }

    pub(crate) fn settle_accept_single_lamps(&self) {
        if self.pulls_from_a_peer() {
            self.write_inner().cluster_legacy_accept_single_lamps = false;
        } else {
            self.spend_accept_single_lamps();
        }
    }

    fn pulls_from_a_peer(&self) -> bool {
        let g = self.read_inner();
        let redundancy = &g.redundancy_settings;
        should_pull(redundancy.enabled, g.dali_settings.application_active, &redundancy.peer_url)
    }

    pub(crate) fn spend_accept_single_lamps(&self) {
        let spent = std::mem::take(&mut self.write_inner().cluster_legacy_accept_single_lamps);
        if spent {
            self.dirty.mark_cluster_settings_dirty();
        }
    }

    pub(crate) fn forget_lamp_placement(&self, adapter_id: u8, lamp: u8) {
        let changed = self.write_inner().cluster_placement.forget_lamp(adapter_id, lamp);
        if changed {
            self.dirty.mark_cluster_placement_dirty();
        }
    }
}

pub(crate) fn persistable_snapshot(inner: &Inner) -> PersistableClusterPlacementSlice {
    let placement = &inner.cluster_placement;
    PersistableClusterPlacementSlice {
        adapters: placement
            .rows
            .iter()
            .map(|(adapter_id, row)| PersistableClusterPlacementRow {
                adapter_id: *adapter_id,
                cluster_lamps: row.cluster_lamps,
                ha_cluster_lamps: row.ha_lamps,
                ha_cluster_groups: row.ha_groups,
                ha_cluster_scene_select: row.ha_scene_select,
                ha_cluster_input_devices: row.ha_input_devices,
            })
            .collect(),
        ha_cluster_new_entities: placement.ha_new_entities,
    }
}

fn stored_placement(slice: &PersistableClusterPlacementSlice) -> Option<ClusterPlacement> {
    let mut rows = BTreeMap::new();
    for stored in &slice.adapters {
        let row = PlacementRow {
            cluster_lamps: stored.cluster_lamps,
            ha_lamps: stored.ha_cluster_lamps,
            ha_groups: stored.ha_cluster_groups,
            ha_scene_select: stored.ha_cluster_scene_select,
            ha_input_devices: stored.ha_cluster_input_devices,
        };
        let fits = usize::from(stored.adapter_id) < MAX_DIRTY_ADAPTERS;
        if !fits || rows.insert(stored.adapter_id, row).is_some() {
            return None;
        }
    }
    Some(ClusterPlacement { rows, ha_new_entities: slice.ha_cluster_new_entities })
}

pub(crate) fn decode_cluster_placement(bytes: &[u8]) -> Result<PersistableClusterPlacementSlice, StoreError> {
    let slice: PersistableClusterPlacementSlice =
        decode_versioned_slice(bytes, CLUSTER_PLACEMENT_SLICE_VERSION).map_err(|e| StoreError::Backend(e.to_string()))?;
    stored_placement(&slice)
        .map(|_| slice.clone())
        .ok_or_else(|| StoreError::Backend("cluster placement refused: adapter rows".to_string()))
}

pub(crate) fn hydrate_cluster_placement_inner(inner: &mut Inner, slice: &PersistableClusterPlacementSlice) {
    inner.cluster_placement = stored_placement(slice).unwrap_or_default();
}

fn share_every_lamp(inner: &mut Inner) {
    let mut masks = BTreeMap::new();
    for (adapter_id, lamp) in inner.lamps.keys() {
        *masks.entry(*adapter_id).or_insert(0) |= lamp_bit(*lamp);
    }
    for (adapter_id, lamps) in masks {
        inner.cluster_placement.share(adapter_id, lamps);
    }
}

#[cfg(test)]
mod tests;
