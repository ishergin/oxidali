use std::cell::RefCell;
use std::collections::BTreeMap;

use db4b_firmware::registers::Registers;

const ISR: u32 = 0x4001_2400;
const CR: u32 = ISR + 0x08;
const CHSELR: u32 = ISR + 0x28;
const DR: u32 = ISR + 0x40;
const FACTORY_REFERENCE: u32 = 0x1FF8_0078;

const READY: u32 = 1;
const CONVERTED: u32 = 1 << 2;
const ENABLE: u32 = 1;
const DISABLE: u32 = 1 << 1;
const START: u32 = 1 << 2;
const STOP: u32 = 1 << 4;
const CALIBRATE: u32 = 1 << 31;
const STORE_CHANNEL: u32 = 1 << 2;

const HOLD_US: u32 = 157;
const RESULT_US: u32 = 171;
const FACTORY_CODE: u32 = 1650;

#[derive(Default)]
struct State {
    cells: BTreeMap<u32, u32>,
    now: u32,
    begun: u32,
    held: u32,
}

#[derive(Default)]
pub struct Converter {
    state: RefCell<State>,
}

impl State {
    fn cell(&mut self, address: u32) -> &mut u32 {
        self.cells.entry(address).or_default()
    }

    fn convert(&mut self, spent: u32, sense: u32, reference: u32) {
        if spent == HOLD_US {
            self.held = if *self.cell(CHSELR) == STORE_CHANNEL { sense } else { reference };
        }
        if spent >= RESULT_US {
            *self.cell(DR) = self.held;
            *self.cell(CR) &= !START;
            *self.cell(ISR) |= CONVERTED;
        }
    }
}

impl Converter {
    #[allow(dead_code, reason = "the register tests build a fresh converter instead")]
    pub fn reset(&self) {
        *self.state.borrow_mut() = State::default();
    }

    pub fn run(&self, now: u32, sense: u32, reference: u32) {
        let mut state = self.state.borrow_mut();
        state.now = now;
        for (request, done) in [(STOP, STOP | START), (DISABLE, DISABLE | ENABLE), (CALIBRATE, CALIBRATE)] {
            if *state.cell(CR) & request != 0 {
                *state.cell(CR) &= !done;
            }
        }
        if *state.cell(CR) & ENABLE != 0 {
            *state.cell(ISR) |= READY;
        }
        if *state.cell(CR) & START != 0 {
            let spent = now - state.begun;
            state.convert(spent, sense, reference);
        }
    }
}

impl Registers for &Converter {
    fn read(self, address: u32) -> u32 {
        if address == FACTORY_REFERENCE { FACTORY_CODE } else { *self.state.borrow_mut().cell(address) }
    }

    fn write(self, address: u32, value: u32) {
        let mut state = self.state.borrow_mut();
        if address == CR && value & !*state.cell(CR) & START != 0 {
            state.begun = state.now;
        }
        let cell = state.cell(address);
        *cell = if address == ISR { *cell & !value } else { value };
    }
}
