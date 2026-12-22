use super::*;

use dali2rust_contracts::msg::{Dali103ButtonStatusReadCommand, Dali103ButtonStatusReadEvent};

use crate::runtime::executor::dev103_button_status::read_button_status;

const BUTTON_STATUS_LOST: &str = "button_status_event_lost";

pub(super) fn handle_button_status_read(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &Dali103ButtonStatusReadCommand,
    counters: &DaliWorkerCounters,
) {
    let read = match read_button_status(controller, cmd.short_address, cmd.find_controllers_group) {
        Ok(read) => read,
        Err(error) => return end_unanswered(publisher, correlation_id, error, counters),
    };
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(Origin::Poller),
        Dali103ButtonStatusReadEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            short_address: cmd.short_address,
            answer: read.answer,
            controllers_group: read.controllers_group,
        },
    );
    if !publish_event_required(publisher, ev, counters, PublishKind::Singleton, "button-status") {
        let lost = (ErrorCode::CommandsIngressOverload, BUTTON_STATUS_LOST);
        answer_each_failed(publisher, &[correlation_id], counters, lost);
    }
}

pub(super) fn end_unanswered(
    publisher: &BusPublisher,
    correlation_id: u64,
    error: SemanticDaliError,
    counters: &DaliWorkerCounters,
) {
    end_with_cause(publisher, correlation_id, error.held_as_preempted(), counters);
}

pub(super) fn end_with_cause(
    publisher: &BusPublisher,
    correlation_id: u64,
    error: SemanticDaliError,
    counters: &DaliWorkerCounters,
) {
    if !error.is_preempted() && !error.is_held() {
        counters.execution_failed.fetch_add(1, Ordering::Relaxed);
    }
    answer_each_refused(publisher, &[correlation_id], counters, (error.code(), error.message()));
}
