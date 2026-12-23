use dali2rust_button_link::image::Checksum;

use crate::registers::{bit, rcc, Registers};

const DR: u32 = 0x4002_3000;
const CR: u32 = DR + 0x08;
const RESET: u32 = bit(0);
const REVERSE_INPUT_WORD: u32 = 3 << 5;
const REVERSE_OUTPUT: u32 = bit(7);

#[derive(Debug, Clone, Copy)]
pub struct CrcUnit<R>(pub R);

impl<R: Registers> Checksum for CrcUnit<R> {
    fn crc32(&mut self, first: &[u32], second: &[u32]) -> u32 {
        let registers = self.0;
        registers.enable(rcc::AHBENR, rcc::CRC);
        registers.write(CR, REVERSE_OUTPUT | REVERSE_INPUT_WORD | RESET);
        for part in [first, second] {
            for word in part {
                registers.write(DR, *word);
            }
        }
        let crc = !registers.read(DR);
        registers.clear(rcc::AHBENR, rcc::CRC);
        crc
    }
}
