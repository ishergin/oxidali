use dali2rust_contracts::msg::KeyAddress;
use dali2rust_domain::key_actions::{KeyAction, KeyGesture, KeyTarget};
use dali2rust_rules_model::{reserved_name, InputRef, TriggerKind};

use super::input::{EngineInput as In, InputEventKind};
use super::outcome::{ActivationOutcome, Effect, PartialReason};
use super::world::WorldSnapshot;
use deed::Deed;
use dial::{Dial, Push, Travel};
use slots::Slots;

mod deed;
mod dial;
mod slots;

const BETWEEN_COMMANDS_MS: u64 = 100;
const PUSH_AFTER_THE_KNOB: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnobAction {
    knob: InputRef,
    pushed: bool,
    name: String,
    deed: Deed,
    targets: Vec<KeyTarget>,
}

impl KnobAction {
    #[must_use]
    pub fn of(address: &KeyAddress, action: &KeyAction) -> Option<Self> {
        let gesture = KeyGesture::from_code(address.gesture).filter(|gesture| gesture.is_a_turn())?;
        let knob = InputRef {
            adapter_id: address.registry_adapter_id,
            device_short_address: address.short_address,
            instance_number: address.instance_number,
        };
        Some(Self {
            knob,
            pushed: gesture == KeyGesture::PushAndTurn,
            name: reserved_name(knob, gesture),
            deed: Deed::of(&action.effect)?,
            targets: action.targets.clone(),
        })
    }
}

#[derive(Debug)]
struct Act {
    action: KnobAction,
    slots: Slots,
}

#[derive(Debug, Clone, Copy, Default)]
struct Kind {
    counts_detents: bool,
    has_push: bool,
}

#[derive(Debug)]
struct Knob {
    at: InputRef,
    kind: Kind,
    dial: Dial,
    push: Push,
    acts: Vec<Act>,
    next_command_ms: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Knobs(Vec<Knob>);

impl Knobs {
    pub(crate) fn set(&mut self, actions: Vec<KnobAction>) {
        let mut before = std::mem::take(&mut self.0);
        for action in actions {
            let at = action.knob;
            if !self.0.iter().any(|knob| knob.at == at) {
                let held = before.iter().position(|knob| knob.at == at).map(|index| before.swap_remove(index));
                self.0.push(held.map_or_else(|| Knob::at(at), Knob::without_actions));
            }
            if let Some(knob) = self.0.iter_mut().find(|knob| knob.at == at) {
                knob.acts.push(Act { action, slots: Slots::default() });
            }
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn act_on(&self, input: &In<'_>, now_ms: u64) -> bool {
        match input {
            In::Tick => self.next_deadline_ms().is_some_and(|due| due <= now_ms),
            In::InputEvent { kind: InputEventKind::PositionChanged, .. } => self.0.iter().any(|knob| knob.is_moved_by(input)),
            _ => false,
        }
    }

    pub(crate) fn next_deadline_ms(&self) -> Option<u64> {
        self.0.iter().filter_map(Knob::next_deadline_ms).min()
    }

    pub(crate) fn handle(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        self.0.iter_mut().flat_map(|knob| knob.handle(input, world)).collect()
    }
}

impl Knob {
    fn at(at: InputRef) -> Self {
        let (dial, push) = (Dial::default(), Push::default());
        Self { at, kind: Kind::default(), dial, push, acts: Vec::new(), next_command_ms: 0 }
    }

    fn without_actions(self) -> Self {
        Self { acts: Vec::new(), ..self }
    }

    fn heard_at(&self, input: &In<'_>) -> Option<u8> {
        match input {
            In::InputEvent { adapter_id, short_address: Some(short), instance_number, .. }
                if (*adapter_id, *short) == (self.at.adapter_id, self.at.device_short_address) =>
            {
                *instance_number
            }
            _ => None,
        }
    }

    fn is_moved_by(&self, input: &In<'_>) -> bool {
        self.heard_at(input) == Some(self.at.instance_number)
    }

    fn next_deadline_ms(&self) -> Option<u64> {
        let waiting = self.acts.iter().any(|act| act.slots.are_waiting()).then_some(self.next_command_ms);
        [waiting, self.dial.recentre_at_ms()].into_iter().flatten().min()
    }

    fn handle(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        match input {
            In::InputEvent { kind, value, .. } => match self.heard_at(input) {
                Some(instance) if instance == self.at.instance_number => self.turned(*kind, *value, world),
                Some(instance) if instance == self.at.instance_number.saturating_add(PUSH_AFTER_THE_KNOB) => {
                    self.push.hear(*kind, world.now_ms);
                    Vec::new()
                }
                _ => Vec::new(),
            },
            In::LampChanged { adapter_id, lamp_id, is_on: false, was_on: true, .. } => {
                self.acts.iter_mut().for_each(|act| act.slots.drop_if_they_hold(*adapter_id, *lamp_id));
                Vec::new()
            }
            In::PowerCycled { adapter_id, short_address } => {
                self.started_anew(*adapter_id, *short_address);
                Vec::new()
            }
            In::ButtonSettingsChanged { adapter_id, short_address } => {
                self.started_anew(*adapter_id, Some(*short_address));
                Vec::new()
            }
            In::Tick => self.on_tick(world),
            _ => Vec::new(),
        }
    }

    fn started_anew(&mut self, adapter_id: u8, short_address: Option<u8>) {
        let named = short_address.is_none_or(|short| short == self.at.device_short_address);
        if adapter_id == self.at.adapter_id && named {
            (self.dial, self.push) = (Dial::default(), Push::default());
        }
    }

    fn turned(&mut self, kind: InputEventKind, position: u16, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        if kind != InputEventKind::PositionChanged {
            return Vec::new();
        }
        if self.dial.rests(world.now_ms) {
            self.kind = kind_of(self.at, world);
        }
        let rested = self.dial.rests(world.now_ms);
        let Some(travel) = self.dial.turned(position, world.now_ms, self.kind.counts_detents) else {
            return Vec::new();
        };
        let pushed = self.kind.has_push && self.push.is_down(world.now_ms);
        if let Some(act) = self.acts.iter_mut().find(|act| act.action.pushed == pushed) {
            act.move_by(travel, rested, world);
        }
        self.send(world)
    }

    fn on_tick(&mut self, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        let mut out = self.send(world);
        let far = self.dial.is_to_be_centred(world.now_ms);
        if far && self.kind.counts_detents && world.controller_active {
            let name = self.acts.first().map(|act| act.action.name.clone());
            out.extend(name.map(|name| outcome(name, vec![Effect::KnobRecentre { input: self.at }], None)));
        }
        out
    }

    fn send(&mut self, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        if world.now_ms < self.next_command_ms {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut line_ms = 0;
        for act in self.acts.iter_mut().filter(|act| act.slots.are_waiting()) {
            let sent = act.slots.send(act.action.deed, world);
            line_ms += sent.line_ms;
            out.push(outcome(act.action.name.clone(), sent.effects, sent.partial));
        }
        if !out.is_empty() {
            self.next_command_ms = world.now_ms.saturating_add(line_ms.max(BETWEEN_COMMANDS_MS));
        }
        out
    }
}

impl Act {
    fn move_by(&mut self, travel: Travel, rested: bool, world: &WorldSnapshot) {
        let KnobAction { deed, targets, .. } = &self.action;
        if self.slots.are_empty() || rested && !self.slots.are_waiting() {
            self.slots.read(*deed, targets, travel.is_clockwise(), world);
        }
        self.slots.move_by(*deed, travel);
    }
}

fn kind_of(at: InputRef, world: &WorldSnapshot) -> Kind {
    world.input(at.adapter_id, at.device_short_address, at.instance_number).map_or_else(Kind::default, |input| Kind {
        counts_detents: input.counts_detents,
        has_push: input.has_push,
    })
}

fn outcome(rule: String, effects: Vec<Effect>, partial: Option<PartialReason>) -> ActivationOutcome {
    ActivationOutcome { rule, dry: false, effects, partial, trigger_kind: TriggerKind::InputPositionChange.name(), depth: 0 }
}
