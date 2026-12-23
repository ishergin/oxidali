use super::*;

use dali2rust_contracts::msg::{
    Dali103ApplicationControllerSetCommand, Dali103ButtonReplaceAbandonedEvent, Dali103ButtonReplaceCommand,
    Dali103ButtonReplacedEvent,
    Dali103InstanceConfigureCommand, InstancePatchField,
};
use dali2rust_domain::dali::dev103::button_filter;
use dali2rust_domain::registry::InputInstanceCopy;

use super::button_settings::ButtonJob;
use super::dev103::{
    configure_feedback_and_tell, configure_instance_and_tell, configured_event_base, set_application_controller_and_tell,
};
use crate::runtime::executor::dev103::ensure_double_press;
use crate::runtime::executor::dev103_place::{holds_the_address_already, move_button, OLD_BUTTON_ANSWERS};

const COPY_NOT_READ: &str = "settings_not_read";
const NOT_RECORDED: &str = "replacement_not_recorded";
const DOUBLE_TIMER_SLOT: usize = 1;

pub(super) fn handle_button_replace(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali103ButtonReplaceCommand,
) {
    let (registry_adapter_id, short_address) = (cmd.registry_adapter_id, cmd.new_short_address);
    let job = ButtonJob { env, correlation_id, origin, registry_adapter_id, short_address };
    let recorded = replace(controller, &job, cmd.short_address);
    job.close(recorded);
}

fn replace(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    home: u8,
) -> Result<bool, SemanticDaliError> {
    let (adapter_id, newcomer) = (job.registry_adapter_id, job.short_address);
    let recorded = || job.env.read_port.button_replacing(adapter_id, home, newcomer);
    let serial = recorded().ok_or(SemanticDaliError::Conflict(NOT_RECORDED))?;
    let mut told = true;
    if !holds_the_address_already(controller, home, serial).map_err(|error| before_the_move(job, home, error))? {
        job.prove_the_button(controller).map_err(|error| abandoned(job, home, error))?;
        told = make_a_copy(controller, job, home).map_err(|error| abandoned(job, home, error))?;
        if recorded() != Some(serial) {
            return Err(SemanticDaliError::Conflict(NOT_RECORDED));
        }
        move_button(controller, newcomer, home, serial)?;
    }
    let replaced = Dali103ButtonReplacedEvent {
        registry_adapter_id: adapter_id,
        short_address: home,
        left_short_address: newcomer,
        serial,
    };
    Ok(told && job.publish(replaced.into()))
}

fn before_the_move(job: &ButtonJob<'_>, home: u8, error: SemanticDaliError) -> SemanticDaliError {
    if error == SemanticDaliError::Conflict(OLD_BUTTON_ANSWERS) { abandoned(job, home, error) } else { error }
}

fn abandoned(job: &ButtonJob<'_>, home: u8, error: SemanticDaliError) -> SemanticDaliError {
    let abandoned = Dali103ButtonReplaceAbandonedEvent {
        registry_adapter_id: job.registry_adapter_id,
        short_address: home,
        new_short_address: job.short_address,
    };
    let _ = job.publish(abandoned.into());
    error
}

fn make_a_copy(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    home: u8,
) -> Result<bool, SemanticDaliError> {
    let read_port = job.env.read_port;
    let copy = read_port.button_settings(job.registry_adapter_id, home);
    let wanted = copy.ok_or(SemanticDaliError::Conflict(COPY_NOT_READ))?.settings;
    let mut told = job.put(controller, &wanted)?;
    for number in 0..wanted.port_mode().instances() as u8 {
        controller.step_boundary();
        let from = (job.registry_adapter_id, home);
        if let Some(copy) = read_port.input_instance_copy(from, job.short_address, number) {
            told &= copy_an_instance(controller, job, &copy, !wanted.port_mode().is_encoder(number))?;
        }
    }
    let Some(enabled) = read_port.application_controller_on(job.registry_adapter_id, home) else {
        return Ok(told);
    };
    let (registry_adapter_id, short_address) = (job.registry_adapter_id, job.short_address);
    let set = Dali103ApplicationControllerSetCommand { registry_adapter_id, short_address, enabled };
    let WorkerEnv { publisher, adapter_id, counters, .. } = *job.env;
    let set = set_application_controller_and_tell(controller, publisher, adapter_id, job.correlation_id, &set, counters)?;
    Ok(set && told)
}

fn copy_an_instance(
    controller: &mut impl DaliApplicationController,
    job: &ButtonJob<'_>,
    copy: &InputInstanceCopy,
    is_a_key: bool,
) -> Result<bool, SemanticDaliError> {
    let InputInstanceCopy { configure, feedback } = copy;
    let (WorkerEnv { publisher, adapter_id, counters, .. }, id) = (*job.env, job.correlation_id);
    let mut told = configure.patch_mask == 0
        || configure_instance_and_tell(controller, publisher, adapter_id, id, configure, counters)?;
    if is_a_key && has_a_double_press_of_unknown_time(configure) {
        controller.step_boundary();
        let number = configure.instance_number;
        let mut proved = configured_event_base(job.registry_adapter_id, job.short_address, number);
        proved.timers[DOUBLE_TIMER_SLOT] = Some(ensure_double_press(controller, job.short_address, number)?);
        told &= job.publish(proved.into());
    }
    if feedback.patch_mask != 0 {
        controller.step_boundary();
        told &= configure_feedback_and_tell(controller, publisher, adapter_id, id, feedback, counters)?;
    }
    Ok(told)
}

// IEC 62386-301 §9.4.6, §9.5.1
fn has_a_double_press_of_unknown_time(configure: &Dali103InstanceConfigureCommand) -> bool {
    let sent = configure.patches(InstancePatchField::EventFilter) && configure.event_filter[0] & button_filter::DOUBLE_PRESS != 0;
    sent && !configure.patches(InstancePatchField::TimerDouble)
}
