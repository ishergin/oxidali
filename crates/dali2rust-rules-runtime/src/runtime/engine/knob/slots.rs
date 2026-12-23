use dali2rust_contracts::msg::{ClusterTarget, StepKind};
use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_rules_model::{place_of, AskedTarget, ClusterLightTarget, LampRef, LightTarget, ReadScope};

use super::super::cluster::sender;
use super::super::group_read::read_channel;
use super::super::outcome::{Effect, LightVerb, PartialReason};
use super::super::world::{LampState, WorldSnapshot};
use super::deed::{Deed, UNIT};
use super::dial::Travel;
use super::lines::{Line, Lines};

const LEVELS_AT_ONCE: usize = 4;
const REFUSALS_IN_A_ROW: u8 = 30;
const LAMPS_IN_A_MASK: u16 = 64;

#[derive(Debug, Clone, Copy)]
enum Drive {
    To { value: i32, sent: LightVerb },
    By { travelled: i32, lit: bool },
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    place: AskedTarget,
    drive: Drive,
    lamps: u64,
    was_lit: bool,
    sent_ms: u64,
}

#[derive(Debug, Default)]
pub(super) struct Slots {
    slots: Vec<Slot>,
    waiting: bool,
    hue: i32,
    offered: Vec<Slot>,
    refusals: u8,
}

pub(super) struct Sent {
    pub(super) effects: Vec<Effect>,
    pub(super) partial: Option<PartialReason>,
}

impl Slots {
    pub(super) const fn are_waiting(&self) -> bool {
        self.waiting
    }

    pub(super) const fn are_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(super) fn next_free_ms(&self, deed: Deed, lines: &Lines) -> Option<u64> {
        self.slots.iter().filter(|slot| slot.waits(deed)).map(|slot| lines.free_at(slot.line())).min()
    }

    fn see_who_waits(&mut self, deed: Deed) {
        self.waiting = self.slots.iter().any(|slot| slot.waits(deed));
    }

    pub(super) fn went_dark(&mut self, deed: Deed, dark: LampRef) {
        self.let_go(deed, dark, |_| true);
        self.see_who_waits(deed);
    }

    fn let_go(&mut self, deed: Deed, dark: LampRef, concerns: impl Fn(&Slot) -> bool) {
        let before = std::mem::take(&mut self.slots);
        self.slots = before.into_iter().flat_map(|slot| if concerns(&slot) { slot.without(deed, dark) } else { vec![slot] }).collect();
    }

    fn let_go_of_the_dark(&mut self, deed: Deed, world: &WorldSnapshot) {
        if deed == Deed::Brightness && self.slots.iter().any(|slot| slot.was_lit) {
            for lamp in world.view().lamps.iter().filter(|lamp| lamp.power_known && !lamp.is_on) {
                self.let_go(deed, LampRef { adapter_id: lamp.adapter_id, id: lamp.id }, |slot| slot.was_lit);
            }
        }
    }

    pub(super) fn published(&mut self, deed: Deed, refused: &[usize], controller_active: bool) {
        self.refusals = if refused.is_empty() { 0 } else { self.refusals.saturating_add(1) };
        if self.refusals > REFUSALS_IN_A_ROW || !refused.is_empty() && !controller_active {
            *self = Self { hue: self.hue, ..Self::default() };
            return;
        }
        for before in refused.iter().filter_map(|index| self.offered.get(*index)) {
            if let Some(slot) = self.slots.iter_mut().find(|slot| slot.place == before.place) {
                slot.drive = before.drive;
            }
        }
        self.see_who_waits(deed);
    }

    pub(super) fn read(&mut self, deed: Deed, targets: &[KeyTarget], clockwise: bool, world: &WorldSnapshot) {
        let places = targets.iter().filter_map(|target| place_of(*target));
        self.slots = match deed {
            Deed::Brightness => places.flat_map(|place| brightness_of(place, clockwise, world)).collect(),
            Deed::Temperature { .. } => places.map(|place| temperature_of(deed, place, clockwise, world)).collect(),
            Deed::Colour => places.map(|place| slot(deed, place, self.hue).over(&lit_at(&place, world))).collect(),
        };
        let mut seen = Vec::new();
        self.slots.retain(|slot| {
            let is_new = !seen.contains(&slot.place);
            seen.push(slot.place);
            is_new
        });
        self.waiting = false;
    }

    pub(super) fn move_by(&mut self, deed: Deed, travel: Travel) {
        for slot in &mut self.slots {
            slot.drive.move_by(deed, travel);
            if let (Deed::Colour, Drive::To { value, .. }) = (deed, slot.drive) {
                self.hue = value;
            }
        }
        self.see_who_waits(deed);
    }

    pub(super) fn send(&mut self, deed: Deed, lines: &mut Lines, world: &WorldSnapshot) -> Sent {
        self.let_go_of_the_dark(deed, world);
        self.slots.sort_by_key(|slot| slot.sent_ms);
        self.offered.clear();
        let at_once = if deed == Deed::Brightness { LEVELS_AT_ONCE } else { 1 };
        let open = lines.clone();
        let mut sent = Sent { effects: Vec::new(), partial: None };
        let free = self.slots.iter_mut().filter(|slot| open.free_at(slot.line()) <= world.now_ms);
        let waiting = free.filter_map(|slot| slot.drive.verb(deed).map(|verb| (slot, verb)));
        for (slot, verb) in waiting.take(at_once) {
            slot.sent_ms = world.now_ms;
            match effect(slot.place, verb, world) {
                Ok(effect) => {
                    self.offered.push(*slot);
                    lines.take(slot.line(), world.now_ms, deed);
                    sent.effects.push(effect);
                }
                Err(cause) => sent.partial = Some(cause),
            }
            slot.drive.has_sent(verb);
        }
        self.see_who_waits(deed);
        sent
    }
}

impl Slot {
    fn waits(&self, deed: Deed) -> bool {
        self.drive.verb(deed).is_some()
    }

    const fn line(&self) -> Line {
        match self.place {
            AskedTarget::Local(target) => Some(adapter_of(&target)),
            AskedTarget::Cluster(_) => None,
        }
    }

    fn over(self, lamps: &[LampState]) -> Self {
        let bits = lamps.iter().filter(|lamp| lamp.id < LAMPS_IN_A_MASK).map(|lamp| 1 << lamp.id);
        Self { lamps: bits.fold(0, |mask, bit: u64| mask | bit), ..self }
    }

    fn without(self, deed: Deed, dark: LampRef) -> Vec<Self> {
        let holds = |id: &u16| *id < LAMPS_IN_A_MASK && self.lamps >> id & 1 == 1;
        if self.line() != Some(dark.adapter_id) || !holds(&dark.id) {
            return vec![self];
        }
        let left = self.lamps & !(1 << dark.id);
        if deed != Deed::Brightness || matches!(self.drive, Drive::By { .. }) {
            return if left == 0 { Vec::new() } else { vec![Self { lamps: left, ..self }] };
        }
        let others = (0..LAMPS_IN_A_MASK).filter(holds).filter(|id| *id != dark.id);
        others.map(|id| Self { place: lamp_at(dark.adapter_id, id), lamps: 1 << id, ..self }).collect()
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
    Slot { place, drive: Drive::To { value, sent: deed.verb(value) }, lamps: 0, was_lit: false, sent_ms: 0 }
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
    let drive = Drive::By { travelled: 0, lit: lit == Some(true) };
    acts.then_some(Slot { place, drive, lamps: 0, was_lit: false, sent_ms: 0 })
}

fn brightness_of(place: AskedTarget, clockwise: bool, world: &WorldSnapshot) -> Vec<Slot> {
    let AskedTarget::Local(target) = place else {
        return relative(place, lit_channel(&place, world), clockwise).into_iter().collect();
    };
    let lamps = members(&target, world);
    let lit: Vec<&LampState> = lamps.iter().filter(|lamp| lamp.is_on).collect();
    let is_known = |lamp: &LampState| if lamp.is_on { lamp.level.is_some() } else { lamp.power_known };
    if lamps.is_empty() || !lamps.iter().all(is_known) {
        let all = relative(place, (!lit.is_empty()).then_some(true), clockwise);
        return all.map(|slot| slot.over(&lamps)).into_iter().collect();
    }
    let level = |lamp: &LampState| i32::from(lamp.level.unwrap_or_default()) * UNIT;
    let one_level = lit.len() == lamps.len() && lit.windows(2).all(|pair| pair[0].level == pair[1].level);
    let lit_slot = |place, lamp: &LampState| Slot { was_lit: true, ..slot(Deed::Brightness, place, level(lamp)) };
    match lit.first() {
        None => clockwise.then(|| slot(Deed::Brightness, place, 0).over(&lamps)).into_iter().collect(),
        Some(first) if one_level => vec![lit_slot(place, first).over(&lamps)],
        Some(_) => lit.iter().map(|lamp| lit_slot(lamp_at(lamp.adapter_id, lamp.id), lamp).over(&[**lamp])).collect(),
    }
}

const fn lamp_at(adapter_id: u8, id: u16) -> AskedTarget {
    AskedTarget::Local(LightTarget::Lamp(LampRef { adapter_id, id }))
}

const fn adapter_of(target: &LightTarget) -> u8 {
    match target {
        LightTarget::Lamp(at) => at.adapter_id,
        LightTarget::Group(at) => at.adapter_id,
        LightTarget::Broadcast { adapter_id } => *adapter_id,
    }
}

fn lit_at(place: &AskedTarget, world: &WorldSnapshot) -> Vec<LampState> {
    let AskedTarget::Local(target) = place else { return Vec::new() };
    let mut lamps = members(target, world);
    lamps.retain(|lamp| lamp.is_on);
    lamps
}

fn temperature_of(deed: Deed, place: AskedTarget, clockwise: bool, world: &WorldSnapshot) -> Slot {
    let lit = lit_at(&place, world);
    let (low, high) = deed.span();
    let known = lit.iter().find_map(|lamp| lamp.cct_kelvin).map(|kelvin| deed.place_of_kelvin(kelvin));
    slot(deed, place, known.unwrap_or(if clockwise { low } else { high })).over(&lit)
}
