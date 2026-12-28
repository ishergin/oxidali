use dali2rust_contracts::msg::{ClusterTarget, KeyIndicatorShows};
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::KeyAction;
use dali2rust_rules_model::{
    lights_of, reserved_name, AskedTarget, ClusterChannelRef, ClusterLightTarget, InputRef, LightTarget, ReadScope, TriggerKind,
};

use super::ask::{own_lights, touches};
use super::cluster::switch_port;
use super::eval::first_known;
use super::group_read::read_channel;
use super::input::{EngineInput as In, InputEventKind};
use super::outcome::{ActivationOutcome, Effect, LightVerb, PartialReason};
use super::world::{known_lit, WorldSnapshot};
use crate::runtime::funnel::button_kind;

pub(crate) const LIGHT_SETTLES_WITHIN_MS: u64 = 50;
const REFUSED_AGAIN_AFTER_MS: u64 = 1_000;

type Answer = (LightTarget, Option<bool>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shows {
    Light(Vec<AskedTarget>),
    Own,
    Shared { channel: ClusterChannelRef, is_flipped: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndicatorPlan {
    key: InputRef,
    name: String,
    gesture: InputEventKind,
    shows: Shows,
}

impl IndicatorPlan {
    #[must_use]
    pub fn of(place: &KeyPlace, indicator: &KeyIndicator, action: Option<&KeyAction>, adapters: &[u8]) -> Option<Self> {
        let key = InputRef {
            adapter_id: place.registry_adapter_id,
            device_short_address: place.short_address,
            instance_number: place.instance_number,
        };
        let shows = match indicator.shows {
            KeyIndicatorShows::Light => Shows::Light(action.map(|action| lights_of(key, action, adapters)).unwrap_or_default()),
            KeyIndicatorShows::Own { channel: None } => Shows::Own,
            KeyIndicatorShows::Own { channel: Some(number) } => {
                let channel = ClusterChannelRef::new(number)?;
                let mut driven = action.into_iter().flat_map(|action| lights_of(key, action, adapters));
                Shows::Shared { channel, is_flipped: !driven.any(|target| names_channel(&target, channel)) }
            }
        };
        let gesture = button_kind(u16::from(indicator.gesture.code()))?;
        Some(Self { key, name: reserved_name(key, indicator.gesture), gesture, shows })
    }
}

#[derive(Debug)]
struct Indicator {
    plan: IndicatorPlan,
    own: bool,
    lit: Option<bool>,
    is_told: bool,
    shown: Option<bool>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Glance {
    pub drives: Vec<(InputRef, bool)>,
    pub told: Vec<(InputRef, Option<bool>)>,
    pub asks: Vec<LightTarget>,
}

#[derive(Debug, Default)]
pub(crate) struct Indicators {
    held: Vec<Indicator>,
    left_lit: Vec<InputRef>,
    answers: Vec<Answer>,
    due_ms: Option<u64>,
}

impl Indicators {
    pub(crate) fn set(&mut self, plans: Vec<IndicatorPlan>, now_ms: u64) {
        let mut before = std::mem::take(&mut self.held);
        for plan in plans {
            let same_key = before.iter().position(|held| held.plan.key == plan.key).map(|index| before.swap_remove(index));
            self.held.push(Indicator::planned(plan, same_key));
        }
        self.left_lit.extend(before.iter().filter(|held| held.shown == Some(true)).map(|held| held.plan.key));
        if !self.is_empty() {
            self.look_at(now_ms);
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.held.is_empty() && self.left_lit.is_empty()
    }

    pub(crate) fn look_again(&mut self, now_ms: u64) {
        if !self.is_empty() {
            self.look_at(now_ms.saturating_add(LIGHT_SETTLES_WITHIN_MS));
        }
    }

    fn look_at(&mut self, due_ms: u64) {
        self.due_ms = Some(self.due_ms.map_or(due_ms, |held| held.min(due_ms)));
    }

    pub(crate) fn wait_ms(&self, now_ms: u64, wait_ms: u64) -> u64 {
        self.due_ms.map_or(wait_ms, |due| due.saturating_sub(now_ms).min(wait_ms))
    }

    pub(crate) fn is_due(&self, now_ms: u64) -> bool {
        self.due_ms.is_some_and(|due| due <= now_ms)
    }

    pub(crate) fn table(&self) -> Vec<(InputRef, Option<bool>)> {
        self.held.iter().map(|held| (held.plan.key, held.lit)).collect()
    }

    pub(crate) fn set_own(&mut self, key: InputRef, on: bool, now_ms: u64) -> bool {
        let held = self.held.iter_mut().find(|held| held.plan.key == key && held.plan.shows == Shows::Own);
        let is_set = held.map(|held| held.own = on).is_some();
        if is_set {
            self.look_at(now_ms);
        }
        is_set
    }

    pub(crate) fn hear(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        match input {
            In::InputEvent { .. } => return self.pressed(input, world),
            In::LitAnswered { target, lit } => self.answered(target, *lit, world.now_ms),
            In::LampChanged { adapter_id, lamp_id, .. } => {
                let lamp_id = u8::try_from(*lamp_id).unwrap_or(u8::MAX);
                self.answers.retain(|(target, _)| !touches(world, target, *adapter_id, lamp_id));
            }
            In::PowerCycled { adapter_id, short_address } => self.forget_shown(*adapter_id, *short_address, world.now_ms),
            In::ButtonSettingsChanged { adapter_id, short_address } | In::ManualConfigChanged { adapter_id, short_address } => {
                self.forget_shown(*adapter_id, Some(*short_address), world.now_ms);
            }
            In::ControllerActive { .. } => {
                self.answers.clear();
                self.held.iter_mut().for_each(|held| held.shown = None);
                self.look_again(world.now_ms);
            }
            _ => {}
        }
        Vec::new()
    }

    fn pressed(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        let mut flips = Vec::new();
        let mut counted = false;
        for held in self.held.iter_mut().filter(|held| held.plan.is_made_by(input)) {
            match held.plan.shows {
                Shows::Light(_) | Shows::Shared { is_flipped: false, .. } => {}
                Shows::Own => {
                    held.own = !held.own;
                    counted = true;
                }
                Shows::Shared { channel, is_flipped: true } => flips.push(held.plan.flip(channel, world)),
            }
        }
        if counted {
            self.look_at(world.now_ms);
        }
        flips
    }

    fn answered(&mut self, target: &LightTarget, lit: Option<bool>, now_ms: u64) {
        if let Some((_, held)) = self.answers.iter_mut().find(|(asked, _)| asked == target) {
            *held = lit;
            self.look_at(now_ms);
        }
    }

    pub(crate) fn forget_shown(&mut self, adapter_id: u8, short_address: Option<u8>, now_ms: u64) {
        let is_named = |key: &InputRef| key.adapter_id == adapter_id && short_address.is_none_or(|short| short == key.device_short_address);
        for held in self.held.iter_mut().filter(|held| is_named(&held.plan.key)) {
            held.shown = None;
        }
        self.look_again(now_ms);
    }

    pub(crate) fn refused(&mut self, key: InputRef, now_ms: u64) {
        if let Some(held) = self.held.iter_mut().find(|held| held.plan.key == key) {
            held.shown = None;
            self.look_at(now_ms.saturating_add(REFUSED_AGAIN_AFTER_MS));
        }
    }

    pub(crate) fn glance(&mut self, world: &WorldSnapshot) -> Glance {
        self.due_ms = None;
        let mut glance = Glance::default();
        let left_lit = std::mem::take(&mut self.left_lit);
        glance.drives.extend(left_lit.into_iter().filter(|_| world.controller_active).map(|key| (key, false)));
        for held in &mut self.held {
            let lit = held.reads(world, &mut self.answers, &mut glance.asks);
            if !held.is_told || held.lit != lit {
                glance.told.push((held.plan.key, lit));
            }
            (held.lit, held.is_told) = (lit, true);
            glance.drives.extend(held.drive(world));
        }
        glance
    }
}

impl Indicator {
    fn planned(plan: IndicatorPlan, before: Option<Self>) -> Self {
        let Some(before) = before else {
            return Self { plan, own: false, lit: None, is_told: false, shown: None };
        };
        let is_told = before.is_told && before.plan == plan;
        let own = before.own && plan.shows == Shows::Own;
        Self { plan, own, is_told, ..before }
    }

    fn reads(&self, world: &WorldSnapshot, answers: &mut Vec<Answer>, asks: &mut Vec<LightTarget>) -> Option<bool> {
        let targets = match &self.plan.shows {
            Shows::Own => return Some(self.own),
            Shows::Shared { channel, .. } => return read_channel(world.cluster()?, channel.number(), ReadScope::Cluster).ok()?.on,
            Shows::Light(targets) => targets,
        };
        let answered = || targets.iter().find_map(|target| told_by_the_lamps(world, target, answers));
        let lit = first_known(world, targets).or_else(answered);
        if lit.is_none() && world.controller_active {
            let mut unread = targets.iter().flat_map(|target| own_lights(world, target)).filter(|own| world.own_lamps_lit(own).is_none());
            if let Some(target) = unread.find(|target| !answers.iter().any(|(asked, _)| asked == target)) {
                answers.push((target, None));
                asks.push(target);
            }
        }
        lit
    }

    fn drive(&mut self, world: &WorldSnapshot) -> Option<(InputRef, bool)> {
        let key = self.plan.key;
        let is_there = world.input(key.adapter_id, key.device_short_address, key.instance_number).is_some_and(|input| !input.is_absent);
        if !is_there || !world.controller_active {
            self.shown = None;
            return None;
        }
        let on = self.lit.unwrap_or(false);
        (self.shown.replace(on) != Some(on)).then_some((key, on))
    }
}

impl IndicatorPlan {
    fn is_made_by(&self, input: &In<'_>) -> bool {
        let In::InputEvent { adapter_id, short_address: Some(short), instance_number: Some(instance), kind, .. } = input else {
            return false;
        };
        let InputRef { adapter_id: adapter, device_short_address, instance_number } = self.key;
        (*adapter_id, *short, *instance, *kind) == (adapter, device_short_address, instance_number, self.gesture)
    }

    fn flip(&self, channel: ClusterChannelRef, world: &WorldSnapshot) -> ActivationOutcome {
        let read = switch_port(world).and_then(|port| read_channel(port, channel.number(), ReadScope::Cluster));
        let (effects, partial) = match read {
            Ok(reading) => {
                let verb = if reading.on == Some(true) { LightVerb::Off } else { LightVerb::On { level: None } };
                (vec![Effect::ClusterLight { target: ClusterTarget::Channel(reading.record), verb, hold_hcl: true }], None)
            }
            Err(cause) => (Vec::new(), Some(cause)),
        };
        self.outcome(effects, partial)
    }

    fn outcome(&self, effects: Vec<Effect>, partial: Option<PartialReason>) -> ActivationOutcome {
        ActivationOutcome { rule: self.name.clone(), dry: false, effects, partial, trigger_kind: TriggerKind::InputEvent.name(), depth: 0 }
    }
}

fn names_channel(target: &AskedTarget, channel: ClusterChannelRef) -> bool {
    matches!(target, AskedTarget::Cluster(ClusterLightTarget::Channel(named)) if *named == channel)
}

fn told_by_the_lamps(world: &WorldSnapshot, target: &AskedTarget, answers: &[Answer]) -> Option<bool> {
    let answer = |own: &LightTarget| answers.iter().find(|(asked, _)| asked == own).and_then(|(_, lit)| *lit);
    let own = own_lights(world, target);
    let told: Vec<Option<bool>> = own.iter().map(|own| answer(own).or_else(|| world.own_lamps_lit(own))).collect();
    (!told.is_empty()).then(|| known_lit(told.contains(&Some(true)), told.iter().all(Option::is_some))).flatten()
}

#[cfg(test)]
mod tests;
