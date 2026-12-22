use std::cell::RefCell;
use std::collections::BTreeMap;

use db4b_firmware::reference::{Captures, Reference};
use db4b_firmware::registers::timer::{CCR1, CHANNEL_1, CR1, DIER, RUN, SR, TIM21};
use db4b_firmware::registers::{rcc, Registers};

const CAPTURE_US: u32 = 244;
const CAPTURE_TICKS: u32 = 1_024;
const SPAN: u32 = 8_192;
const LONGEST_HOLD_US: u32 = 7_000;
const PASS_US: u32 = 100;
const RUN_US: u32 = 20_000;

static CAPTURES: Captures = Captures::new();

#[derive(Default)]
struct Chip(RefCell<BTreeMap<u32, u32>>);

impl Registers for &Chip {
    fn read(self, address: u32) -> u32 {
        self.0.borrow().get(&address).copied().unwrap_or(0)
    }

    fn write(self, address: u32, value: u32) {
        self.0.borrow_mut().insert(address, value);
    }

    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        work()
    }
}

impl Chip {
    fn capture(&self, count: u32) {
        if !self.has(TIM21 + CR1, RUN) || !self.has(TIM21 + DIER, CHANNEL_1) {
            return;
        }
        self.write(TIM21 + SR, CHANNEL_1);
        self.write(TIM21 + CCR1, count * CAPTURE_TICKS);
        CAPTURES.capture(self);
    }
}

#[test]
fn a_measurement_that_the_wire_held_back_at_its_start_still_ends_with_every_capture() {
    for hold in (0..=LONGEST_HOLD_US).step_by(PASS_US as usize) {
        let chip = Chip::default();
        chip.write(rcc::CSR, rcc::LSE_READY);
        let mut reference = Reference::start(&chip, &CAPTURES);
        reference.service(0);
        for now in hold..RUN_US {
            if (now - hold) % CAPTURE_US == 0 {
                chip.capture((now - hold) / CAPTURE_US);
            }
            if now % PASS_US == 0 {
                reference.service(now);
            }
        }
        assert_eq!(reference.measured.span, SPAN, "held for {hold} us");
    }
}
