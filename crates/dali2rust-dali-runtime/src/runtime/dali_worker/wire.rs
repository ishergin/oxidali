use super::*;

use dali2rust_contracts::msg::DaliCommandPayload;

use dali2rust_domain::dali::controller::WireFault;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WireFailure {
    Invalid,
    Held(HoldCause),
    Failed,
}

impl WireFailure {
    fn of(error: &impl WireFault) -> Self {
        error.held().map_or(Self::Failed, Self::Held)
    }
}

#[derive(Clone, Copy)]
enum WireReading {
    Value(u8),
    Silent,
    Violation,
    Done,
}

fn reading(response: DaliResponse, expects_backward: bool) -> WireReading {
    match response {
        DaliResponse::Answer(value) => WireReading::Value(value),
        DaliResponse::Violation => WireReading::Violation,
        DaliResponse::NoAnswer if expects_backward => WireReading::Silent,
        DaliResponse::NoAnswer => WireReading::Done,
    }
}

pub(super) fn process_wire_payload(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    correlation_id: u64,
    pl: &DaliCommandPayload,
    counters: &DaliWorkerCounters,
) {
    let Some(reading) = run_wire_payload(controller, publisher, correlation_id, pl, counters) else {
        return;
    };

    publish_wire_payload_results(publisher, correlation_id, pl.wire_address, pl.command, reading, counters);
}

fn run_wire_payload(
    controller: &mut impl DaliApplicationController,
    publisher: &BusPublisher,
    correlation_id: u64,
    pl: &DaliCommandPayload,
    counters: &DaliWorkerCounters,
) -> Option<WireReading> {
    let result = if pl.raw_mode {
        process_raw_payload(
            controller,
            pl.wire_address,
            pl.command,
            pl.repeat_count,
            pl.raw_expects_backward,
        )
    } else {
        process_typed_payload(controller, pl.wire_address, pl.command, pl.repeat_count)
    };
    match result {
        Ok(res) => Some(res),
        Err(WireFailure::Held(cause)) => {
            answer_each_refused(publisher, &[correlation_id], counters, (ErrorCode::Conflict, cause.message()));
            None
        }
        Err(failure) => {
            if failure == WireFailure::Invalid {
                counters.invalid_command.fetch_add(1, Ordering::Relaxed);
            } else {
                counters.execution_failed.fetch_add(1, Ordering::Relaxed);
            }
            emit_execution_failed(publisher, correlation_id, counters);
            None
        }
    }
}

fn process_raw_payload(
    controller: &mut impl DaliApplicationController,
    wire_address: u8,
    command: u8,
    repeat_count: u8,
    raw_expects_backward: bool,
) -> Result<WireReading, WireFailure> {
    let frame = ForwardFrame::new(wire_address, command);
    let n = repeat_count.max(1);
    let answer = match n {
        2 => controller
            .send_raw_pair(frame, raw_expects_backward)
            .map(|(response, _)| response)
            .map_err(|error| WireFailure::of(&error))?,
        _ => controller
            .transaction(|controller| {
                let mut answer = DaliResponse::NoAnswer;
                for i in 0..n {
                    let expect = raw_expects_backward && i + 1 == n;
                    let response = controller.send_raw(frame, expect).map_err(|error| WireFailure::of(&error))?;
                    if !matches!(response, DaliResponse::NoAnswer) {
                        answer = response;
                    }
                }
                Ok(answer)
            })?,
    };
    if raw_expects_backward {
        Ok(reading(answer, true))
    } else {
        Ok(WireReading::Done)
    }
}

fn process_typed_payload(
    controller: &mut impl DaliApplicationController,
    wire_address: u8,
    command: u8,
    repeat_count: u8,
) -> Result<WireReading, WireFailure> {
    let cmd = dali_command_from_wire(wire_address, command, repeat_count)
        .map_err(|_| WireFailure::Invalid)?;

    let response = controller
        .with_wire_class(Some(command_priority(&cmd)), |c| c.send_command(&cmd))
        .map_err(|error| WireFailure::of(&error))?;
    Ok(reading(response, cmd.is_query()))
}

fn publish_wire_payload_results(
    publisher: &BusPublisher,
    correlation_id: u64,
    wire_address: u8,
    command: u8,
    reading: WireReading,
    counters: &DaliWorkerCounters,
) {
    publish_confirmation_typed(publisher, wire_confirmation(correlation_id, reading), counters);

    let ev = dali2rust_contracts::bus::event_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, Some(dali2rust_contracts::msg::Origin::Internal), dali2rust_contracts::msg::DaliEventPayload { wire_address, command, repeat_count: 1 });
    publish_event_typed(publisher, ev);
}

fn wire_confirmation(correlation_id: u64, reading: WireReading) -> ConfirmationEnvelope {
    let failed = DeliveryStatus::ExecutionFailed;
    match reading {
        WireReading::Value(value) => build_confirmation_envelope(correlation_id, DeliveryStatus::Ok, value, SOURCE_ID_UNSPECIFIED),
        WireReading::Done => build_confirmation_envelope(correlation_id, DeliveryStatus::Ok, 0, SOURCE_ID_UNSPECIFIED),
        WireReading::Silent => build_confirmation_envelope(correlation_id, failed, 0, SOURCE_ID_UNSPECIFIED),
        WireReading::Violation => build_confirmation_envelope_violation(correlation_id, failed, SOURCE_ID_UNSPECIFIED),
    }
}
