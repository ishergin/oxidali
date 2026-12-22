use core::sync::atomic::Ordering::Relaxed;

use dali2rust_button_link::service::Power;
use dali2rust_button_link::store;
use dali2rust_button_link::tag::{Password, Tag, TagResult, PASSWORD_BYTES};
use dali2rust_button_link::time::Micros;
use dali2rust_button_link::wire::TxState;

use super::cpu::{Chip, CHIP};
use super::STATUS;
use crate::identity::uid;
use crate::tag_bus::TagPort;

const SETTLE_US: Micros = 1_000_000;
const DIGITS: usize = PASSWORD_BYTES * 2;
const PASSWORD: Option<Password> = parse(option_env!("NFC_PASSWORD"));

#[derive(Default)]
pub struct Provision {
    stable: Option<Micros>,
    step: u8,
}

const fn digit(character: u8) -> u8 {
    match character {
        b'0'..=b'9' => character - b'0',
        b'a'..=b'f' => character - b'a' + 10,
        b'A'..=b'F' => character - b'A' + 10,
        _ => panic!("NFC_PASSWORD holds 16 hexadecimal digits"),
    }
}

const fn parse(text: Option<&str>) -> Option<Password> {
    let Some(text) = text else {
        return None;
    };
    let text = text.as_bytes();
    assert!(text.len() == DIGITS, "NFC_PASSWORD holds 16 hexadecimal digits");
    let mut password = [0; PASSWORD_BYTES];
    let mut at = 0;
    while at < DIGITS {
        password[at / 2] = password[at / 2] << 4 | digit(text[at]);
        at += 1;
    }
    Some(password)
}

impl Provision {
    fn request(&self, tag: &mut Tag<TagPort<Chip>, true>) -> bool {
        match (self.step, PASSWORD) {
            (0, _) => tag.request_device_info(uid(CHIP)),
            (1, Some(password)) => tag.result() == TagResult::Ok && tag.request_protection(password),
            _ => false,
        }
    }

    pub fn advance(&mut self, tag: &mut Tag<TagPort<Chip>, true>, power: &Power) {
        let age = power.now.wrapping_sub(power.store_at);
        if !power.clock_ok || !store::is_ready(TxState::Idle, power.store_mv, age) {
            self.stable = None;
            return;
        }
        let since = *self.stable.get_or_insert(power.now);
        if power.now.wrapping_sub(since) < SETTLE_US || tag.is_pending() || !self.request(tag) {
            return;
        }
        self.step += 1;
        STATUS.tag_requests.store(self.step.into(), Relaxed);
    }
}
