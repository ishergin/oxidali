use dali2rust_button_link::clock;
use dali2rust_button_link::time::{sooner, Micros};

use super::cpu::{Chip, CHIP};
use crate::adc::StoreAdc;
use crate::reference::{Captures, Reference};

static CAPTURES: Captures = Captures::new();

pub struct Sensors {
    store: StoreAdc<Chip>,
    reference: Reference<Chip>,
}

impl Sensors {
    pub fn start() -> Self {
        Self { store: StoreAdc::new(CHIP), reference: Reference::start(CHIP, &CAPTURES) }
    }

    pub fn store(&mut self, now: Micros) -> Option<u16> {
        self.store.service(now)
    }

    pub fn clock(&mut self, now: Micros) -> &clock::Reference {
        self.reference.service(now);
        &self.reference.measured
    }

    pub fn hasten_store(&mut self, now: Micros, latest: Micros) {
        if self.store.is_idle() {
            self.store.due = sooner(now, self.store.due, latest);
        }
    }

    pub fn due(&self, now: Micros) -> Micros {
        sooner(now, self.store.due, self.reference.measured.due)
    }
}

#[no_mangle]
pub extern "C" fn reference_irq() {
    CAPTURES.capture(CHIP);
}
