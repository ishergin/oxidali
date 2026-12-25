use dali2rust_rules_model::{AskedTarget, LightTarget};

use super::super::outcome::LightVerb;
use super::super::world::{LampState, WorldSnapshot};
use super::deed::Deed;
use super::slots::{Slots, LAMPS_IN_A_MASK};

pub(super) struct Left {
    pub(super) adapter_id: u8,
    pub(super) lamps: u64,
    pub(super) lit: u64,
    pub(super) verb: LightVerb,
}

pub(super) struct Room<'a> {
    pub(super) world: &'a WorldSnapshot,
    pub(super) hue: Option<i32>,
    lamps: Vec<LampState>,
    left: Vec<Left>,
}

impl<'a> Room<'a> {
    pub(super) fn left_by(world: &'a WorldSnapshot, turns: [Option<(Deed, &Slots)>; 2]) -> Self {
        let mut room = Self { world, hue: None, lamps: world.view().lamps.clone(), left: Vec::new() };
        for (deed, slots) in turns.into_iter().flatten() {
            room.hue = Some(slots.hue());
            for left in slots.left(deed) {
                room.lamps.iter_mut().filter(|lamp| left.holds(lamp)).for_each(|lamp| left.shown_by(lamp));
                room.left.push(left);
            }
        }
        room
    }

    pub(super) fn is_ahead_of_the_registry(&self, lamps: &[LampState]) -> bool {
        lamps.iter().any(|lamp| self.left.iter().any(|left| left.holds(lamp)))
    }

    pub(super) fn has_seen_lit(&self, lamp: &LampState) -> bool {
        let at = |known: &&LampState| (known.adapter_id, known.id) == (lamp.adapter_id, lamp.id);
        self.world.view().lamps.iter().find(at).is_some_and(|known| known.is_on)
            || self.left.iter().any(|left| left.holds(lamp) && left.lit >> lamp.id & 1 == 1)
    }

    pub(super) fn members(&self, target: &LightTarget) -> Vec<LampState> {
        let mask = match target {
            LightTarget::Group(at) => self.world.group(at.adapter_id, at.id).map_or(0, |group| group.members),
            _ => 0,
        };
        let is_member = |lamp: &LampState| match target {
            LightTarget::Lamp(at) => (at.adapter_id, at.id) == (lamp.adapter_id, lamp.id),
            LightTarget::Broadcast { adapter_id } => *adapter_id == lamp.adapter_id && lamp.bound,
            LightTarget::Group(at) => at.adapter_id == lamp.adapter_id && lamp.id < LAMPS_IN_A_MASK && mask >> lamp.id & 1 == 1,
        };
        self.lamps.iter().filter(|lamp| is_member(lamp)).copied().collect()
    }

    pub(super) fn at(&self, place: &AskedTarget) -> Vec<LampState> {
        let AskedTarget::Local(target) = place else { return Vec::new() };
        self.members(target)
    }

    pub(super) fn lit_at(&self, place: &AskedTarget) -> Vec<LampState> {
        let mut lamps = self.at(place);
        lamps.retain(|lamp| lamp.is_on);
        lamps
    }
}

impl Left {
    fn holds(&self, lamp: &LampState) -> bool {
        self.adapter_id == lamp.adapter_id && lamp.id < LAMPS_IN_A_MASK && self.lamps >> lamp.id & 1 == 1
    }

    const fn shown_by(&self, lamp: &mut LampState) {
        match self.verb {
            LightVerb::Level { level } => (lamp.is_on, lamp.power_known, lamp.level) = (true, true, Some(level)),
            LightVerb::Cct { kelvin } => lamp.cct_kelvin = Some(kelvin),
            _ => {}
        }
    }
}
