use std::sync::atomic::Ordering;

use dali2rust_contracts::msg::{
    BusCommandPayload, DaliDimCommand, DaliRecallLevelPresetCommand, DaliSetTargetStateCommand, DaliStepCommand,
    DaliStopFadeCommand, DaliTargetScope, DimDirection, LevelPreset, LightSetpoint, StepKind,
};
use dali2rust_rules_model::LightTarget;

use super::setpoints::setpoint_of;
use super::targets::{lamp_bound, lamp_of, scope_of};
use super::EffectExecutor;
use crate::runtime::engine::{Effect, LightVerb, WorldSnapshot};

pub(super) struct MergedLight {
    pub at: usize,
    target: LightTarget,
    setpoint: LightSetpoint,
    hold_hcl: bool,
    bound: bool,
}

impl MergedLight {
    fn absorb(&mut self, later: &MergedLight) {
        self.setpoint.merge_from(&later.setpoint);
    }
}

#[derive(Default)]
struct LightSeries {
    lights: Vec<MergedLight>,
    open: Vec<(LightKey, usize)>,
}

impl LightSeries {
    fn close(&mut self) {
        self.open.clear();
    }

    fn absorb(&mut self, light: MergedLight) {
        let Some(key) = light_key(&light.target) else {
            self.lights.push(light);
            return;
        };
        match self.open.iter_mut().find(|(open, _)| *open == key) {
            Some((_, slot)) if self.lights[*slot].hold_hcl == light.hold_hcl => {
                self.lights[*slot].absorb(&light);
            }
            Some((_, slot)) => {
                *slot = self.lights.len();
                self.lights.push(light);
            }
            None => {
                self.open.push((key, self.lights.len()));
                self.lights.push(light);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LightKey {
    scope: u8,
    id: u8,
    adapter: u8,
}

fn light_key(target: &LightTarget) -> Option<LightKey> {
    let (scope, virtual_lamp_id, group_id, adapter) = scope_of(target)?;
    Some(LightKey {
        scope: scope as u8,
        id: virtual_lamp_id.max(group_id),
        adapter,
    })
}

impl EffectExecutor<'_> {
    pub(super) fn merge_lights(&self, effects: &[Effect], snapshot: &WorldSnapshot) -> Vec<MergedLight> {
        let mut series = LightSeries::default();
        for (index, effect) in effects.iter().enumerate() {
            let Effect::Light { target, verb, hold_hcl } = effect else {
                series.close();
                continue;
            };
            if verb.stands_alone() {
                series.close();
                continue;
            }
            if let Some(light) = self.plan_light(index, target, verb, *hold_hcl, snapshot) {
                series.absorb(light);
            }
        }
        series.lights
    }

    pub(super) fn plan_light(
        &self,
        at: usize,
        target: &LightTarget,
        verb: &LightVerb,
        hold_hcl: bool,
        snapshot: &WorldSnapshot,
    ) -> Option<MergedLight> {
        let bound = lamp_bound(target, snapshot);
        let setpoint = match setpoint_of(verb, lamp_of(target, snapshot)) {
            Some(setpoint) => setpoint,
            None if bound => {
                self.counters.effects_skipped_dark.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            None => LightSetpoint::default(),
        };
        Some(MergedLight { at, target: *target, setpoint, hold_hcl, bound })
    }

    pub(super) fn publish_light(&self, light: MergedLight, corr: u64) -> bool {
        let Some((scope, virtual_lamp_id, group_id, adapter)) = scope_of(&light.target) else {
            return false;
        };
        if !light.bound {
            return self.unbound_lamp();
        }
        self.publish(
            corr,
            DaliSetTargetStateCommand {
                scope,
                virtual_lamp_id,
                short_address: 0,
                group_id,
                setpoint: light.setpoint,
                registry_adapter_id: adapter,
                hold_hcl: light.hold_hcl,
            },
        )
    }

    pub(super) fn standalone_light(
        &self,
        target: &LightTarget,
        verb: LightVerb,
        hold_hcl: bool,
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> bool {
        match verb {
            LightVerb::RecallMax => self.recall_preset(target, LevelPreset::MaxLevel, hold_hcl, snapshot, corr),
            LightVerb::RecallMin => self.recall_preset(target, LevelPreset::MinLevel, hold_hcl, snapshot, corr),
            LightVerb::StopFade => self.stop_fade(target, snapshot, corr),
            LightVerb::DimUp => self.dim(target, DimDirection::Up, hold_hcl, snapshot, corr),
            LightVerb::DimDown => self.dim(target, DimDirection::Down, hold_hcl, snapshot, corr),
            LightVerb::Step(step) => self.step(target, step, hold_hcl, snapshot, corr),
            _ => self.misrouted(),
        }
    }

    // IEC 62386-102 §9.5.9
    pub(super) fn stop_fade(&self, target: &LightTarget, snapshot: &WorldSnapshot, corr: u64) -> bool {
        self.publish_scoped(target, snapshot, corr, |(scope, virtual_lamp_id, group_id, adapter)| {
            DaliStopFadeCommand {
                registry_adapter_id: adapter,
                scope,
                virtual_lamp_id,
                short_address: 0,
                group_id,
            }
        })
    }

    // IEC 62386-102 §11.3.7, §11.3.8
    pub(super) fn recall_preset(
        &self,
        target: &LightTarget,
        preset: LevelPreset,
        hold_hcl: bool,
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> bool {
        self.publish_scoped(target, snapshot, corr, |(scope, virtual_lamp_id, group_id, adapter)| {
            DaliRecallLevelPresetCommand {
                registry_adapter_id: adapter,
                scope,
                virtual_lamp_id,
                short_address: 0,
                group_id,
                preset,
                hold_hcl,
            }
        })
    }

    // IEC 62386-102 §11.3.3, §11.3.4
    pub(super) fn dim(
        &self,
        target: &LightTarget,
        direction: DimDirection,
        hold_hcl: bool,
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> bool {
        self.publish_scoped(target, snapshot, corr, |(scope, virtual_lamp_id, group_id, adapter)| {
            DaliDimCommand {
                registry_adapter_id: adapter,
                scope,
                virtual_lamp_id,
                short_address: 0,
                group_id,
                direction,
                hold_hcl,
            }
        })
    }

    // IEC 62386-102 §11.3.5, §11.3.6, §11.3.9, §11.3.10
    pub(super) fn step(&self, target: &LightTarget, step: StepKind, hold_hcl: bool, snapshot: &WorldSnapshot, corr: u64) -> bool {
        self.publish_scoped(target, snapshot, corr, |(scope, virtual_lamp_id, group_id, adapter)| DaliStepCommand {
            registry_adapter_id: adapter,
            scope,
            virtual_lamp_id,
            short_address: 0,
            group_id,
            step,
            hold_hcl,
        })
    }

    pub(super) fn publish_scoped<P>(
        &self,
        target: &LightTarget,
        snapshot: &WorldSnapshot,
        corr: u64,
        build: impl FnOnce((DaliTargetScope, u8, u8, u8)) -> P,
    ) -> bool
    where
        BusCommandPayload: From<P>,
    {
        let Some(scoped) = scope_of(target) else {
            return false;
        };
        if !lamp_bound(target, snapshot) {
            return self.unbound_lamp();
        }
        self.publish(corr, build(scoped))
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;
    use dali2rust_contracts::msg::{ColorMode, ColorValue, PowerState};

    fn sp(power: PowerState, level: Option<u8>, color: Option<ColorValue>) -> LightSetpoint {
        LightSetpoint { power, level, color }
    }

    #[test]
    fn a_level_and_a_colour_on_one_lamp_become_one_setpoint() {
        let mut acc = sp(PowerState::On, Some(200), None);
        let colour_only = sp(PowerState::Unknown, None, Some(ColorValue::default()));
        acc.merge_from(&colour_only);
        assert_eq!(acc.power, PowerState::On, "colour must not clear power");
        assert_eq!(acc.level, Some(200), "colour must not clear the level");
        assert!(acc.color.is_some(), "the colour is carried too");
    }

    #[test]
    fn a_later_power_verb_wins_and_carries_its_own_level() {
        let mut acc = sp(PowerState::On, Some(200), Some(ColorValue::default()));
        acc.merge_from(&sp(PowerState::Off, Some(0), None));
        assert_eq!(acc.power, PowerState::Off);
        assert_eq!(acc.level, Some(0));
        assert!(acc.color.is_some(), "a power verb says nothing about colour");
    }

    #[test]
    fn a_later_level_does_not_erase_a_stated_colour() {
        let stated = ColorValue {
            mode: ColorMode::Cct,
            ..ColorValue::default()
        };
        let mut acc = sp(PowerState::On, None, Some(stated));
        acc.merge_from(&sp(PowerState::On, Some(200), Some(ColorValue::default())));
        assert_eq!(acc.level, Some(200), "the later level wins");
        assert_eq!(
            acc.color.map(|c| c.mode),
            Some(ColorMode::Cct),
            "a setpoint that states no colour must leave the stated one alone"
        );
    }

    fn light(at: usize, target: LightTarget, setpoint: LightSetpoint) -> MergedLight {
        MergedLight { at, target, setpoint, hold_hcl: true, bound: true }
    }

    #[test]
    fn a_target_whose_id_does_not_fit_its_field_opens_no_merge_slot() {
        let wide = LightTarget::Lamp(dali2rust_rules_model::LampRef { id: 300, adapter_id: 0 });
        let mut series = LightSeries::default();
        series.absorb(light(0, wide, sp(PowerState::Off, None, None)));
        series.absorb(light(1, wide, sp(PowerState::On, Some(10), None)));
        assert_eq!(series.lights.len(), 2, "each effect stays apart and fails on its own");
        assert!(series.open.is_empty(), "no merge slot for a key that cannot be built");
    }

    #[test]
    fn different_targets_do_not_merge() {
        let a = light_key(&LightTarget::Lamp(dali2rust_rules_model::LampRef {
            id: 1,
            adapter_id: 0,
        }));
        let b = light_key(&LightTarget::Lamp(dali2rust_rules_model::LampRef {
            id: 2,
            adapter_id: 0,
        }));
        assert!(a != b);
    }
}
