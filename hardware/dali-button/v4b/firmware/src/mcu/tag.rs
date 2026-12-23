use core::sync::atomic::Ordering::Relaxed;

use dali2rust_button_link::service::tag::TagService;
use dali2rust_button_link::service::{Machine, Power, Service};
use dali2rust_button_link::time::Micros;

use super::cpu::{Chip, CHIP};
use super::STATUS;
use crate::tag_bus::TagPort;

const PROVISION: bool = cfg!(feature = "provision");

pub struct TagUnit {
    service: TagService<TagPort<Chip>, PROVISION>,
    #[cfg(feature = "provision")]
    provision: super::provision::Provision,
}

impl TagUnit {
    pub fn start() -> Self {
        Self {
            service: TagService::new(TagPort::start(CHIP)),
            #[cfg(feature = "provision")]
            provision: super::provision::Provision::default(),
        }
    }

    pub fn arrival(&mut self) {
        self.service.tag.bus_mut().arrival_irq();
    }

    pub fn run(
        &mut self, button: &mut Service, board: &mut impl Machine, power: &Power, next: Micros,
    ) -> Micros {
        #[cfg(feature = "provision")]
        self.provision.advance(&mut self.service.tag, power);
        let next = self.service.run(button, board, power, next);
        STATUS.tag_result.store(self.service.tag.result() as u32, Relaxed);
        next
    }
}
