use dali2rust_contracts::msg::{DaliSetTargetStateCommand, DaliTargetScope, PowerState};
use dali2rust_domain::rooms::{AdapterLamps, LampSet, RoomLamp, RoomLamps, RoomLampsReadPort, Sight};

use super::groups::{applied_member_devices, group_bit, group_row, GROUP_COUNT};
use super::physical_devices::PhysicalDeviceRecord;
use super::store::{Inner, RegistryStore};
use super::virtual_lamps::lamp_ids;

fn adapter_lamps(inner: &Inner, adapter_id: u8) -> AdapterLamps {
    let mut lamps = AdapterLamps::default();
    for id in lamp_ids(inner, adapter_id) {
        let bit = 1u64 << id;
        lamps.known |= bit;
        let wanted = group_row(inner, adapter_id, id).desired_groups_mask;
        for (group, members) in (0..GROUP_COUNT).zip(&mut lamps.groups) {
            if wanted & group_bit(group) != 0 {
                *members |= bit;
            }
        }
    }
    lamps
}

fn fade_ms(device: &PhysicalDeviceRecord) -> u32 {
    let known = &device.attributes;
    let own = known.common102.fade_time_ms.as_ref().map_or(0, |fade| fade.value);
    if own > 0 { own } else { known.extended.fade_time_ms.as_ref().map_or(0, |fade| fade.value) }
}

impl RegistryStore {
    pub fn room_sight(&self) -> Sight {
        let inner = self.read_inner();
        let mut sight = Sight::default();
        for ((adapter_id, id), lamp) in &inner.lamps {
            let Some(device) = lamp.binding_short.and_then(|short| inner.physical_devices.get(&(*adapter_id, short))) else { continue };
            let lamps = LampSet::one(RoomLamp { adapter_id: *adapter_id, id: *id });
            match device.runtime.power {
                PowerState::On => sight.lit = sight.lit.or(&lamps),
                PowerState::Unknown => sight.unknown = sight.unknown.or(&lamps),
                PowerState::Off => {}
            }
        }
        sight
    }

    pub fn bound_lamps_reached_by(&self, command: &DaliSetTargetStateCommand) -> LampSet {
        let inner = self.read_inner();
        let adapter_id = command.registry_adapter_id;
        let mask = if command.scope == DaliTargetScope::Group {
            applied_member_devices(&inner, adapter_id, command.group_id).fold(0, |mask, (id, _)| mask | 1 << id)
        } else {
            let is_reached = |id: u8, short: u8| match command.scope {
                DaliTargetScope::VirtualLamp => id == command.virtual_lamp_id,
                DaliTargetScope::Short => short == command.short_address,
                scope => scope == DaliTargetScope::Broadcast,
            };
            let bound = inner.lamps.iter().filter(|((adapter, _), _)| *adapter == adapter_id);
            let reached = bound.filter(|((_, id), lamp)| lamp.binding_short.is_some_and(|short| is_reached(*id, short)));
            reached.fold(0, |mask, ((_, id), _)| mask | 1 << id)
        };
        LampSet::of_adapter(adapter_id, mask)
    }

    pub fn slowest_fade_ms(&self, lamps: &LampSet) -> u32 {
        let inner = self.read_inner();
        let device = |lamp: RoomLamp| {
            let short = inner.lamps.get(&(lamp.adapter_id, lamp.id))?.binding_short?;
            inner.physical_devices.get(&(lamp.adapter_id, short))
        };
        lamps.iter().filter_map(device).map(|device| fade_ms(device)).max().unwrap_or(0)
    }
}

impl RoomLampsReadPort for RegistryStore {
    fn room_lamps(&self) -> RoomLamps {
        let inner = self.read_inner();
        let adapters = (0..).zip(&inner.adapters).map(|(adapter_id, _)| adapter_lamps(&inner, adapter_id));
        RoomLamps { adapters: adapters.collect() }
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::GroupMatrixDesiredRow;
    use dali2rust_domain::rooms::{RoomLampsReadPort, RoomTarget};

    use super::RegistryStore;

    #[test]
    fn the_rooms_are_told_which_lamps_exist_and_which_groups_want_them() {
        let store = RegistryStore::with_adapter_count(2);
        for lamp in [2, 5] {
            store.write_inner().lamps.entry((1, lamp)).or_default();
        }
        let wants = |virtual_lamp_id, desired_groups_mask| GroupMatrixDesiredRow { virtual_lamp_id, desired_groups_mask };
        store.apply_group_matrix_rows(1, &[wants(2, 0b1000), wants(5, 0b1001), wants(7, 0b1000)]);
        let told = store.room_lamps();
        assert_eq!(told.adapters.len(), 2);
        assert_eq!(told.adapters[0].known, 0);
        assert_eq!(told.adapters[1].known, 0b10_0100);
        assert_eq!(told.adapters[1].groups[3], 0b10_0100, "a lamp nobody has is in no group");
        assert_eq!(told.adapters[1].groups[0], 0b10_0000);
        assert!(told.knows(RoomTarget::Group { adapter_id: 1, id: 9 }));
        assert!(!told.knows(RoomTarget::Group { adapter_id: 2, id: 9 }));
    }
}
