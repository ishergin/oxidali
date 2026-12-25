use super::*;

pub const DALI_WORKER_REQUIRED_EVENTS: &[&str] = &[
    "DaliDiscoveryProgressEvent",
    "DaliDiscoveryScanReconciledEvent",
    "DaliAttributeReadOutcomesEvent",
    "DaliAttributesReadEvent",
    "DaliMemoryBankReadEvent",
    "DaliMemoryBankReadAbortedEvent",
    "DaliSceneRecalledEvent",
    "DaliSceneProgrammedEvent",
    "DaliGroupMembershipProgrammedEvent",
    "DaliTargetStateAppliedEvent",
    "DaliLevelTransitionAppliedEvent",
    "DaliStopFadeAppliedEvent",
    "DaliAddressingCompletedEvent",
    "DaliDeviceIdentifiedEvent",
    "DaliDeviceReplacedEvent",
    "DaliAttributesWrittenEvent",
    "OperationWorkerSignalEvent",
    "Dali103ScanProgressEvent",
    "Dali103ScanStartedEvent",
    "Dali103InstanceConfiguredEvent",
    "Dali103DeviceConfiguredEvent",
    "Dali103ManualConfigReadEvent",
    "Dali103ButtonReadEvent",
    "Dali103ButtonStatusReadEvent",
    "Dali103ControllersGroupAnsweredEvent",
    "Dali103ButtonSettingsChunkEvent",
    "Dali103ButtonSettingsReadEvent",
    "Dali103ButtonStatisticsReadEvent",
    "Dali103KeySavedEvent",
    "Dali103ButtonReplacedEvent",
    "Dali103ButtonReplaceAbandonedEvent",
    "Dali103ButtonResetEvent",
    "Dali105FirmwareStepEvent",
    "Dali105FirmwareBlockEvent",
];

pub(super) fn publish_event_typed(publisher: &BusPublisher, env: EventEnvelope) {
    let result = publisher.try_publish(BusChannel::Events, BusFrame::event(env));
    if result != PublishResult::Queued {
        log::warn!("DALI worker: event publish failed: {result:?}");
    }
}

pub(super) fn publish_event_required(
    publisher: &BusPublisher,
    env: EventEnvelope,
    counters: &DaliWorkerCounters,
    kind: PublishKind,
    label: &str,
) -> bool {
    debug_assert!(
        DALI_WORKER_REQUIRED_EVENTS.contains(&env.payload.variant_name()),
        "{} published on the required path is missing from DALI_WORKER_REQUIRED_EVENTS",
        env.payload.variant_name(),
    );
    let outcome = dali2rust_bus::publish_required(
        publisher,
        BusChannel::Events,
        BusFrame::event(env),
        &dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS,
        crate::runtime::required_publish::budget_ms(kind),
        label,
    );
    crate::runtime::required_publish::charge_ms(kind, outcome.slept_ms);
    if outcome.retries > 0 {
        counters
            .event_publish_retried
            .fetch_add(outcome.retries, Ordering::Relaxed);
    }
    if outcome.slept_ms > 0 {
        counters
            .event_publish_backoff_ms
            .fetch_add(outcome.slept_ms, Ordering::Relaxed);
    }
    if !outcome.queued {
        counters
            .event_publish_failed
            .fetch_add(1, Ordering::Relaxed);
    }
    outcome.queued
}

pub(super) fn publish_closing_fact_or_fail(
    publisher: &BusPublisher,
    env: EventEnvelope,
    counters: &DaliWorkerCounters,
    kind: PublishKind,
    label: &str,
) -> bool {
    let correlation_id = env.meta.correlation_id;
    let published = publish_event_required(publisher, env, counters, kind, label);
    if !published {
        counters.execution_failed.fetch_add(1, Ordering::Relaxed);
        emit_execution_failed(publisher, correlation_id, counters);
    }
    published
}

#[derive(Clone, Copy)]
pub(super) struct Answer<'a> {
    pub(super) correlation_id: u64,
    pub(super) riders: &'a [u64],
}

impl Answer<'_> {
    pub(super) fn failed(self, publisher: &BusPublisher, counters: &DaliWorkerCounters, error: (ErrorCode, &str)) {
        answer_each_failed(publisher, &[self.correlation_id], counters, error);
        answer_each_failed(publisher, self.riders, counters, error);
    }

    pub(super) fn refused(self, publisher: &BusPublisher, counters: &DaliWorkerCounters, error: (ErrorCode, &str)) {
        answer_each_refused(publisher, &[self.correlation_id], counters, error);
        answer_each_refused(publisher, self.riders, counters, error);
    }

    pub(super) fn ended_by(self, publisher: &BusPublisher, counters: &DaliWorkerCounters, error: SemanticDaliError) {
        let named = (error.code(), error.message());
        if error.is_held() {
            self.refused(publisher, counters, named);
        } else {
            self.failed(publisher, counters, named);
        }
    }
}

pub(super) fn count_failure(counters: &DaliWorkerCounters, error: SemanticDaliError) {
    if !error.is_held() {
        counters.execution_failed.fetch_add(1, Ordering::Relaxed);
    }
}

pub(super) fn answer_each_ok(publisher: &BusPublisher, correlations: &[u64], counters: &DaliWorkerCounters) {
    for &correlation_id in correlations {
        publish_confirmation_ok(publisher, correlation_id, counters);
    }
}

pub(super) fn answer_each_failed(
    publisher: &BusPublisher,
    correlations: &[u64],
    counters: &DaliWorkerCounters,
    error: (ErrorCode, &str),
) {
    let failed = u32::try_from(correlations.len()).unwrap_or(u32::MAX);
    counters.execution_failed.fetch_add(failed, Ordering::Relaxed);
    answer_each_refused(publisher, correlations, counters, error);
}

pub(super) fn answer_each_refused(
    publisher: &BusPublisher,
    correlations: &[u64],
    counters: &DaliWorkerCounters,
    (code, message): (ErrorCode, &str),
) {
    for &correlation_id in correlations {
        emit_execution_failed_with_product_error(publisher, correlation_id, counters, code, message);
    }
}

pub(super) fn count_lost_fact(counters: &DaliWorkerCounters) {
    counters.evidence_publish_failed.fetch_add(1, Ordering::Relaxed);
    counters.execution_failed.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn fail_operation_over_lost_fact(
    publisher: &BusPublisher,
    adapter_id: BusId,
    workflow: u64,
    origin: Origin,
    lost: &str,
    counters: &DaliWorkerCounters,
) {
    count_lost_fact(counters);
    publish_worker_failed(
        publisher,
        adapter_id,
        workflow,
        origin,
        ErrorCode::CommandsIngressOverload,
        lost,
        counters,
    );
}

pub(super) fn publish_confirmation_typed(
    publisher: &BusPublisher,
    env: ConfirmationEnvelope,
    counters: &DaliWorkerCounters,
) {
    let result = publisher.try_publish(BusChannel::Confirmations, BusFrame::confirmation(env));
    if result != dali2rust_bus::PublishResult::Queued {
        counters
            .confirmation_publish_failed
            .fetch_add(1, Ordering::Relaxed);
        log::warn!("DALI worker: confirmation publish failed: {result:?}");
    }
}

pub(super) fn publish_operation_worker_signal(
    publisher: &BusPublisher,
    adapter_id: BusId,
    workflow_correlation_id: u64,
    signal: OperationWorkerSignal,
    error: Option<(ErrorCode, &str)>,
    origin: Origin,
    counters: &DaliWorkerCounters,
) {
    let body = match signal {
        OperationWorkerSignal::WorkerStarted => {
            dali2rust_contracts::msg::OperationWorkerSignalEvent::started(workflow_correlation_id)
        }
        OperationWorkerSignal::WorkerSucceeded => {
            dali2rust_contracts::msg::OperationWorkerSignalEvent::succeeded(workflow_correlation_id)
        }
        OperationWorkerSignal::WorkerCancelled => {
            dali2rust_contracts::msg::OperationWorkerSignalEvent::cancelled(workflow_correlation_id)
        }
        OperationWorkerSignal::WorkerFailed => {
            let (code, message) = error.unwrap_or(EXECUTION_FAILED);
            dali2rust_contracts::msg::OperationWorkerSignalEvent::failed(
                workflow_correlation_id,
                code,
                message,
            )
        }
    };
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        workflow_correlation_id,
        adapter_id.0,
        Some(origin),
        body,
    );
    let kind = match signal {
        OperationWorkerSignal::WorkerStarted => PublishKind::Series,
        OperationWorkerSignal::WorkerSucceeded
        | OperationWorkerSignal::WorkerFailed
        | OperationWorkerSignal::WorkerCancelled => PublishKind::Singleton,
    };
    publish_event_required(publisher, ev, counters, kind, "operation-worker-signal");
}

pub(super) fn publish_worker_started(
    publisher: &BusPublisher,
    adapter_id: BusId,
    w: u64,
    origin: Origin,
    counters: &DaliWorkerCounters,
) {
    publish_operation_worker_signal(
        publisher,
        adapter_id,
        w,
        OperationWorkerSignal::WorkerStarted,
        None,
        origin,
        counters,
    );
}

pub(super) fn publish_worker_succeeded(
    publisher: &BusPublisher,
    adapter_id: BusId,
    w: u64,
    origin: Origin,
    counters: &DaliWorkerCounters,
) {
    publish_operation_worker_signal(
        publisher,
        adapter_id,
        w,
        OperationWorkerSignal::WorkerSucceeded,
        None,
        origin,
        counters,
    );
}

pub(super) fn publish_worker_failed(
    publisher: &BusPublisher,
    adapter_id: BusId,
    w: u64,
    origin: Origin,
    code: ErrorCode,
    message: &str,
    counters: &DaliWorkerCounters,
) {
    publish_operation_worker_signal(
        publisher,
        adapter_id,
        w,
        OperationWorkerSignal::WorkerFailed,
        Some((code, message)),
        origin,
        counters,
    );
}

pub(super) fn publish_confirmation_ok(
    publisher: &BusPublisher,
    correlation_id: u64,
    counters: &DaliWorkerCounters,
) {
    let env =
        build_confirmation_envelope(correlation_id, DeliveryStatus::Ok, 0, SOURCE_ID_UNSPECIFIED);
    publish_confirmation_typed(publisher, env, counters);
}

pub(super) const EXECUTION_FAILED: (ErrorCode, &str) = (ErrorCode::ExecutionFailed, "execution_failed");

pub(super) fn emit_execution_failed(
    publisher: &BusPublisher,
    correlation_id: u64,
    counters: &DaliWorkerCounters,
) {
    let ce = build_confirmation_envelope_with_product_error(
        correlation_id,
        DeliveryStatus::ExecutionFailed,
        0,
        SOURCE_ID_UNSPECIFIED,
        Some(EXECUTION_FAILED),
    );
    publish_confirmation_typed(publisher, ce, counters);
}

pub(super) fn emit_execution_failed_with_product_error(
    publisher: &BusPublisher,
    correlation_id: u64,
    counters: &DaliWorkerCounters,
    code: ErrorCode,
    message: &str,
) {
    let ce = build_confirmation_envelope_with_product_error(
        correlation_id,
        DeliveryStatus::ExecutionFailed,
        0,
        SOURCE_ID_UNSPECIFIED,
        Some((code, message)),
    );
    publish_confirmation_typed(publisher, ce, counters);
}
