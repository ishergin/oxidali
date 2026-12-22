use dali2rust_button_link::clock::{Reference, NOMINAL_SPAN};
use dali2rust_button_link::store::millivolts;
use dali2rust_button_link::time::{reached, sooner, Micros};

use super::cpu::CHIP;
use crate::registers::{bit, gpio, Registers};

const FIRST_SAMPLE_US: Micros = 8_000;
const REFERENCE_PERIOD_US: Micros = 1_000_000;
const STORE_PERIOD_US: Micros = 12_000;
const NOMINAL_SENSE: u32 = 900;
const DIPPED_SENSE: u32 = 660;
const REFERENCE_SAMPLE: u32 = 1_500;
const REFERENCE_FACTORY: u32 = 1_650;
const DIP_INPUT: u32 = bit(0);
const DIP_MODE: u32 = 3;

pub struct Sensors {
    store_due: Micros,
    dipped: bool,
    reference: Reference,
}

impl Sensors {
    pub fn start() -> Self {
        CHIP.clear(gpio::B + gpio::MODE, DIP_MODE);
        let reference = Reference { due: FIRST_SAMPLE_US, ..Reference::default() };
        Self { store_due: FIRST_SAMPLE_US, dipped: false, reference }
    }

    pub fn store(&mut self, now: Micros) -> Option<u16> {
        let dipped = CHIP.has(gpio::B + gpio::INPUT, DIP_INPUT);
        if dipped == self.dipped && !reached(now, self.store_due) {
            return None;
        }
        self.dipped = dipped;
        self.store_due = now.wrapping_add(STORE_PERIOD_US);
        let sense = if dipped { DIPPED_SENSE } else { NOMINAL_SENSE };
        Some(millivolts(sense, REFERENCE_SAMPLE, REFERENCE_FACTORY))
    }

    pub fn clock(&mut self, now: Micros) -> &Reference {
        if reached(now, self.reference.due) {
            self.reference.last = now;
            self.reference.span = NOMINAL_SPAN;
            self.reference.due = now.wrapping_add(REFERENCE_PERIOD_US);
        }
        self.reference.expire(now);
        &self.reference
    }

    pub fn hasten_store(&mut self, _: Micros, _: Micros) {}

    pub fn due(&self, now: Micros) -> Micros {
        sooner(now, self.store_due, self.reference.due)
    }
}

#[no_mangle]
pub extern "C" fn reference_irq() {}
