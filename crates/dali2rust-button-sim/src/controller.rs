use crate::bus::Bus;
use crate::line::{Heard, Speaker, STOP_US};

const SETTLE_US: u64 = 14_000;
const REPLY_END_US: u64 = 12_400;
const POLL_US: u64 = 500;
const IDLE_TIMEOUT_US: u64 = 1_000_000;
const SEND_ATTEMPTS: usize = 10;
const SEARCH_BITS: u32 = 24;
const RANDOM_TIME_US: u64 = 100_000;
const DEVICE: u8 = 0xFE;
const SPECIAL: u8 = 0xC1;
const UNLOCK: u8 = 0x55;
const LOCK_AT: u8 = 0x02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    None,
    Byte(u8),
    Violation,
}

impl Bus {
    fn wait_idle(&mut self, quiet_us: u64) -> bool {
        let limit = self.now + IDLE_TIMEOUT_US;
        while self.idle_since().is_none_or(|since| self.now < since + quiet_us) {
            if self.now >= limit {
                return false;
            }
            self.run_for(POLL_US);
        }
        true
    }

    pub fn finish_capture(&mut self) -> bool {
        self.wait_idle(STOP_US + 1)
    }

    pub fn send(&mut self, data: u32, bits: u8) -> Heard {
        for _ in 0..SEND_ATTEMPTS {
            assert!(self.wait_idle(SETTLE_US), "the simulated line stayed busy before {data:#x}");
            let now = self.now;
            let end = self.source(Speaker::Controller).frame(now, data, bits);
            self.run_until(end + STOP_US + 1);
            assert!(self.finish_capture(), "the simulated line stayed busy during {data:#x}");
            if let Some(heard) = self.heard.last().filter(|h| h.start == now && h.frame == Some((data, bits))) {
                return heard.clone();
            }
        }
        panic!("the bus never let {data:#x} through");
    }

    pub fn query(&mut self, data: u32, bits: u8) -> Answer {
        let sent = self.send(data, bits);
        let before = self.heard.len();
        self.run_until(sent.end + REPLY_END_US);
        if !self.finish_capture() {
            return Answer::Violation;
        }
        match self.heard.get(before) {
            None => Answer::None,
            Some(Heard { frame: Some((byte, 8)), .. }) => Answer::Byte(*byte as u8),
            _ => Answer::Violation,
        }
    }

    pub fn send_twice(&mut self, data: u32, bits: u8) -> Answer {
        self.send(data, bits);
        self.query(data, bits)
    }

    pub fn command(&mut self, bytes: [u8; 3]) -> Answer {
        self.query(device_frame(bytes), 24)
    }

    pub fn command_twice(&mut self, bytes: [u8; 3]) -> Answer {
        self.send_twice(device_frame(bytes), 24)
    }

    pub fn set_dtr(&mut self, register: u8, value: u8) {
        self.command([SPECIAL, 0x30 + register, value]);
    }

    pub fn device_query(&mut self, address: u8, opcode: u8) -> Answer {
        self.command([address << 1 | 1, DEVICE, opcode])
    }

    pub fn read_bank(&mut self, address: u8, bank: u8, from: u8, count: usize) -> Vec<Answer> {
        self.set_dtr(1, bank);
        self.set_dtr(0, from);
        (0..count).map(|_| self.device_query(address, 0x3C)).collect()
    }

    pub fn write_bank(&mut self, address: u8, bank: u8, from: u8, bytes: &[u8]) -> Vec<Answer> {
        self.set_dtr(1, bank);
        self.set_dtr(0, from);
        self.command_twice([address << 1 | 1, DEVICE, 0x15]);
        bytes.iter().map(|&byte| self.command([SPECIAL, 0x20, byte])).collect()
    }

    pub fn unlock_bank(&mut self, address: u8, bank: u8) {
        self.write_bank(address, bank, LOCK_AT, &[UNLOCK]);
    }

    pub fn commission(&mut self, first: u8) -> Vec<u8> {
        self.command_twice([SPECIAL, 0x01, 0x7F]);
        self.command_twice([SPECIAL, 0x02, 0x00]);
        self.run_for(RANDOM_TIME_US);
        let mut assigned = Vec::new();
        while self.compare(u32::MAX >> 8) != Answer::None {
            let random = self.lowest_random();
            let address = first + assigned.len() as u8;
            self.compare(random);
            self.command([SPECIAL, 0x08, address]);
            assert_eq!(self.command([SPECIAL, 0x09, address]), Answer::Byte(0xFF), "the address is verified");
            self.command([SPECIAL, 0x04, 0x00]);
            assigned.push(address);
        }
        self.command([SPECIAL, 0x00, 0x00]);
        assigned
    }

    fn compare(&mut self, search: u32) -> Answer {
        for (register, byte) in (0x05..).zip(&search.to_be_bytes()[1..]) {
            self.command([SPECIAL, register, *byte]);
        }
        self.command([SPECIAL, 0x03, 0x00])
    }

    fn lowest_random(&mut self) -> u32 {
        (0..SEARCH_BITS).rev().fold(u32::MAX >> 8, |search, bit| {
            let below = search & !(1 << bit);
            if self.compare(below) == Answer::None { search } else { below }
        })
    }
}

#[must_use]
pub const fn device_frame(bytes: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]])
}

const UPDATE: u8 = 0xFB;
const SESSION_ADDRESS: u8 = 0xBF;
const BEGIN_BLOCK: u8 = 0xCB;
const BLOCK_DATA: u8 = 0xBD;
const TRANSFER_READY_US: u64 = 500_000;
const RESTART_US: u64 = 5_000_000;

impl Bus {
    fn update_command(&mut self, address: u8, opcode: u8, twice: bool) -> Answer {
        let data = u32::from_be_bytes([address, UPDATE, opcode, 0]);
        if twice { self.send_twice(data, 32) } else { self.query(data, 32) }
    }

    pub fn start_transfer(&mut self, address: u8) -> Answer {
        let answer = self.update_command(address << 1 | 1, 0x00, true);
        self.run_for(TRANSFER_READY_US);
        answer
    }

    pub fn send_block_data(&mut self, number: usize, bytes: &[u8]) {
        self.send_twice(u32::from(BEGIN_BLOCK) << 24 | number as u32, 32);
        for chunk in bytes.chunks(3) {
            let at = |index: usize| chunk.get(index).copied().unwrap_or(0);
            self.send(u32::from_be_bytes([BLOCK_DATA, at(0), at(1), at(2)]), 32);
        }
    }

    pub fn send_block(&mut self, number: usize, bytes: &[u8]) -> bool {
        self.send_block_data(number, bytes);
        self.update_command(SESSION_ADDRESS, 0x08, false) == Answer::None
    }

    pub fn finish_transfer(&mut self) -> Answer {
        self.update_command(SESSION_ADDRESS, 0x03, true)
    }

    pub fn cancel_transfer(&mut self) {
        self.update_command(SESSION_ADDRESS, 0x04, true);
        self.run_for(RESTART_US);
    }

    pub fn transfer_runs(&mut self) -> bool {
        self.update_command(SESSION_ADDRESS, 0x07, false) != Answer::None
    }

    pub fn restart_firmware(&mut self, address: u8) {
        self.update_command(address << 1 | 1, 0x01, true);
        self.run_for(RESTART_US);
    }
}
