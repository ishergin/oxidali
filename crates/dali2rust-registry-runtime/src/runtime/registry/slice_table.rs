use dali2rust_platform::slice_store::SliceKey;

use self::Owner::{Controller, Redundancy, Registry, Rooms, Rules};
use self::Reach::{ThisUnit, Transferred};
use self::Shape::{Banked, PerAdapter, Single};

pub(crate) const TABLE_ADAPTER_COUNT: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    Registry,
    Controller,
    Rules,
    Redundancy,
    Rooms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    Transferred,
    ThisUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    Single,
    Banked,
    PerAdapter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SliceFacts {
    pub(crate) owner: Owner,
    pub(crate) reach: Reach,
    pub(crate) shape: Shape,
}

const fn of(owner: Owner, reach: Reach, shape: Shape) -> SliceFacts {
    SliceFacts { owner, reach, shape }
}

pub(crate) const fn facts(key: SliceKey) -> SliceFacts {
    match key {
        SliceKey::Adapters
        | SliceKey::DaliSettings
        | SliceKey::RedundancySettings
        | SliceKey::DisplaySettings
        | SliceKey::HaDelivered => of(Registry, ThisUnit, Single),
        SliceKey::HclSchedules
        | SliceKey::PollerSettings
        | SliceKey::HomeAssistantSettings
        | SliceKey::Policies
        | SliceKey::ClusterSettings
        | SliceKey::ClusterChannelParts
        | SliceKey::ClusterSceneParts
        | SliceKey::ClusterChannelCopies
        | SliceKey::ClusterSceneCopies
        | SliceKey::ClusterPlacement
        | SliceKey::Buttons
        | SliceKey::KeyActions => of(Registry, Transferred, Single),
        SliceKey::InputDevices { .. } => of(Registry, Transferred, Banked),
        SliceKey::VirtualLamps { .. }
        | SliceKey::Groups { .. }
        | SliceKey::PhysicalDevices { .. }
        | SliceKey::PhysicalDeviceBank { .. }
        | SliceKey::Scene { .. } => of(Registry, Transferred, PerAdapter),
        SliceKey::PairEdits => of(Redundancy, ThisUnit, Single),
        SliceKey::ControllerSettings => of(Controller, Transferred, Single),
        SliceKey::Rules { .. } => of(Rules, Transferred, Banked),
        SliceKey::Rooms => of(Rooms, Transferred, Single),
    }
}

pub(crate) fn keys_where(adapter_count: u8, wanted: impl Fn(SliceFacts) -> bool) -> std::collections::BTreeSet<String> {
    SliceKey::every(adapter_count).filter(|key| wanted(facts(*key))).map(|key| key.label()).collect()
}

pub(crate) fn labels(keys: impl IntoIterator<Item = SliceKey>) -> std::collections::BTreeSet<String> {
    keys.into_iter().map(|key| key.label()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::registry::transfer::transferable_slices;

    const ADAPTER_COUNT: u8 = TABLE_ADAPTER_COUNT;

    #[test]
    fn the_transferred_slices_are_the_ones_the_table_does_not_bind_to_this_unit() {
        assert_eq!(
            labels(transferable_slices(ADAPTER_COUNT)),
            keys_where(ADAPTER_COUNT, |facts| facts.reach == Reach::Transferred),
        );
    }

    #[test]
    fn a_transferred_slice_list_names_each_slice_once() {
        let keys = transferable_slices(ADAPTER_COUNT);
        assert_eq!(labels(keys.iter().copied()).len(), keys.len());
    }
}
