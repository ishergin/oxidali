use dali2rust_contracts::msg::KeyAddress;
use dali2rust_domain::key_actions::{KeyAction, KeyGesture, KeyTarget};
use dali2rust_platform::small_sort::insertion_sort_by;
use dali2rust_rules_model::{reserved_name, InputRef, LampRef, TriggerKind};

use super::input::{EngineInput as In, InputEventKind};
use super::outcome::{ActivationOutcome, Effect, PartialReason};
use super::world::WorldSnapshot;
use deed::Deed;
use dial::{Dial, Push, Travel, PAUSE_MS};
use lines::Lines;
use room::Room;
use slots::Slots;

mod deed;
mod dial;
mod lines;
mod room;
mod slots;

pub(crate) const RECENTRE_LANDS_WITHIN_MS: u64 = 10_000;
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
    moved_ms: u64,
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
pub(crate) struct Knobs {
    knobs: Vec<Knob>,
    lines: Lines,
}

impl Knobs {
    pub(crate) fn set(&mut self, actions: Vec<KnobAction>) {
        let mut before = std::mem::take(&mut self.knobs);
        let mut acts: Vec<Act> = before.iter_mut().flat_map(|knob| std::mem::take(&mut knob.acts)).collect();
        for action in actions {
            let at = action.knob;
            if !self.knobs.iter().any(|knob| knob.at == at) {
                let held = before.iter().position(|knob| knob.at == at).map(|index| before.swap_remove(index));
                self.knobs.push(held.unwrap_or_else(|| Knob::at(at)));
            }
            let same = acts.iter().position(|act| act.action == action).map(|index| acts.swap_remove(index));
            let act = same.unwrap_or_else(|| Act { action, slots: Slots::default(), moved_ms: 0 });
            if let Some(knob) = self.knobs.iter_mut().find(|knob| knob.at == at) {
                knob.acts.push(act);
                insertion_sort_by(&mut knob.acts, |a, b| a.moved_ms > b.moved_ms);
            }
        }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.knobs.is_empty()
    }

    pub(crate) fn act_on(&self, input: &In<'_>, now_ms: u64) -> bool {
        match input {
            In::Tick => self.next_deadline_ms().is_some_and(|due| due <= now_ms),
            In::InputEvent { kind: InputEventKind::PositionChanged, .. } => self.knobs.iter().any(|knob| knob.is_moved_by(input)),
            _ => false,
        }
    }

    pub(crate) fn next_deadline_ms(&self) -> Option<u64> {
        self.knobs.iter().filter_map(|knob| knob.next_deadline_ms(&self.lines)).min()
    }

    pub(crate) fn handle(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        let sends = self.act_on(input, world.now_ms);
        let mut out: Vec<_> = self.knobs.iter_mut().filter_map(|knob| knob.handle(input, world)).collect();
        if sends {
            let mut in_turn: Vec<&mut Knob> = self.knobs.iter_mut().collect();
            insertion_sort_by(&mut in_turn, |a, b| a.next_command_ms > b.next_command_ms);
            out.extend(in_turn.into_iter().flat_map(|knob| knob.send(&mut self.lines, world)));
        }
        out
    }

    pub(crate) fn published(&mut self, outcome: &ActivationOutcome, refused: &[usize], world: &WorldSnapshot) {
        if let Some(Effect::KnobRecentre { input }) = outcome.effects.first() {
            if !refused.is_empty() {
                self.recentre_refused(*input, world.now_ms);
            }
            return;
        }
        let mut acts = self.knobs.iter_mut().flat_map(|knob| &mut knob.acts);
        if let Some(act) = acts.find(|act| act.action.name == outcome.rule) {
            act.slots.published(act.action.deed, refused, world.controller_active);
        }
    }

    pub(crate) fn recentre_refused(&mut self, at: InputRef, now_ms: u64) {
        if let Some(knob) = self.knobs.iter_mut().find(|knob| knob.at == at) {
            knob.dial.recentre_refused(now_ms);
        }
    }

    pub(crate) fn recentre_taken(&mut self, at: InputRef, now_ms: u64) {
        if let Some(knob) = self.knobs.iter_mut().find(|knob| knob.at == at) {
            knob.dial.recentre_over(now_ms);
        }
    }
}

impl Knob {
    fn at(at: InputRef) -> Self {
        let (dial, push) = (Dial::default(), Push::default());
        Self { at, kind: Kind::default(), dial, push, acts: Vec::new(), next_command_ms: 0 }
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

    fn next_deadline_ms(&self, lines: &Lines) -> Option<u64> {
        let waiting = self.acts.iter().filter(|act| act.slots.are_waiting());
        let free_ms = waiting.filter_map(|act| act.slots.next_free_ms(act.action.deed, lines)).min();
        [free_ms.map(|free_ms| free_ms.max(self.next_command_ms)), self.dial.recentre_at_ms()].into_iter().flatten().min()
    }

    fn handle(&mut self, input: &In<'_>, world: &WorldSnapshot) -> Option<ActivationOutcome> {
        match input {
            In::InputEvent { kind, value, .. } => match self.heard_at(input) {
                Some(instance) if instance == self.at.instance_number => self.turned(*kind, *value, world),
                Some(instance) if instance == self.at.instance_number.saturating_add(PUSH_AFTER_THE_KNOB) => {
                    self.push.hear(*kind, world.now_ms);
                }
                _ => {}
            },
            In::LampChanged { adapter_id, lamp_id, is_on: true, .. } => {
                let lit = LampRef { adapter_id: *adapter_id, id: *lamp_id };
                self.acts.iter_mut().for_each(|act| act.slots.went_lit(lit));
            }
            In::LampChanged { adapter_id, lamp_id, is_on: false, was_on: true, .. } => {
                let dark = LampRef { adapter_id: *adapter_id, id: *lamp_id };
                self.acts.iter_mut().for_each(|act| act.slots.went_dark(act.action.deed, dark));
            }
            In::PowerCycled { adapter_id, short_address } => self.started_anew(*adapter_id, *short_address),
            In::ButtonSettingsChanged { adapter_id, short_address } => self.started_anew(*adapter_id, Some(*short_address)),
            In::Tick => return self.recentre(world),
            _ => {}
        }
        None
    }

    fn started_anew(&mut self, adapter_id: u8, short_address: Option<u8>) {
        let named = short_address.is_none_or(|short| short == self.at.device_short_address);
        if adapter_id == self.at.adapter_id && named {
            (self.dial, self.push) = (Dial::default(), Push::default());
            self.acts.iter_mut().for_each(|act| act.moved_ms = 0);
        }
    }

    fn turned(&mut self, kind: InputEventKind, position: u16, world: &WorldSnapshot) {
        if kind != InputEventKind::PositionChanged {
            return;
        }
        if self.dial.rests(world.now_ms) {
            self.kind = kind_of(self.at, world);
        }
        let Some(travel) = self.dial.turned(position, world.now_ms, self.kind.counts_detents) else {
            return;
        };
        let pushed = self.kind.has_push && self.push.is_down(world.now_ms);
        if let Some(at) = self.acts.iter().position(|act| act.action.pushed == pushed) {
            let moves_last = at + 1 == self.acts.len();
            let mut act = self.acts.remove(at);
            act.move_by(travel, world, self.acts.last().filter(|_| !moves_last));
            self.acts.push(act);
        }
    }

    fn recentre(&mut self, world: &WorldSnapshot) -> Option<ActivationOutcome> {
        if !self.dial.is_to_be_centred(world.now_ms) || !kind_of(self.at, world).counts_detents {
            return None;
        }
        if world.input(self.at.adapter_id, self.at.device_short_address, self.at.instance_number).is_some_and(|knob| knob.is_absent) {
            self.dial.recentre_later(world.now_ms);
            return None;
        }
        self.dial.recentre_asked(world.now_ms);
        if !world.controller_active {
            return None;
        }
        let name = self.acts.first()?.action.name.clone();
        Some(outcome(name, vec![Effect::KnobRecentre { input: self.at }], None))
    }

    fn send(&mut self, lines: &mut Lines, world: &WorldSnapshot) -> Vec<ActivationOutcome> {
        if world.now_ms < self.next_command_ms {
            return Vec::new();
        }
        let mut out = Vec::new();
        for act in self.acts.iter_mut().filter(|act| act.slots.are_waiting()) {
            let sent = act.slots.send(act.action.deed, lines, world);
            if !sent.effects.is_empty() || sent.partial.is_some() {
                out.push(outcome(act.action.name.clone(), sent.effects, sent.partial));
            }
        }
        if !out.is_empty() {
            self.next_command_ms = world.now_ms.saturating_add(BETWEEN_COMMANDS_MS);
        }
        out
    }
}

impl Act {
    const fn rests(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.moved_ms) >= PAUSE_MS
    }

    fn move_by(&mut self, travel: Travel, world: &WorldSnapshot, moved_since: Option<&Self>) {
        let KnobAction { deed, targets, .. } = &self.action;
        let is_over = self.rests(world.now_ms) && !self.slots.are_waiting();
        let ahead = moved_since.filter(|other| other.action.deed.is_like(*deed) && !other.rests(world.now_ms));
        self.moved_ms = world.now_ms;
        if self.slots.are_empty() || is_over || ahead.is_some() {
            let own = Some((*deed, &self.slots)).filter(|_| !is_over);
            let room = Room::left_by(world, [own, ahead.map(|other| (other.action.deed, &other.slots))]);
            self.slots.read(*deed, targets, travel.is_clockwise(), &room);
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
