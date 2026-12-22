use dali2rust_button_link::store::millivolts;
use dali2rust_button_link::time::{reached, Micros};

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

const REGULATOR_READY_US: Micros = 40;
const REFERENCE_READY_US: Micros = 3_200;
const POLL_US: Micros = 100;
const CADENCE_US: Micros = 11_000;
const TIMEOUT_US: Micros = 5_500;
const RESET_US: Micros = TIMEOUT_US + 500;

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

#[derive(Debug)]
pub struct StoreAdc<R> {
    registers: R,
    pub due: Micros,
    start: Micros,
    moved: Micros,
    phase: Phase,
    rail: u32,
}

impl<R: Registers> StoreAdc<R> {
    pub const fn new(registers: R) -> Self {
        Self { registers, due: 0, start: 0, moved: 0, phase: Phase::Off, rail: 0 }
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Off
    }

    fn begin(&mut self, now: Micros) {
        let registers = self.registers;
        registers.enable(rcc::APB2ENR, rcc::ADC);
        registers.write(CFGR2, CLOCK_DIVIDED_BY_4);
        registers.write(SMPR, LONG_SAMPLE);
        registers.set(CR, REGULATOR);
        registers.set(CCR, LOW_FREQUENCY | REFERENCE_ON);
        self.phase = Phase::Calibrate;
        self.start = now;
        self.due = now.wrapping_add(REGULATOR_READY_US);
    }

    fn end(&mut self, now: Micros) {
        if self.registers.has(CR, START) {
            self.registers.set(CR, STOP);
        }
        self.phase = Phase::Stop;
        self.due = now.wrapping_add(POLL_US);
    }

    fn convert(&self, channel: u32) {
        self.registers.write(ISR, CONVERTED);
        self.registers.write(CHSELR, channel);
        self.registers.set(CR, START);
    }

    fn enable(&mut self) {
        if self.registers.has(CR, CALIBRATE) {
            return;
        }
        self.registers.write(ISR, READY);
        self.registers.set(CR, ENABLE);
        self.due = self.start.wrapping_add(REFERENCE_READY_US);
        self.phase = Phase::MeasureStore;
    }

    fn switch_off(&mut self, now: Micros) {
        let registers = self.registers;
        if now.wrapping_sub(self.moved) >= RESET_US {
            registers.set(rcc::APB2RSTR, rcc::ADC);
            registers.clear(rcc::APB2RSTR, rcc::ADC);
        }
        if registers.has(CR, START | CALIBRATE) {
            return;
        }
        if registers.has(CR, ENABLE) {
            registers.set(CR, DISABLE);
            return;
        }
        registers.clear(CCR, LOW_FREQUENCY | REFERENCE_ON);
        registers.clear(CR, REGULATOR);
        registers.clear(rcc::APB2ENR, rcc::ADC);
        self.phase = Phase::Off;
        self.due = self.start.wrapping_add(CADENCE_US);
    }

    #[inline(always)]
    fn finish(&mut self, now: Micros) -> u16 {
        let factory = self.registers.read(FACTORY_REFERENCE) & u32::from(u16::MAX);
        let mv = millivolts(self.rail, self.registers.read(DR), factory);
        self.end(now);
        mv
    }

    fn advance(&mut self, now: Micros) -> Option<u16> {
        let registers = self.registers;
        match self.phase {
            Phase::Off => self.begin(now),
            Phase::Calibrate => {
                registers.set(CR, CALIBRATE);
                self.phase = Phase::Enable;
            }
            Phase::Enable => self.enable(),
            Phase::MeasureStore if registers.has(ISR, READY) => {
                self.convert(STORE_CHANNEL);
                self.phase = Phase::MeasureReference;
            }
            Phase::MeasureReference if registers.has(ISR, CONVERTED) => {
                self.rail = registers.read(DR) & u32::from(u16::MAX);
                self.convert(REFERENCE_CHANNEL);
                self.phase = Phase::Result;
            }
            Phase::Result if registers.has(ISR, CONVERTED) => return Some(self.finish(now)),
            Phase::Stop => self.switch_off(now),
            _ => {}
        }
        None
    }

    pub fn service(&mut self, now: Micros) -> Option<u16> {
        if !reached(now, self.due) {
            return None;
        }
        self.due = now.wrapping_add(POLL_US);
        let phase = self.phase;
        let measured = self.advance(now);
        if self.phase != phase {
            self.moved = now;
        }
        let waits = !matches!(self.phase, Phase::Off | Phase::Stop);
        if measured.is_some() || !waits || now.wrapping_sub(self.moved) < TIMEOUT_US {
            return measured;
        }
        self.end(now);
        self.moved = now;
        Some(0)
    }
}
