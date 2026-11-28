use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};

use super::limits::{GROUP_COUNT, MAX_ADAPTERS, SCENE_COUNT, VIRTUAL_LAMP_COUNT};

pub const CLUSTER_PART_LOCALS: u8 = GROUP_COUNT;

const _: () = assert!(GROUP_COUNT == SCENE_COUNT, "a part key is one group or one scene of an adapter");

const ADAPTER_SLOTS: usize = MAX_ADAPTERS as usize;

pub const MAX_CLUSTER_PARTS_PER_KIND: usize = ADAPTER_SLOTS * CLUSTER_PART_LOCALS as usize;

pub const MAX_CLUSTER_COPIES_PER_KIND: usize = MAX_CLUSTER_PARTS_PER_KIND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterPartView {
    pub kind: ClusterRecordKind,
    pub adapter: u8,
    pub local: u8,
    pub record: ClusterRecordRef,
    pub send: bool,
    pub accept: bool,
    pub revision: u32,
    pub lamps: ClusterPartLamps,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClusterPartLamps {
    pub taken: bool,
    pub desired: u64,
    pub written: u64,
}

impl ClusterPartLamps {
    #[must_use]
    pub const fn holds(&self, lamp: u8) -> bool {
        lamp < VIRTUAL_LAMP_COUNT && (self.desired | self.written) & (1_u64 << lamp) != 0
    }

    #[must_use]
    pub const fn mark(&self, lamp: u8) -> Option<LampMark> {
        if lamp >= VIRTUAL_LAMP_COUNT {
            return None;
        }
        let bit = 1_u64 << lamp;
        match (self.desired & bit != 0, self.written & bit != 0) {
            (true, true) => Some(LampMark::Written),
            (true, false) => Some(LampMark::Waiting),
            (false, true) => Some(LampMark::Leaving),
            (false, false) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LampMark {
    Written,
    Waiting,
    Leaving,
}

impl LampMark {
    #[must_use]
    pub const fn rest_name(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Waiting => "waiting",
            Self::Leaving => "leaving",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupOccupancy {
    pub gear: u16,
    pub desired: u16,
    pub named: u16,
    pub parts: u16,
}

impl GroupOccupancy {
    #[must_use]
    pub const fn occupied(&self) -> u16 {
        self.gear | self.desired | self.named | self.parts
    }

    #[must_use]
    pub const fn held_here(&self) -> u16 {
        self.desired | self.named | self.parts
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClusterPartKeys {
    pub linked: [u16; ADAPTER_SLOTS],
}

impl ClusterPartKeys {
    pub fn insert(&mut self, adapter: u8, local: u8) {
        if let Some(mask) = self.linked.get_mut(usize::from(adapter)) {
            *mask |= 1_u16.checked_shl(u32::from(local)).unwrap_or(0);
        }
    }

    pub fn iter(self) -> impl Iterator<Item = (u8, u8)> {
        (0..MAX_ADAPTERS).flat_map(move |adapter| {
            let mask = self.linked.get(usize::from(adapter)).copied().unwrap_or(0);
            (0..CLUSTER_PART_LOCALS).filter(move |local| mask & (1 << local) != 0).map(move |local| (adapter, local))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lamp_is_written_waiting_or_leaving_by_its_two_bits() {
        let lamps = ClusterPartLamps { taken: true, desired: 0b0011, written: 0b0101 };
        let marks: Vec<_> = (0..4).map(|lamp| lamps.mark(lamp)).collect();
        assert_eq!(marks, [Some(LampMark::Written), Some(LampMark::Waiting), Some(LampMark::Leaving), None]);
        assert_eq!(lamps.mark(64), None);
        assert!(lamps.holds(2) && !lamps.holds(3) && !lamps.holds(64));
    }

    #[test]
    fn a_group_is_occupied_by_any_cause_and_held_here_by_all_but_gear() {
        let map = GroupOccupancy { gear: 1, desired: 2, named: 4, parts: 8 };
        assert_eq!(map.occupied(), 0b1111);
        assert_eq!(map.held_here(), 0b1110);
    }

    #[test]
    fn keys_come_out_by_adapter_then_by_group_or_scene() {
        let mut keys = ClusterPartKeys::default();
        for (adapter, local) in [(7, 0), (0, 15), (0, 3), (2, 9)] {
            keys.insert(adapter, local);
        }
        assert_eq!(keys.iter().collect::<Vec<_>>(), [(0, 3), (0, 15), (2, 9), (7, 0)]);
    }

    #[test]
    fn a_key_past_the_last_adapter_or_group_is_not_kept() {
        let mut keys = ClusterPartKeys::default();
        keys.insert(MAX_ADAPTERS, 0);
        keys.insert(0, CLUSTER_PART_LOCALS);
        assert_eq!(keys, ClusterPartKeys::default());
    }
}
