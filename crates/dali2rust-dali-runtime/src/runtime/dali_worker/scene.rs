use dali2rust_bsp::monotonic_clock::observation_stamp_ms;
use dali2rust_contracts::msg::{DaliSetTargetStateCommand, LevelSource, PowerState};
use dali2rust_domain::rooms::{ToldAs, ToldLight};

use super::of_a_schedule::{light_of_a_schedule, light_outside_the_rooms, LightOfASchedule};
use super::target_state::Reply;
use super::*;

const SCENE_RECALLED: &str = "scene-recalled";

pub(super) fn handle_program_scene(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    command: &dali2rust_contracts::msg::DaliProgramSceneCommand,
) {
    let WorkerEnv { read_port, publisher, adapter_id, counters, .. } = *env;
    let registry_adapter_id = command.registry_adapter_id;
    let outcome_event = |short, scene_level, error| {
        scene_programmed_event(correlation_id, adapter_id, command, short, scene_level, error)
    };
    let sink: ProgramOutcomeSink<'_, u8> = ProgramOutcomeSink {
        read_port,
        publisher,
        correlation_id,
        registry_adapter_id,
        target: command.target,
        counters,
        outcome_label: "scene-programmed",
        outcome_event: &outcome_event,
    };
    match resolve_membership_short(read_port, registry_adapter_id, command.target) {
        Some(short_address) => program_scene_and_publish(controller, env, command, short_address, &sink),
        None => sink.unbound(),
    }
    counters
        .semantic_program_scene_handled
        .fetch_add(1, Ordering::Relaxed);
}

fn program_scene_and_publish(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    command: &dali2rust_contracts::msg::DaliProgramSceneCommand,
    short_address: u8,
    sink: &ProgramOutcomeSink<'_, u8>,
) {
    let result = crate::runtime::executor::scene::program_scene_row(
        controller,
        short_address,
        command.scene_id,
        command.action,
        command.target_state.as_ref(),
    );
    match result {
        Ok(scene_level) => {
            publish_scene_colour_verify(controller, env, sink.correlation_id, command, short_address);
            sink.succeeded(short_address, scene_level);
        }
        Err(error) => sink.failed(&error),
    }
}

fn publish_scene_colour_verify(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    command: &dali2rust_contracts::msg::DaliProgramSceneCommand,
    short_address: u8,
) {
    let WorkerEnv { publisher, adapter_id, counters, .. } = *env;
    let Ok(chunk) = crate::runtime::executor::read_scene_colour_readback(
        controller,
        short_address,
        command.scene_id,
    ) else {
        return;
    };
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliAttributesReadEvent {
            registry_adapter_id: command.registry_adapter_id,
            short_address,
            last_chunk: true,
            chunk,
        },
    );
    publish_event_required(publisher, ev, counters, PublishKind::Series, "attributes-read-chunk");
}

pub(super) struct RecallOutcome<'a> {
    pub(super) publisher: &'a BusPublisher,
    pub(super) adapter_id: BusId,
    pub(super) correlation_id: u64,
    pub(super) source: RuntimeSource,
    pub(super) counters: &'a DaliWorkerCounters,
}

#[derive(Clone, Copy)]
struct RecallTarget {
    scope: DaliTargetScope,
    short_address: u8,
    group_id: u8,
}

impl RecallTarget {
    fn as_commanded(command: &dali2rust_contracts::msg::DaliRecallSceneCommand) -> Self {
        Self {
            scope: command.scope,
            short_address: command.short_address,
            group_id: command.group_id,
        }
    }

    fn short(short_address: u8) -> Self {
        Self { scope: DaliTargetScope::Short, short_address, group_id: 0 }
    }
}

pub(super) fn handle_recall_scene(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    outcome: &RecallOutcome<'_>,
    command: &dali2rust_contracts::msg::DaliRecallSceneCommand,
) {
    match execute_recall_scene(controller, env, command) {
        Ok(target) => {
            let recalled = scene_recalled_event(outcome, command, target, None);
            if publish_closing_fact_or_fail(outcome.publisher, recalled, outcome.counters, PublishKind::Singleton, SCENE_RECALLED) {
                publish_confirmation_ok(outcome.publisher, outcome.correlation_id, outcome.counters);
            }
        }
        Err(error) => fail_recall_scene(outcome, command, error),
    }
    outcome
        .counters
        .semantic_recall_scene_handled
        .fetch_add(1, Ordering::Relaxed);
}

fn fail_recall_scene(
    outcome: &RecallOutcome<'_>,
    command: &dali2rust_contracts::msg::DaliRecallSceneCommand,
    error: SemanticDaliError,
) {
    count_failure(outcome.counters, error);
    let target = RecallTarget::as_commanded(command);
    let recalled = scene_recalled_event(outcome, command, target, Some((error.code(), error.message())));
    publish_event_required(outcome.publisher, recalled, outcome.counters, PublishKind::Singleton, SCENE_RECALLED);
    emit_execution_failed_with_product_error(
        outcome.publisher,
        outcome.correlation_id,
        outcome.counters,
        error.code(),
        error.message(),
    );
}

fn execute_recall_scene(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    command: &dali2rust_contracts::msg::DaliRecallSceneCommand,
) -> Result<RecallTarget, SemanticDaliError> {
    let at_mono_ms = observation_stamp_ms();
    let (address, target) = recall_address(env.read_port, command)?;
    if command.scene_id > 15 {
        return Err(SemanticDaliError::Conflict("invalid_scene_id"));
    }
    send_standard(
        controller,
        address,
        StandardCommand::GoToScene {
            scene: command.scene_id,
        },
    )?;
    env.just_told.note(ToldLight { adapter_id: command.registry_adapter_id, address, told: ToldAs::Scene(command.scene_id), at_mono_ms });
    Ok(target)
}

fn recall_address(
    read_port: &dyn RegistryReadPort,
    command: &dali2rust_contracts::msg::DaliRecallSceneCommand,
) -> Result<(DaliAddress, RecallTarget), SemanticDaliError> {
    let commanded = RecallTarget::as_commanded(command);
    match command.scope {
        DaliTargetScope::Broadcast => Ok((DaliAddress::Broadcast, commanded)),
        DaliTargetScope::Group => Ok((group_address(command.group_id)?, commanded)),
        DaliTargetScope::Short => short_recall(command.short_address),
        DaliTargetScope::VirtualLamp => short_recall(
            read_port
                .virtual_lamp_binding_short(command.registry_adapter_id, command.virtual_lamp_id)
                .ok_or(SemanticDaliError::Conflict(VL_UNBOUND_MESSAGE))?,
        ),
        DaliTargetScope::AddressRange => Err(SemanticDaliError::Conflict("invalid_recall_scope")),
    }
}

fn short_recall(short_address: u8) -> Result<(DaliAddress, RecallTarget), SemanticDaliError> {
    let address = DaliAddress::short(short_address)
        .map_err(|_| SemanticDaliError::Conflict("invalid_short_address"))?;
    Ok((address, RecallTarget::short(short_address)))
}

pub(super) fn handle_recall_last_active_level(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    command: &DaliRecallLastActiveLevelCommand,
) {
    let WorkerEnv { publisher, adapter_id, counters, .. } = *env;
    if recall_outside_the_rooms(controller, env, (correlation_id, origin), command) {
        counters.semantic_recall_last_active_level_handled.fetch_add(1, Ordering::Relaxed);
        return;
    }
    match execute_recall_last_active_level(controller, env, command) {
        Ok(()) => {
            let applied = recall_last_active_applied_event(adapter_id, correlation_id, origin, command);
            if publish_closing_fact_or_fail(publisher, applied, counters, PublishKind::Singleton, "recall-last-active-applied") {
                publish_confirmation_ok(publisher, correlation_id, counters);
            }
        }
        Err(error) => {
            count_failure(counters, error);
            emit_execution_failed_with_product_error(publisher, correlation_id, counters, error.code(), error.message());
        }
    }
    counters
        .semantic_recall_last_active_level_handled
        .fetch_add(1, Ordering::Relaxed);
}

fn recall_outside_the_rooms(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    (correlation_id, origin): (u64, Origin),
    command: &DaliRecallLastActiveLevelCommand,
) -> bool {
    let (scope, group_id) = match (command.scope, command.group_id) {
        (HclTargetScope::Broadcast, _) => (DaliTargetScope::Broadcast, 0),
        (HclTargetScope::Group, Some(group_id)) => (DaliTargetScope::Group, group_id),
        (HclTargetScope::Group, None) => return false,
    };
    let told = DaliSetTargetStateCommand {
        registry_adapter_id: command.registry_adapter_id,
        scope,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id,
        setpoint: LightSetpoint { power: PowerState::On, ..LightSetpoint::default() },
        hold_hcl: true,
        over_level: None,
    };
    let LightOfASchedule::Apart(outside) = light_of_a_schedule(env, origin, &told) else { return false };
    let reply = Reply::of(env, Answer { correlation_id, riders: &[] }, origin, told.hold_hcl);
    light_outside_the_rooms(controller, env, &reply, &told, &outside);
    true
}

fn recall_last_active_applied_event(
    adapter_id: BusId,
    correlation_id: u64,
    origin: Origin,
    command: &DaliRecallLastActiveLevelCommand,
) -> EventEnvelope {
    let (scope, group_id) = match command.scope {
        HclTargetScope::Broadcast => (DaliTargetScope::Broadcast, None),
        HclTargetScope::Group => (DaliTargetScope::Group, command.group_id),
    };
    let applied = super::target_state::target_state_applied_event(
        command.registry_adapter_id,
        scope,
        None,
        None,
        group_id,
        &LightSetpoint {
            power: dali2rust_contracts::msg::PowerState::On,
            level: None,
            color: None,
        },
        super::target_state::Provenance {
            source: RuntimeSource::from_origin(origin).unwrap_or(RuntimeSource::Api),
            hold_hcl: true,
            level_source: LevelSource::Told,
        },
    );
    dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(Origin::Internal),
        applied,
    )
}

fn execute_recall_last_active_level(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    command: &DaliRecallLastActiveLevelCommand,
) -> Result<(), SemanticDaliError> {
    let at_mono_ms = observation_stamp_ms();
    let address = recall_last_active_address(command)?;
    send_standard(controller, address, StandardCommand::GoToLastActiveLevel)?;
    env.just_told.note(ToldLight { adapter_id: command.registry_adapter_id, address, told: ToldAs::Lit, at_mono_ms });
    Ok(())
}

fn recall_last_active_address(
    command: &DaliRecallLastActiveLevelCommand,
) -> Result<DaliAddress, SemanticDaliError> {
    match command.scope {
        HclTargetScope::Broadcast => Ok(DaliAddress::Broadcast),
        HclTargetScope::Group => {
            let group_id = command
                .group_id
                .ok_or(SemanticDaliError::Conflict("missing_group_id"))?;
            DaliAddress::group(group_id)
                .map_err(|_| SemanticDaliError::Conflict("invalid_group_id"))
        }
    }
}

fn scene_recalled_event(
    outcome: &RecallOutcome<'_>,
    command: &dali2rust_contracts::msg::DaliRecallSceneCommand,
    target: RecallTarget,
    error: Option<(ErrorCode, &'static str)>,
) -> EventEnvelope {
    dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        outcome.correlation_id,
        outcome.adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliSceneRecalledEvent {
            registry_adapter_id: command.registry_adapter_id,
            scope: target.scope,
            short_address: target.short_address,
            group_id: target.group_id,
            scene_id: command.scene_id,
            error: error
                .map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)),
            recalled_at_mono_ms: dali2rust_bsp::monotonic_clock::observation_stamp_ms(),
            source: outcome.source,
            hold_hcl: command.hold_hcl,
            virtual_lamp_id: (command.scope == DaliTargetScope::VirtualLamp)
                .then_some(command.virtual_lamp_id),
        },
    )
}

fn scene_programmed_event(
    correlation_id: u64,
    adapter_id: BusId,
    command: &dali2rust_contracts::msg::DaliProgramSceneCommand,
    physical_short_address: Option<u8>,
    scene_level: Option<u8>,
    error: Option<(ErrorCode, &'static str)>,
) -> EventEnvelope {
    let target_state = if error.is_none() {
        command.target_state
    } else {
        None
    };
    dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::DaliSceneProgrammedEvent {
            registry_adapter_id: command.registry_adapter_id,
            target: command.target,
            scene_id: command.scene_id,
            action: command.action,
            physical_short_address,
            target_state,
            scene_level,
            error: error
                .map(|(code, message)| dali2rust_contracts::msg::CompactErrorPayload::new(code, message)),
        },
    )
}

pub(super) fn scene_levels_fixed(levels: Option<&[u8]>) -> Option<[u8; 16]> {
    let src = levels?;
    let mut out = [0u8; 16];
    let take = src.len().min(16);
    out[..take].copy_from_slice(&src[..take]);
    Some(out)
}
