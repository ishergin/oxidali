use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;

use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, CorrelationIdAllocator, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    ColorMode, ColorValue, Dali103InstanceAction, Dali103InstanceActionCommand, Dali103KnobRecentreCommand, DaliDimCommand,
    DaliRecallLevelPresetCommand, DaliRecallSceneCommand, DaliSetTargetStateCommand, DaliStepCommand,
    DaliStopFadeCommand, DaliTargetScope, StepKind,
    ClusterAction, ClusterCommandCommand, ClusterLightVerb, ClusterSourceClass, DimDirection, ErrorCode, FixedText32,
    LevelTransition, HclOverrideHoldCommand, HclOverrideResumeCommand, HclOverrideTarget,
    HclScheduleEnableCommand, LevelPreset, LightSetpoint, MqttPublishCommand, OperationBeginCommand, OperationKey,
    OperationType, OperationWorkerSignalEvent, Origin, PowerState, SceneApplyExecuteCommand,
};
use dali2rust_contracts::{rules_chain_correlation, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_platform::liveness::LivenessBeat;
use dali2rust_rules_model::{InputRef, LightTarget};

use crate::runtime::engine::{Effect, LightVerb, WorldSnapshot};
use crate::runtime::worker::{publish_signal, RulesWorkerCounters};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ExecutionReport {
    pub executed: u8,
    pub failed: u8,
    pub refused: Vec<usize>,
}

impl ExecutionReport {
    fn note(&mut self, published: bool) {
        if published {
            self.executed = self.executed.saturating_add(1);
        } else {
            self.failed = self.failed.saturating_add(1);
        }
    }
}

struct MergedLight {
    at: usize,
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

pub(crate) const RULES_LOG_TARGET: &str = "rules";

pub(crate) struct EffectExecutor<'a> {
    pub publisher: &'a BusPublisher,
    pub bus_id: BusId,
    pub counters: &'a RulesWorkerCounters,
    pub rule: &'a str,
    pub correlation: &'a CorrelationIdAllocator,
    pub liveness: &'a LivenessBeat,
    pub depth: u8,
    pub sequence: &'a Cell<u32>,
    pub issued: RefCell<Vec<u64>>,
    pub ingress_full: Cell<bool>,
}

impl EffectExecutor<'_> {
    pub(crate) fn execute(
        &self,
        effects: &[Effect],
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> ExecutionReport {
        let mut report = ExecutionReport::default();
        let mut lights = self.merge_lights(effects, snapshot);
        for (index, effect) in effects.iter().enumerate() {
            let published = match effect {
                Effect::Light { target, verb, hold_hcl } if verb.stands_alone() => {
                    self.standalone_light(target, *verb, *hold_hcl, snapshot, corr)
                }
                Effect::Light { .. } => match lights.iter().position(|light| light.at == index) {
                    Some(slot) => self.publish_light(lights.remove(slot), corr),
                    None => continue,
                },
                other => self.one(other, snapshot, corr),
            };
            report.note(published);
            if self.ingress_full.take() {
                report.refused.push(index);
            }
        }
        report
    }

    fn merge_lights(&self, effects: &[Effect], snapshot: &WorldSnapshot) -> Vec<MergedLight> {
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

    fn plan_light(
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

    fn one(&self, effect: &Effect, snapshot: &WorldSnapshot, corr: u64) -> bool {
        match effect {
            Effect::Light { .. } => self.misrouted(),
            Effect::SceneRecall { .. } | Effect::SceneApply { .. } => {
                self.scene_effect(effect, snapshot, corr)
            }
            Effect::HclResume { .. } | Effect::HclHold { .. } | Effect::HclSchedule { .. } => {
                self.hcl_effect(effect, snapshot, corr)
            }
            Effect::InputFeedback { .. } | Effect::PanelSelect { .. } => {
                self.input_effect(effect, corr)
            }
            Effect::CancelHold { .. } | Effect::CatchMovement { .. } | Effect::KnobRecentre { .. } => {
                self.instance_effect(effect, snapshot, corr)
            }
            Effect::MqttPublish { .. } | Effect::Log { .. } => {
                self.state_effect(effect, corr)
            }
            Effect::ClusterLight { .. } | Effect::ClusterScene { .. } => self.cluster_effect(effect),
        }
    }

    fn cluster_effect(&self, effect: &Effect) -> bool {
        let (action, hold_hcl) = match effect {
            Effect::ClusterLight { target, verb, hold_hcl } => match cluster_verb(verb) {
                Some(verb) => (ClusterAction::Light { target: *target, verb }, *hold_hcl),
                None => return self.misrouted(),
            },
            Effect::ClusterScene { scene, scope, hold_hcl } => {
                (ClusterAction::RecallScene { scene: *scene, scope: *scope }, *hold_hcl)
            }
            _ => return self.misrouted(),
        };
        let sequence = self.sequence.get().wrapping_add(1);
        self.sequence.set(sequence);
        let corr = rules_chain_correlation(self.depth, sequence);
        let command = ClusterCommandCommand { action, source: ClusterSourceClass::Rules, hold_hcl, chain_depth: self.depth };
        let queued = self.send(corr, command);
        if queued {
            self.counters.cluster_commands_published.fetch_add(1, Ordering::Relaxed);
            self.issued.borrow_mut().push(corr);
        }
        self.note(queued)
    }

    fn misrouted(&self) -> bool {
        debug_assert!(false, "an effect reached the executor of another family");
        false
    }

    fn scene_effect(&self, effect: &Effect, snapshot: &WorldSnapshot, corr: u64) -> bool {
        match effect {
            Effect::SceneRecall { scene, target, hold_hcl } => {
                self.scene_recall(*scene, target, *hold_hcl, snapshot, corr)
            }
            Effect::SceneApply { scene, .. } => self.scene_apply(*scene),
            _ => self.misrouted(),
        }
    }

    fn hcl_effect(&self, effect: &Effect, snapshot: &WorldSnapshot, corr: u64) -> bool {
        match effect {
            Effect::HclResume { target } => self.hcl_resume(target, snapshot, corr),
            Effect::HclHold { target } => self.hcl_hold(target, snapshot, corr),
            Effect::HclSchedule { schedule, enabled } => {
                self.hcl_switch(schedule, *enabled, snapshot, corr)
            }
            _ => self.misrouted(),
        }
    }

    fn input_effect(&self, effect: &Effect, corr: u64) -> bool {
        match effect {
            Effect::InputFeedback { input, on } => self.feedback_drive(
                Some(input.device_short_address),
                Some(input.instance_number),
                None,
                if *on { 0 } else { 1 },
                0,
                input.adapter_id,
                corr,
            ),
            Effect::PanelSelect { adapter_id, group, selected } => {
                self.feedback_drive(None, None, Some(*group), 2, *selected, *adapter_id, corr)
            }
            _ => self.misrouted(),
        }
    }

    fn instance_effect(&self, effect: &Effect, snapshot: &WorldSnapshot, corr: u64) -> bool {
        let (input, action) = match effect {
            Effect::KnobRecentre { input } => {
                let command = Dali103KnobRecentreCommand {
                    registry_adapter_id: input.adapter_id,
                    short_address: input.device_short_address,
                };
                return self.publish(corr, command);
            }
            Effect::CancelHold { input } => (input, Dali103InstanceAction::CancelHoldTimer),
            Effect::CatchMovement { input } => (input, Dali103InstanceAction::CatchMovement),
            _ => return self.misrouted(),
        };
        if !is_occupancy_sensor(snapshot, input) {
            return false;
        }
        let command = Dali103InstanceActionCommand {
            registry_adapter_id: input.adapter_id,
            short_address: input.device_short_address,
            instance_number: input.instance_number,
            action,
        };
        self.publish(corr, command)
    }

    fn state_effect(&self, effect: &Effect, corr: u64) -> bool {
        match effect {
            Effect::MqttPublish { topic, payload, retain } => {
                self.mqtt(topic, payload, *retain, corr)
            }
            Effect::Log { text } => self.log_line(text),
            _ => self.misrouted(),
        }
    }

    fn log_line(&self, text: &str) -> bool {
        log::info!(target: RULES_LOG_TARGET, "{}: {text}", self.rule);
        self.counters.log_lines.fetch_add(1, Ordering::Relaxed);
        true
    }

    fn publish_light(&self, light: MergedLight, corr: u64) -> bool {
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

    fn standalone_light(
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
    fn stop_fade(&self, target: &LightTarget, snapshot: &WorldSnapshot, corr: u64) -> bool {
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
    fn recall_preset(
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
    fn dim(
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
    fn step(&self, target: &LightTarget, step: StepKind, hold_hcl: bool, snapshot: &WorldSnapshot, corr: u64) -> bool {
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

    fn publish_scoped<P>(
        &self,
        target: &LightTarget,
        snapshot: &WorldSnapshot,
        corr: u64,
        build: impl FnOnce((DaliTargetScope, u8, u8, u8)) -> P,
    ) -> bool
    where
        dali2rust_contracts::msg::BusCommandPayload: From<P>,
    {
        let Some(scoped) = scope_of(target) else {
            return false;
        };
        if !lamp_bound(target, snapshot) {
            return self.unbound_lamp();
        }
        self.publish(corr, build(scoped))
    }

    fn scene_recall(
        &self,
        scene: u8,
        target: &Option<LightTarget>,
        hold_hcl: bool,
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> bool {
        let Some(command) = recall_command(scene, target) else {
            return false;
        };
        if target.is_some_and(|target| !lamp_bound(&target, snapshot)) {
            return self.unbound_lamp();
        }
        self.publish(corr, DaliRecallSceneCommand { hold_hcl, ..command })
    }

    fn scene_apply(&self, scene: u8) -> bool {
        let workflow = self.correlation.next_id();
        let operation_key = format!("scn-apply-0-{scene}-{workflow}");
        let begin = OperationBeginCommand::with_defaults(&OperationKey::whole(&operation_key), OperationType::SceneApply);
        if !self.send(workflow, begin) {
            return self.note(false);
        }
        let execute = SceneApplyExecuteCommand {
            registry_adapter_id: 0,
            scene_id: scene,
            operation_key: dali2rust_contracts::msg::fixed_text_32(&operation_key),
        };
        let queued = self.publish(workflow, execute);
        if !queued {
            let failed = OperationWorkerSignalEvent::failed(
                workflow,
                ErrorCode::CommandsIngressOverload,
                "semantic_ingress_overload",
            );
            publish_signal(self.publisher, self.bus_id, self.liveness, Origin::Rules, failed);
        }
        queued
    }

    fn hcl_resume(&self, target: &LightTarget, snapshot: &WorldSnapshot, corr: u64) -> bool {
        let Some((registry_adapter_id, resumed)) = self.hcl_target(target, snapshot) else {
            return false;
        };
        self.publish(corr, HclOverrideResumeCommand { registry_adapter_id, target: resumed })
    }

    fn hcl_hold(&self, target: &LightTarget, snapshot: &WorldSnapshot, corr: u64) -> bool {
        let Some((registry_adapter_id, held)) = self.hcl_target(target, snapshot) else {
            return false;
        };
        self.publish(corr, HclOverrideHoldCommand { registry_adapter_id, target: held })
    }

    fn hcl_target(
        &self,
        target: &LightTarget,
        snapshot: &WorldSnapshot,
    ) -> Option<(u8, HclOverrideTarget)> {
        let named = override_target_of(target)?;
        if !lamp_bound(target, snapshot) {
            self.unbound_lamp();
            return None;
        }
        Some(named)
    }

    fn hcl_switch(
        &self,
        schedule: &str,
        enabled: bool,
        snapshot: &WorldSnapshot,
        corr: u64,
    ) -> bool {
        if !snapshot.view().hcl_schedules.iter().any(|known| known == schedule) {
            return false;
        }
        let Some(schedule_id) = schedule_id_of(schedule) else {
            return false;
        };
        self.publish(corr, HclScheduleEnableCommand { schedule_id, enabled })
    }

    #[allow(clippy::too_many_arguments, reason = "one private call shape for both drive forms")]
    fn feedback_drive(
        &self,
        feature_number: Option<u8>,
        instance: Option<u8>,
        feature_group: Option<u8>,
        action: u8,
        selected: u8,
        adapter: u8,
        corr: u64,
    ) -> bool {
        let _ = feature_number;
        self.publish(
            corr,
            dali2rust_contracts::msg::Dali103FeedbackDriveCommand {
                registry_adapter_id: adapter,
                action,
                short_address: feature_number,
                feature_number: instance,
                feature_group,
                selected_group: selected,
                opcode_map: 0,
            },
        )
    }

    fn mqtt(&self, topic: &str, payload: &str, retain: bool, corr: u64) -> bool {
        self.publish(
            corr,
            MqttPublishCommand {
                topic: dali2rust_contracts::msg::fixed_text_48(topic),
                payload: dali2rust_contracts::msg::fixed_text_48(payload),
                retain,
            },
        )
    }

    fn unbound_lamp(&self) -> bool {
        self.counters.effects_unbound.fetch_add(1, Ordering::Relaxed);
        false
    }

    fn publish<P>(&self, corr: u64, payload: P) -> bool
    where
        dali2rust_contracts::msg::BusCommandPayload: From<P>,
    {
        self.note(self.send(corr, payload))
    }

    fn send<P>(&self, corr: u64, payload: P) -> bool
    where
        dali2rust_contracts::msg::BusCommandPayload: From<P>,
    {
        let env = command_envelope(
            SOURCE_ID_UNSPECIFIED,
            corr,
            self.bus_id.0,
            Some(Origin::Rules),
            payload,
        );
        let queued = self.publisher.try_publish(BusChannel::Commands, BusFrame::command(env)) == PublishResult::Queued;
        if !queued {
            self.ingress_full.set(true);
        }
        queued
    }

    fn note(&self, queued: bool) -> bool {
        if queued {
            self.counters.effects_published.fetch_add(1, Ordering::Relaxed);
        } else {
            self.counters.effects_ingress_rejected.fetch_add(1, Ordering::Relaxed);
        }
        queued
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

fn setpoint_of(verb: &LightVerb, current: Option<&crate::runtime::engine::LampState>) -> Option<LightSetpoint> {
    let powered = |power| LightSetpoint { power, ..LightSetpoint::default() };
    Some(match verb {
        LightVerb::On { level } => LightSetpoint { level: *level, ..powered(PowerState::On) },
        LightVerb::Off => powered(PowerState::Off),
        LightVerb::Level { level } => LightSetpoint::from_level(*level, None),
        LightVerb::Dim { delta } => {
            let lamp = current.filter(|lamp| lamp.is_on)?;
            LightSetpoint::from_level(clamp_level(i32::from(lamp.level?) + i32::from(*delta)), None)
        }
        LightVerb::Cct { .. }
        | LightVerb::CctRelative { .. }
        | LightVerb::Xy { .. }
        | LightVerb::Rgb { .. } => LightSetpoint {
            color: Some(colour_of(verb, current)?),
            ..LightSetpoint::default()
        },
        LightVerb::LastActive => powered(PowerState::On),
        LightVerb::StopFade
        | LightVerb::RecallMax
        | LightVerb::RecallMin
        | LightVerb::DimUp
        | LightVerb::DimDown
        | LightVerb::Step(_) => return None,
    })
}

fn cluster_verb(verb: &LightVerb) -> Option<ClusterLightVerb> {
    Some(match verb {
        LightVerb::RecallMax => ClusterLightVerb::Transition(LevelTransition::RecallMaxLevel),
        LightVerb::RecallMin => ClusterLightVerb::Transition(LevelTransition::RecallMinLevel),
        LightVerb::DimUp => ClusterLightVerb::Transition(LevelTransition::Up),
        LightVerb::DimDown => ClusterLightVerb::Transition(LevelTransition::Down),
        LightVerb::Step(step) => ClusterLightVerb::Transition(step.transition()),
        LightVerb::StopFade => ClusterLightVerb::StopFade,
        LightVerb::Dim { .. } | LightVerb::CctRelative { .. } => return None,
        absolute => ClusterLightVerb::Setpoint(setpoint_of(absolute, None)?),
    })
}

fn colour_of(
    verb: &LightVerb,
    current: Option<&crate::runtime::engine::LampState>,
) -> Option<ColorValue> {
    Some(match verb {
        LightVerb::Cct { kelvin } => cct(*kelvin),
        LightVerb::CctRelative { delta_k } => {
            let base = current?.cct_kelvin?;
            cct(clamp_kelvin(i64::from(base) + i64::from(*delta_k)))
        }
        LightVerb::Xy { x_1e4, y_1e4 } => ColorValue {
            mode: ColorMode::Xy,
            x: *x_1e4,
            y: *y_1e4,
            ..cct(0)
        },
        LightVerb::Rgb { r, g, b } => {
            ColorValue { mode: ColorMode::Rgb, r: *r, g: *g, b: *b, ..cct(0) }
        }
        _ => return None,
    })
}

fn cct(kelvin: u16) -> ColorValue {
    ColorValue {
        mode: if kelvin == 0 { ColorMode::None } else { ColorMode::Cct },
        color_temperature_kelvin: kelvin,
        x: 0,
        y: 0,
        r: 0,
        g: 0,
        b: 0,
        w: 0,
        a: 0,
        f: 0,
    }
}

fn clamp_level(level: i32) -> u8 {
    level.clamp(0, 254) as u8
}

fn clamp_kelvin(kelvin: i64) -> u16 {
    kelvin.clamp(1000, 20_000) as u16
}

fn lamp_of<'a>(
    target: &LightTarget,
    snapshot: &'a WorldSnapshot,
) -> Option<&'a crate::runtime::engine::LampState> {
    match target {
        LightTarget::Lamp(lamp) => snapshot.lamp(lamp.adapter_id, lamp.id),
        _ => None,
    }
}

fn lamp_bound(target: &LightTarget, snapshot: &WorldSnapshot) -> bool {
    match target {
        LightTarget::Lamp(_) => lamp_of(target, snapshot).is_some_and(|lamp| lamp.bound),
        LightTarget::Group(_) | LightTarget::Broadcast { .. } => true,
    }
}

fn recall_command(scene: u8, target: &Option<LightTarget>) -> Option<DaliRecallSceneCommand> {
    Some(match target {
        Some(LightTarget::Group(group)) => {
            DaliRecallSceneCommand::for_group(group.adapter_id, u8::try_from(group.id).ok()?, scene)
        }
        Some(LightTarget::Lamp(lamp)) => DaliRecallSceneCommand::for_virtual_lamp(
            lamp.adapter_id,
            u8::try_from(lamp.id).ok()?,
            scene,
        ),
        Some(LightTarget::Broadcast { adapter_id }) => {
            DaliRecallSceneCommand::broadcast(*adapter_id, scene)
        }
        None => DaliRecallSceneCommand::broadcast(0, scene),
    })
}

fn override_target_of(target: &LightTarget) -> Option<(u8, HclOverrideTarget)> {
    Some(match target {
        LightTarget::Lamp(lamp) => (
            lamp.adapter_id,
            HclOverrideTarget::VirtualLamp { virtual_lamp_id: u8::try_from(lamp.id).ok()? },
        ),
        LightTarget::Group(group) => (
            group.adapter_id,
            HclOverrideTarget::Group { group_id: u8::try_from(group.id).ok()? },
        ),
        LightTarget::Broadcast { adapter_id } => (*adapter_id, HclOverrideTarget::Broadcast),
    })
}

fn is_occupancy_sensor(snapshot: &WorldSnapshot, input: &InputRef) -> bool {
    let known = snapshot
        .input(input.adapter_id, input.device_short_address, input.instance_number)
        .and_then(|state| state.instance_type);
    known == Some(instance_type::OCCUPANCY)
}

fn schedule_id_of(name: &str) -> Option<FixedText32> {
    let mut id = FixedText32::new();
    id.push_str(name).ok()?;
    Some(id)
}

fn scope_of(target: &LightTarget) -> Option<(DaliTargetScope, u8, u8, u8)> {
    Some(match target {
        LightTarget::Lamp(lamp) => (
            DaliTargetScope::VirtualLamp,
            u8::try_from(lamp.id).ok()?,
            0,
            lamp.adapter_id,
        ),
        LightTarget::Group(group) => {
            (DaliTargetScope::Group, 0, u8::try_from(group.id).ok()?, group.adapter_id)
        }
        LightTarget::Broadcast { adapter_id } => (DaliTargetScope::Broadcast, 0, 0, *adapter_id),
    })
}

#[cfg(test)]
mod merge_tests {
    use super::*;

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
    fn the_compilers_schedule_id_limit_is_the_bus_fields_capacity() {
        let longest = "s".repeat(dali2rust_rules_model::limits::MAX_SCHEDULE_ID_BYTES);
        assert!(schedule_id_of(&longest).is_some());
        assert!(schedule_id_of(&format!("{longest}s")).is_none());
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
