use dali2rust_contracts::msg::{ClusterTarget, KeyIndicatorShows};
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::{KeyAction, KeyTarget};
use dali2rust_rules_model::{lights_of, reserved_name, AskedTarget, ClusterChannelRef, InputRef, LightTarget, ReadScope, TriggerKind};

use super::ask::{own_lights, touches};
use super::cluster::channel_sender;
use super::eval::first_known;
use super::group_read::read_channel;
use super::input::{EngineInput as In, InputEventKind};
use super::outcome::{ActivationOutcome, Effect, LightVerb, PartialReason};
use super::world::{known_lit, InputState, WorldSnapshot};
use crate::runtime::cluster_pending::CLUSTER_ANSWER_POLL_MS;
use crate::runtime::funnel::button_kind;
use landing::{Landing, Room};

mod landing;

pub(crate) use landing::Sent;

pub(crate) const LIGHT_SETTLES_WITHIN_MS: u64 = 50;
const REFUSED_AGAIN_AFTER_MS: u64 = 1_000;
const FAILED_AGAIN_AFTER_MS: u64 = 5_000;
const ASKED_AGAIN_AFTER_MS: u64 = 60_000;
const TOLD_PER_LOOK: usize = 8;

#[derive(Debug)]
struct Answer {
    target: LightTarget,
    lit: Option<bool>,
    again_ms: u64,
}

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
    set: KeyIndicator,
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
                let is_switched = action.is_some_and(|action| action.switches(KeyTarget::Channel(number)));
                Shows::Shared { channel, is_flipped: !is_switched }
            }
        };
        let gesture = button_kind(u16::from(indicator.gesture.code()))?;
        Some(Self { key, name: reserved_name(key, indicator.gesture), gesture, shows, set: *indicator })
    }
}

#[derive(Debug)]
struct Indicator {
    plan: IndicatorPlan,
    own: bool,
    lit: Option<bool>,
    is_told: bool,
    shown: Option<bool>,
    was_lit_by_us: bool,
    rests_until_ms: u64,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Glance {
    pub drives: Vec<(InputRef, bool)>,
    pub told: Vec<(InputRef, Option<bool>)>,
    pub asks: Vec<LightTarget>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IndicatorRow {
    pub key: InputRef,
    pub set: KeyIndicator,
    pub lit: Option<bool>,
}

#[derive(Debug, Default)]
pub(crate) struct Indicators {
    held: Vec<Indicator>,
    left_lit: Vec<(InputRef, u64)>,
    answers: Vec<Answer>,
    landing: Landing,
    waits_for_room: bool,
    due_ms: Option<u64>,
}

impl Indicators {
    pub(crate) fn set(&mut self, plans: Vec<IndicatorPlan>, now_ms: u64) {
        let mut before = std::mem::take(&mut self.held);
        for plan in plans {
            let same_key = before.iter().position(|held| held.plan.key == plan.key).map(|index| before.swap_remove(index));
            self.held.push(Indicator::planned(plan, same_key));
        }
        self.left_lit.extend(before.iter().filter(|held| held.was_lit_by_us).map(|held| (held.plan.key, held.rests_until_ms)));
        let held = &self.held;
        self.left_lit.retain(|(key, _)| !held.iter().any(|held| held.plan.key == *key));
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
        let polls = self.waits_for_room && !self.landing.is_empty();
        let wait_ms = if polls { wait_ms.min(CLUSTER_ANSWER_POLL_MS) } else { wait_ms };
        self.due_ms.map_or(wait_ms, |due| due.saturating_sub(now_ms).min(wait_ms))
    }

    pub(crate) fn is_due(&self, now_ms: u64) -> bool {
        self.due_ms.is_some_and(|due| due <= now_ms)
    }

    pub(crate) fn table(&self) -> Vec<IndicatorRow> {
        self.held.iter().map(|held| IndicatorRow { key: held.plan.key, set: held.plan.set, lit: held.lit }).collect()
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
                self.answers.retain(|answer| !touches(world, &answer.target, *adapter_id, lamp_id));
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
        self.landing.landed(&Sent::Question(*target));
        if let Some(answer) = self.answers.iter_mut().find(|answer| answer.target == *target) {
            answer.lit = lit;
            self.look_at(now_ms);
        }
        self.fill_the_room(now_ms);
    }

    pub(crate) fn forget_shown(&mut self, adapter_id: u8, short_address: Option<u8>, now_ms: u64) {
        let is_named = |key: &InputRef| key.adapter_id == adapter_id && short_address.is_none_or(|short| short == key.device_short_address);
        for held in self.held.iter_mut().filter(|held| is_named(&held.plan.key)) {
            held.shown = None;
        }
        self.look_again(now_ms);
    }

    pub(crate) fn sent(&mut self, what: Sent, correlation_id: Option<u64>, now_ms: u64) {
        match correlation_id {
            Some(correlation_id) => self.landing.left(what, correlation_id, now_ms),
            None => self.send_again(what, now_ms.saturating_add(REFUSED_AGAIN_AFTER_MS)),
        }
    }

    pub(crate) fn concluded(&mut self, correlation_id: u64, is_done: bool, now_ms: u64) {
        let Some(what) = self.landing.concluded(correlation_id) else {
            return;
        };
        if !is_done {
            self.send_again(what, now_ms.saturating_add(FAILED_AGAIN_AFTER_MS));
        }
        self.fill_the_room(now_ms);
    }

    pub(crate) fn send_the_lost_again(&mut self, now_ms: u64) {
        for what in self.landing.lost(now_ms) {
            self.send_again(what, now_ms);
        }
    }

    pub(crate) fn untold(&mut self, key: InputRef, now_ms: u64) {
        if let Some(held) = self.held.iter_mut().find(|held| held.plan.key == key) {
            held.is_told = false;
            self.look_at(now_ms.saturating_add(REFUSED_AGAIN_AFTER_MS));
        }
    }

    fn fill_the_room(&mut self, now_ms: u64) {
        if self.waits_for_room {
            self.look_again(now_ms);
        }
    }

    fn send_again(&mut self, what: Sent, at_ms: u64) {
        match what {
            Sent::Question(target) => {
                self.answers.iter_mut().filter(|answer| answer.target == target).for_each(|answer| answer.again_ms = at_ms);
            }
            Sent::Led(key) => match self.held.iter_mut().find(|held| held.plan.key == key) {
                Some(held) => held.failed(at_ms),
                None => self.left_lit.push((key, at_ms)),
            },
        }
        self.look_at(at_ms);
    }

    pub(crate) fn glance(&mut self, world: &WorldSnapshot) -> Glance {
        self.due_ms = None;
        let mut glance = Glance::default();
        let (mut sends, mut tells) = (self.landing.room(), Room::of(TOLD_PER_LOOK));
        self.darken_the_left(world, &mut sends, &mut glance.drives);
        for held in &mut self.held {
            let lit = held.reads(world, &self.answers);
            if lit.is_none() {
                glance.asks.extend(held.question(world, &mut self.answers, &mut sends));
            }
            held.now_reads(lit);
            glance.told.extend(held.tells(&mut tells));
            glance.drives.extend(held.drives(world, &mut sends));
        }
        self.waits_for_room = sends.is_short;
        self.look_later(tells.is_short, world.now_ms);
        glance
    }

    fn look_later(&mut self, has_more_to_tell: bool, now_ms: u64) {
        let resting = self.held.iter().map(|held| held.rests_until_ms);
        let unanswered = self.answers.iter().filter(|answer| answer.lit.is_none()).map(|answer| answer.again_ms);
        let left = self.left_lit.iter().map(|(_, again_ms)| *again_ms);
        let next = resting.chain(unanswered).chain(left).filter(|at_ms| *at_ms > now_ms).min();
        next.into_iter().for_each(|at_ms| self.look_at(at_ms));
        if has_more_to_tell {
            self.look_again(now_ms);
        }
    }

    fn darken_the_left(&mut self, world: &WorldSnapshot, sends: &mut Room, drives: &mut Vec<(InputRef, bool)>) {
        for (key, again_ms) in std::mem::take(&mut self.left_lit) {
            let Some(input) = input_of(world, key) else { continue };
            let is_ready = !input.is_absent && world.controller_active && again_ms <= world.now_ms;
            if is_ready && sends.takes_one() {
                drives.push((key, false));
            } else {
                self.left_lit.push((key, again_ms));
            }
        }
    }
}

impl Indicator {
    fn planned(plan: IndicatorPlan, before: Option<Self>) -> Self {
        let Some(before) = before else {
            return Self { plan, own: false, lit: None, is_told: false, shown: None, was_lit_by_us: false, rests_until_ms: 0 };
        };
        let is_told = before.is_told && before.plan == plan;
        let own = before.own && plan.shows == Shows::Own;
        Self { plan, own, is_told, ..before }
    }

    fn reads(&self, world: &WorldSnapshot, answers: &[Answer]) -> Option<bool> {
        match &self.plan.shows {
            Shows::Own => Some(self.own),
            Shows::Shared { channel, .. } => read_channel(world.cluster()?, channel.number(), ReadScope::Cluster).ok()?.on,
            Shows::Light(targets) => {
                let answered = || targets.iter().find_map(|target| told_by_the_lamps(world, target, answers));
                first_known(world, targets).or_else(answered)
            }
        }
    }

    fn question(&self, world: &WorldSnapshot, answers: &mut Vec<Answer>, sends: &mut Room) -> Option<LightTarget> {
        let Shows::Light(targets) = &self.plan.shows else { return None };
        let is_waited_for = |target: &LightTarget| {
            answers.iter().any(|answer| answer.target == *target && (answer.lit.is_some() || answer.again_ms > world.now_ms))
        };
        let mut unread = targets.iter().flat_map(|target| own_lights(world, target)).filter(|own| world.own_lamps_lit(own).is_none());
        let target = unread.find(|target| !is_waited_for(target)).filter(|_| world.controller_active && sends.takes_one())?;
        answers.retain(|answer| answer.target != target);
        answers.push(Answer { target, lit: None, again_ms: world.now_ms.saturating_add(ASKED_AGAIN_AFTER_MS) });
        Some(target)
    }

    fn now_reads(&mut self, lit: Option<bool>) {
        self.is_told &= self.lit == lit;
        self.lit = lit;
    }

    fn tells(&mut self, tells: &mut Room) -> Option<(InputRef, Option<bool>)> {
        if self.is_told || !tells.takes_one() {
            return None;
        }
        self.is_told = true;
        Some((self.plan.key, self.lit))
    }

    fn drives(&mut self, world: &WorldSnapshot, sends: &mut Room) -> Option<(InputRef, bool)> {
        let on = self.wants(world).filter(|_| sends.takes_one())?;
        self.shown = Some(on);
        self.was_lit_by_us = on;
        Some((self.plan.key, on))
    }

    fn wants(&mut self, world: &WorldSnapshot) -> Option<bool> {
        let Some(input) = input_of(world, self.plan.key).filter(|input| !input.is_absent && world.controller_active) else {
            self.shown = None;
            return None;
        };
        if self.rests_until_ms > world.now_ms {
            return None;
        }
        if input.acts_itself {
            self.shown = None;
            return self.was_lit_by_us.then_some(false);
        }
        let on = self.lit.unwrap_or(false);
        (self.shown != Some(on)).then_some(on)
    }

    fn failed(&mut self, again_ms: u64) {
        self.shown = None;
        self.was_lit_by_us = true;
        self.rests_until_ms = again_ms;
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
        let read = channel_sender(world, channel).and_then(|port| read_channel(port, channel.number(), ReadScope::Cluster));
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

fn input_of(world: &WorldSnapshot, key: InputRef) -> Option<&InputState> {
    world.input(key.adapter_id, key.device_short_address, key.instance_number)
}

fn told_by_the_lamps(world: &WorldSnapshot, target: &AskedTarget, answers: &[Answer]) -> Option<bool> {
    let answer = |own: &LightTarget| answers.iter().find(|answer| answer.target == *own).and_then(|answer| answer.lit);
    let own = own_lights(world, target);
    let told: Vec<Option<bool>> = own.iter().map(|own| answer(own).or_else(|| world.own_lamps_lit(own))).collect();
    (!told.is_empty()).then(|| known_lit(told.contains(&Some(true)), told.iter().all(Option::is_some))).flatten()
}

#[cfg(test)]
mod tests;
