use dali2rust_button_link::io::Io;
use dali2rust_button_link::journal::{Bank, Eeprom, BANK_WORDS};

use crate::registers::flash::{
    BUSY, DATA_KEYS, DATA_LOCK, ERRORS, FINISHED, LOCKED, OPTION_LOCK, PECR, PEKEYR, PROGRAM_LOCK, SR,
};
use crate::registers::Registers;

const BANKS: [u32; 2] = [0x0808_0000, 0x0808_0C00];

const _: () = assert!(BANKS[0] + BANK_WORDS as u32 * 4 == BANKS[1]);

const fn address(bank: Bank, index: usize) -> u32 {
    BANKS[matches!(bank, Bank::Write) as usize] + index as u32 * 4
}

#[derive(Debug, Clone, Copy)]
pub struct DataEeprom<R>(pub R);

impl<R: Registers> DataEeprom<R> {
    fn unlock(self) -> bool {
        if self.0.has(PECR, DATA_LOCK) {
            for key in DATA_KEYS {
                self.0.write(PEKEYR, key);
            }
        }
        !self.0.has(PECR, DATA_LOCK)
    }
}

impl<R: Registers> Eeprom for DataEeprom<R> {
    fn is_ready(&self) -> bool {
        !self.0.has(SR, BUSY)
    }

    fn read(&self, bank: Bank, index: usize) -> u32 {
        self.0.read(address(bank, index))
    }

    fn begin(&mut self, index: usize, value: u32) -> bool {
        if index >= BANK_WORDS || self.0.has(SR, BUSY) || !self.unlock() {
            return false;
        }
        self.0.write(PECR, PROGRAM_LOCK | OPTION_LOCK);
        self.0.write(SR, ERRORS | FINISHED);
        self.0.write(address(Bank::Write, index), value);
        true
    }

    fn poll(&mut self) -> Io {
        let status = self.0.read(SR);
        if status & BUSY != 0 {
            return Io::Busy;
        }
        self.0.write(PECR, LOCKED);
        self.0.write(SR, ERRORS | FINISHED);
        if status & ERRORS == 0 { Io::Done } else { Io::Failed }
    }
}
