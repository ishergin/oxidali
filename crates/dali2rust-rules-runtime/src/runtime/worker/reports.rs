use std::sync::atomic::Ordering;

use dali2rust_bus::{
    publish_or_drop, publish_required, BusChannel, BusFrame, BusId, BusPublisher, PublishResult,
    REQUIRED_PUBLISH_BACKOFF_MS, REQUIRED_PUBLISH_UNCAPPED,
};
use dali2rust_contracts::bus::{build_confirmation_envelope, build_confirmation_envelope_with_product_error, event_envelope};
use dali2rust_contracts::msg::{
    fixed_text_64, DeliveryStatus, ErrorCode, OperationWorkerSignalEvent, Origin, RulesActivationEvent, RulesChangedEvent,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_platform::liveness::LivenessBeat;

use super::RulesWorker;
use crate::runtime::engine::{ActivationOutcome, PartialReason};

impl RulesWorker {
    pub(super) fn publish_activation(
        &self,
        outcome: &ActivationOutcome,
        executed: u8,
        latency: u16,
    ) {
        let partial = outcome.partial.map_or(0, PartialReason::code);
        self.publish_activation_code(&outcome.rule, outcome.dry, executed, partial, latency);
    }

    pub(super) fn publish_activation_code(&self, rule: &str, dry: bool, executed: u8, partial: u8, latency: u16) {
        let ev = event_envelope(
            SOURCE_ID_UNSPECIFIED,
            CORRELATION_NONE,
            self.bus_id.0,
            Some(Origin::Rules),
            RulesActivationEvent {
                rule_name: fixed_text_64(rule),
                dry,
                effects: executed,
                partial,
                trigger_to_publish_ms: latency,
            },
        );
        if self
            .publisher
            .try_publish(BusChannel::Events, BusFrame::event(ev))
            == PublishResult::Queued
        {
            self.counters.activations_published.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(super) fn confirm(&self, correlation_id: u64, outcome: Result<(), (ErrorCode, &'static str)>) {
        if correlation_id == CORRELATION_NONE {
            return;
        }
        let envelope = match outcome {
            Ok(()) => build_confirmation_envelope(
                correlation_id,
                DeliveryStatus::Ok,
                0,
                SOURCE_ID_UNSPECIFIED,
            ),
            Err(error) => build_confirmation_envelope_with_product_error(
                correlation_id,
                DeliveryStatus::ExecutionFailed,
                0,
                SOURCE_ID_UNSPECIFIED,
                Some(error),
            ),
        };
        publish_or_drop(
            &self.publisher,
            BusChannel::Confirmations,
            BusFrame::confirmation(envelope),
            "rules-confirm",
        );
    }

    pub(super) fn store_engine_cells(&self) {
        self.engine_cells.store(&self.engine.counters());
        self.engine_cells.store_stats(self.engine.stat_counts());
    }

    pub(super) fn publish_changed(&self) {
        let doc = self.store.document();
        let ev = event_envelope(
            SOURCE_ID_UNSPECIFIED,
            CORRELATION_NONE,
            self.bus_id.0,
            Some(Origin::Api),
            RulesChangedEvent {
                revision: doc.revision,
                rule_count: doc
                    .compiled
                    .as_ref()
                    .map(|set| u8::try_from(set.rules.len()).unwrap_or(u8::MAX))
                    .unwrap_or(0),
                lang_id: doc.lang_id,
            },
        );
        let _ = self.publisher.try_publish(
            BusChannel::Events,
            BusFrame::event(ev),
        );
    }

    pub(super) fn signal(&self, correlation_id: u64, error: Option<&'static str>) {
        let signal = match error {
            None => OperationWorkerSignalEvent::succeeded(correlation_id),
            Some(message) => OperationWorkerSignalEvent::failed(
                correlation_id,
                error_code(message),
                message,
            ),
        };
        publish_signal(&self.publisher, self.bus_id, &self.liveness, Origin::Api, signal);
    }
}

fn error_code(message: &str) -> ErrorCode {
    match message {
        "rule_set_conflict" => ErrorCode::Conflict,
        _ => ErrorCode::OperationFailed,
    }
}

pub(crate) fn publish_signal(
    publisher: &BusPublisher,
    bus_id: BusId,
    liveness: &LivenessBeat,
    origin: Origin,
    signal: OperationWorkerSignalEvent,
) {
    let ev = event_envelope(
        SOURCE_ID_UNSPECIFIED,
        signal.workflow_correlation_id,
        bus_id.0,
        Some(origin),
        signal,
    );
    let _ = liveness.while_turning(|| {
        publish_required(
            publisher,
            BusChannel::Events,
            BusFrame::event(ev),
            &REQUIRED_PUBLISH_BACKOFF_MS,
            REQUIRED_PUBLISH_UNCAPPED,
            "rules-worker-signal",
        )
    });
}
