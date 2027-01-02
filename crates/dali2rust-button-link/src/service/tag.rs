use dali2rust_button_core::core::Core;
use dali2rust_button_core::update::Progress;

use super::{Machine, Power, Service};
use crate::journal::{Journals, Kind, Saving};
use crate::store;
use crate::tag::{Message, Opcode, Outcome, Tag, TagBus};
use crate::time::{sooner, Micros};
use crate::wire::TxState;

const STEPS_PER_PASS: usize = 4;
const STEP_US: Micros = 100;
const OFFER_RETRY_US: Micros = 1_000;

#[derive(Debug)]
pub struct TagService<B, const PROVISION: bool> {
    pub tag: Tag<B, PROVISION>,
    settings_storing: bool,
}

fn block_outcome(core: &mut Core, message: &Message) -> Outcome {
    if core.offer_block(message.number, message.bytes) {
        Outcome::Accepted
    } else if core.update.progress() == Progress::Storing {
        Outcome::Busy
    } else {
        Outcome::Refused
    }
}

fn progress_outcome(core: &Core) -> Outcome {
    match core.update.progress() {
        Progress::Receiving => Outcome::Accepted,
        Progress::Storing | Progress::Checking => Outcome::Busy,
        Progress::Ready => Outcome::Complete,
        Progress::None => Outcome::Refused,
    }
}

fn message_outcome(core: &mut Core, message: &Message) -> Outcome {
    match message.opcode {
        Opcode::SendBlock => block_outcome(core, message),
        Opcode::Query => progress_outcome(core),
        Opcode::Install if core.update.install() => Outcome::Accepted,
        Opcode::Install => Outcome::Refused,
    }
}

impl<B: TagBus, const PROVISION: bool> TagService<B, PROVISION> {
    pub const fn new(bus: B) -> Self {
        Self { tag: Tag::new(bus), settings_storing: false }
    }

    fn take_settings(&mut self, core: &mut Core, journals: &Journals, now: Micros) {
        let stored = journals.saving(Kind::Settings) == Saving::Stored;
        if let Some(settings) = self.tag.take_settings() {
            self.settings_storing = core.offer_settings(settings, now);
            if !self.settings_storing {
                self.tag.settings_outcome(false);
            } else if !stored {
                core.store_settings();
            }
        }
        if !self.settings_storing || core.unsaved().settings || journals.is_pending() {
            return;
        }
        self.settings_storing = false;
        self.tag.settings_outcome(stored);
    }

    fn take_offer(&mut self, core: &mut Core, journals: &Journals, now: Micros) {
        self.take_settings(core, journals, now);
        if let Some(message) = self.tag.take_message() {
            let outcome = message_outcome(core, &message);
            self.tag.message_outcome(outcome);
        }
    }

    fn step(&mut self, machine: &impl Machine, mut now: Micros) -> Micros {
        let mut due = self.tag.service(now);
        for _ in 1..STEPS_PER_PASS {
            if due.wrapping_sub(now) > STEP_US || !self.tag.is_pending() {
                break;
            }
            now = machine.now();
            due = self.tag.service(now);
        }
        due
    }

    fn withdraw(&mut self, now: Micros, next: Micros) -> Micros {
        if self.tag.is_pending() {
            self.tag.cancel_low_power(now);
        }
        if self.tag.is_pending() { sooner(now, next, self.tag.service(now)) } else { next }
    }

    fn serve(&mut self, service: &Service, machine: &mut impl Machine, power: &Power, next: Micros) -> Micros {
        let now = power.now;
        if !power.clock_ok || !store::is_ready(TxState::Idle, power.store_mv, power.age()) {
            return self.withdraw(now, next);
        }
        let next = sooner(now, next, self.tag.watch(now));
        if !self.tag.is_pending() {
            return next;
        }
        let due = self.step(machine, now);
        if !self.tag.offers() && !self.settings_storing {
            return sooner(now, next, due);
        }
        machine.with_core(|core| self.take_offer(core, &service.journals, now));
        sooner(now, next, now.wrapping_add(OFFER_RETRY_US))
    }

    pub fn run(
        &mut self, service: &mut Service, machine: &mut impl Machine, power: &Power, next: Micros,
    ) -> Micros {
        let next = self.serve(service, machine, power, next);
        service.visited = self.tag.is_pending();
        next
    }
}
