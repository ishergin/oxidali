use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome, FirmwareSessionAction,
};
use dali2rust_domain::dali::controller::{DaliApplicationController, Frame32Fault};
use dali2rust_domain::dali::dev105::{block_data_frame, block_data_frames, step_wire, ForwardFrame32};
use dali2rust_domain::dali::pres::DaliResponse;

use super::dev103::fault_to_error;
use crate::runtime::executor::helpers::dali_short_address;
use crate::runtime::executor::SemanticDaliError;

pub const TRANSPORT_UNSUPPORTED_32BIT: &str = "transport_unsupported_32bit";
pub const NO_SUCH_FRAME_OF_THE_BLOCK: &str = "no_such_frame_of_the_block";

pub fn run_step(
    controller: &mut impl DaliApplicationController,
    step: DeviceFirmwareStep,
) -> Result<DeviceFirmwareAnswer, SemanticDaliError> {
    if let DeviceFirmwareStep::Device { scope: DeviceCommandScope::Short(short), .. } = step {
        dali_short_address(short)?;
    }
    let wire = step_wire(step);
    let frame = wire.frame.as_bytes();
    let response = if wire.send_twice {
        controller.send_frame32_twice(frame, wire.expects_backward)
    } else {
        controller.send_frame32(frame, wire.expects_backward)
    };
    response.map(answer_of).map_err(fault32_to_error)
}

// IEC 62386-105 §9.6.2.2
pub fn transfer_block(
    controller: &mut impl DaliApplicationController,
    block: u32,
    bytes: &[u8],
    from_frame: u8,
) -> Result<FirmwareBlockOutcome, SemanticDaliError> {
    if usize::from(from_frame) > block_data_frames(bytes) {
        return Err(SemanticDaliError::Conflict(NO_SUCH_FRAME_OF_THE_BLOCK));
    }
    let mut next_frame = from_frame;
    match send_block(controller, block, bytes, &mut next_frame).and_then(|()| judge_block(controller)) {
        Err(error) if error.is_preempted() => Ok(FirmwareBlockOutcome::Paused { next_frame }),
        judged => judged,
    }
}

fn send_block(
    controller: &mut impl DaliApplicationController,
    block: u32,
    bytes: &[u8],
    next_frame: &mut u8,
) -> Result<(), SemanticDaliError> {
    if *next_frame == 0 {
        controller
            .send_frame32_twice(ForwardFrame32::begin_block(block).as_bytes(), false)
            .map_err(fault32_to_error)?;
    }
    while let Some(frame) = block_data_frame(bytes, usize::from(*next_frame)) {
        controller.send_frame32(frame.as_bytes(), false).map_err(fault32_to_error)?;
        *next_frame += 1;
    }
    Ok(())
}

fn judge_block(controller: &mut impl DaliApplicationController) -> Result<FirmwareBlockOutcome, SemanticDaliError> {
    if ask_session(controller, FirmwareSessionAction::QueryBlockFault)?.is_yes() {
        return Ok(FirmwareBlockOutcome::Faulty);
    }
    let running = ask_session(controller, FirmwareSessionAction::QueryRunning)?.is_yes();
    Ok(if running { FirmwareBlockOutcome::Accepted } else { FirmwareBlockOutcome::NobodyReceives })
}

fn ask_session(
    controller: &mut impl DaliApplicationController,
    action: FirmwareSessionAction,
) -> Result<DeviceFirmwareAnswer, SemanticDaliError> {
    run_step(controller, DeviceFirmwareStep::Session(action))
}

const fn answer_of(response: DaliResponse) -> DeviceFirmwareAnswer {
    match response {
        DaliResponse::NoAnswer => DeviceFirmwareAnswer::Silence,
        DaliResponse::Answer(value) => DeviceFirmwareAnswer::Value(value),
        DaliResponse::Violation => DeviceFirmwareAnswer::Garbled,
    }
}

fn fault32_to_error(fault: Frame32Fault) -> SemanticDaliError {
    match fault {
        Frame32Fault::Unsupported => SemanticDaliError::OperationFailed(TRANSPORT_UNSUPPORTED_32BIT),
        fault => fault_to_error(fault),
    }
}
