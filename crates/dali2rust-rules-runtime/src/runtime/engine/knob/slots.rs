use dali2rust_contracts::msg::{ClusterTarget, StepKind};
use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_domain::registry::LevelLimits;
use dali2rust_platform::small_sort::insertion_sort_by;
use dali2rust_rules_model::{place_of, AskedTarget, ClusterLightTarget, LampRef, LightTarget, ReadScope};

use super::super::cluster::{known_to_be_lit, sender, target_is_lit};
use super::super::group_read::read_channel;
use super::super::outcome::{Effect, LightVerb, PartialReason};
use super::super::world::{LampState, WorldSnapshot};
use super::deed::{a_detent_below_the_minimum, Deed, UNIT};
use super::dial::Travel;
use super::lines::{Line, Lines};
use super::room::{Left, Room};

const LEVELS_AT_ONCE: usize = 4;
const REFUSALS_IN_A_ROW: u8 = 30;
pub(super) const LAMPS_IN_A_MASK: u16 = 64;

#[derive(Debug, Clone, Copy)]
enum Drive {
    To { value: i32, sent: Option<LightVerb> },
    By { travelled: i32, lit: bool },
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    place: AskedTarget,
    drive: Drive,
    limits: LevelLimits,
    lamps: u64,
    lit: u64,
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

    pub(super) const fn hue(&self) -> i32 {
        self.hue
    }

    pub(super) fn left(&self, deed: Deed) -> Vec<Left> {
        self.slots.iter().filter_map(|slot| slot.left(deed)).collect()
    }

    pub(super) fn went_lit(&mut self, lit: LampRef) {
        self.slots.iter_mut().filter(|slot| slot.holds(lit)).for_each(|slot| slot.lit |= 1 << lit.id);
    }

    pub(super) fn went_dark(&mut self, deed: Deed, dark: LampRef) {
        self.slots.iter_mut().filter(|slot| slot.holds(dark)).for_each(|slot| slot.lit = slot.lamps);
        self.let_go(deed, dark, |_| true);
        self.see_who_waits(deed);
    }

    fn let_go(&mut self, deed: Deed, dark: LampRef, concerns: impl Fn(&Slot) -> bool) {
        let before = std::mem::take(&mut self.slots);
        self.slots = before.into_iter().flat_map(|slot| if concerns(&slot) { slot.without(deed, dark) } else { vec![slot] }).collect();
    }

    fn let_go_of_the_dark(&mut self, deed: Deed, world: &WorldSnapshot) {
        if deed != Deed::Brightness {
            return;
        }
        for lamp in world.view().lamps.iter().filter(|lamp| lamp.power_known) {
            let at = LampRef { adapter_id: lamp.adapter_id, id: lamp.id };
            if lamp.is_on {
                self.went_lit(at);
            } else if self.slots.iter().any(|slot| slot.was_lit(at)) {
                self.let_go(deed, at, |slot| slot.was_lit(at));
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

    pub(super) fn read(&mut self, deed: Deed, targets: &[KeyTarget], clockwise: bool, room: &Room<'_>) {
        self.hue = room.hue.unwrap_or(self.hue);
        let before = std::mem::take(&mut self.slots);
        let places = targets.iter().filter_map(|target| place_of(*target));
        self.slots = match deed {
            Deed::Brightness => brightness_at(&places.collect::<Vec<_>>(), clockwise, room),
            Deed::Temperature { .. } => places.map(|place| temperature_of(deed, place, clockwise, room)).collect(),
            Deed::Colour => places.map(|place| slot(deed, place, self.hue).over(&room.lit_at(&place), room)).collect(),
        };
        let mut seen = Vec::new();
        self.slots.retain(|slot| {
            let is_new = !seen.contains(&slot.place);
            seen.push(slot.place);
            is_new
        });
        for slot in &mut self.slots {
            slot.keep_the_steps_of(&before);
        }
        self.waiting = false;
    }

    pub(super) fn move_by(&mut self, deed: Deed, travel: Travel) {
        for slot in &mut self.slots {
            slot.drive.move_by(deed, travel, slot.limits);
            if let (Deed::Colour, Drive::To { value, .. }) = (deed, slot.drive) {
                self.hue = value;
            }
        }
        self.see_who_waits(deed);
    }

    pub(super) fn send(&mut self, deed: Deed, lines: &mut Lines, world: &WorldSnapshot) -> Sent {
        self.let_go_of_the_dark(deed, world);
        insertion_sort_by(&mut self.slots, |a, b| a.sent_ms > b.sent_ms);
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

    fn over(mut self, lamps: &[LampState], room: &Room<'_>) -> Self {
        for lamp in lamps.iter().filter(|lamp| lamp.id < LAMPS_IN_A_MASK) {
            self.lamps |= 1 << lamp.id;
            self.lit |= u64::from(room.has_seen_lit(lamp)) << lamp.id;
        }
        if let Drive::To { sent, .. } = &mut self.drive {
            *sent = sent.filter(|_| !room.is_ahead_of_the_registry(lamps));
        }
        self
    }

    fn keep_the_steps_of(&mut self, before: &[Self]) {
        let same = before.iter().find(|slot| slot.place == self.place);
        if let (Drive::By { travelled, .. }, Some(Drive::By { travelled: waiting, .. })) = (&mut self.drive, same.map(|slot| slot.drive)) {
            *travelled = waiting;
        }
    }

    fn left(&self, deed: Deed) -> Option<Left> {
        let (Some(adapter_id), Drive::To { value, .. }) = (self.line(), self.drive) else { return None };
        Some(Left { adapter_id, lamps: self.lamps, lit: self.lit, verb: deed.verb(value) })
    }

    fn holds(&self, lamp: LampRef) -> bool {
        self.line() == Some(lamp.adapter_id) && lamp.id < LAMPS_IN_A_MASK && self.lamps >> lamp.id & 1 == 1
    }

    fn was_lit(&self, lamp: LampRef) -> bool {
        matches!(self.drive, Drive::To { .. }) && self.holds(lamp) && self.lit >> lamp.id & 1 == 1
    }

    const fn light_no_lamp(&mut self) {
        if let Drive::By { lit, .. } = &mut self.drive {
            *lit = true;
        }
    }

    fn without(self, deed: Deed, dark: LampRef) -> Vec<Self> {
        if !self.holds(dark) {
            return vec![self];
        }
        let left = self.lamps & !(1 << dark.id);
        if deed != Deed::Brightness || matches!(self.drive, Drive::By { .. }) {
            return if left == 0 { Vec::new() } else { vec![Self { lamps: left, ..self }] };
        }
        let others = (0..LAMPS_IN_A_MASK).filter(|id| left >> id & 1 == 1);
        others.map(|id| Self { place: lamp_at(dark.adapter_id, id), lamps: 1 << id, lit: self.lit & 1 << id, ..self }).collect()
    }
}

impl Drive {
    fn move_by(&mut self, deed: Deed, travel: Travel, limits: LevelLimits) {
        match self {
            Self::To { value, .. } => *value = deed.moved(*value, travel, limits),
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
            Self::To { value, sent } => Some(deed.verb(value)).filter(|verb| Some(*verb) != sent),
            Self::By { travelled: 0, .. } => None,
            Self::By { travelled: ..0, .. } => Some(LightVerb::DimDown),
            Self::By { lit: true, .. } => Some(LightVerb::DimUp),
            Self::By { .. } => Some(LightVerb::Step(StepKind::OnAndUp)),
        }
    }

    fn has_sent(&mut self, verb: LightVerb) {
        match self {
            Self::To { sent, .. } => *sent = Some(verb),
            Self::By { travelled, lit } => {
                *travelled = 0;
                *lit |= verb == LightVerb::Step(StepKind::OnAndUp);
            }
        }
    }
}

fn slot(deed: Deed, place: AskedTarget, value: i32) -> Slot {
    Slot { place, drive: Drive::To { value, sent: Some(deed.verb(value)) }, limits: LevelLimits::default(), lamps: 0, lit: 0, sent_ms: 0 }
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

fn is_lit(place: &AskedTarget, room: &Room<'_>) -> Option<bool> {
    let target = match place {
        AskedTarget::Local(target) => target,
        AskedTarget::Cluster(channel) => return known_to_be_lit(room.world, channel),
    };
    let lamps = room.members(target);
    let is_dark = !lamps.is_empty() && lamps.iter().all(|lamp| lamp.power_known);
    if lamps.iter().any(|lamp| lamp.is_on) { Some(true) } else { is_dark.then_some(false) }
}

fn brightness_at(places: &[AskedTarget], clockwise: bool, room: &Room<'_>) -> Vec<Slot> {
    if places.iter().find_map(|place| is_lit(place, room)) != Some(true) {
        return places.iter().flat_map(|place| brightness_of(*place, clockwise, room)).collect();
    }
    let mut slots: Vec<Slot> = places.iter().flat_map(|place| brightness_of(*place, false, room)).collect();
    slots.iter_mut().for_each(Slot::light_no_lamp);
    slots
}

fn relative(place: AskedTarget, lit: Option<bool>, clockwise: bool) -> Option<Slot> {
    let acts = clockwise || lit != Some(false);
    let drive = Drive::By { travelled: 0, lit: lit == Some(true) };
    acts.then_some(Slot { place, drive, limits: LevelLimits::default(), lamps: 0, lit: 0, sent_ms: 0 })
}

fn counted(place: AskedTarget, level: Option<u8>, lamps: &[LampState], room: &Room<'_>) -> Slot {
    let limits = lamps.iter().fold(LevelLimits::default(), |limits, lamp| limits.around(lamp.limits));
    let (low, high) = Deed::Brightness.span(limits);
    let start = level.map_or_else(|| a_detent_below_the_minimum(limits), |level| (i32::from(level) * UNIT).clamp(low, high));
    Slot { limits, ..slot(Deed::Brightness, place, start) }.over(lamps, room)
}

fn brightness_of(place: AskedTarget, clockwise: bool, room: &Room<'_>) -> Vec<Slot> {
    let target = match place {
        AskedTarget::Local(target) => target,
        AskedTarget::Cluster(channel) => return relative(place, target_is_lit(room.world, &channel), clockwise).into_iter().collect(),
    };
    let lamps = room.members(&target);
    let lit: Vec<&LampState> = lamps.iter().filter(|lamp| lamp.is_on).collect();
    let is_known = |lamp: &LampState| if lamp.is_on { lamp.level.is_some() } else { lamp.power_known };
    if lamps.is_empty() || !lamps.iter().all(is_known) {
        let all = relative(place, (!lit.is_empty()).then_some(true), clockwise);
        return all.map(|slot| slot.over(&lamps, room)).into_iter().collect();
    }
    let one_level = lit.len() == lamps.len() && lit.windows(2).all(|pair| pair[0].level == pair[1].level);
    match lit.first() {
        None => clockwise.then(|| counted(place, None, &lamps, room)).into_iter().collect(),
        Some(first) if one_level => vec![counted(place, first.level, &lamps, room)],
        Some(_) => lit.iter().map(|lamp| counted(lamp_at(lamp.adapter_id, lamp.id), lamp.level, &[**lamp], room)).collect(),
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

fn temperature_of(deed: Deed, place: AskedTarget, clockwise: bool, room: &Room<'_>) -> Slot {
    let lit = room.lit_at(&place);
    let (low, high) = deed.span(LevelLimits::default());
    let known = lit.iter().chain(&room.at(&place)).find_map(|lamp| lamp.cct_kelvin).map(|kelvin| deed.place_of_kelvin(kelvin));
    slot(deed, place, known.unwrap_or(if clockwise { low } else { high })).over(&lit, room)
}
