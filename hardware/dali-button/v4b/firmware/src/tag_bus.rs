use dali2rust_button_link::io::Io;
use dali2rust_button_link::tag::{TagBus, Transfer, SYSTEM_AREA};

use crate::registers::{bit, exti, gpio, rcc, syscfg, Registers};

const CR1: u32 = 0x4000_5400;
const CR2: u32 = CR1 + 0x04;
const TIMINGR: u32 = CR1 + 0x10;
const ISR: u32 = CR1 + 0x18;
const ICR: u32 = CR1 + 0x1C;
const RXDR: u32 = CR1 + 0x24;
const TXDR: u32 = CR1 + 0x28;

const ENABLE: u32 = bit(0);
const TRANSMIT_READY: u32 = bit(1);
const RECEIVED: u32 = bit(2);
const REFUSED: u32 = bit(4);
const STOPPED: u32 = bit(5);
const COMPLETE: u32 = bit(6);
const BUS_ERROR: u32 = bit(8);
const ARBITRATION_LOST: u32 = bit(9);
const OVERRUN: u32 = bit(10);
const BUSY: u32 = bit(15);
const ERRORS: u32 = REFUSED | BUS_ERROR | ARBITRATION_LOST | OVERRUN;
const CLEARED: u32 = ERRORS | STOPPED;
const READ: u32 = bit(10);
const START: u32 = bit(13);
const AUTO_END: u32 = bit(25);
const COUNT_SHIFT: u32 = 16;
const USER_SELECT: u32 = 0x53 << 1;
const SYSTEM_SELECT: u32 = 0x57 << 1;
const TIMING: u32 = 1 << 28 | 4 << 20 | 17 << 8 | 21;
const ADDRESS_BYTES: u8 = 2;

const CLOCK: u32 = bit(6);
const DATA: u32 = bit(7);
const POWER: u32 = bit(8);
const POWER_OFF: u32 = POWER << gpio::RESET_SHIFT;
const BUS_MODES: u32 = 0x0F << 12;
const BUS_FUNCTION_MODES: u32 = 0x0A << 12;
const ARRIVAL_FIELD: u32 = 3 << 10;
const ARRIVAL_PULL_UP: u32 = 1 << 10;
const POWER_FIELD: u32 = 3 << 16;
const POWER_OUTPUT: u32 = 1 << 16;
const BUS_FUNCTION_FIELDS: u32 = 0xFF00_0000;
const BUS_FUNCTIONS: u32 = 0x1100_0000;
const ARRIVAL_PORT_FIELD: u32 = 0x0F << 4;
const ARRIVAL_PORT_B: u32 = 1 << 4;
const ARRIVAL_LINE: u32 = bit(5);

const NOTHING: Transfer = Transfer { address: 0, count: 0, read: false };

#[derive(Debug)]
pub struct TagPort<R> {
    registers: R,
    transfer: Transfer,
    sent: u8,
    received: u8,
    reading: bool,
    arrived: bool,
}

impl<R: Registers> TagPort<R> {
    pub fn start(registers: R) -> Self {
        registers.enable(rcc::IOPENR, rcc::GPIO_B);
        registers.write(gpio::B + gpio::SET, POWER_OFF);
        registers.change(gpio::B + gpio::OPEN_DRAIN, POWER, CLOCK | DATA);
        registers.clear(gpio::B + gpio::SPEED, BUS_MODES | POWER_FIELD);
        registers.change(gpio::B + gpio::PULL, ARRIVAL_FIELD | BUS_MODES | POWER_FIELD, ARRIVAL_PULL_UP);
        registers.change(gpio::B + gpio::FUNCTION_LOW, BUS_FUNCTION_FIELDS, BUS_FUNCTIONS);
        registers.change(gpio::B + gpio::MODE, POWER_FIELD | ARRIVAL_FIELD, BUS_MODES | POWER_OUTPUT);
        let port = Self { registers, transfer: NOTHING, sent: 0, received: 0, reading: false, arrived: false };
        port.latch_arrivals();
        port
    }

    fn latch_arrivals(&self) {
        let registers = self.registers;
        let clocks = registers.read(rcc::APB2ENR);
        registers.write(rcc::APB2ENR, clocks | rcc::SYSCFG);
        registers.read(rcc::APB2ENR);
        registers.change(syscfg::EXTICR2, ARRIVAL_PORT_FIELD, ARRIVAL_PORT_B);
        registers.read(syscfg::EXTICR2);
        registers.write(rcc::APB2ENR, clocks);
        registers.set(exti::IMR, ARRIVAL_LINE);
        registers.set(exti::FTSR, ARRIVAL_LINE);
        registers.write(exti::PR, ARRIVAL_LINE);
    }

    pub fn arrival_irq(&mut self) {
        if self.registers.has(exti::PR, ARRIVAL_LINE) {
            self.registers.write(exti::PR, ARRIVAL_LINE);
            self.arrived = true;
        }
    }

    fn enable_bus(&self) {
        let registers = self.registers;
        registers.enable(rcc::APB1ENR, rcc::I2C1);
        registers.clear(rcc::CCIPR, rcc::I2C1_SOURCE);
        registers.set(rcc::APB1RSTR, rcc::I2C1);
        registers.clear(rcc::APB1RSTR, rcc::I2C1);
        registers.write(TIMINGR, TIMING);
        registers.write(CR1, ENABLE);
    }

    fn begin(&self, count: u8, flags: u32) {
        let system = self.transfer.address & SYSTEM_AREA != 0;
        let select = if system { SYSTEM_SELECT } else { USER_SELECT };
        self.registers.write(CR2, select | u32::from(count) << COUNT_SHIFT | flags | START);
    }

    const fn octets_to_send(&self) -> u8 {
        match self.transfer {
            Transfer { count: 0, .. } => 0,
            Transfer { read: true, .. } => ADDRESS_BYTES,
            Transfer { count, .. } => ADDRESS_BYTES.wrapping_add(count),
        }
    }

    fn octet_to_send(&mut self, data: &[u8]) -> u8 {
        let [high, low] = (self.transfer.address & !SYSTEM_AREA).to_be_bytes();
        let octet = match self.sent {
            0 => high,
            1 => low,
            index => data.get(usize::from(index - ADDRESS_BYTES)).copied().unwrap_or_default(),
        };
        self.sent = self.sent.wrapping_add(1);
        octet
    }

    fn take_octet(&mut self, data: &mut [u8]) -> bool {
        let Some(octet) = data.get_mut(usize::from(self.received)).filter(|_| self.reading) else {
            return false;
        };
        *octet = self.registers.read(RXDR) as u8;
        self.received += 1;
        true
    }

    fn stopped(&self) -> Io {
        self.registers.write(ICR, STOPPED);
        let received = !self.transfer.read || self.received == self.transfer.count;
        if received && self.sent == self.octets_to_send() { Io::Done } else { Io::Failed }
    }
}

impl<R: Registers> TagBus for TagPort<R> {
    fn power(&mut self, on: bool) {
        let registers = self.registers;
        if on {
            registers.write(gpio::B + gpio::SET, POWER);
            registers.change(gpio::B + gpio::MODE, BUS_MODES, BUS_FUNCTION_MODES);
            self.enable_bus();
            return;
        }
        if registers.has(rcc::APB1ENR, rcc::I2C1) {
            registers.write(CR1, 0);
        }
        registers.set(gpio::B + gpio::MODE, BUS_MODES);
        registers.write(gpio::B + gpio::SET, POWER_OFF);
        registers.clear(rcc::APB1ENR, rcc::I2C1);
    }

    fn cancel(&mut self) {
        self.enable_bus();
    }

    fn start(&mut self, transfer: Transfer) -> bool {
        if self.registers.has(ISR, BUSY) || transfer.count > u8::MAX - ADDRESS_BYTES {
            return false;
        }
        self.transfer = transfer;
        self.sent = 0;
        self.received = 0;
        self.reading = false;
        self.registers.write(ICR, CLEARED);
        self.begin(self.octets_to_send(), if transfer.read { 0 } else { AUTO_END });
        true
    }

    fn step(&mut self, data: &mut [u8]) -> Io {
        let flags = self.registers.read(ISR);
        if flags & ERRORS != 0 {
            self.registers.write(ICR, flags & CLEARED);
            return Io::Failed;
        }
        if flags & RECEIVED != 0 && !self.take_octet(data) {
            return Io::Failed;
        }
        if flags & TRANSMIT_READY != 0 {
            let octet = self.octet_to_send(data);
            self.registers.write(TXDR, octet.into());
        }
        if flags & COMPLETE != 0 && self.transfer.read && !self.reading {
            self.reading = true;
            self.begin(self.transfer.count, READ | AUTO_END);
        }
        if flags & STOPPED == 0 { Io::Busy } else { self.stopped() }
    }

    fn event(&mut self) -> bool {
        self.arrival_irq();
        core::mem::take(&mut self.arrived)
    }
}
