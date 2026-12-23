#![no_std]

pub mod adc;
pub mod crc;
pub mod eeprom;
pub mod flash;
pub mod identity;
pub mod reference;
pub mod registers;
pub mod tag_bus;

#[cfg(target_arch = "arm")]
pub mod mcu;
