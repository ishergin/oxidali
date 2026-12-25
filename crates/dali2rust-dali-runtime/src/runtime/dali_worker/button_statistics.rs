use super::*;

use dali2rust_contracts::msg::{Dali103ButtonStatisticsReadCommand, Dali103ButtonStatisticsReadEvent};

use super::button_settings::ButtonJob;
use crate::runtime::executor::dev103_button_statistics::read_button_statistics;

const STATISTICS_FACT: &str = "button-statistics";
const STATISTICS_LOST: &str = "button_statistics_event_lost";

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
    job.close_over(told, STATISTICS_LOST);
}

fn tell_the_statistics(controller: &mut impl DaliApplicationController, job: &ButtonJob<'_>) -> Result<bool, SemanticDaliError> {
    job.prove_the_button(controller)?;
    let counters = read_button_statistics(controller, job.short_address)?;
    let (registry_adapter_id, short_address) = (job.registry_adapter_id, job.short_address);
    let read = Dali103ButtonStatisticsReadEvent { registry_adapter_id, short_address, counters };
    Ok(job.publish_as(STATISTICS_FACT, read.into()))
}
