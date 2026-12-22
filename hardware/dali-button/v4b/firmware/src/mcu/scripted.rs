use dali2rust_button_link::clock::{Reference, NOMINAL_SPAN};
use dali2rust_button_link::time::{reached, Micros};

use super::cpu::CHIP;
use crate::adc::{ticks, Codes, Step};
use crate::registers::{bit, gpio, Registers};

const FIRST_SAMPLE_US: Micros = 8_000;
const REFERENCE_PERIOD_US: Micros = 1_000_000;
const LOOK: u32 = ticks(1_400);
const FIRST_LOOKS: u32 = 6;
const SAMPLE_LOOKS: u32 = 8;
const NOMINAL_SENSE: u16 = 900;
const DIPPED_SENSE: u16 = 660;
const REFERENCE_SAMPLE: u16 = 1_500;
const REFERENCE_FACTORY: u32 = 1_650;
const DIP_INPUT: u32 = bit(0);
const DIP_MODE: u32 = 3;

pub struct Store {
    looks: u32,
    dipped: bool,
}

pub const fn store() -> Store {
    Store { looks: FIRST_LOOKS, dipped: false }
}

impl Store {
    pub const fn is_idle(&self) -> bool {
        false
    }

    pub fn step(&mut self) -> Step {
        let dipped = CHIP.has(gpio::B + gpio::INPUT, DIP_INPUT);
        self.looks -= 1;
        if dipped == self.dipped && self.looks != 0 {
            return Step { wait: LOOK, measured: None };
        }
        self.dipped = dipped;
        self.looks = SAMPLE_LOOKS;
        let sense = if dipped { DIPPED_SENSE } else { NOMINAL_SENSE };
        Step { wait: LOOK, measured: Some(Codes { sense, reference: REFERENCE_SAMPLE }) }
    }
}

pub fn millivolts(codes: Codes) -> u16 {
    codes.millivolts(REFERENCE_FACTORY)
}

pub struct ClockSource(Reference);

impl ClockSource {
    pub fn start() -> Self {
        CHIP.clear(gpio::B + gpio::MODE, DIP_MODE);
        Self(Reference { due: FIRST_SAMPLE_US, ..Reference::default() })
    }

    pub fn measure(&mut self, now: Micros) -> &Reference {
        let reference = &mut self.0;
        if reached(now, reference.due) {
            reference.last = now;
            reference.span = NOMINAL_SPAN;
            reference.due = now.wrapping_add(REFERENCE_PERIOD_US);
        }
        reference.expire(now);
        reference
    }

    pub fn due(&self) -> Micros {
        self.0.due
    }
}

#[no_mangle]
pub extern "C" fn reference_irq() {}
