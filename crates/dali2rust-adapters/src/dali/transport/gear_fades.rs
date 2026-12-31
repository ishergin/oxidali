use std::collections::HashMap;

use dali2rust_platform::dali::TransferOutcome;

const CARRIES_A_COMMAND: u8 = 1;
const GROUPS_AND_ABOVE: u8 = 0x80;
const RATE_BITS: u8 = 0x0F;
const TIME_BITS: u8 = 0xF0;
const TIME_SHIFT: u32 = 4;
// IEC 62386-102 §11.4.12, §11.4.13, §11.4.14
const SET_FADE_TIME: u8 = 0x2E;
const SET_FADE_RATE: u8 = 0x2F;
const SET_EXTENDED_FADE_TIME: u8 = 0x30;
// IEC 62386-102 §11.5.23, §11.5.26
const QUERY_FADE_TIME_AND_RATE: u8 = 0xA5;
const QUERY_EXTENDED_FADE_TIME: u8 = 0xA8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GearFade {
    pub time_and_rate: u8,
    pub extended: Option<u8>,
    pub keeps_its_own: bool,
    pub is_silent: bool,
}

#[derive(Debug, Default)]
pub(super) struct GearFades {
    held: HashMap<u8, GearFade>,
    heard_once: Option<u16>,
}

impl GearFades {
    pub(super) fn hold(&mut self, short_address: u8, fade: GearFade) {
        self.held.insert(short_address, fade);
    }

    pub(super) fn of(&self, short_address: u8) -> Option<GearFade> {
        self.held.get(&short_address).copied()
    }

    pub(super) fn hear(&mut self, frame: u16, dtr0: u8) -> Option<TransferOutcome> {
        let again = self.heard_once.replace(frame) == Some(frame);
        let [address, opcode] = frame.to_be_bytes();
        if address & CARRIES_A_COMMAND == 0 || address >= GROUPS_AND_ABOVE {
            return None;
        }
        let gear = self.held.get_mut(&(address >> 1))?;
        let answer = match opcode {
            QUERY_FADE_TIME_AND_RATE => Some(gear.time_and_rate),
            QUERY_EXTENDED_FADE_TIME => gear.extended,
            SET_FADE_TIME..=SET_EXTENDED_FADE_TIME => {
                if again {
                    self.heard_once = None;
                    gear.store(opcode, dtr0);
                }
                None
            }
            _ => return None,
        };
        let told = answer.filter(|_| !gear.is_silent);
        Some(told.map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer))
    }
}

impl GearFade {
    fn store(&mut self, opcode: u8, dtr0: u8) {
        if self.keeps_its_own || self.is_silent {
            return;
        }
        match opcode {
            SET_FADE_TIME => self.time_and_rate = dtr0 << TIME_SHIFT | self.time_and_rate & RATE_BITS,
            SET_FADE_RATE => self.time_and_rate = self.time_and_rate & TIME_BITS | dtr0 & RATE_BITS,
            _ => self.extended = self.extended.map(|_| dtr0),
        }
    }
}
