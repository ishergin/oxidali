pub trait Registers: Copy {
    fn read(self, address: u32) -> u32;
    fn write(self, address: u32, value: u32);
    fn alone<T>(self, work: impl FnOnce() -> T) -> T;

    #[inline(always)]
    fn set(self, address: u32, bits: u32) {
        self.change(address, 0, bits);
    }

    #[inline(always)]
    fn clear(self, address: u32, bits: u32) {
        self.change(address, bits, 0);
    }

    #[inline(always)]
    fn change(self, address: u32, mask: u32, value: u32) {
        self.alone(|| self.write(address, self.read(address) & !mask | value));
    }

    #[inline(always)]
    fn has(self, address: u32, bits: u32) -> bool {
        self.read(address) & bits != 0
    }

    #[inline(always)]
    fn enable(self, address: u32, bits: u32) {
        self.set(address, bits);
        self.read(address);
    }
}

#[must_use]
pub const fn bit(n: u32) -> u32 {
    1 << n
}

pub mod rcc {
    use super::bit;

    const BASE: u32 = 0x4002_1000;
    pub const CR: u32 = BASE;
    pub const ICSCR: u32 = BASE + 0x04;
    pub const APB2RSTR: u32 = BASE + 0x24;
    pub const APB1RSTR: u32 = BASE + 0x28;
    pub const IOPENR: u32 = BASE + 0x2C;
    pub const AHBENR: u32 = BASE + 0x30;
    pub const APB2ENR: u32 = BASE + 0x34;
    pub const APB1ENR: u32 = BASE + 0x38;
    pub const APB1SMENR: u32 = BASE + 0x48;
    pub const CCIPR: u32 = BASE + 0x4C;
    pub const CSR: u32 = BASE + 0x50;

    pub const MSI_READY: u32 = bit(9);
    pub const MSI_RANGE: u32 = 7 << 13;
    pub const MSI_4MHZ: u32 = 6 << 13;
    pub const MSI_2MHZ: u32 = 5 << 13;
    pub const GPIO_A: u32 = bit(0);
    pub const GPIO_B: u32 = bit(1);
    pub const CRC: u32 = bit(12);
    pub const SYSCFG: u32 = bit(0);
    pub const TIM21: u32 = bit(2);
    pub const ADC: u32 = bit(9);
    pub const TIM2: u32 = bit(0);
    pub const TIM3: u32 = bit(1);
    pub const TIM6: u32 = bit(4);
    pub const I2C1: u32 = bit(21);
    pub const PWR: u32 = bit(28);
    pub const I2C1_SOURCE: u32 = 3 << 12;
    pub const LSE_ON: u32 = bit(8);
    pub const LSE_READY: u32 = bit(9);
    pub const LSE_DRIVE_MEDIUM_HIGH: u32 = 2 << 11;
}

pub mod pwr {
    use super::bit;

    pub const CR: u32 = 0x4000_7000;
    pub const CSR: u32 = CR + 0x04;

    pub const VOLTAGE: u32 = 3 << 11;
    pub const VOLTAGE_RANGE_2: u32 = 2 << 11;
    pub const VOLTAGE_BUSY: u32 = bit(4);
    pub const BACKUP_ACCESS: u32 = bit(8);
}

pub mod gpio {
    pub const A: u32 = 0x5000_0000;
    pub const B: u32 = 0x5000_0400;
    pub const MODE: u32 = 0x00;
    pub const OPEN_DRAIN: u32 = 0x04;
    pub const SPEED: u32 = 0x08;
    pub const PULL: u32 = 0x0C;
    pub const INPUT: u32 = 0x10;
    pub const SET: u32 = 0x18;
    pub const FUNCTION_LOW: u32 = 0x20;

    pub const RESET_SHIFT: u32 = 16;
}

pub mod timer {
    use super::bit;

    pub const TIM2: u32 = 0x4000_0000;
    pub const TIM3: u32 = 0x4000_0400;
    pub const TIM6: u32 = 0x4000_1000;
    pub const TIM21: u32 = 0x4001_0800;
    pub const CR1: u32 = 0x00;
    pub const DIER: u32 = 0x0C;
    pub const SR: u32 = 0x10;
    pub const EGR: u32 = 0x14;
    pub const CCMR1: u32 = 0x18;
    pub const CCMR2: u32 = 0x1C;
    pub const CCER: u32 = 0x20;
    pub const CNT: u32 = 0x24;
    pub const PSC: u32 = 0x28;
    pub const ARR: u32 = 0x2C;
    pub const CCR1: u32 = 0x34;
    pub const CCR2: u32 = 0x38;
    pub const CCR3: u32 = 0x3C;
    pub const CCR4: u32 = 0x40;
    pub const OPTION: u32 = 0x50;

    pub const RUN: u32 = 1;
    pub const ONLY_OVERFLOWS: u32 = bit(2);
    pub const ONE_PULSE: u32 = bit(3);
    pub const LOAD: u32 = 1;
    pub const OVERFLOW: u32 = bit(0);
    pub const CHANNEL_1: u32 = bit(1);
    pub const CHANNEL_2: u32 = bit(2);
    pub const CHANNEL_3: u32 = bit(3);
    pub const CHANNEL_4: u32 = bit(4);
    pub const CHANNEL_1_OVERRUN: u32 = bit(9);
    pub const FULL_RANGE: u32 = u16::MAX as u32;
}

pub mod flash {
    use super::bit;

    const BASE: u32 = 0x4002_2000;
    pub const ACR: u32 = BASE;
    pub const PECR: u32 = BASE + 0x04;
    pub const PEKEYR: u32 = BASE + 0x0C;
    pub const PRGKEYR: u32 = BASE + 0x10;
    pub const SR: u32 = BASE + 0x18;
    pub const OPTR: u32 = BASE + 0x1C;

    pub const DATA_LOCK: u32 = bit(0);
    pub const PROGRAM_LOCK: u32 = bit(1);
    pub const OPTION_LOCK: u32 = bit(2);
    pub const PROGRAM: u32 = bit(3);
    pub const ERASE: u32 = bit(9);
    pub const HALF_PAGE: u32 = bit(10);
    pub const LOCKED: u32 = DATA_LOCK | PROGRAM_LOCK | OPTION_LOCK;
    pub const BUSY: u32 = bit(0);
    pub const FINISHED: u32 = bit(1);
    pub const ERRORS: u32 = bit(8) | bit(9) | bit(10) | bit(11) | bit(13) | bit(16) | bit(17);
    pub const DATA_KEYS: [u32; 2] = [0x89AB_CDEF, 0x0203_0405];
    pub const PROGRAM_KEYS: [u32; 2] = [0x8C9D_AEBF, 0x1314_1516];
}

pub mod syscfg {
    use super::bit;

    pub const CFGR1: u32 = 0x4001_0000;
    pub const EXTICR2: u32 = CFGR1 + 0x0C;
    pub const EXTICR4: u32 = CFGR1 + 0x14;

    pub const SECOND_BANK: u32 = bit(3);
}

pub mod exti {
    pub const IMR: u32 = 0x4001_0400;
    pub const RTSR: u32 = IMR + 0x08;
    pub const FTSR: u32 = IMR + 0x0C;
    pub const PR: u32 = IMR + 0x14;
}

pub mod system {
    use super::{bit, Registers};

    pub const NVIC_ISER: u32 = 0xE000_E100;
    pub const NVIC_ISPR: u32 = 0xE000_E200;
    pub const NVIC_ICPR: u32 = 0xE000_E280;
    pub const ICSR: u32 = 0xE000_ED04;
    pub const VTOR: u32 = 0xE000_ED08;
    pub const AIRCR: u32 = 0xE000_ED0C;
    pub const SHPR3: u32 = 0xE000_ED20;
    pub const PENDSV_SET: u32 = bit(28);
    pub const RESET_REQUEST: u32 = 0x05FA_0004;

    const NVIC_IPR: u32 = 0xE000_E400;
    const PRIORITY_SHIFT: u32 = 6;
    const PENDSV_SHIFT: u32 = 16;
    const FIELD_BITS: u32 = 8;
    const FIELDS: u32 = 4;

    #[derive(Clone, Copy)]
    #[repr(u32)]
    pub enum Priority {
        Edges,
        Sensors,
        Wire,
        Service,
    }

    pub fn set_priority(registers: impl Registers, irq: u32, priority: Priority) {
        let shift = irq % FIELDS * FIELD_BITS;
        let value = (priority as u32) << PRIORITY_SHIFT << shift;
        registers.change(NVIC_IPR + irq / FIELDS * 4, u32::from(u8::MAX) << shift, value);
    }

    pub fn set_pendsv_priority(registers: impl Registers, priority: Priority) {
        registers.write(SHPR3, (priority as u32) << PRIORITY_SHIFT << PENDSV_SHIFT);
    }
}
