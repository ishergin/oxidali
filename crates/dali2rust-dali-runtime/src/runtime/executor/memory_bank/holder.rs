use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, ForwardFrame24, Special103Command};
use dali2rust_domain::dali::net::address::DaliAddress;
use dali2rust_domain::dali::pres::special::SpecialCommand;
use dali2rust_domain::dali::pres::standard::StandardCommand;

use crate::runtime::executor::helpers::{
    map_transport_error, send_raw_query_once_response, send_special, send_standard_response,
    SemanticDaliError, READ_MEMORY_LOCATION_OPCODE,
};

// IEC 62386-102 §9.10
// IEC 62386-103 §9.10
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankHolder {
    Gear(DaliAddress),
    Device(Device103Address),
}

impl BankHolder {
    pub(super) fn stage_pointer(
        self,
        controller: &mut impl DaliApplicationController,
        bank: u8,
        offset: u8,
    ) -> Result<(), SemanticDaliError> {
        match self {
            Self::Gear(_) => {
                send_special(controller, SpecialCommand::Dtr1(bank))?;
                send_special(controller, SpecialCommand::Dtr0(offset))
            }
            Self::Device(_) => {
                exchange(controller, Special103Command::Dtr1.frame(bank), false)?;
                exchange(controller, Special103Command::Dtr0.frame(offset), false).map(|_| ())
            }
        }
    }

    pub(super) fn query_pointer(
        self,
        controller: &mut impl DaliApplicationController,
    ) -> Result<[DaliResponse; 2], SemanticDaliError> {
        match self {
            Self::Gear(address) => Ok([
                send_standard_response(controller, address, StandardCommand::QueryContentDtr1)?,
                send_standard_response(controller, address, StandardCommand::QueryContentDtr0)?,
            ]),
            Self::Device(address) => Ok([
                exchange(controller, Device103Command::QueryContentDtr1.frame(address), true)?,
                exchange(controller, Device103Command::QueryContentDtr0.frame(address), true)?,
            ]),
        }
    }

    // IEC 62386-103 §9.10.4
    pub(super) fn read_location(
        self,
        controller: &mut impl DaliApplicationController,
    ) -> Result<(DaliResponse, bool), SemanticDaliError> {
        match self {
            Self::Gear(address) => {
                send_raw_query_once_response(controller, address, READ_MEMORY_LOCATION_OPCODE)
            }
            Self::Device(address) => controller
                .send_frame24_once(Device103Command::ReadMemoryLocation.frame(address).as_bytes(), true)
                .map_err(|fault| map_transport_error(&fault)),
        }
    }
}

pub(super) fn exchange(
    controller: &mut impl DaliApplicationController,
    frame: ForwardFrame24,
    expects_backward: bool,
) -> Result<DaliResponse, SemanticDaliError> {
    controller
        .send_frame24(frame.as_bytes(), expects_backward)
        .map_err(|fault| map_transport_error(&fault))
}
