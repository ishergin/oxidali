use super::*;

use dali2rust_contracts::msg::{Dali103ButtonResetCommand, Dali103ButtonResetEvent};
use dali2rust_domain::dali::db4b::Settings;

use super::button_settings::ButtonJob;
use crate::runtime::executor::dev103_place::reset_device_verified;

pub(super) fn handle_button_reset(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103ButtonResetCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = reset(controller, &job);
    job.close(recorded);
}

fn reset(controller: &mut impl DaliApplicationController, job: &ButtonJob<'_>) -> Result<bool, SemanticDaliError> {
    job.prove_the_button(controller)?;
    let told = job.put(controller, &Settings::DEFAULT)?;
    controller.step_boundary();
    reset_device_verified(controller, job.short_address)?;
    let (registry_adapter_id, short_address) = (job.registry_adapter_id, job.short_address);
    Ok(told && job.publish(Dali103ButtonResetEvent { registry_adapter_id, short_address }.into()))
}
