use std::cell::RefCell;
use std::collections::BTreeMap;

use db4b_firmware::adc::{factory_reference, Step, StoreAdc, TICK_CYCLES};
use db4b_firmware::registers::Registers;

const ISR: u32 = 0x4001_2400;
const CR: u32 = ISR + 0x08;
const CHSELR: u32 = ISR + 0x28;
const DR: u32 = ISR + 0x40;
const CCR: u32 = ISR + 0x308;
const APB2ENR: u32 = 0x4002_1034;
const ADC_CLOCK: u32 = 1 << 9;
const FACTORY_REFERENCE: u32 = 0x1FF8_0078;

const READY: u32 = 1;
const CONVERTED: u32 = 1 << 2;
const ENABLE: u32 = 1;
const DISABLE: u32 = 1 << 1;
const START: u32 = 1 << 2;
const STOP: u32 = 1 << 4;
const CALIBRATE: u32 = 1 << 31;
const STORE_CHANNEL: u32 = 1 << 2;

const TRIGGER_CYCLES: u32 = 17;
const HOLD_CYCLES: u32 = 642;
const RESULT_CYCLES: u32 = 59;
const FACTORY_CODE: u32 = 1650;
const US_PER_S: u64 = 1_000_000;

pub const NOMINAL_HZ: u32 = 4_194_304;

const fn micros(cycles: u32, clock_hz: u32) -> u32 {
    (cycles as u64 * US_PER_S).div_ceil(clock_hz as u64) as u32
}

struct State {
    clock_hz: u32,
    cells: BTreeMap<u32, u32>,
    now: u32,
    begun: u32,
    held: u32,
}

impl State {
    const fn at(clock_hz: u32) -> Self {
        Self { clock_hz, cells: BTreeMap::new(), now: 0, begun: 0, held: 0 }
    }
}

pub struct Converter {
    state: RefCell<State>,
}

pub struct Sampler<'a> {
    adc: StoreAdc<&'a Converter>,
    clock_hz: u32,
    factory: u32,
    pub due: u32,
}

impl<'a> Sampler<'a> {
    pub fn new(converter: &'a Converter) -> Self {
        let clock_hz = converter.state.borrow().clock_hz;
        Self { adc: StoreAdc::new(converter), clock_hz, factory: factory_reference(converter), due: 0 }
    }

    pub fn run(&mut self, now: u32, late: u32) -> Option<u16> {
        if now < self.due + late {
            return None;
        }
        let Step { wait, measured } = self.adc.step();
        self.due = now + micros(wait * TICK_CYCLES, self.clock_hz);
        measured.map(|codes| codes.millivolts(self.factory))
    }
}

impl State {
    fn cell(&mut self, address: u32) -> &mut u32 {
        self.cells.entry(address).or_default()
    }

    fn is_clocked(&mut self) -> bool {
        *self.cell(APB2ENR) & ADC_CLOCK != 0
    }

    fn is_asleep(&mut self, address: u32) -> bool {
        (ISR..=CCR).contains(&address) && !self.is_clocked()
    }

    fn convert(&mut self, spent: u32, sense: u32, reference: u32) {
        let hold = micros(TRIGGER_CYCLES + HOLD_CYCLES, self.clock_hz);
        if spent == hold {
            self.held = if *self.cell(CHSELR) == STORE_CHANNEL { sense } else { reference };
        }
        if spent >= hold + micros(RESULT_CYCLES, self.clock_hz) {
            *self.cell(DR) = self.held;
            *self.cell(CR) &= !START;
            *self.cell(ISR) |= CONVERTED;
        }
    }
}

impl Converter {
    pub const fn new(clock_hz: u32) -> Self {
        Self { state: RefCell::new(State::at(clock_hz)) }
    }

    #[allow(dead_code, reason = "the register tests build a fresh converter instead")]
    pub fn reset(&self) {
        let mut state = self.state.borrow_mut();
        *state = State::at(state.clock_hz);
    }

    pub fn run(&self, now: u32, sense: u32, reference: u32) {
        let mut state = self.state.borrow_mut();
        state.now = now;
        if !state.is_clocked() {
            return;
        }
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
        let mut state = self.state.borrow_mut();
        match address {
            FACTORY_REFERENCE => FACTORY_CODE,
            _ if state.is_asleep(address) => 0,
            _ => *state.cell(address),
        }
    }

    fn write(self, address: u32, value: u32) {
        let mut state = self.state.borrow_mut();
        if state.is_asleep(address) {
            return;
        }
        if address == CR && value & !*state.cell(CR) & START != 0 {
            state.begun = state.now;
        }
        let cell = state.cell(address);
        *cell = if address == ISR { *cell & !value } else { value };
    }

    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        work()
    }
}
