use dali2rust_button_link::clock;
use dali2rust_button_link::time::Micros;

use super::cpu::{Chip, CHIP};
use crate::adc::{factory_reference, Codes, StoreAdc};
use crate::reference::{Captures, Reference};

pub type Store = StoreAdc<Chip>;

static CAPTURES: Captures = Captures::new();

pub const fn store() -> Store {
    StoreAdc::new(CHIP)
}

pub fn millivolts(codes: Codes) -> u16 {
    codes.millivolts(factory_reference(CHIP))
}

pub struct ClockSource(Reference<Chip>);

impl ClockSource {
    pub fn start() -> Self {
        Self(Reference::start(CHIP, &CAPTURES))
    }

    pub fn measure(&mut self, now: Micros) -> &clock::Reference {
        self.0.service(now);
        &self.0.measured
    }

    pub fn due(&self) -> Micros {
        self.0.measured.due
    }
}

#[no_mangle]
pub extern "C" fn reference_irq() {
    CAPTURES.capture(CHIP);
}
