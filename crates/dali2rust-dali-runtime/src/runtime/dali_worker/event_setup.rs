use super::*;

use dali2rust_contracts::msg::Dali103EventSetupCommand;
use dali2rust_domain::dali::dev103::EventScheme;

use super::button_settings::ButtonJob;
use super::dev103::{configured_event_base, publish_scanned_device};
use crate::runtime::executor::dev103::{ensure_event_scheme, read_control_device};

pub(super) const EVENTS_NOT_SET_UP: &str = "button_events_not_set_up";

pub(super) fn handle_event_setup(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103EventSetupCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = set_up_events(controller, &job);
    job.close(recorded);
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
