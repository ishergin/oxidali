use std::cell::RefCell;

use dali2rust_bsp::monotonic_clock::observation_stamp_ms;
use dali2rust_contracts::mass_correlation;
use dali2rust_contracts::msg::{DaliSetTargetStateCommand, DaliTargetStateAppliedEvent, LevelSource, PowerState};
use dali2rust_domain::rooms::{OwnLight, SwitchOn, TableLight, ToldLight};

use super::target_address::scoped_address;
use super::target_state::{
    close_mass_applied, close_target_state_failure, resolve_color_write_policy, target_state_applied_event, FailedTarget,
    Provenance, Reply,
};
use super::*;

const REGISTRY_CATCHES_UP_MS: u32 = 500;
const APPLIED_FACT_LOST: &str = "applied_fact_lost";

#[derive(Default)]
pub(super) struct JustTold(RefCell<Vec<(u32, ToldLight)>>);

impl JustTold {
    pub(super) fn note(&self, told: ToldLight) {
        self.note_at(observation_stamp_ms(), told);
    }

    fn note_at(&self, now_ms: u32, told: ToldLight) {
        let mut lately = self.0.borrow_mut();
        lately.retain(|(ended_ms, _)| is_recent(*ended_ms, now_ms));
        lately.push((now_ms, told));
    }

    pub(super) fn lately(&self, now_ms: u32) -> Vec<ToldLight> {
        let told = self.0.borrow();
        told.iter().filter(|(ended_ms, _)| is_recent(*ended_ms, now_ms)).map(|(_, told)| *told).collect()
    }
}

const fn is_recent(ended_ms: u32, now_ms: u32) -> bool {
    now_ms.wrapping_sub(ended_ms) < REGISTRY_CATCHES_UP_MS
}

pub(super) fn address_told(read_port: &dyn RegistryReadPort, told: &DaliSetTargetStateCommand) -> Option<DaliAddress> {
    let DaliSetTargetStateCommand { registry_adapter_id, scope, virtual_lamp_id, short_address, group_id, .. } = *told;
    scoped_address(read_port, registry_adapter_id, scope, virtual_lamp_id, short_address, group_id).ok()
}

#[inline(never)]
pub(super) fn light_of_the_table(env: &WorkerEnv<'_>, told: &DaliSetTargetStateCommand) -> TableLight {
    if told.setpoint.power != PowerState::On || told.setpoint.dapc_level().is_some() {
        return TableLight::AsTold;
    }
    let Some(address) = address_told(env.read_port, told) else { return TableLight::AsTold };
    let switch_on = SwitchOn { adapter_id: told.registry_adapter_id, address, states_color: told.setpoint.states_color() };
    env.table.light_of(switch_on, &env.just_told.lately(observation_stamp_ms()))
}

#[inline(never)]
pub(super) fn switch_on_each(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    reply: &Reply<'_>,
    told: &DaliSetTargetStateCommand,
    lamps: &[OwnLight],
) -> bool {
    let group_id = (told.scope == DaliTargetScope::Group).then_some(told.group_id);
    if let Err(error) = light_each(controller, env, reply, told, lamps) {
        let target = FailedTarget { group_id, ..FailedTarget::new(told.registry_adapter_id, told.scope) };
        close_target_state_failure(reply, target, &error);
        return false;
    }
    let provenance = Provenance { level_source: LevelSource::EachLampItsOwn, ..reply.provenance };
    let applied =
        target_state_applied_event(told.registry_adapter_id, told.scope, None, None, group_id, &told.setpoint, provenance);
    close_mass_applied(reply, applied)
}

fn light_each(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    reply: &Reply<'_>,
    told: &DaliSetTargetStateCommand,
    lamps: &[OwnLight],
) -> Result<(), SemanticDaliError> {
    let retries = env.runtime_config.target_state_sequence_retries;
    let everyone = match told.scope {
        DaliTargetScope::Group => group_address(told.group_id)?,
        _ => DaliAddress::Broadcast,
    };
    let states_color = told.setpoint.states_color();
    if states_color {
        ready_each_for_color(controller, env, told, lamps)?;
    }
    controller.restart_line_wait();
    apply_with_sequence_retry(controller, retries, |c| stage_color_on_all(c, everyone, &told.setpoint))?;
    for (lit_before, lamp) in lamps.iter().enumerate() {
        controller.restart_line_wait();
        let switch_on = |c: &mut _| switch_on_staged(c, lamp.short_address, lamp.level, states_color);
        let is_lit = apply_with_sequence_retry(controller, retries, switch_on);
        is_lit.map_err(|error| if lit_before > 0 { unfinished(error) } else { error })?;
        publish_own_light(reply, told, lamp)?;
    }
    Ok(())
}

fn ready_each_for_color(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    told: &DaliSetTargetStateCommand,
    lamps: &[OwnLight],
) -> Result<(), SemanticDaliError> {
    let retries = env.runtime_config.target_state_sequence_retries;
    for lamp in lamps.iter().filter(|lamp| lamp.level.is_some()) {
        controller.restart_line_wait();
        let policy = resolve_color_write_policy(env.read_port, told.registry_adapter_id, lamp.short_address);
        match apply_with_sequence_retry(controller, retries, |c| ready_for_color(c, lamp.short_address, policy)) {
            Err(AUTO_ACTIVATION_UNRESTORED) => log::warn!("dali_worker: SA{} may keep its colour", lamp.short_address),
            ended => ended?,
        }
    }
    Ok(())
}

fn publish_own_light(reply: &Reply<'_>, told: &DaliSetTargetStateCommand, lamp: &OwnLight) -> Result<(), SemanticDaliError> {
    let color = told.setpoint.color.filter(|_| told.setpoint.states_color());
    let setpoint = LightSetpoint { power: PowerState::On, level: lamp.level, color };
    publish_own_applied(reply, told.registry_adapter_id, (lamp.virtual_lamp, lamp.short_address), &setpoint)
}

pub(super) fn publish_own_applied(
    reply: &Reply<'_>,
    adapter_id: u8,
    lamp: (Option<u8>, u8),
    setpoint: &LightSetpoint,
) -> Result<(), SemanticDaliError> {
    let applied = own_light_applied(reply.provenance, adapter_id, lamp, setpoint);
    let correlation = mass_correlation(reply.provenance.source, reply.answer.correlation_id);
    let envelope = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation,
        reply.adapter_id.0,
        Some(Origin::Internal),
        applied,
    );
    let is_queued = publish_event_required(reply.publisher, envelope, reply.counters, PublishKind::Series, "own-light-applied");
    is_queued.then_some(()).ok_or(SemanticDaliError::OperationFailed(APPLIED_FACT_LOST))
}

fn own_light_applied(
    from: Provenance,
    adapter_id: u8,
    (virtual_lamp, short_address): (Option<u8>, u8),
    setpoint: &LightSetpoint,
) -> DaliTargetStateAppliedEvent {
    let scope = virtual_lamp.map_or(DaliTargetScope::Short, |_| DaliTargetScope::VirtualLamp);
    let provenance = Provenance { level_source: LevelSource::EachLampItsOwn, ..from };
    target_state_applied_event(adapter_id, scope, virtual_lamp, Some(short_address), None, setpoint, provenance)
}

#[cfg(test)]
mod tests {
    use dali2rust_domain::rooms::ToldAs;

    use super::*;

    const NOW: u32 = u32::MAX - 100;
    const TOLD: ToldLight = ToldLight { adapter_id: 0, address: DaliAddress::Broadcast, told: ToldAs::Dark, at_mono_ms: NOW };

    #[test]
    fn a_word_is_remembered_from_the_end_of_its_command_until_the_registry_has_had_time() {
        let told = JustTold::default();
        told.note_at(NOW, TOLD);
        assert_eq!(told.lately(NOW.wrapping_add(REGISTRY_CATCHES_UP_MS - 1)), [TOLD]);
        assert_eq!(told.lately(NOW.wrapping_add(REGISTRY_CATCHES_UP_MS)), []);
        told.note_at(NOW.wrapping_add(REGISTRY_CATCHES_UP_MS), TOLD);
        assert_eq!(told.0.borrow().len(), 1, "what is out of date is dropped");
    }
}
