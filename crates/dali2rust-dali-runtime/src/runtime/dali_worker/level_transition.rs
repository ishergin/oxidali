use super::*;
use dali2rust_contracts::msg::{
    BusEventPayload, DaliDimCommand, DaliLevelTransitionAppliedEvent, DaliRecallLevelPresetCommand, DaliStepCommand, DimDirection,
    LevelPreset, LevelTransition, StepKind,
};
use dali2rust_domain::rooms::{ToldAs, ToldLight};

use super::target_state::{publish_target_state_failed, FailedTarget};

pub(super) struct LevelTransitionRequest {
    registry_adapter_id: u8,
    scope: DaliTargetScope,
    virtual_lamp_id: u8,
    short_address: u8,
    group_id: u8,
    hold_hcl: bool,
    command: StandardCommand,
    transition: LevelTransition,
}

// IEC 62386-102 §11.3.7, §11.3.8
impl From<&DaliRecallLevelPresetCommand> for LevelTransitionRequest {
    fn from(command: &DaliRecallLevelPresetCommand) -> Self {
        Self {
            registry_adapter_id: command.registry_adapter_id,
            scope: command.scope,
            virtual_lamp_id: command.virtual_lamp_id,
            short_address: command.short_address,
            group_id: command.group_id,
            hold_hcl: command.hold_hcl,
            command: match command.preset {
                LevelPreset::MaxLevel => StandardCommand::RecallMaxLevel,
                LevelPreset::MinLevel => StandardCommand::RecallMinLevel,
            },
            transition: command.preset.transition(),
        }
    }
}

// IEC 62386-102 §11.3.3, §11.3.4
impl From<&DaliDimCommand> for LevelTransitionRequest {
    fn from(command: &DaliDimCommand) -> Self {
        Self {
            registry_adapter_id: command.registry_adapter_id,
            scope: command.scope,
            virtual_lamp_id: command.virtual_lamp_id,
            short_address: command.short_address,
            group_id: command.group_id,
            hold_hcl: command.hold_hcl,
            command: match command.direction {
                DimDirection::Up => StandardCommand::Up,
                DimDirection::Down => StandardCommand::Down,
            },
            transition: command.direction.transition(),
        }
    }
}

// IEC 62386-102 §11.3.5, §11.3.6, §11.3.9, §11.3.10
impl From<&DaliStepCommand> for LevelTransitionRequest {
    fn from(command: &DaliStepCommand) -> Self {
        Self {
            registry_adapter_id: command.registry_adapter_id,
            scope: command.scope,
            virtual_lamp_id: command.virtual_lamp_id,
            short_address: command.short_address,
            group_id: command.group_id,
            hold_hcl: command.hold_hcl,
            command: match command.step {
                StepKind::Up => StandardCommand::StepUp,
                StepKind::Down => StandardCommand::StepDown,
                StepKind::OnAndUp => StandardCommand::OnAndStepUp,
                StepKind::DownAndOff => StandardCommand::StepDownAndOff,
            },
            transition: command.step.transition(),
        }
    }
}

pub(super) fn handle_level_transition(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    command: &LevelTransitionRequest,
) {
    let WorkerEnv { publisher, adapter_id, counters, .. } = *env;
    match execute_level_transition(controller, env, command) {
        Ok(address) => {
            let applied = level_transition_applied_event(adapter_id, correlation_id, origin, command, address);
            if publish_closing_fact_or_fail(publisher, applied, counters, PublishKind::Singleton, "level-transition-applied")
                && !command.scope.names_one_lamp()
            {
                publish_confirmation_ok(publisher, correlation_id, counters);
            }
        }
        Err(error) => close_level_transition_failure(env, correlation_id, command, &error),
    }
}

fn close_level_transition_failure(
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    command: &LevelTransitionRequest,
    error: &SemanticDaliError,
) {
    let WorkerEnv { publisher, adapter_id, counters, .. } = *env;
    let short_address = match address_of(env, command) {
        Ok(DaliAddress::Short(short)) => Some(short),
        _ => None,
    };
    let target = FailedTarget {
        short_address,
        group_id: (command.scope == DaliTargetScope::Group).then_some(command.group_id),
        virtual_lamp_id: (command.scope == DaliTargetScope::VirtualLamp).then_some(command.virtual_lamp_id),
        ..FailedTarget::new(command.registry_adapter_id, command.scope)
    };
    publish_target_state_failed(publisher, adapter_id, correlation_id, target, error);
    count_failure(counters, *error);
    emit_execution_failed_with_product_error(publisher, correlation_id, counters, error.code(), error.message());
}

fn address_of(env: &WorkerEnv<'_>, command: &LevelTransitionRequest) -> Result<DaliAddress, SemanticDaliError> {
    super::target_address::scoped_address(
        env.read_port,
        command.registry_adapter_id,
        command.scope,
        command.virtual_lamp_id,
        command.short_address,
        command.group_id,
    )
}

// IEC 62386-102 §11.3.7, §11.3.8, §11.3.10
const fn lights_whatever_was(command: StandardCommand) -> bool {
    matches!(command, StandardCommand::RecallMaxLevel | StandardCommand::RecallMinLevel | StandardCommand::OnAndStepUp)
}

fn execute_level_transition(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    command: &LevelTransitionRequest,
) -> Result<DaliAddress, SemanticDaliError> {
    let at_mono_ms = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
    let address = address_of(env, command)?;
    send_standard(controller, address, command.command)?;
    let told = if lights_whatever_was(command.command) { ToldAs::Lit } else { ToldAs::Moved };
    env.just_told.note(ToldLight { adapter_id: command.registry_adapter_id, address, told, at_mono_ms });
    Ok(address)
}

pub(super) struct AppliedTarget {
    pub(super) virtual_lamp_id: Option<u8>,
    pub(super) short_address: Option<u8>,
    pub(super) group_id: Option<u8>,
}

impl AppliedTarget {
    pub(super) fn of(scope: DaliTargetScope, (virtual_lamp_id, group_id): (u8, u8), address: DaliAddress) -> Self {
        Self {
            virtual_lamp_id: (scope == DaliTargetScope::VirtualLamp).then_some(virtual_lamp_id),
            short_address: match address {
                DaliAddress::Short(short) => Some(short),
                _ => None,
            },
            group_id: (scope == DaliTargetScope::Group).then_some(group_id),
        }
    }
}

pub(super) fn applied_envelope(adapter_id: BusId, correlation_id: u64, applied: impl Into<BusEventPayload>) -> EventEnvelope {
    dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, adapter_id.0, Some(Origin::Internal), applied)
}

fn level_transition_applied_event(
    adapter_id: BusId,
    correlation_id: u64,
    origin: Origin,
    command: &LevelTransitionRequest,
    address: DaliAddress,
) -> EventEnvelope {
    let target = AppliedTarget::of(command.scope, (command.virtual_lamp_id, command.group_id), address);
    let applied = DaliLevelTransitionAppliedEvent {
        registry_adapter_id: command.registry_adapter_id,
        scope: command.scope,
        virtual_lamp_id: target.virtual_lamp_id,
        short_address: target.short_address,
        group_id: target.group_id,
        transition: command.transition,
        source: RuntimeSource::from_origin(origin).unwrap_or(RuntimeSource::Api),
        applied_at_mono_ms: dali2rust_bsp::monotonic_clock::observation_stamp_ms(),
        hold_hcl: command.hold_hcl,
    };
    applied_envelope(adapter_id, correlation_id, applied)
}
