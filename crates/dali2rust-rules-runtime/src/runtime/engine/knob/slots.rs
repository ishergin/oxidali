use dali2rust_contracts::msg::{ClusterTarget, StepKind};
use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_rules_model::{place_of, AskedTarget, ClusterLightTarget, LampRef, LightTarget, ReadScope};

use super::super::cluster::sender;
use super::super::group_read::read_channel;
use super::super::outcome::{Effect, LightVerb, PartialReason};
use super::super::world::{LampState, WorldSnapshot};
use super::deed::{Deed, UNIT};
use super::dial::Travel;

// A level is one frame, a colour temperature and a colour are staged in the DTRs and activated
const LEVEL_LINE_MS: u64 = 25;
const TEMPERATURE_LINE_MS: u64 = 160;
const COLOUR_LINE_MS: u64 = 280;
const LINE_SHARE: u64 = 2;
const LEVELS_AT_ONCE: usize = 4;
const LAMPS_IN_A_MASK: u16 = 64;

#[derive(Debug, Clone, Copy)]
enum Drive {
    To { value: i32, sent: LightVerb },
    By { travelled: i32, lit: bool },
}

#[derive(Debug)]
struct Slot {
    place: AskedTarget,
    drive: Drive,
    sent_ms: u64,
}

#[derive(Debug, Default)]
pub(super) struct Slots {
    slots: Vec<Slot>,
    waiting: bool,
    hue: i32,
}

pub(super) struct Sent {
    pub(super) effects: Vec<Effect>,
    pub(super) partial: Option<PartialReason>,
    pub(super) line_ms: u64,
}

impl Slots {
    pub(super) const fn are_waiting(&self) -> bool {
        self.waiting
    }

    pub(super) const fn are_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(super) fn drop_if_they_hold(&mut self, adapter: u8, lamp: u16) {
        let dark = LampRef { adapter_id: adapter, id: lamp };
        let holds = |slot: &Slot| match slot.place {
            AskedTarget::Local(LightTarget::Lamp(at)) => at == dark,
            AskedTarget::Local(LightTarget::Group(at)) => at.adapter_id == adapter,
            AskedTarget::Local(LightTarget::Broadcast { adapter_id }) => adapter_id == adapter,
            AskedTarget::Cluster(_) => false,
        };
        if self.slots.iter().any(holds) {
            self.slots.clear();
            self.waiting = false;
        }
    }

    pub(super) fn read(&mut self, deed: Deed, targets: &[KeyTarget], clockwise: bool, world: &WorldSnapshot) {
        let places = targets.iter().filter_map(|target| place_of(*target));
        self.slots = match deed {
            Deed::Brightness => places.flat_map(|place| brightness_of(place, clockwise, world)).collect(),
            Deed::Temperature { .. } => places.map(|place| slot(deed, place, temperature_of(deed, &place, clockwise, world))).collect(),
            Deed::Colour => places.map(|place| slot(deed, place, self.hue)).collect(),
        };
        self.waiting = false;
    }

    pub(super) fn move_by(&mut self, deed: Deed, travel: Travel) {
        for slot in &mut self.slots {
            slot.drive.move_by(deed, travel);
            if let (Deed::Colour, Drive::To { value, .. }) = (deed, slot.drive) {
                self.hue = value;
            }
        }
        self.waiting = self.slots.iter().any(|slot| slot.drive.verb(deed).is_some());
    }

    pub(super) fn send(&mut self, deed: Deed, world: &WorldSnapshot) -> Sent {
        let (at_once, line_ms) = match deed {
            Deed::Brightness => (LEVELS_AT_ONCE, LEVEL_LINE_MS),
            Deed::Temperature { .. } => (1, TEMPERATURE_LINE_MS),
            Deed::Colour => (1, COLOUR_LINE_MS),
        };
        self.slots.sort_by_key(|slot| slot.sent_ms);
        let mut sent = Sent { effects: Vec::new(), partial: None, line_ms: 0 };
        let waiting = self.slots.iter_mut().filter_map(|slot| slot.drive.verb(deed).map(|verb| (slot, verb)));
        for (slot, verb) in waiting.take(at_once) {
            slot.drive.has_sent(verb);
            slot.sent_ms = world.now_ms;
            sent.line_ms += line_ms * LINE_SHARE;
            match effect(slot.place, verb, world) {
                Ok(effect) => sent.effects.push(effect),
                Err(cause) => sent.partial = Some(cause),
            }
        }
        self.waiting = self.slots.iter().any(|slot| slot.drive.verb(deed).is_some());
        sent
    }
}

impl Drive {
    fn move_by(&mut self, deed: Deed, travel: Travel) {
        match self {
            Self::To { value, .. } => *value = deed.moved(*value, travel),
            Self::By { travelled, .. } => {
                *travelled += match travel {
                    Travel::Detents(by) => by,
                    Travel::Up { by, .. } => by,
                    Travel::Down { by, .. } => -by,
                }
            }
        }
    }

    fn verb(self, deed: Deed) -> Option<LightVerb> {
        match self {
            Self::To { value, sent } => Some(deed.verb(value)).filter(|verb| *verb != sent),
            Self::By { travelled: 0, .. } => None,
            Self::By { travelled: ..0, .. } => Some(LightVerb::DimDown),
            Self::By { lit: true, .. } => Some(LightVerb::DimUp),
            Self::By { .. } => Some(LightVerb::Step(StepKind::OnAndUp)),
        }
    }

    fn has_sent(&mut self, verb: LightVerb) {
        match self {
            Self::To { sent, .. } => *sent = verb,
            Self::By { travelled, lit } => {
                *travelled = 0;
                *lit |= verb == LightVerb::Step(StepKind::OnAndUp);
            }
        }
    }
}

fn slot(deed: Deed, place: AskedTarget, value: i32) -> Slot {
    Slot { place, drive: Drive::To { value, sent: deed.verb(value) }, sent_ms: 0 }
}

fn effect(place: AskedTarget, verb: LightVerb, world: &WorldSnapshot) -> Result<Effect, PartialReason> {
    match place {
        AskedTarget::Local(target) => Ok(Effect::Light { target, verb, hold_hcl: true }),
        AskedTarget::Cluster(ClusterLightTarget::Channel(channel)) => {
            let reading = read_channel(sender(world)?, channel.number(), ReadScope::Cluster)?;
            Ok(Effect::ClusterLight { target: ClusterTarget::Channel(reading.record), verb, hold_hcl: true })
        }
        AskedTarget::Cluster(ClusterLightTarget::Lamp(_)) => Err(PartialReason::ClusterCommandUnsupported),
    }
}

fn members(target: &LightTarget, world: &WorldSnapshot) -> Vec<LampState> {
    let mask = match target {
        LightTarget::Group(at) => world.group(at.adapter_id, at.id).map_or(0, |group| group.members),
        _ => 0,
    };
    let is_member = |lamp: &LampState| match target {
        LightTarget::Lamp(at) => (at.adapter_id, at.id) == (lamp.adapter_id, lamp.id),
        LightTarget::Broadcast { adapter_id } => *adapter_id == lamp.adapter_id && lamp.bound,
        LightTarget::Group(at) => at.adapter_id == lamp.adapter_id && lamp.id < LAMPS_IN_A_MASK && mask >> lamp.id & 1 == 1,
    };
    world.view().lamps.iter().filter(|lamp| is_member(lamp)).copied().collect()
}

fn lit_channel(place: &AskedTarget, world: &WorldSnapshot) -> Option<bool> {
    let AskedTarget::Cluster(ClusterLightTarget::Channel(channel)) = place else { return None };
    read_channel(world.cluster()?, channel.number(), ReadScope::Cluster).ok()?.on
}

fn relative(place: AskedTarget, lit: Option<bool>, clockwise: bool) -> Option<Slot> {
    let acts = clockwise || lit != Some(false);
    acts.then_some(Slot { place, drive: Drive::By { travelled: 0, lit: lit == Some(true) }, sent_ms: 0 })
}

fn brightness_of(place: AskedTarget, clockwise: bool, world: &WorldSnapshot) -> Vec<Slot> {
    let AskedTarget::Local(target) = place else {
        return relative(place, lit_channel(&place, world), clockwise).into_iter().collect();
    };
    let lamps = members(&target, world);
    let lit: Vec<&LampState> = lamps.iter().filter(|lamp| lamp.is_on).collect();
    let is_known = |lamp: &LampState| if lamp.is_on { lamp.level.is_some() } else { lamp.power_known };
    if lamps.is_empty() || !lamps.iter().all(is_known) {
        return relative(place, (!lit.is_empty()).then_some(true), clockwise).into_iter().collect();
    }
    let level = |lamp: &LampState| i32::from(lamp.level.unwrap_or_default()) * UNIT;
    let one_level = lit.len() == lamps.len() && lit.windows(2).all(|pair| pair[0].level == pair[1].level);
    match lit.first() {
        None => clockwise.then(|| slot(Deed::Brightness, place, 0)).into_iter().collect(),
        Some(first) if one_level => vec![slot(Deed::Brightness, place, level(first))],
        Some(_) => lit.iter().map(|lamp| slot(Deed::Brightness, only(lamp), level(lamp))).collect(),
    }
}

const fn only(lamp: &LampState) -> AskedTarget {
    AskedTarget::Local(LightTarget::Lamp(LampRef { adapter_id: lamp.adapter_id, id: lamp.id }))
}

fn temperature_of(deed: Deed, place: &AskedTarget, clockwise: bool, world: &WorldSnapshot) -> i32 {
    let lamps = match place {
        AskedTarget::Local(target) => members(target, world),
        AskedTarget::Cluster(_) => Vec::new(),
    };
    let kelvin = lamps.iter().filter(|lamp| lamp.is_on).find_map(|lamp| lamp.cct_kelvin);
    let (low, high) = deed.span();
    kelvin.map_or(if clockwise { low } else { high }, |kelvin| deed.place_of_kelvin(kelvin))
}
