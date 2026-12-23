use std::cell::RefCell;
use std::collections::BTreeMap;

use dali2rust_button_link::io::Io;
use dali2rust_button_link::tag::{TagBus, Transfer, SYSTEM_AREA};
use db4b_firmware::registers::Registers;
use db4b_firmware::tag_bus::TagPort;

const PCLK_HZ: u64 = 4_194_304;
const NANOSECONDS: u64 = 1_000_000_000;
const RCC: u32 = 0x4002_1000;
const APB2ENR: u32 = RCC + 0x34;
const APB1ENR: u32 = RCC + 0x38;
const I2C_ENABLE: u32 = 0x0020_0000;
const GPIO_MODE: u32 = 0x5000_0400;
const GPIO_PULL: u32 = GPIO_MODE + 0x0C;
const GPIO_SET: u32 = GPIO_MODE + 0x18;
const GPIO_FUNCTION: u32 = GPIO_MODE + 0x20;
const SYSCFG_EXTICR2: u32 = 0x4001_000C;
const EXTI: u32 = 0x4001_0400;
const PENDING: u32 = EXTI + 0x14;
const I2C: u32 = 0x4000_5400;
const CONTROL_2: u32 = I2C + 0x04;
const TIMING: u32 = I2C + 0x10;
const STATUS: u32 = I2C + 0x18;
const CLEAR: u32 = I2C + 0x1C;
const RECEIVE: u32 = I2C + 0x24;
const TRANSMIT: u32 = I2C + 0x28;
const POWER_ON: u32 = 0x100;
const POWER_OFF: u32 = 0x0100_0000;

#[derive(Default)]
struct Chip {
    cells: RefCell<BTreeMap<u32, u32>>,
}

impl Chip {
    fn poke(&self, address: u32, value: u32) {
        self.cells.borrow_mut().insert(address, value);
    }

    fn peek(&self, address: u32) -> u32 {
        self.cells.borrow().get(&address).copied().unwrap_or(0)
    }
}

impl Registers for &Chip {
    fn read(self, address: u32) -> u32 {
        self.peek(address)
    }

    fn write(self, address: u32, value: u32) {
        let known = [RCC, GPIO_MODE, 0x4001_0000, EXTI, I2C];
        assert!(known.iter().any(|base| (*base..base + 0x60).contains(&address)), "{address:x}");
        self.poke(address, value);
    }

    fn alone<T>(self, work: impl FnOnce() -> T) -> T {
        work()
    }
}

fn started(chip: &Chip) -> TagPort<&Chip> {
    let port = TagPort::start(chip);
    chip.poke(PENDING, 0);
    port
}

fn scaled_ns(timing: u32, count: u32) -> u64 {
    (u64::from(timing >> 28) + 1) * (u64::from(count) + 1) * NANOSECONDS / PCLK_HZ
}

#[test]
fn the_tag_is_powered_with_its_bus_and_the_clock_meets_the_standard_mode() {
    let chip = Chip::default();
    chip.poke(GPIO_MODE, u32::MAX);
    chip.poke(GPIO_PULL, 0x5500_0C00);
    chip.poke(SYSCFG_EXTICR2, 0xFFFF);
    let mut port = TagPort::start(&chip);
    assert_eq!((chip.peek(GPIO_MODE), chip.peek(GPIO_PULL)), (0xFFFD_F3FF, 0x5500_0400));
    assert_eq!((chip.peek(GPIO_SET), chip.peek(GPIO_FUNCTION)), (POWER_OFF, 0x1100_0000));
    port.power(true);
    assert_eq!((chip.peek(GPIO_MODE), chip.peek(GPIO_SET)), (0xFFFD_A3FF, POWER_ON));
    assert!(chip.peek(APB1ENR) & I2C_ENABLE != 0 && chip.peek(I2C) == 1);
    let timing = chip.peek(TIMING);
    let (low, high) = (scaled_ns(timing, timing & 0xFF), scaled_ns(timing, timing >> 8 & 0xFF));
    assert!(low >= 4_700 && high >= 4_000 && scaled_ns(timing, timing >> 20 & 0x0F) >= 250);
    assert!((18_000..=21_000).contains(&(low + high)));
    assert_eq!((chip.peek(APB2ENR) & 1, chip.peek(SYSCFG_EXTICR2)), (0, 0xFF1F));
    assert_eq!([EXTI, EXTI + 4, EXTI + 8, EXTI + 0x0C].map(|at| chip.peek(at)), [0x20, 0, 0, 0x20]);
}

#[test]
fn an_arrival_is_latched_by_the_interrupt_or_by_the_look() {
    let chip = Chip::default();
    let mut port = started(&chip);
    assert!(!port.event() && chip.peek(PENDING) == 0);
    chip.poke(PENDING, 0x1_0020);
    assert!(port.event() && chip.peek(PENDING) == 0x20);
    chip.poke(PENDING, 0x1_0000);
    assert!(!port.event() && chip.peek(PENDING) == 0x1_0000);
    chip.poke(PENDING, 0xF000);
    port.arrival_irq();
    assert!(chip.peek(PENDING) == 0xF000 && !port.event());
    chip.poke(PENDING, 0xF020);
    port.arrival_irq();
    assert_eq!(chip.peek(PENDING), 0x20);
    chip.poke(PENDING, 0);
    port.arrival_irq();
    assert!(port.event() && !port.event());
    assert!(!started(&chip).event());
}

fn expect_octet(chip: &Chip, port: &mut TagPort<&Chip>, data: &mut [u8], octet: u8) {
    chip.poke(STATUS, 2);
    assert_eq!((port.step(data), chip.peek(TRANSMIT)), (Io::Busy, octet.into()));
}

fn step(chip: &Chip, port: &mut TagPort<&Chip>, data: &mut [u8], status: u32) -> Io {
    chip.poke(STATUS, status);
    port.step(data)
}

fn begin(chip: &Chip, port: &mut TagPort<&Chip>, address: u16, count: u8, read: bool) -> u32 {
    chip.poke(STATUS, 0);
    assert!(port.start(Transfer { address, count, read }));
    chip.peek(CONTROL_2)
}

#[test]
fn a_random_read_sends_the_address_and_turns_around() {
    let chip = Chip::default();
    let mut port = started(&chip);
    let mut value = [0];
    assert_eq!(begin(&chip, &mut port, 0x2002, 1, true), 0x0002_20A6);
    expect_octet(&chip, &mut port, &mut value, 0x20);
    expect_octet(&chip, &mut port, &mut value, 0x02);
    assert_eq!(step(&chip, &mut port, &mut value, 0x40), Io::Busy);
    assert_eq!(chip.peek(CONTROL_2), 0x0201_24A6);
    chip.poke(RECEIVE, 8);
    assert_eq!((step(&chip, &mut port, &mut value, 0x24), value), (Io::Done, [8]));
    assert_eq!(chip.peek(CLEAR), 0x20);
}

#[test]
fn a_write_sends_every_octet_and_a_refusal_ends_it() {
    let chip = Chip::default();
    let mut port = started(&chip);
    let mut bytes = [0xD1, 1];
    port.power(true);
    assert_eq!(begin(&chip, &mut port, 6, 2, false), 0x0204_20A6);
    for octet in [0, 6, 0xD1, 1] {
        expect_octet(&chip, &mut port, &mut bytes, octet);
    }
    assert_eq!(step(&chip, &mut port, &mut bytes, 0x20), Io::Done);
    begin(&chip, &mut port, 6, 2, false);
    assert_eq!((step(&chip, &mut port, &mut bytes, 0x30), chip.peek(CLEAR)), (Io::Failed, 0x30));
    begin(&chip, &mut port, 6, 2, false);
    assert_eq!(step(&chip, &mut port, &mut bytes, 0x20), Io::Failed);
    chip.poke(STATUS, 1 << 15);
    assert!(!port.start(Transfer { address: 0, count: 1, read: true }));
    port.cancel();
    assert_eq!(chip.peek(I2C), 1);
    port.power(false);
    assert!(chip.peek(I2C) == 0 && chip.peek(APB1ENR) & I2C_ENABLE == 0);
    assert_eq!(chip.peek(GPIO_SET), POWER_OFF);
}

#[test]
fn the_system_area_has_a_select_code_of_its_own() {
    let chip = Chip::default();
    let mut port = started(&chip);
    let mut value = [1];
    assert_eq!(begin(&chip, &mut port, SYSTEM_AREA | 0x000F, 1, false), 0x0203_20AE);
    for octet in [0, 0x0F, 1] {
        expect_octet(&chip, &mut port, &mut value, octet);
    }
    assert_eq!(step(&chip, &mut port, &mut value, 0x20), Io::Done);
    assert_eq!(begin(&chip, &mut port, SYSTEM_AREA | 0x0109, 1, true), 0x0002_20AE);
    expect_octet(&chip, &mut port, &mut value, 1);
    expect_octet(&chip, &mut port, &mut value, 9);
    assert_eq!(step(&chip, &mut port, &mut value, 0x40), Io::Busy);
    assert_eq!(chip.peek(CONTROL_2), 0x0201_24AE);
    chip.poke(RECEIVE, 7);
    assert_eq!((step(&chip, &mut port, &mut value, 0x24), value), (Io::Done, [7]));
}

#[test]
fn an_empty_transfer_asks_for_the_acknowledge_alone() {
    let chip = Chip::default();
    let mut port = started(&chip);
    assert_eq!(begin(&chip, &mut port, 0x2008, 0, false), 0x0200_20A6);
    assert_eq!(step(&chip, &mut port, &mut [], 0), Io::Busy);
    assert_eq!(step(&chip, &mut port, &mut [], 0x20), Io::Done);
    begin(&chip, &mut port, 0x2008, 0, false);
    assert_eq!(step(&chip, &mut port, &mut [], 0x10), Io::Failed);
}

#[test]
fn a_full_message_is_received_octet_by_octet() {
    let chip = Chip::default();
    let mut port = started(&chip);
    let mut bytes = [0; 149];
    begin(&chip, &mut port, 0x2008, 149, true);
    expect_octet(&chip, &mut port, &mut bytes, 0x20);
    expect_octet(&chip, &mut port, &mut bytes, 0x08);
    assert_eq!((step(&chip, &mut port, &mut bytes, 0x40), chip.peek(CONTROL_2)), (Io::Busy, 0x0295_24A6));
    for octet in 0..149 {
        chip.poke(RECEIVE, octet);
        assert_eq!(step(&chip, &mut port, &mut bytes, 4), Io::Busy);
    }
    assert_eq!(step(&chip, &mut port, &mut bytes, 0x20), Io::Done);
    assert!(bytes.iter().enumerate().all(|(at, octet)| usize::from(*octet) == at));
}
