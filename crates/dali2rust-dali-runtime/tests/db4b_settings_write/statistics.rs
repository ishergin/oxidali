use dali2rust_contracts::msg::{ButtonCounters, Dali103ButtonStatisticsReadCommand};
use dali2rust_domain::dali::db4b::record::statistics::{STATISTICS_BANK, STATISTICS_FORMAT, STATISTICS_LAST};

use crate::*;

const COUNT: u64 = 30;
const IDENTITY_BANK: u8 = 0;
const UNLOCKED: u8 = 0xFF;
const NEVER: usize = usize::MAX;

impl Stack {
    fn counting(format: u8, counted: u32) -> Self {
        let stack = Self::scanned();
        stack.holds_counters(format, counted);
        stack
    }

    fn holds_counters(&self, format: u8, counted: u32) {
        let mut bank = vec![Some(STATISTICS_LAST), None, Some(UNLOCKED), Some(format)];
        bank.extend(counters(counted).iter().flat_map(|counter| counter.to_be_bytes()).map(Some));
        let line = self.transport.lock().expect("wire lock");
        line.later_banks.hold_memory_bank24(BUTTON, IDENTITY_BANK, vec![None, None, Some(STATISTICS_BANK)]);
        line.later_banks.hold_memory_bank24(BUTTON, STATISTICS_BANK, bank);
    }

    fn read_counters(&self) -> Result<(), String> {
        self.publish(COUNT, Dali103ButtonStatisticsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
        self.outcome(COUNT)
    }

    fn counters(&self) -> Option<ButtonCounters> {
        self.store.button_statistics(ADAPTER, BUTTON).and_then(|copy| copy.counters)
    }

    fn exchanges(&self) -> usize {
        self.transport.lock().expect("wire lock").exchanges
    }
}

fn counters(counted: u32) -> ButtonCounters {
    std::array::from_fn(|index| counted + index as u32)
}

#[test]
fn an_operator_in_the_middle_of_the_counters_ends_the_reading_and_the_old_ones_stay() {
    let stack = Stack::counting(STATISTICS_FORMAT, 100);
    stack.strike_at(Fault::OperatorArrives, NEVER);
    assert_eq!(stack.read_counters(), Ok(()));
    wait_until(|| stack.counters() == Some(counters(100)), WAIT);
    let whole = stack.exchanges();
    stack.holds_counters(STATISTICS_FORMAT, 200);
    stack.strike_at(Fault::OperatorArrives, whole / 2);
    assert_eq!(stack.read_counters(), Err("preempted".to_string()));
    assert!((whole / 2..whole).contains(&stack.exchanges()), "{} of {whole}", stack.exchanges());
    assert_eq!(stack.counters(), Some(counters(100)));
}

#[test]
fn another_button_at_the_address_gives_no_reading_and_the_old_one_goes() {
    let stack = Stack::scanned();
    assert_eq!(stack.read_counters(), Ok(()));
    wait_until(|| stack.store.button_statistics(ADAPTER, BUTTON).is_some(), WAIT);
    stack.answers_as(OTHER_SERIAL);
    assert_eq!(stack.read_counters(), Err("button_replaced".to_string()));
    let serial = || stack.store.input_device_button(ADAPTER, BUTTON).map(|button| button.identity.serial);
    wait_until(|| serial() == Some(OTHER_SERIAL), WAIT);
    assert_eq!(stack.store.button_statistics(ADAPTER, BUTTON), None);
}

#[test]
fn counters_of_an_unknown_format_end_the_operation_with_their_own_cause() {
    let stack = Stack::counting(STATISTICS_FORMAT + 1, 100);
    assert_eq!(stack.read_counters(), Err("button_statistics_unknown".to_string()));
    assert_eq!(stack.store.button_statistics(ADAPTER, BUTTON), None);
}
