use dali2rust_contracts::msg::{ButtonIdentity, ButtonPortMode, ButtonReadout};
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::{
    bears_mark, parse_identity, port_mode_from, settled, BankSpan, ButtonSerial, KnownButton, Occupant, RecordState, SettingsHeader,
    HEADER, IDENTITY, LAST_BANK, MARK, PORT_MODE, SETTINGS_BANK,
};
use dali2rust_domain::dali::dev103::Device103Address;

use super::memory_bank::{
    read_held_bank, BankHolder, MEMORY_LATCH_LOST, MEMORY_LOCATION_UNANSWERED, MEMORY_MISALIGNED,
    MEMORY_POINTER_UNCONFIRMED,
};
use crate::runtime::executor::SemanticDaliError;

pub(super) const RECORD_IN_CHANGE: &str = "button_record_in_change";
const READINGS_DISAGREE: SemanticDaliError = SemanticDaliError::OperationFailed(MEMORY_MISALIGNED);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVerdict {
    Button(ButtonReadout),
    NotAButton,
    Unsettled(&'static str),
}

pub fn recognise_buttons(
    controller: &mut impl DaliApplicationController,
    short_addresses: &[u8],
    known: &dyn Fn(u8) -> Option<KnownButton>,
    on_verdict: &mut dyn FnMut(u8, ButtonVerdict),
) -> Result<(), SemanticDaliError> {
    for short_address in short_addresses {
        let holder = BankHolder::Device(Device103Address::Short(*short_address));
        let verdict = match judge(controller, holder, known(*short_address)) {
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
    known: Option<KnownButton>,
) -> Result<ButtonVerdict, SemanticDaliError> {
    if lacks_the_settings(controller, holder)? && (known.is_none() || lacks_the_settings(controller, holder)?) {
        return Ok(ButtonVerdict::NotAButton);
    }
    let (identity, known_mode) = match occupant(controller, holder, known.map(|known| known.serial))? {
        None => return Ok(ButtonVerdict::NotAButton),
        Some(Occupant::Unread) => return Err(READINGS_DISAGREE),
        Some(Occupant::Same(identity)) => (identity, known.map(|known| known.port_mode)),
        Some(Occupant::Another(identity)) => (identity, None),
    };
    match read_header(controller, holder)? {
        [_, Some(header)] if header.state == RecordState::Applied => {
            let port_mode = read_port_mode(controller, holder, known_mode)?;
            Ok(ButtonVerdict::Button(ButtonReadout { identity, port_mode, generation: header.generation }))
        }
        [None, None] => Ok(ButtonVerdict::NotAButton),
        _ => Ok(ButtonVerdict::Unsettled(RECORD_IN_CHANGE)),
    }
}

fn lacks_the_settings(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<bool, SemanticDaliError> {
    Ok(read_span(controller, holder, LAST_BANK)?.iter().any(|last| *last < SETTINGS_BANK))
}

fn read_port_mode(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
    known: Option<Option<ButtonPortMode>>,
) -> Result<Option<ButtonPortMode>, SemanticDaliError> {
    let mut code = || Ok(read_span(controller, holder, PORT_MODE)?.first().copied());
    let first = code()?.ok_or(READINGS_DISAGREE)?;
    let judge = (|code: &u8| *code, |code| known == Some(port_mode_from(code)));
    settled(first, judge, code)?.believed().map(port_mode_from).ok_or(READINGS_DISAGREE)
}

pub fn answers_as(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
    serial: ButtonSerial,
) -> Result<bool, SemanticDaliError> {
    let found = occupant(controller, BankHolder::Device(Device103Address::Short(short_address)), Some(serial))?;
    Ok(matches!(found, Some(Occupant::Same(_))))
}

fn occupant(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
    known: Option<ButtonSerial>,
) -> Result<Option<Occupant<ButtonIdentity>>, SemanticDaliError> {
    let Some(first) = read_identity(controller, holder)? else { return Ok(None) };
    let judge = (|identity: &ButtonIdentity| identity.serial, |serial| known == Some(serial));
    settled(first, judge, || read_identity(controller, holder)).map(Some)
}

fn read_identity(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<Option<ButtonIdentity>, SemanticDaliError> {
    let identity = parse_identity(&read_span(controller, holder, IDENTITY)?);
    if identity.is_some() || !bears_mark(&read_span(controller, holder, MARK)?) {
        return Ok(identity);
    }
    Ok(parse_identity(&read_span(controller, holder, IDENTITY)?))
}

fn read_header(
    controller: &mut impl DaliApplicationController,
    holder: BankHolder,
) -> Result<[Option<SettingsHeader>; 2], SemanticDaliError> {
    let first = SettingsHeader::parse(&read_span(controller, holder, HEADER)?);
    if first.is_some_and(|header| header.state == RecordState::Applied) {
        return Ok([first; 2]);
    }
    Ok([first, SettingsHeader::parse(&read_span(controller, holder, HEADER)?)])
}

pub(super) fn read_span(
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
        None if read.bytes.len() == usize::from(span.length) => Ok(read.bytes),
        None => Err(SemanticDaliError::OperationFailed(MEMORY_LOCATION_UNANSWERED)),
    }
}
