use super::*;

use dali2rust_contracts::msg::{Dali103ButtonStatisticsReadCommand, Dali103ButtonStatisticsReadEvent};

use super::button_settings::ButtonJob;
use crate::runtime::executor::dev103_button_statistics::read_button_statistics;

pub(super) fn handle_button_statistics_read(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103ButtonStatisticsReadCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let told = tell_the_statistics(controller, &job);
    job.close(told);
}

fn tell_the_statistics(controller: &mut impl DaliApplicationController, job: &ButtonJob<'_>) -> Result<bool, SemanticDaliError> {
    job.prove_the_button(controller)?;
    let counters = read_button_statistics(controller, job.short_address)?;
    let (registry_adapter_id, short_address) = (job.registry_adapter_id, job.short_address);
    Ok(job.publish(Dali103ButtonStatisticsReadEvent { registry_adapter_id, short_address, counters }.into()))
}
