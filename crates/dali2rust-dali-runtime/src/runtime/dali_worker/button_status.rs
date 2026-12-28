use super::*;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use dali2rust_contracts::msg::{ButtonAnswer, Dali103ButtonStatusReadCommand, Dali103ButtonStatusReadEvent};
use dali2rust_domain::dali::dev103::bus_unit::IDENTIFY_MS;

use crate::runtime::executor::dev103_button_status::{left_for_after_the_identification, note_a_power_cycle, read_button_status};

const BUTTON_STATUS_LOST: &str = "button_status_event_lost";

#[derive(Default)]
pub(super) struct Identifications {
    begun: RefCell<BTreeMap<(u8, u8), Instant>>,
}

impl Identifications {
    pub(super) fn begins(&self, device: (u8, u8)) {
        self.begun.borrow_mut().insert(device, Instant::now());
    }

    fn goes_on(&self, device: (u8, u8)) -> bool {
        let mut begun = self.begun.borrow_mut();
        begun.retain(|_, at| at.elapsed() < Duration::from_millis(u64::from(IDENTIFY_MS)));
        begun.contains_key(&device)
    }
}

fn after_a_power_cycle(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    (registry_adapter_id, short_address): (u8, u8),
    answer: ButtonAnswer,
) -> ButtonAnswer {
    if env.identifications.goes_on((registry_adapter_id, short_address)) {
        return left_for_after_the_identification(answer);
    }
    note_a_power_cycle(controller, short_address, answer);
    answer
}

pub(super) fn handle_button_status_read(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    cmd: &Dali103ButtonStatusReadCommand,
) {
    let WorkerEnv { publisher, adapter_id, counters, .. } = *env;
    let read = match read_button_status(controller, cmd.short_address, cmd.find_controllers_group) {
        Ok(read) => read,
        Err(error) => return end_unanswered(publisher, correlation_id, error, counters),
    };
    let answer = after_a_power_cycle(controller, env, (cmd.registry_adapter_id, cmd.short_address), read.answer);
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(Origin::Poller),
        Dali103ButtonStatusReadEvent {
            registry_adapter_id: cmd.registry_adapter_id,
            short_address: cmd.short_address,
            answer,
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
