use super::*;

use dali2rust_contracts::msg::{CompactErrorPayload, Dali103KeySaveCommand, Dali103KeySavedEvent};

use dali2rust_domain::key_actions::save::opened_at;
use dali2rust_domain::key_actions::KeyGesture;

use super::button_settings::{as_events_not_set_up, ButtonJob, Recorded, LOST};
use super::event_setup::open_key_events;
use super::publish::count_lost_fact;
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
    let recorded = cmd.base_generation.map(|base| record(controller, &job, cmd, base)).transpose();
    if matches!(recorded, Err(SemanticDaliError::Conflict(SETTINGS_CHANGED))) {
        let _ = job.read_anew(controller);
    }
    match recorded {
        Ok(recorded) => settle(controller, &job, cmd, recorded.flatten()),
        Err(refused) => job.close(Err(refused)),
    }
}

fn record(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    cmd: &Dali103KeySaveCommand,
    base_generation: u16,
) -> Result<Option<Recorded>, SemanticDaliError> {
    job.prove_the_mode(controller, cmd.application_controller)?;
    if cmd.writes_the_record {
        return job.record(controller, base_generation).map(Some);
    }
    job.prove_the_button(controller)?;
    job.prove_the_generation(controller, base_generation).map(|()| None)
}

fn left_undone(job: &ButtonJob<'_>, set_up: Result<bool, SemanticDaliError>) -> Option<CompactErrorPayload> {
    match set_up {
        Ok(true) => None,
        Ok(false) => {
            count_lost_fact(job.env.counters);
            Some(CompactErrorPayload::new(LOST.0, LOST.1))
        }
        Err(error) => Some(CompactErrorPayload::new(error.code(), error.message())),
    }
}

fn settle(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    cmd: &Dali103KeySaveCommand,
    recorded: Option<Recorded>,
) {
    let own = KeyGesture::from_code(cmd.key.gesture)
        .map_or_else(Vec::new, |gesture| opened_at((cmd.key.instance_number, gesture), cmd.opens));
    let set_up = match recorded {
        Some(recorded) => recorded.with_events(controller, job, &own),
        None => open_key_events(controller, job, &own).map_err(as_events_not_set_up),
    };
    let error = left_undone(job, set_up);
    if !job.publish(Dali103KeySavedEvent { key: cmd.key, error }.into()) {
        job.close(Ok(false));
    }
}
