mod lights;
mod setpoints;
mod targets;

use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;

use dali2rust_bus::{BusChannel, BusFrame, BusId, BusPublisher, CorrelationIdAllocator, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    fixed_text_32, fixed_text_48, BusCommandPayload, ClusterAction, ClusterCommandCommand, ClusterSourceClass,
    Dali103FeedbackDriveCommand, Dali103InstanceAction, Dali103InstanceActionCommand, Dali103KnobRecentreCommand,
    DaliRecallSceneCommand, ErrorCode, FixedText32, HclOverrideHoldCommand, HclOverrideResumeCommand, HclOverrideTarget,
    HclScheduleEnableCommand, MqttPublishCommand, NightScope, NightTurnCommand, OperationBeginCommand, OperationKey, OperationType,
    OperationWorkerSignalEvent, Origin, RoomLightCommand, RoomVerb, SceneApplyExecuteCommand,
};
use dali2rust_contracts::{rules_chain_correlation, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::rooms::Rooms;
use dali2rust_platform::liveness::LivenessBeat;
use dali2rust_rules_model::{InputRef, LightTarget, NightVerb, RoomRef, RoomSwitch};

use crate::runtime::engine::{master_id, room_id, Effect, WorldSnapshot};
use crate::runtime::worker::{publish_signal, RulesWorkerCounters};
use setpoints::cluster_verb;
pub(crate) use targets::scope_of;
use targets::{lamp_bound, override_target_of, recall_command};

const FEEDBACK_ON: u8 = 0;
const FEEDBACK_OFF: u8 = 1;
const SELECT_IN_GROUP: u8 = 2;
const UNADDRESSED_DRIVE: Dali103FeedbackDriveCommand = Dali103FeedbackDriveCommand {
    registry_adapter_id: 0,
    action: FEEDBACK_OFF,
    short_address: None,
    feature_number: None,
    feature_group: None,
    selected_group: 0,
    opcode_map: 0,
};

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
            Effect::RoomLight { room, verb } => self.room_light(room_id(&snapshot.night.table.rooms, room), *verb, corr),
            Effect::MasterSwitch { master, verb } => self.room_light(master_id(&snapshot.night.table.rooms, master), *verb, corr),
            Effect::NightTurn { verb, room } => self.night_turn((*verb, room.as_ref()), &snapshot.night.table.rooms, corr),
        }
    }

    fn night_turn(&self, (verb, room): (NightVerb, Option<&RoomRef>), rooms: &Rooms, corr: u64) -> bool {
        let scope = match room {
            None => Some(NightScope::House),
            Some(room) => room_id(rooms, room).map(NightScope::RoomAndItsOwn),
        };
        let begins = verb == NightVerb::Start;
        scope.is_some_and(|scope| self.publish(corr, NightTurnCommand { begins, scope }))
    }

    fn room_light(&self, led: Option<u8>, verb: RoomSwitch, corr: u64) -> bool {
        let Some(room_id) = led else { return false };
        let verb = match verb {
            RoomSwitch::On => RoomVerb::On,
            RoomSwitch::Off => RoomVerb::Off,
            RoomSwitch::Toggle => RoomVerb::Toggle,
        };
        self.publish(corr, RoomLightCommand { room_id, verb })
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
        let command = match effect {
            Effect::InputFeedback { input, on } => Dali103FeedbackDriveCommand {
                registry_adapter_id: input.adapter_id,
                action: if *on { FEEDBACK_ON } else { FEEDBACK_OFF },
                short_address: Some(input.device_short_address),
                feature_number: Some(input.instance_number),
                ..UNADDRESSED_DRIVE
            },
            Effect::PanelSelect { adapter_id, group, selected } => Dali103FeedbackDriveCommand {
                registry_adapter_id: *adapter_id,
                action: SELECT_IN_GROUP,
                feature_group: Some(*group),
                selected_group: *selected,
                ..UNADDRESSED_DRIVE
            },
            _ => return self.misrouted(),
        };
        self.publish(corr, command)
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
            operation_key: fixed_text_32(&operation_key),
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

    fn mqtt(&self, topic: &str, payload: &str, retain: bool, corr: u64) -> bool {
        self.publish(
            corr,
            MqttPublishCommand {
                topic: fixed_text_48(topic),
                payload: fixed_text_48(payload),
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
        BusCommandPayload: From<P>,
    {
        self.note(self.send(corr, payload))
    }

    fn send<P>(&self, corr: u64, payload: P) -> bool
    where
        BusCommandPayload: From<P>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compilers_schedule_id_limit_is_the_bus_fields_capacity() {
        let longest = "s".repeat(dali2rust_rules_model::limits::MAX_SCHEDULE_ID_BYTES);
        assert!(schedule_id_of(&longest).is_some());
        assert!(schedule_id_of(&format!("{longest}s")).is_none());
    }
}
