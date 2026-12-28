use dali2rust_contracts::msg::{ClusterRecordKind, ErrorCode, LevelTransition, LightSetpoint, PowerState};
use dali2rust_domain::registry::cluster_node_of;
use dali2rust_platform::liveness::{monotonic_millis, monotonic_ms};

use crate::frame::{Action, Frame, LightVerb, RecallScope, RecordRef, SwitchPage, Target, SWITCHES_PER_FRAME};
use crate::info::Naming;
use crate::presence::OwnMode;

use super::super::announce::reached;
use super::super::outgoing::COPY_GAP_MS;
use super::super::standing::{HomeReads, RecordStanding};
use super::{confirm, NodeSender, Reading, CLUSTER_COMMAND_UNSUPPORTED, CLUSTER_OFF, CONTROLLER_PASSIVE};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SwitchAsk {
    record: RecordRef,
    on: Option<bool>,
}

impl SwitchAsk {
    fn of(action: &Action) -> Option<Self> {
        match action {
            Action::Light { target: Target::Channel(record), verb } => Some(Self { record: *record, on: turned_on(verb) }),
            Action::RecallScene { scope: RecallScope::Channel(record), .. } => Some(Self { record: *record, on: None }),
            Action::Light { .. } | Action::RecallScene { .. } => None,
        }
    }
}

fn turned_on(verb: &LightVerb) -> Option<bool> {
    match verb {
        LightVerb::Setpoint(LightSetpoint { power: PowerState::Off, .. }) => Some(false),
        LightVerb::Setpoint(setpoint @ LightSetpoint { power: PowerState::On, level: None, .. }) => {
            (!setpoint.states_color()).then_some(true)
        }
        LightVerb::Transition(LevelTransition::RecallMaxLevel | LevelTransition::GoToLastActiveLevel) => Some(true),
        _ => None,
    }
}

impl NodeSender<'_> {
    pub(super) fn switch_asked(&self, action: &Action, node: u8) -> Option<SwitchAsk> {
        let ask = SwitchAsk::of(action)?;
        if cluster_node_of(ask.record.number) == node {
            self.keep_own_switches(node);
        }
        self.ports.switches.holds(ask.record).then_some(ask)
    }

    pub(super) fn answer_switch(&mut self, correlation_id: u64, reading: &Reading, ask: SwitchAsk) {
        let refusal = match ask.on {
            _ if !reading.active => Some(CONTROLLER_PASSIVE),
            _ if !reading.settings.enabled => Some(CLUSTER_OFF),
            None => Some(CLUSTER_COMMAND_UNSUPPORTED),
            Some(on) => {
                self.ports.switches.turn(ask.record, on, monotonic_millis());
                self.send_switches(reading);
                self.switch_copy_ms = Some(monotonic_ms().wrapping_add(COPY_GAP_MS));
                None
            }
        };
        confirm(&self.ports.publisher, correlation_id, refusal.map(|cause| (ErrorCode::Conflict, cause)));
    }

    pub(super) fn repeat_switches(&mut self, reading: &Reading, now_ms: u32) {
        if self.switch_copy_ms.take_if(|at_ms| reached(now_ms, *at_ms)).is_some() {
            self.send_switches(reading);
        }
    }

    pub(super) fn tend_switches(&mut self, reading: &Reading) {
        self.keep_own_switches(reading.settings.node_number);
        let home = HomeReads { presence: &*self.ports.presence, info: &*self.ports.info };
        let gone = |record| home.standing(ClusterRecordKind::Channel, record, Naming::Seen) == RecordStanding::Orphan;
        self.ports.switches.drop_gone(gone);
        if self.mode == OwnMode::Running {
            self.ports.switches.settle();
            self.send_switches(reading);
        }
    }

    pub(super) fn tell_switches_first(&mut self, reading: &Reading) {
        self.keep_own_switches(reading.settings.node_number);
        self.send_switches(reading);
    }

    fn keep_own_switches(&self, node: u8) {
        let record = |number| self.ports.records.cluster_record(ClusterRecordKind::Channel, number);
        self.ports.switches.keep_own(node, |number| record(number).filter(|held| held.holds.is_switch()).map(|held| held.mark));
    }

    fn send_switches(&mut self, reading: &Reading) {
        if self.mode != OwnMode::Running {
            return;
        }
        let (clock_ms, entries) = self.ports.switches.entries(monotonic_millis());
        for page in entries.chunks(SWITCHES_PER_FRAME) {
            let packed = SwitchPage::pack(page);
            self.send(reading, &Frame::SwitchState(SwitchPage::of(clock_ms, &packed)));
        }
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{ColorMode, ColorValue};

    use super::*;

    #[test]
    fn a_switch_takes_on_and_off_and_nothing_that_names_a_brightness_or_a_colour() {
        let setpoint_of = |power| LightSetpoint { power, level: None, color: None };
        let setpoint = |power, level| LightVerb::Setpoint(LightSetpoint { level, ..setpoint_of(power) });
        let coloured = LightSetpoint { power: PowerState::On, level: None, color: Some(ColorValue { mode: ColorMode::Cct, ..ColorValue::default() }) };
        let colourless = LightSetpoint { color: Some(ColorValue::default()), ..setpoint_of(PowerState::On) };
        let asked = [
            (setpoint(PowerState::On, None), Some(true)),
            (LightVerb::Setpoint(colourless), Some(true)),
            (setpoint(PowerState::Off, None), Some(false)),
            (setpoint(PowerState::Off, Some(0)), Some(false)),
            (LightVerb::Transition(LevelTransition::GoToLastActiveLevel), Some(true)),
            (LightVerb::Transition(LevelTransition::RecallMaxLevel), Some(true)),
            (setpoint(PowerState::On, Some(120)), None),
            (LightVerb::Setpoint(coloured), None),
            (LightVerb::Transition(LevelTransition::Up), None),
            (LightVerb::StopFade, None),
        ];
        for (verb, on) in asked {
            assert_eq!(turned_on(&verb), on, "{verb:?}");
        }
    }
}
