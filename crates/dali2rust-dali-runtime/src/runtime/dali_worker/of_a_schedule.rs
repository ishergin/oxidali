use dali2rust_bsp::monotonic_clock::observation_stamp_ms;
use dali2rust_contracts::msg::{DaliSetTargetStateCommand, LevelSource, PowerState};
use dali2rust_domain::rooms::{ReachedGear, ToldAs, ToldLight};

use super::table_light::{address_told, publish_own_applied};
use super::target_state::{
    apply_to_the_target, close_mass_applied, close_target_state_failure, target_state_applied_event, FailedTarget, Provenance, Reply,
};
use super::*;

pub(super) enum LightOfASchedule {
    AsTold,
    Nothing,
    Apart(Vec<ReachedGear>),
}

#[inline(never)]
pub(super) fn light_of_a_schedule(env: &WorkerEnv<'_>, origin: Origin, told: &DaliSetTargetStateCommand) -> LightOfASchedule {
    let is_of_a_schedule = RuntimeSource::from_origin(origin).is_some_and(RuntimeSource::is_hcl);
    if !is_of_a_schedule || !told.setpoint.states_level() {
        return LightOfASchedule::AsTold;
    }
    let Some(address) = address_told(env.read_port, told) else { return LightOfASchedule::AsTold };
    let adapter_id = told.registry_adapter_id;
    if let Some(level) = told.over_level {
        let stands = env.table.is_left_at(level, (adapter_id, address), &env.just_told.lately(observation_stamp_ms()));
        return if stands { LightOfASchedule::AsTold } else { LightOfASchedule::Nothing };
    }
    env.table.outside_the_rooms(adapter_id, address).map_or(LightOfASchedule::AsTold, LightOfASchedule::Apart)
}

#[inline(never)]
pub(super) fn light_outside_the_rooms(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    reply: &Reply<'_>,
    told: &DaliSetTargetStateCommand,
    outside: &[ReachedGear],
) -> bool {
    let only_colour = colour_of(told);
    if matches!(told.scope, DaliTargetScope::VirtualLamp | DaliTargetScope::Short) {
        return only_colour.map_or_else(|| answer_with_nothing_sent(reply), |colour| apply_to_the_target(controller, env, reply, &colour));
    }
    let group_id = (told.scope == DaliTargetScope::Group).then_some(told.group_id);
    if let Err(error) = colour_all_and_light_each(controller, env, reply, (told, only_colour.as_ref()), outside) {
        let target = FailedTarget { group_id, ..FailedTarget::new(told.registry_adapter_id, told.scope) };
        close_target_state_failure(reply, target, &error);
        return false;
    }
    let provenance = Provenance { level_source: LevelSource::OutsideTheRooms, ..reply.provenance };
    let applied = target_state_applied_event(told.registry_adapter_id, told.scope, None, None, group_id, &told.setpoint, provenance);
    close_mass_applied(reply, applied)
}

pub(super) fn answer_with_nothing_sent(reply: &Reply<'_>) -> bool {
    publish_confirmation_ok(reply.publisher, reply.answer.correlation_id, reply.counters);
    answer_each_ok(reply.publisher, reply.answer.riders, reply.counters);
    true
}

fn colour_of(told: &DaliSetTargetStateCommand) -> Option<DaliSetTargetStateCommand> {
    let color = told.setpoint.color.filter(|_| told.setpoint.states_color())?;
    let setpoint = LightSetpoint { power: PowerState::Unknown, level: None, color: Some(color) };
    Some(DaliSetTargetStateCommand { setpoint, ..told.clone() })
}

fn colour_all_and_light_each(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    reply: &Reply<'_>,
    (told, only_colour): (&DaliSetTargetStateCommand, Option<&DaliSetTargetStateCommand>),
    outside: &[ReachedGear],
) -> Result<(), SemanticDaliError> {
    let retries = env.runtime_config.target_state_sequence_retries;
    if let Some(colour) = only_colour {
        controller.restart_line_wait();
        apply_with_sequence_retry(controller, retries, |c| match told.scope {
            DaliTargetScope::Group => apply_group_target_state(c, told.group_id, &colour.setpoint),
            _ => apply_broadcast_target_state(c, &colour.setpoint),
        })?;
    }
    let level = LightSetpoint { color: None, ..told.setpoint.clone() };
    for (lit_before, gear) in outside.iter().enumerate() {
        controller.restart_line_wait();
        let at_mono_ms = observation_stamp_ms();
        let light = |c: &mut _| apply_short_target_state(c, gear.short_address, &level, ColorWritePolicy::NONE);
        let is_unfinished = lit_before > 0 || only_colour.is_some();
        apply_with_sequence_retry(controller, retries, light).map_err(|error| if is_unfinished { unfinished(error) } else { error })?;
        note_told(env, told.registry_adapter_id, (gear.short_address, &level), at_mono_ms);
        publish_own_applied(reply, told.registry_adapter_id, (gear.virtual_lamp, gear.short_address), &level)?;
    }
    Ok(())
}

fn note_told(env: &WorkerEnv<'_>, adapter_id: u8, (short_address, level): (u8, &LightSetpoint), at_mono_ms: u32) {
    let told = if level.commanded_power() == Some(false) { ToldAs::Dark } else { ToldAs::Lit };
    env.just_told.note(ToldLight { adapter_id, address: DaliAddress::Short(short_address), told, at_mono_ms });
}
