use super::*;

use dali2rust_contracts::msg::Dali103EventSetupCommand;
use dali2rust_domain::dali::dev103::EventScheme;

use super::button_settings::ButtonJob;
use super::dev103::{configured_event_base, publish_scanned_device};
use crate::runtime::executor::dev103::{ensure_event_scheme, open_key_event, read_control_device};

pub(super) const EVENTS_NOT_SET_UP: &str = "button_events_not_set_up";
const DOUBLE_TIMER_SLOT: usize = 1;

pub(super) fn handle_event_setup(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103EventSetupCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let keys = env.read_port.listening_keys(registry_adapter_id, short_address);
    let asked: Vec<(u8, u8)> = keys.iter().map(|key| (key.instance_number, key.asked)).filter(|(_, bits)| *bits != 0).collect();
    let recorded = set_up_events(controller, &job).and_then(|told| Ok(open_key_events(controller, &job, &asked)? && told));
    job.close(recorded);
}

pub(super) fn open_key_events(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    asked: &[(u8, u8)],
) -> Result<bool, SemanticDaliError> {
    let mut told = true;
    for (instance, opens) in asked.iter().copied() {
        controller.step_boundary();
        let opened = open_key_event(controller, job.short_address, instance, opens)?;
        let mut proved = configured_event_base(job.registry_adapter_id, job.short_address, instance);
        proved.event_scheme = Some(EventScheme::DeviceInstance.code());
        proved.event_filter = Some(opened.filter);
        proved.timers[DOUBLE_TIMER_SLOT] = opened.double_timer;
        told &= job.publish(proved.into());
    }
    Ok(told)
}

// IEC 62386-103 §9.6.3
pub(super) fn set_up_events(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
) -> Result<bool, SemanticDaliError> {
    let device = read_control_device(controller, job.short_address)?;
    let WorkerEnv { publisher, adapter_id, counters, .. } = *job.env;
    publish_scanned_device(publisher, adapter_id, job.correlation_id, job.registry_adapter_id, &device, counters);
    let mut recorded = true;
    for number in 0..device.instance_count {
        controller.step_boundary();
        ensure_event_scheme(controller, job.short_address, number, EventScheme::DeviceInstance)?;
        let mut told = configured_event_base(job.registry_adapter_id, job.short_address, number);
        told.event_scheme = Some(EventScheme::DeviceInstance.code());
        recorded &= job.publish(told.into());
    }
    Ok(recorded)
}
