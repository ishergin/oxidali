use dali2rust_domain::rooms::{AdapterLamps, RoomLamps, RoomLampsReadPort};

use super::groups::{group_bit, group_row, GROUP_COUNT};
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
