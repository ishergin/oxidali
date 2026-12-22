use super::*;

use dali2rust_contracts::msg::{
    BusEventPayload, Dali103ArbitrationProbeCommand, Dali103ArbitrationProbedEvent, Dali103ControllersGroupAnsweredEvent,
};

pub(super) fn handle_arbitration_probe(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    adapter_id: BusId,
    correlation_id: u64,
    cmd: &Dali103ArbitrationProbeCommand,
    counters: &DaliWorkerCounters,
) {
    let verdict = match arbitration::probe_application_controller(controller, cmd.audience) {
        Ok(verdict) => verdict,
        Err(error) => return end_without_verdict(error, counters),
    };
    let registry_adapter_id = cmd.registry_adapter_id;
    let heard = |payload: BusEventPayload| event_from_the_probe(adapter_id, correlation_id, payload);
    if let Some(group) = verdict.confirmed_group {
        let answered = heard(Dali103ControllersGroupAnsweredEvent { registry_adapter_id, group }.into());
        publish_event_required(publisher, answered, counters, PublishKind::Series, "controllers-group");
    }
    let arbitration::ProbeVerdict { owned, outside_the_group, .. } = verdict;
    let probed = Dali103ArbitrationProbedEvent { registry_adapter_id, owned, outside_the_group };
    publish_event_typed(publisher, heard(probed.into()));
}

fn event_from_the_probe(adapter_id: BusId, correlation_id: u64, payload: BusEventPayload) -> EventEnvelope {
    dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        adapter_id.0,
        Some(Origin::Poller),
        payload,
    )
}

fn end_without_verdict(error: SemanticDaliError, counters: &DaliWorkerCounters) {
    if !error.held_as_preempted().is_preempted() {
        counters.arbitration_probe_failed.fetch_add(1, Ordering::Relaxed);
    }
}
