use super::*;

use dali2rust_contracts::msg::{
    Dali105FirmwareBlockCommand, Dali105FirmwareBlockEvent, Dali105FirmwareStepCommand,
    Dali105FirmwareStepEvent, FirmwareBlockOutcome,
};
use dali2rust_domain::dali::dev105::{BLOCK_BYTES_MAX, BLOCK_NUMBER_MAX};

use super::button_status::end_with_cause;
use crate::runtime::executor::dev105::{run_step, transfer_block};

const FIRMWARE_FACT_LOST: &str = "firmware_event_lost";
const NO_FIRMWARE_BLOCK: &str = "no_firmware_block";

pub(super) fn handle_firmware_step(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    &Dali105FirmwareStepCommand { registry_adapter_id, step }: &Dali105FirmwareStepCommand,
) {
    let fact = run_step(controller, step)
        .map(|answer| Dali105FirmwareStepEvent { registry_adapter_id, step, answer }.into());
    end_step(env, correlation_id, origin, fact);
}

pub(super) fn handle_firmware_block(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    cmd: &Dali105FirmwareBlockCommand,
) {
    let &Dali105FirmwareBlockCommand { registry_adapter_id, block, .. } = cmd;
    let fact = send_stored_block(controller, env, cmd)
        .map(|outcome| Dali105FirmwareBlockEvent { registry_adapter_id, block, outcome }.into());
    end_step(env, correlation_id, origin, fact);
}

fn send_stored_block(
    controller: &mut impl DaliApplicationController,
    env: &WorkerEnv<'_>,
    cmd: &Dali105FirmwareBlockCommand,
) -> Result<FirmwareBlockOutcome, SemanticDaliError> {
    let mut stored = [0; BLOCK_BYTES_MAX];
    let bytes = Some(cmd.block)
        .filter(|&block| block <= BLOCK_NUMBER_MAX)
        .and_then(|block| env.firmware.read_block(cmd.registry_adapter_id, block, &mut stored))
        .and_then(|length| stored.get(..length))
        .ok_or(SemanticDaliError::Conflict(NO_FIRMWARE_BLOCK))?;
    transfer_block(controller, cmd.block, bytes, cmd.from_frame)
}

fn end_step(
    env: &WorkerEnv<'_>,
    correlation_id: u64,
    origin: Origin,
    fact: Result<dali2rust_contracts::msg::BusEventPayload, SemanticDaliError>,
) {
    let fact = match fact {
        Ok(fact) => fact,
        Err(error) => return end_with_cause(env.publisher, correlation_id, error, env.counters),
    };
    let ev = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        correlation_id,
        env.adapter_id.0,
        Some(origin),
        fact,
    );
    if !publish_event_required(env.publisher, ev, env.counters, PublishKind::Singleton, "device-firmware") {
        let lost = (ErrorCode::CommandsIngressOverload, FIRMWARE_FACT_LOST);
        answer_each_failed(env.publisher, &[correlation_id], env.counters, lost);
    }
}
