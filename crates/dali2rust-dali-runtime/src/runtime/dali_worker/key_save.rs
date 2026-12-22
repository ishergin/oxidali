use super::*;

use dali2rust_contracts::msg::{Dali103KeySaveCommand, Dali103KeySavedEvent};
use dali2rust_domain::dali::dev103::EventScheme;

use super::button_settings::{as_events_not_set_up, ButtonJob};
use super::dev103::configured_event_base;
use crate::runtime::executor::dev103::open_key_event;
use crate::runtime::executor::dev103_button_settings::SETTINGS_CHANGED;

const DOUBLE_TIMER_SLOT: usize = 1;

pub(super) fn handle_key_save(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103KeySaveCommand,
) {
    let (registry_adapter_id, short_address) = cmd.key.device();
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = cmd.base_generation.map(|base| job.record(controller, base)).transpose();
    if matches!(recorded, Err(SemanticDaliError::Conflict(SETTINGS_CHANGED))) {
        let _ = job.read(controller);
    }
    let closed = recorded.and_then(|recorded| {
        let told = job.publish(Dali103KeySavedEvent { key: cmd.key }.into());
        let written = recorded.map_or(Ok(true), |recorded| recorded.with_events(controller, &job))?;
        Ok(told && written && open_event(controller, &job, cmd)?)
    });
    job.close(closed);
}

fn open_event(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    cmd: &Dali103KeySaveCommand,
) -> Result<bool, SemanticDaliError> {
    if cmd.opens == 0 {
        return Ok(true);
    }
    let instance = cmd.key.instance_number;
    let opened = open_key_event(controller, job.short_address, instance, cmd.opens).map_err(as_events_not_set_up)?;
    let mut proved = configured_event_base(job.registry_adapter_id, job.short_address, instance);
    proved.event_scheme = Some(EventScheme::DeviceInstance.code());
    proved.event_filter = Some(opened.filter);
    proved.timers[DOUBLE_TIMER_SLOT] = opened.double_timer;
    Ok(job.publish(proved.into()))
}
