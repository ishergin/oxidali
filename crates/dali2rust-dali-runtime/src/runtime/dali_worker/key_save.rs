use super::*;

use dali2rust_contracts::msg::{Dali103KeySaveCommand, Dali103KeySavedEvent};

use super::button_settings::{as_events_not_set_up, ButtonJob, Recorded};
use super::event_setup::open_key_events;
use crate::runtime::executor::dev103_button_settings::SETTINGS_CHANGED;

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
    let ended = recorded.and_then(|recorded| settle(controller, &job, cmd, recorded));
    if ended != Ok(true) {
        job.close(ended);
    }
}

fn settle(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    cmd: &Dali103KeySaveCommand,
    recorded: Option<Recorded>,
) -> Result<bool, SemanticDaliError> {
    let own = (cmd.opens != 0).then_some((cmd.key.instance_number, cmd.opens));
    let set_up = match recorded {
        Some(recorded) => recorded.with_events(controller, job, own),
        None => open_key_events(controller, job, own.as_slice()).map_err(as_events_not_set_up),
    };
    let saved = Dali103KeySavedEvent { key: cmd.key, closes_the_operation: set_up == Ok(true) };
    let told = job.publish(saved.into());
    set_up.map(|set_up| told && set_up)
}
