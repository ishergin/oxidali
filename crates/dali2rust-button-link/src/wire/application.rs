use dali2rust_button_core::core::Core;
use dali2rust_button_core::frame::{Received, Reply};
use dali2rust_button_core::outbox::{Outcome, Transmit};
use dali2rust_button_core::statistics::LineCounts;

use crate::time::Micros;

pub trait Application {
    fn receive(&mut self, frame: &Received, line: impl FnOnce() -> LineCounts, entropy: u32) -> Reply;
    fn inputs(&mut self, now: Micros, pressed: u8);
    fn next(&mut self, now: Micros) -> Option<Transmit>;
    fn transmitted(&mut self, now: Micros, outcome: Outcome);
    fn reception_interrupted(&mut self);
    fn bus_down(&mut self);
    fn power_cycle(&mut self, now: Micros, entropy: u32);
}

impl Application for Core {
    fn receive(&mut self, frame: &Received, line: impl FnOnce() -> LineCounts, entropy: u32) -> Reply {
        Self::receive(self, frame, line, entropy)
    }

    fn inputs(&mut self, now: Micros, pressed: u8) {
        Self::inputs(self, now, pressed);
    }

    fn next(&mut self, now: Micros) -> Option<Transmit> {
        Self::next(self, now)
    }

    fn transmitted(&mut self, now: Micros, outcome: Outcome) {
        Self::transmitted(self, now, outcome);
    }

    fn reception_interrupted(&mut self) {
        Self::reception_interrupted(self);
    }

    fn bus_down(&mut self) {
        Self::bus_down(self);
    }

    fn power_cycle(&mut self, now: Micros, entropy: u32) {
        Self::power_cycle(self, now, entropy);
    }
}
