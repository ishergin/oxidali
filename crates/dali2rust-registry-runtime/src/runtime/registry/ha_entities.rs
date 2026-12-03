use dali2rust_contracts::msg::ClusterPlacementEntity as Entity;
use dali2rust_domain::registry::GROUP_COUNT;

use super::groups::VIRTUAL_LAMP_COUNT;
use super::persistence_slices::PersistableHaEntities;

pub(crate) const INPUT_DEVICE_ADDRESSES: u8 = 64;

pub(crate) fn address_bit(address: u8) -> u64 {
    1u64.checked_shl(u32::from(address)).unwrap_or(0)
}

pub(crate) fn names_one_entity(entity: Entity) -> bool {
    match entity {
        Entity::Lamp(lamp) => lamp < VIRTUAL_LAMP_COUNT,
        Entity::InputDevice(address) => address < INPUT_DEVICE_ADDRESSES,
        Entity::Group(group) => group < GROUP_COUNT,
        Entity::SceneSelect => true,
        Entity::NewEntities => false,
    }
}

fn group_bit(group: u8) -> u16 {
    1u16.checked_shl(u32::from(group)).unwrap_or(0)
}

impl PersistableHaEntities {
    pub(crate) fn holds(&self, entity: Entity) -> bool {
        match entity {
            Entity::Lamp(lamp) => self.lamps & address_bit(lamp) != 0,
            Entity::Group(group) => group < GROUP_COUNT && self.groups & group_bit(group) != 0,
            Entity::SceneSelect => self.scene_select,
            Entity::InputDevice(address) => self.input_devices & address_bit(address) != 0,
            Entity::NewEntities => false,
        }
    }

    pub(crate) fn set(&mut self, entity: Entity, on: bool) -> bool {
        let before = *self;
        let word = |held: u64, bit: u64| if on { held | bit } else { held & !bit };
        match entity {
            Entity::Lamp(lamp) => self.lamps = word(self.lamps, address_bit(lamp)),
            Entity::Group(group) if group < GROUP_COUNT => {
                self.groups = if on { self.groups | group_bit(group) } else { self.groups & !group_bit(group) };
            }
            Entity::SceneSelect => self.scene_select = on,
            Entity::InputDevice(address) => self.input_devices = word(self.input_devices, address_bit(address)),
            Entity::Group(_) | Entity::NewEntities => {}
        }
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Entity; 4] = [Entity::Lamp(63), Entity::Group(15), Entity::SceneSelect, Entity::InputDevice(63)];

    #[test]
    fn an_entity_set_and_cleared_reads_back_and_reports_only_a_change() {
        for entity in EVERY {
            let mut held = PersistableHaEntities::default();
            assert!(!held.holds(entity), "{entity:?}");
            assert!(held.set(entity, true) && held.holds(entity), "{entity:?}");
            assert!(!held.set(entity, true), "{entity:?}: set twice changes nothing");
            assert!(EVERY.iter().filter(|other| **other != entity).all(|other| !held.holds(*other)), "{entity:?} sets only itself");
            assert!(held.set(entity, false) && held == PersistableHaEntities::default(), "{entity:?}");
        }
    }

    #[test]
    fn an_entity_out_of_range_names_nothing_and_sets_nothing() {
        let mut held = PersistableHaEntities::default();
        for entity in [Entity::Lamp(64), Entity::Group(16), Entity::InputDevice(64), Entity::NewEntities] {
            assert!(!names_one_entity(entity), "{entity:?}");
            assert!(!held.set(entity, true) && !held.holds(entity), "{entity:?}");
        }
        assert!(EVERY.iter().all(|entity| names_one_entity(*entity)));
    }
}
