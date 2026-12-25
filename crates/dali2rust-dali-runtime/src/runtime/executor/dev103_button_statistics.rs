use dali2rust_contracts::msg::ButtonCounters;
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::record::statistics::STATISTICS_FORMAT;
use dali2rust_domain::dali::db4b::{parse_counters, LAST_BANK, STATISTICS, STATISTICS_BANK, STATISTICS_HEAD};
use dali2rust_domain::dali::dev103::Device103Address;

use super::dev103_button::read_span;
use super::memory_bank::{BankHolder, MEMORY_LOCATION_UNANSWERED};
use crate::runtime::executor::SemanticDaliError;

pub const STATISTICS_UNKNOWN: &str = "button_statistics_unknown";

pub fn read_button_statistics(
    controller: &mut impl DaliApplicationController,
    short_address: u8,
) -> Result<Option<ButtonCounters>, SemanticDaliError> {
    let holder = BankHolder::Device(Device103Address::Short(short_address));
    if read_span(controller, holder, LAST_BANK)?.iter().all(|last| *last < STATISTICS_BANK) {
        return Ok(None);
    }
    let unanswered = SemanticDaliError::OperationFailed(MEMORY_LOCATION_UNANSWERED);
    match read_span(controller, holder, STATISTICS_HEAD)?.first() {
        Some(&STATISTICS_FORMAT) => {}
        Some(_) => return Err(SemanticDaliError::Conflict(STATISTICS_UNKNOWN)),
        None => return Err(unanswered),
    }
    parse_counters(&read_span(controller, holder, STATISTICS)?).map(Some).ok_or(unanswered)
}
