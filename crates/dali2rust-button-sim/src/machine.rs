use dali2rust_button_core::core::Core;
use dali2rust_button_core::settings::KEYS;
use dali2rust_button_link::boot;
use dali2rust_button_link::image::{self, SoftwareCrc};
use dali2rust_button_link::io::Io;
use dali2rust_button_link::service::Machine;
use dali2rust_button_link::tag::{TagBus, Transfer};
use dali2rust_button_link::time::Micros;
use dali2rust_button_link::wire::Board;

use crate::chip::Chip;
use crate::image::Image;
use crate::tag::Tag;

pub struct SimMachine<'a> {
    pub chip: &'a mut Chip,
    pub board: &'a mut Board<Core>,
    pub now: Micros,
}

impl Machine for SimMachine<'_> {
    type Cells = Chip;
    type Flash = Chip;

    fn cells(&mut self) -> &mut Chip {
        self.chip
    }

    fn flash(&mut self) -> &mut Chip {
        self.chip
    }

    fn with_core<T>(&mut self, work: impl FnOnce(&mut Core) -> T) -> Option<T> {
        (!self.board.is_transmitting()).then(|| work(&mut self.board.application))
    }

    fn reserve_line(&mut self, now: Micros) -> bool {
        let permitted = self.board.line_free(now);
        self.board.persistence_busy |= permitted;
        permitted
    }

    fn release_line(&mut self) {
        self.board.persistence_busy = false;
    }

    fn has_heard(&self) -> bool {
        self.board.frames != 0 || self.board.heard_itself
    }

    fn light(&mut self, duty: [u8; KEYS]) {
        self.chip.lights = duty;
    }

    fn check_image(&mut self, pages: Option<u32>) -> Io {
        let intact = pages.is_some_and(|pages| {
            image::check(self.chip.other_slot(), pages, Image::HARDWARE, &mut SoftwareCrc).is_ok()
        });
        if intact { Io::Done } else { Io::Failed }
    }

    fn confirm(&mut self) -> bool {
        let running = self.chip.running_slot();
        boot::confirm(self.chip, running)
    }

    fn try_new_image(&mut self) -> bool {
        let running = self.chip.running_slot();
        boot::try_other(self.chip, running)
    }

    fn restart(&mut self) {
        self.chip.restart = true;
    }

    fn now(&self) -> Micros {
        self.now
    }
}

#[derive(Debug, Default)]
pub struct TagPort {
    pub tag: Option<Tag>,
    pub now: u64,
}

impl TagBus for TagPort {
    fn power(&mut self, on: bool) {
        self.tag.iter_mut().for_each(|tag| tag.power(on));
    }

    fn cancel(&mut self) {
        self.tag.iter_mut().for_each(Tag::cancel);
    }

    fn start(&mut self, transfer: Transfer) -> bool {
        self.tag.as_mut().is_none_or(|tag| tag.start(self.now, transfer))
    }

    fn step(&mut self, data: &mut [u8]) -> Io {
        self.tag.as_mut().map_or(Io::Failed, |tag| tag.step(self.now, data))
    }

    fn event(&mut self) -> bool {
        self.tag.as_mut().is_some_and(Tag::take_arrival)
    }
}
