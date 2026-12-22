use dali2rust_contracts::msg::ButtonReadout;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::{
    parse_identity, readout, BankSpan, RecordState, SettingsHeader, HEADER, IDENTITY, LAST_BANK, RECORD,
    SETTINGS_BANK,
};
use dali2rust_domain::dali::dev103::Device103Address;

use super::memory_bank::{
    read_held_bank, BankHolder, MEMORY_LATCH_LOST, MEMORY_LOCATION_UNANSWERED, MEMORY_MISALIGNED,
    MEMORY_POINTER_UNCONFIRMED,
};
use crate::runtime::executor::SemanticDaliError;

const RECORD_IN_CHANGE: &str = "button_record_in_change";
const RECORD_UNSOUND: &str = "button_record_unsound";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVerdict {
    Button(ButtonReadout),
    NotAButton,
    Unsettled(&'static str),
}

pub fn recognise_buttons(
    controller: &mut impl DaliApplicationController,
    short_addresses: &[u8],
    on_verdict: &mut dyn FnMut(u8, ButtonVerdict),
) -> Result<(), SemanticDaliError> {
    for short_address in short_addresses {
        let holder = BankHolder::Device(Device103Address::Short(*short_address));
        let verdict = match judge(controller, holder) {
            Err(error) if says_nothing_of_the_device(error) => ButtonVerdict::Unsettled(error.message()),
            judged => judged?,
        };
        on_verdict(*short_address, verdict);
    }
    Ok(())
}

fn says_nothing_of_the_device(error: SemanticDaliError) -> bool {
    let silent = [MEMORY_POINTER_UNCONFIRMED, MEMORY_LOCATION_UNANSWERED, MEMORY_LATCH_LOST];
    disturbed(error) || silent.contains(&error.message())
}

fn disturbed(error: SemanticDaliError) -> bool {
    error.is_bus_contended() || error.message() == MEMORY_MISALIGNED
}

fn judge(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<ButtonVerdict, SemanticDaliError> {
    let last_bank = read_span(controller, holder, LAST_BANK)?;
    if last_bank.iter().any(|last| *last < SETTINGS_BANK) {
        return Ok(ButtonVerdict::NotAButton);
    }
    let Some(header) = read_header(controller, holder)? else {
        return Ok(ButtonVerdict::NotAButton);
    };
    let record = read_span(controller, holder, RECORD)?;
    if !header.vouches_for(&record) {
        let applied = header.state == RecordState::Applied;
        return Ok(ButtonVerdict::Unsettled(if applied { RECORD_UNSOUND } else { RECORD_IN_CHANGE }));
    }
    let identity = parse_identity(&read_span(controller, holder, IDENTITY)?);
    let button = identity.and_then(|identity| readout(identity, &header, &record));
    Ok(button.map_or(ButtonVerdict::Unsettled(RECORD_UNSOUND), ButtonVerdict::Button))
}

fn read_header(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<Option<SettingsHeader>, SemanticDaliError> {
    let header = SettingsHeader::parse(&read_span(controller, holder, HEADER)?);
    if header.is_some() {
        return Ok(header);
    }
    Ok(SettingsHeader::parse(&read_span(controller, holder, HEADER)?))
}

fn read_span(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
    span: BankSpan,
) -> Result<Vec<u8>, SemanticDaliError> {
    match read_span_once(controller, holder, span) {
        Err(error) if disturbed(error) => read_span_once(controller, holder, span),
        read => read,
    }
}

fn read_span_once(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
    span: BankSpan,
) -> Result<Vec<u8>, SemanticDaliError> {
    let read = read_held_bank(controller, holder, span.bank, (span.start, span.length));
    match read.error {
        Some(error) => Err(error),
        None if read.bytes.len() == usize::from(span.length) || shows_no_bank(span, &read.bytes) => Ok(read.bytes),
        None => Err(SemanticDaliError::OperationFailed(MEMORY_LOCATION_UNANSWERED)),
    }
}

// IEC 62386-103 §9.10.4
fn shows_no_bank(span: BankSpan, bytes: &[u8]) -> bool {
    span.start == 0 && bytes.is_empty()
}
