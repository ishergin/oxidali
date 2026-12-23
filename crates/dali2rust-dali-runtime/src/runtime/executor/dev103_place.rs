use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::ButtonSerial;
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, ShortAddressOperand};
use dali2rust_domain::dali::pres::DaliResponse;

use super::dev103::{send, send_twice, stage_dtr0};
use super::dev103_button::read_serial;
use super::helpers::VERIFY_FAILED_MESSAGE;
use crate::runtime::executor::SemanticDaliError;

pub const OLD_BUTTON_ANSWERS: &str = "button_still_answers";
pub const RESET_UNPROVED: &str = "button_reset_unproved";

const SILENCES_OF_A_GONE_BUTTON: u8 = 3;
const RESET_SETTLE_MS: u64 = 300;

pub fn holds_the_address_already(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    newcomer: ButtonSerial,
) -> Result<bool, SemanticDaliError> {
    let query = Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(short_address));
    for _ in 0..SILENCES_OF_A_GONE_BUTTON {
        if send(controller, query, true)? != DaliResponse::NoAnswer {
            let found = read_serial(controller, short_address)?;
            return if found == Some(newcomer) { Ok(true) } else { Err(SemanticDaliError::Conflict(OLD_BUTTON_ANSWERS)) };
        }
    }
    Ok(false)
}

// IEC 62386-103 §11.5.4
pub fn move_button(
    controller: &mut impl DaliApplicationController,
    from: u8,
    to: u8,
    serial: ButtonSerial,
) -> Result<(), SemanticDaliError> {
    let operand = ShortAddressOperand::new(to).ok_or(SemanticDaliError::OperationFailed("invalid_request"))?;
    let address = Device103Address::Short(from);
    controller.unit(|c| {
        stage_dtr0(c, address, operand.as_byte())?;
        send_twice(c, Device103Command::SetShortAddress.frame(address))
    })?;
    match read_serial(controller, to)? {
        Some(found) if found == serial => Ok(()),
        _ => Err(SemanticDaliError::OperationFailed(VERIFY_FAILED_MESSAGE)),
    }
}

// IEC 62386-103 §9.11.1
pub fn reset_device_verified(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
) -> Result<(), SemanticDaliError> {
    let address = Device103Address::Short(short_address);
    send_twice(controller, Device103Command::Reset.frame(address))?;
    // sleep-ok: documented protocol wait (RESET settling), not a poll
    std::thread::sleep(std::time::Duration::from_millis(RESET_SETTLE_MS));
    let proved = send(controller, Device103Command::QueryResetState.frame(address), true)?.is_yes();
    if proved { Ok(()) } else { Err(SemanticDaliError::OperationFailed(RESET_UNPROVED)) }
}
