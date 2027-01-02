use super::*;

use dali2rust_contracts::msg::Dali103ButtonIdentityReadCommand;

use super::button_status::end_unanswered;
use super::dev103::publish_verdict;
use crate::runtime::executor::dev103_button::{recognise_buttons, ButtonVerdict};

const BUTTON_IDENTITY_LOST: &str = "button_read_event_lost";
const NOT_A_BUTTON: &str = "not_a_button";

pub(super) fn handle_button_identity_read(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    &Dali103ButtonIdentityReadCommand { registry_adapter_id, short_address }: &Dali103ButtonIdentityReadCommand,
) {
    let mut found = ButtonVerdict::NotAButton;
    let known = |short_address| env.read_port.button_serial(registry_adapter_id, short_address);
    let read = recognise_buttons(controller, &[short_address], &known, &mut |_, verdict| found = verdict);
    if let Err(error) = read {
        return end_unanswered(env.publisher, correlation_id, error, env.counters);
    }
    let unread = match found {
        ButtonVerdict::Unsettled(cause) => Some((ErrorCode::ExecutionFailed, cause)),
        ButtonVerdict::NotAButton => Some((ErrorCode::ExecutionFailed, NOT_A_BUTTON)),
        ButtonVerdict::Button(_) => {
            let from = (env.adapter_id, correlation_id);
            let told = publish_verdict(env.publisher, from, (registry_adapter_id, short_address), found, env.counters);
            (!told).then_some((ErrorCode::CommandsIngressOverload, BUTTON_IDENTITY_LOST))
        }
    };
    if let Some(cause) = unread {
        answer_each_refused(env.publisher, &[correlation_id], env.counters, cause);
    }
}
