use serde::{Deserialize, Serialize};

use super::{RoomRow, RoomTarget};
use crate::registry::{GROUP_COUNT, MAX_ADAPTERS, VIRTUAL_LAMP_COUNT};

const ADAPTER_SLOTS: usize = MAX_ADAPTERS as usize;
const GROUP_SLOTS: usize = GROUP_COUNT as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoomLamp {
    pub adapter_id: u8,
    pub id: u8,
}

impl RoomLamp {
    const fn bit(self) -> u64 {
        if self.id < VIRTUAL_LAMP_COUNT { 1 << self.id } else { 0 }
    }
}

impl From<RoomLamp> for RoomTarget {
    fn from(RoomLamp { adapter_id, id }: RoomLamp) -> Self {
        Self::Lamp { adapter_id, id }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LampSet([u64; ADAPTER_SLOTS]);

impl LampSet {
    #[must_use]
    pub fn one(lamp: RoomLamp) -> Self {
        Self::of_adapter(lamp.adapter_id, lamp.bit())
    }

    #[must_use]
    pub fn of_adapter(adapter_id: u8, lamps: u64) -> Self {
        let mut set = Self::default();
        if let Some(slot) = set.0.get_mut(usize::from(adapter_id)) {
            *slot = lamps;
        }
        set
    }

    #[must_use]
    pub fn on_adapter(&self, adapter_id: u8) -> u64 {
        self.0.get(usize::from(adapter_id)).copied().unwrap_or(0)
    }

    #[must_use]
    pub fn contains(&self, lamp: RoomLamp) -> bool {
        self.0.get(usize::from(lamp.adapter_id)).is_some_and(|lamps| lamps & lamp.bit() != 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = RoomLamp> + '_ {
        let every = (0..MAX_ADAPTERS).flat_map(|adapter_id| (0..VIRTUAL_LAMP_COUNT).map(move |id| RoomLamp { adapter_id, id }));
        every.filter(|lamp| self.contains(*lamp))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|lamps| *lamps == 0)
    }

    fn joined(mut self, other: &Self, join: impl Fn(u64, u64) -> u64) -> Self {
        for (slot, lamps) in self.0.iter_mut().zip(other.0) {
            *slot = join(*slot, lamps);
        }
        self
    }

    #[must_use]
    pub fn or(self, other: &Self) -> Self {
        self.joined(other, |one, two| one | two)
    }

    #[must_use]
    pub fn and(self, other: &Self) -> Self {
        self.joined(other, |one, two| one & two)
    }

    #[must_use]
    pub fn without(self, other: &Self) -> Self {
        self.joined(other, |one, two| one & !two)
    }
}

impl FromIterator<RoomLamp> for LampSet {
    fn from_iter<I: IntoIterator<Item = RoomLamp>>(lamps: I) -> Self {
        lamps.into_iter().fold(Self::default(), |all, lamp| all.or(&Self::one(lamp)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdapterLamps {
    pub known: u64,
    pub groups: [u64; GROUP_SLOTS],
    pub in_effect: [u64; GROUP_SLOTS],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomLamps {
    pub adapters: Vec<AdapterLamps>,
}

pub trait RoomLampsReadPort: Send + Sync {
    fn room_lamps(&self) -> RoomLamps;
}

impl RoomLamps {
    fn adapter(&self, adapter_id: u8) -> Option<&AdapterLamps> {
        self.adapters.get(usize::from(adapter_id))
    }

    #[must_use]
    pub fn knows(&self, target: RoomTarget) -> bool {
        match target {
            RoomTarget::Lamp { adapter_id, id } => {
                self.adapter(adapter_id).is_some_and(|lamps| lamps.known & RoomLamp { adapter_id, id }.bit() != 0)
            }
            RoomTarget::Group { adapter_id, .. } => self.adapter(adapter_id).is_some(),
            RoomTarget::Channel(_) => true,
        }
    }

    #[must_use]
    pub fn lit_by(&self, target: RoomTarget) -> LampSet {
        match target {
            RoomTarget::Lamp { .. } => own_lamp(target),
            RoomTarget::Group { .. } => self.in_group(target),
            RoomTarget::Channel(_) => LampSet::default(),
        }
    }

    pub(super) fn in_group(&self, target: RoomTarget) -> LampSet {
        self.members(target, |lamps| &lamps.groups)
    }

    pub(super) fn is_one_on_the_wire(&self, group: RoomTarget) -> bool {
        let wanted = self.in_group(group);
        !wanted.is_empty() && wanted == self.members(group, |lamps| &lamps.in_effect)
    }

    fn members(&self, target: RoomTarget, of: impl Fn(&AdapterLamps) -> &[u64; GROUP_SLOTS]) -> LampSet {
        let RoomTarget::Group { adapter_id, id } = target else { return LampSet::default() };
        let members = self.adapter(adapter_id).and_then(|lamps| of(lamps).get(usize::from(id)));
        LampSet::of_adapter(adapter_id, members.copied().unwrap_or_default())
    }
}

pub(super) fn own_lamp(target: RoomTarget) -> LampSet {
    match target {
        RoomTarget::Lamp { adapter_id, id } => LampSet::one(RoomLamp { adapter_id, id }),
        RoomTarget::Group { .. } | RoomTarget::Channel(_) => LampSet::default(),
    }
}

pub(super) fn own_lamps(rows: &[RoomRow]) -> LampSet {
    rows.iter().fold(LampSet::default(), |held, row| held.or(&own_lamp(row.target)))
}

pub(super) fn grouped_lamps(rows: &[RoomRow], lamps: &RoomLamps) -> LampSet {
    rows.iter().fold(LampSet::default(), |held, row| held.or(&lamps.in_group(row.target)))
}
