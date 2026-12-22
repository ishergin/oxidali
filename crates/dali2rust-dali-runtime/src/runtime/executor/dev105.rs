use dali2rust_contracts::msg::{
    DeviceCommandScope, DeviceFirmwareAnswer, DeviceFirmwareStep, FirmwareBlockOutcome, FirmwarePauseCause,
    FirmwareSessionAction,
};
use dali2rust_domain::dali::controller::{DaliApplicationController, Frame32Fault};
use dali2rust_domain::dali::dev105::{block_data_frame, block_data_frames, step_wire, ForwardFrame32};
use dali2rust_domain::dali::frame::HoldCause;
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
    send_step(controller, step).map(answer_of).map_err(fault32_to_error)
}

fn send_step(
    controller: &mut impl DaliApplicationController,
    step: DeviceFirmwareStep,
) -> Result<DaliResponse, Frame32Fault> {
    let wire = step_wire(step);
    let frame = wire.frame.as_bytes();
    if wire.send_twice {
        controller.send_frame32_twice(frame, wire.expects_backward)
    } else {
        controller.send_frame32(frame, wire.expects_backward)
    }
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
    let judged = send_block(controller, block, bytes, &mut next_frame).and_then(|()| judge_block(controller));
    judged.or_else(|fault| {
        let cause = pause_cause(fault).ok_or_else(|| fault32_to_error(fault))?;
        Ok(FirmwareBlockOutcome::Paused { next_frame, cause })
    })
}

const fn pause_cause(fault: Frame32Fault) -> Option<FirmwarePauseCause> {
    match fault {
        Frame32Fault::Preempted => Some(FirmwarePauseCause::Preempted),
        Frame32Fault::Held(HoldCause::Passive) => Some(FirmwarePauseCause::Passive),
        Frame32Fault::Held(HoldCause::Quiescent) => Some(FirmwarePauseCause::Quiescent),
        Frame32Fault::Contended(_) => Some(FirmwarePauseCause::Contended),
        Frame32Fault::Unsupported | Frame32Fault::Transport => None,
    }
}

fn send_block(
    controller: &mut impl DaliApplicationController,
    block: u32,
    bytes: &[u8],
    next_frame: &mut u8,
) -> Result<(), Frame32Fault> {
    if *next_frame == 0 {
        controller.send_frame32_twice(ForwardFrame32::begin_block(block).as_bytes(), false)?;
    }
    while let Some(frame) = block_data_frame(bytes, usize::from(*next_frame)) {
        controller.send_frame32(frame.as_bytes(), false)?;
        *next_frame += 1;
    }
    Ok(())
}

fn judge_block(controller: &mut impl DaliApplicationController) -> Result<FirmwareBlockOutcome, Frame32Fault> {
    if ask_session(controller, FirmwareSessionAction::QueryBlockFault)?.is_yes() {
        return Ok(FirmwareBlockOutcome::Faulty);
    }
    let running = ask_session(controller, FirmwareSessionAction::QueryRunning)?.is_yes();
    Ok(if running { FirmwareBlockOutcome::Accepted } else { FirmwareBlockOutcome::NobodyReceives })
}

fn ask_session(
    controller: &mut impl DaliApplicationController,
    action: FirmwareSessionAction,
) -> Result<DaliResponse, Frame32Fault> {
    send_step(controller, DeviceFirmwareStep::Session(action))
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
