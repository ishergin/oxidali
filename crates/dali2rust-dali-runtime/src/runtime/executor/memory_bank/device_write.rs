use dali2rust_domain::dali::commands::DaliResponse;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, Special103Command};

use super::holder::exchange;
use super::{pointer_proof, BankHolder, PointerProof, BANK_ARM_RETRIES};
use crate::runtime::executor::dev103::verify_readback;
use crate::runtime::executor::helpers::{map_transport_error, SemanticDaliError};

// IEC 62386-101 §9.2
pub const DEVICE_UNIT_BYTES: usize = 3;

// IEC 62386-103 §9.10.5
pub fn write_device_bank(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
    place: (u8, u8),
    bytes: &[u8],
) -> Result<(), SemanticDaliError> {
    debug_assert!(bytes.len() <= DEVICE_UNIT_BYTES, "a longer unit outlives the transaction budget");
    let mut proof = PointerProof::Unanswered;
    for _ in 0..=BANK_ARM_RETRIES {
        match controller.unit(|c| arm_and_write(c, address, place, bytes))? {
            Ok(echoes) => return confirm(&echoes, bytes),
            Err(other) => proof = other,
        }
    }
    Err(proof.failure())
}

fn arm_and_write(
    controller: &mut impl DaliApplicationController,
    address: Device103Address,
    (bank, location): (u8, u8),
    bytes: &[u8],
) -> Result<Result<Vec<DaliResponse>, PointerProof>, SemanticDaliError> {
    let holder = BankHolder::Device(address);
    holder.stage_pointer(controller, bank, location)?;
    match pointer_proof(controller, holder, bank, (location, false))? {
        PointerProof::Held => {}
        other => return Ok(Err(other)),
    }
    let enable = Device103Command::EnableWriteMemory.frame(address);
    controller.send_frame24_twice(enable.as_bytes()).map_err(|fault| map_transport_error(&fault))?;
    let write = |byte: &u8| exchange(controller, Special103Command::WriteMemoryLocation.frame(*byte), true);
    bytes.iter().map(write).collect::<Result<_, _>>().map(Ok)
}

fn confirm(echoes: &[DaliResponse], bytes: &[u8]) -> Result<(), SemanticDaliError> {
    let mut pairs = echoes.iter().zip(bytes);
    pairs.try_for_each(|(echo, byte)| verify_readback(*echo, |value| value == *byte).map(|_| ()))
}
