use super::cpu::CHIP;
use crate::registers::Registers;

const KEY: u32 = 0x4000_3000;
const PRESCALER: u32 = KEY + 0x04;
const STATUS: u32 = KEY + 0x0C;
const START: u32 = 0xCCCC;
const OPEN: u32 = 0x5555;
const REFRESH: u32 = 0xAAAA;
const DIVIDE_256: u32 = 6;
const UPDATE_POLLS: usize = 2_000;

pub fn refresh() {
    CHIP.write(KEY, REFRESH);
}

fn begin() {
    CHIP.write(KEY, START);
    CHIP.write(KEY, OPEN);
    CHIP.write(PRESCALER, DIVIDE_256);
}

pub fn start() {
    begin();
    refresh();
}

pub fn start_and_wait() {
    begin();
    for _ in 0..UPDATE_POLLS {
        if CHIP.read(STATUS) == 0 {
            break;
        }
    }
    refresh();
}
