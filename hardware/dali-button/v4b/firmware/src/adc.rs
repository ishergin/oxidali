use dali2rust_button_link::clock::SPAN_MAX;
use dali2rust_button_link::store::millivolts;
use dali2rust_button_link::time::Micros;

use crate::registers::{bit, rcc, Registers};

const ISR: u32 = 0x4001_2400;
const CR: u32 = ISR + 0x08;
const CFGR2: u32 = ISR + 0x10;
const SMPR: u32 = ISR + 0x14;
const CHSELR: u32 = ISR + 0x28;
const DR: u32 = ISR + 0x40;
const CCR: u32 = ISR + 0x308;
const FACTORY_REFERENCE: u32 = 0x1FF8_0078;

const READY: u32 = bit(0);
const CONVERTED: u32 = bit(2);
const ENABLE: u32 = bit(0);
const DISABLE: u32 = bit(1);
const START: u32 = bit(2);
const STOP: u32 = bit(4);
const REGULATOR: u32 = bit(28);
const CALIBRATE: u32 = bit(31);
const REFERENCE_ON: u32 = bit(22);
const LOW_FREQUENCY: u32 = bit(25);
const CLOCK_DIVIDED_BY_4: u32 = bit(31);
const LONG_SAMPLE: u32 = 7;
const STORE_CHANNEL: u32 = bit(2);
const REFERENCE_CHANNEL: u32 = bit(17);

pub const TICK_CYCLES: u32 = 32;
const REFERENCE_SPAN_US_BY_8: u32 = 15_625;

const REGULATOR_READY: u32 = ticks(40);
const REFERENCE_READY: u32 = ticks(3_200);
const POLL: u32 = ticks(160);
const CADENCE: u32 = ticks(10_200);
const TIMEOUT: u32 = ticks(5_500);
const RESET: u32 = TIMEOUT + ticks(500);

#[must_use]
pub const fn ticks(at_least: Micros) -> u32 {
    (at_least * SPAN_MAX * 8).div_ceil(REFERENCE_SPAN_US_BY_8 * TICK_CYCLES)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Off,
    Calibrate,
    Enable,
    MeasureStore,
    MeasureReference,
    Result,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Codes {
    pub sense: u16,
    pub reference: u16,
}

impl Codes {
    pub const NONE: Self = Self { sense: 0, reference: 0 };

    #[must_use]
    pub fn millivolts(self, factory: u32) -> u16 {
        millivolts(self.sense.into(), self.reference.into(), factory)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub wait: u32,
    pub measured: Option<Codes>,
}

pub fn factory_reference(registers: impl Registers) -> u32 {
    registers.read(FACTORY_REFERENCE) & u32::from(u16::MAX)
}

#[derive(Debug)]
pub struct StoreAdc<R> {
    registers: R,
    since_start: u32,
    in_phase: u32,
    phase: Phase,
    sense: u16,
}

impl<R: Registers> StoreAdc<R> {
    pub const fn new(registers: R) -> Self {
        Self { registers, since_start: 0, in_phase: 0, phase: Phase::Off, sense: 0 }
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Off
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.in_phase = 0;
    }

    fn begin(&mut self) -> u32 {
        let registers = self.registers;
        registers.enable(rcc::APB2ENR, rcc::ADC);
        registers.write(CFGR2, CLOCK_DIVIDED_BY_4);
        registers.write(SMPR, LONG_SAMPLE);
        registers.set(CR, REGULATOR);
        registers.set(CCR, LOW_FREQUENCY | REFERENCE_ON);
        self.since_start = 0;
        self.enter(Phase::Calibrate);
        REGULATOR_READY
    }

    fn calibrate(&mut self) -> u32 {
        self.registers.set(CR, CALIBRATE);
        self.enter(Phase::Enable);
        POLL
    }

    fn enable(&mut self) -> u32 {
        if self.registers.has(CR, CALIBRATE) {
            return POLL;
        }
        self.registers.write(ISR, READY);
        self.registers.set(CR, ENABLE);
        self.enter(Phase::MeasureStore);
        REFERENCE_READY.saturating_sub(self.since_start).max(POLL)
    }

    fn convert(&mut self, channel: u32, next: Phase) -> u32 {
        self.registers.write(ISR, CONVERTED);
        self.registers.write(CHSELR, channel);
        self.registers.set(CR, START);
        self.enter(next);
        POLL
    }

    fn end(&mut self) -> u32 {
        if self.registers.has(CR, START) {
            self.registers.set(CR, STOP);
        }
        self.enter(Phase::Stop);
        POLL
    }

    fn switch_off(&mut self) -> u32 {
        let registers = self.registers;
        if self.in_phase >= RESET {
            registers.set(rcc::APB2RSTR, rcc::ADC);
            registers.clear(rcc::APB2RSTR, rcc::ADC);
        }
        if registers.has(CR, START | CALIBRATE) {
            return POLL;
        }
        if registers.has(CR, ENABLE) {
            registers.set(CR, DISABLE);
            return POLL;
        }
        registers.clear(CCR, LOW_FREQUENCY | REFERENCE_ON);
        registers.clear(CR, REGULATOR);
        registers.clear(rcc::APB2ENR, rcc::ADC);
        self.enter(Phase::Off);
        CADENCE.saturating_sub(self.since_start).max(POLL)
    }

    fn finish(&mut self) -> Step {
        let codes = Codes { sense: self.sense, reference: self.registers.read(DR) as u16 };
        Step { wait: self.end(), measured: Some(codes) }
    }

    fn advance(&mut self) -> Step {
        let registers = self.registers;
        let wait = match self.phase {
            Phase::Off => self.begin(),
            Phase::Calibrate => self.calibrate(),
            Phase::Enable => self.enable(),
            Phase::MeasureStore if registers.has(ISR, READY) => {
                self.convert(STORE_CHANNEL, Phase::MeasureReference)
            }
            Phase::MeasureReference if registers.has(ISR, CONVERTED) => {
                self.sense = registers.read(DR) as u16;
                self.convert(REFERENCE_CHANNEL, Phase::Result)
            }
            Phase::Result if registers.has(ISR, CONVERTED) => return self.finish(),
            Phase::Stop => self.switch_off(),
            _ => POLL,
        };
        Step { wait, measured: None }
    }

    pub fn step(&mut self) -> Step {
        let mut step = self.advance();
        if self.in_phase >= TIMEOUT && self.phase != Phase::Stop {
            step = Step { wait: self.end(), measured: Some(Codes::NONE) };
        }
        self.since_start += step.wait;
        self.in_phase += step.wait;
        step
    }
}
