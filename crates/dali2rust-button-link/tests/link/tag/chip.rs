use dali2rust_button_link::io::Io;
use dali2rust_button_link::tag::{Password, TagBus, Transfer, PASSWORD_BYTES, SYSTEM_AREA};
use dali2rust_button_link::time::{reached, Micros};

pub const NDEF_END: usize = 508;
pub const SETTINGS: usize = 0x200;
pub const REQUEST: usize = 0x300;
pub const STATUS: usize = 0x310;
pub const ROW: usize = 16;
pub const BLOCK: usize = 4;
pub const MAILBOX_ENABLED: u8 = 1;
pub const REGISTERS: usize = 32;
pub const FIELD_ON: u8 = 4;
pub const RF_SLEEP: u8 = 2;

const HOST_PUT: u8 = 2;
const RF_PUT: u8 = 4;
const SUPPLY_ON: u8 = 8;
const MAILBOX_BUSY: u8 = HOST_PUT | RF_PUT;
const HOST_WROTE: u8 = 0x43;
const HOST_MESSAGE_READ: u8 = 0x41;
const RF_WROTE: u8 = 0x85;
const MEMORY: usize = 8192;
const MAILBOX_BYTES: usize = 256;
const DYNAMIC: u16 = 0x2000;
const FIELD_REGISTER: u16 = 0x2002;
const RF_REGISTER: u16 = 0x2003;
const SESSION_REGISTER: u16 = 0x2004;
const MAILBOX_REGISTER: u16 = 0x2006;
const MAILBOX: u16 = 0x2008;
const PASSWORD: u16 = 0x900;
const PRESENT_CODE: u8 = 9;
const PROGRAMMING_US: Micros = 5_500;
const RESET_MIN_US: Micros = 2_000;
const POLL_AT_ONCE_US: Micros = 200;
const ADDRESS_OCTETS: Micros = 3;
const START: Micros = u32::MAX - 100;

#[derive(Clone)]
pub struct Chip {
    pub at: Micros,
    pub memory: [u8; MEMORY],
    pub registers: [u8; REGISTERS],
    pub password: Password,
    pub control: u8,
    pub field: u8,
    pub powered: bool,
    pub event: bool,
    pub rf_session: bool,
    pub absent: bool,
    pub stall: bool,
    pub fail_payload: bool,
    pub torn_write: bool,
    pub misreport_write: bool,
    pub stuck_register: bool,
    pub glitch_on: bool,
    pub glitch_off: bool,
    pub commit_on_cancel: bool,
    pub writes_unlocked: bool,
    pub write_limit: u32,
    pub writes: u32,
    pub status_writes: u32,
    pub static_writes: u32,
    pub transfers: u32,
    pub looks: u32,
    pub openings: u32,
    pub busy_for: u32,
    pub poll_refusals: u32,
    pub byte_us: Micros,
    pub mail_control: u8,
    pub mail_last: u8,
    mailbox: [u8; MAILBOX_BYTES],
    pending: Option<Transfer>,
    given: Vec<u8>,
    session_open: bool,
    must_poll: bool,
    pointer_lost: bool,
    programmed_at: Option<Micros>,
    step_ready: Micros,
    replied_at: Micros,
    went_low: Micros,
}

fn programs(transfer: Transfer) -> bool {
    !transfer.read && (transfer.address < DYNAMIC || transfer.address >= SYSTEM_AREA)
}

impl Chip {
    pub fn new(erased: u8) -> Self {
        let mut registers = [0; REGISTERS];
        for (register, value) in [(0, 0x11), (1, 0x0C), (2, 1), (5, 0xFF), (7, 0xFF), (9, 0xFF), (0x0E, 0x1A)] {
            registers[register] = value;
        }
        Self {
            at: START,
            memory: [erased; MEMORY],
            registers,
            password: [0; PASSWORD_BYTES],
            control: 0,
            field: 0,
            powered: false,
            event: false,
            rf_session: false,
            absent: false,
            stall: false,
            fail_payload: false,
            torn_write: false,
            misreport_write: false,
            stuck_register: false,
            glitch_on: false,
            glitch_off: false,
            commit_on_cancel: false,
            writes_unlocked: false,
            write_limit: u32::MAX,
            writes: 0,
            status_writes: 0,
            static_writes: 0,
            transfers: 0,
            looks: 0,
            openings: 0,
            busy_for: 0,
            poll_refusals: 0,
            byte_us: 0,
            mail_control: 0,
            mail_last: 0,
            mailbox: [0; MAILBOX_BYTES],
            pending: None,
            given: Vec::new(),
            session_open: false,
            must_poll: false,
            pointer_lost: false,
            programmed_at: None,
            step_ready: 0,
            replied_at: 0,
            went_low: START.wrapping_sub(RESET_MIN_US),
        }
    }

    fn is_programming(&mut self) -> bool {
        if self.programmed_at.is_some_and(|at| reached(self.at, at)) {
            self.programmed_at = None;
        }
        self.programmed_at.is_some()
    }

    fn program(&mut self) {
        self.programmed_at = Some(self.at.wrapping_add(PROGRAMMING_US));
    }

    fn mailbox_register(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        assert_eq!((transfer.address, transfer.count), (MAILBOX_REGISTER, if transfer.read { 2 } else { 1 }));
        if transfer.read {
            data.copy_from_slice(&[self.mail_control, self.mail_last]);
        } else if self.registers[0x0D] & 1 == 0 {
            return Io::Failed;
        } else {
            self.mail_control = data[0] & MAILBOX_ENABLED;
            self.openings += u32::from(self.mail_control);
        }
        Io::Done
    }

    fn dynamic_access(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        match (transfer.address, transfer.read) {
            (FIELD_REGISTER, true) => data.copy_from_slice(&[SUPPLY_ON | self.field]),
            (RF_REGISTER, true) => data.copy_from_slice(&[self.control]),
            (RF_REGISTER, false) => self.control = data[0],
            (SESSION_REGISTER, true) => data.copy_from_slice(&[u8::from(self.session_open)]),
            _ => return self.mailbox_register(transfer, data),
        }
        Io::Done
    }

    fn mailbox_access(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        let offset = usize::from(transfer.address - MAILBOX);
        let (end, whole) = (offset + data.len(), usize::from(self.mail_last) + 1);
        assert!(self.mail_control & MAILBOX_ENABLED != 0);
        if transfer.read {
            assert!(end <= whole);
            data.copy_from_slice(&self.mailbox[offset..end]);
            if end == whole {
                self.mail_control &= !RF_PUT;
            }
            return Io::Done;
        }
        assert_eq!(offset, 0);
        if self.mail_control & MAILBOX_BUSY != 0 {
            return Io::Failed;
        }
        self.mailbox[..end].copy_from_slice(data);
        self.mail_last = (end - 1) as u8;
        self.mail_control = HOST_WROTE;
        self.must_poll = true;
        self.replied_at = self.at;
        Io::Done
    }

    fn system_access(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        let address = transfer.address - SYSTEM_AREA;
        if address == PASSWORD {
            assert!(!transfer.read && data.len() == 2 * PASSWORD_BYTES + 1 && data[PASSWORD_BYTES] == PRESENT_CODE);
            assert_eq!(data[..PASSWORD_BYTES], data[PASSWORD_BYTES + 1..]);
            self.session_open = data[..PASSWORD_BYTES] == self.password;
            return Io::Done;
        }
        let register = usize::from(address);
        if transfer.read {
            data.copy_from_slice(&self.registers[register..register + data.len()]);
            return Io::Done;
        }
        assert!(data.len() == 1 && self.control & RF_SLEEP != 0);
        if !self.session_open {
            return Io::Failed;
        }
        assert!(register != 5 || (self.registers[7], self.registers[9]) == (0xFF, 0xFF));
        if !self.stuck_register {
            self.registers[register] = data[0];
        }
        self.static_writes += 1;
        self.program();
        Io::Done
    }

    fn write_memory(&mut self, start: usize, data: &[u8]) -> Io {
        let end = start + data.len();
        let ndef = end <= NDEF_END;
        assert!(ndef || (start, data.len()) == (STATUS, ROW));
        self.writes_unlocked |= ndef && self.control & RF_SLEEP == 0;
        if self.mail_control & MAILBOX_ENABLED != 0 {
            return Io::Failed;
        }
        if self.fail_payload && start >= 6 || self.writes == self.write_limit {
            if self.torn_write {
                self.memory[start] = data[0];
            }
            return Io::Failed;
        }
        assert_eq!(start / ROW, (end - 1) / ROW);
        self.memory[start..end].copy_from_slice(data);
        self.writes += 1;
        self.status_writes += u32::from(!ndef);
        self.program();
        Io::Done
    }

    fn memory_access(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        let start = usize::from(transfer.address);
        if !transfer.read {
            return self.write_memory(start, data);
        }
        let end = start + data.len();
        assert!(end <= NDEF_END || start >= SETTINGS && end <= STATUS + ROW);
        data.copy_from_slice(&self.memory[start..end]);
        Io::Done
    }

    fn carry_out(&mut self, transfer: Transfer, data: &mut [u8]) -> Io {
        assert!(!self.must_poll || transfer.count == 0);
        self.must_poll = false;
        if transfer.count == 0 {
            return Io::Done;
        }
        assert!(transfer.read || !self.pointer_lost);
        self.pointer_lost &= !transfer.read;
        match transfer.address {
            SYSTEM_AREA.. => self.system_access(transfer, data),
            MAILBOX.. => self.mailbox_access(transfer, data),
            DYNAMIC.. => self.dynamic_access(transfer, data),
            _ => self.memory_access(transfer, data),
        }
    }

    fn refuses(&mut self) -> bool {
        let refused = self.absent || self.busy_for > 0 || self.must_poll && self.poll_refusals > 0;
        if refused {
            self.poll_refusals -= u32::from(self.must_poll && self.poll_refusals > 0);
            self.busy_for = self.busy_for.saturating_sub(1);
            self.replied_at = self.at;
            self.pending = None;
        }
        refused
    }

    pub fn phone_writes(&mut self, address: usize, data: &[u8]) -> bool {
        let beyond = address >= 32 * (usize::from(self.registers[5]) + 1);
        let locked = beyond && self.registers[6] & 0x0C != 0 && !self.rf_session;
        if self.powered && self.mail_control & MAILBOX_ENABLED != 0 || locked {
            return false;
        }
        assert!(address % BLOCK == 0 && data.len() % BLOCK == 0 && !self.is_programming());
        self.memory[address..address + data.len()].copy_from_slice(data);
        self.event |= self.registers[0] & 0x81 == 0x81;
        true
    }

    pub fn phone_sends(&mut self, message: &[u8]) -> bool {
        if !self.powered || self.mail_control & (MAILBOX_ENABLED | MAILBOX_BUSY) != MAILBOX_ENABLED {
            return false;
        }
        self.mailbox[..message.len()].copy_from_slice(message);
        self.mail_last = (message.len() - 1) as u8;
        self.mail_control = RF_WROTE;
        self.event |= self.registers[0] & 0x21 == 0x21;
        true
    }

    pub fn phone_reads_reply(&mut self) -> Option<Vec<u8>> {
        if self.must_poll || self.mail_control & HOST_PUT == 0 {
            return None;
        }
        self.mail_control = HOST_MESSAGE_READ;
        Some(self.mailbox[..=usize::from(self.mail_last)].to_vec())
    }
}

impl TagBus for Chip {
    fn power(&mut self, on: bool) {
        assert!(!on || self.at.wrapping_sub(self.went_low) >= RESET_MIN_US);
        assert!(on || !self.is_programming());
        self.looks += u32::from(on && !self.powered);
        self.event |= if on { self.glitch_on && !self.powered } else { self.glitch_off && self.powered };
        self.powered = on;
        if !on {
            self.pending = None;
            self.session_open = false;
            self.must_poll = false;
            self.pointer_lost = false;
            self.mail_control = 0;
            self.mail_last = 0;
            self.went_low = self.at;
        }
    }

    fn cancel(&mut self) {
        let Some(transfer) = self.pending.take() else {
            return;
        };
        if transfer.address == SYSTEM_AREA | PASSWORD {
            self.pointer_lost = true;
        } else if self.commit_on_cancel && programs(transfer) && !self.given.is_empty() {
            let mut data = core::mem::take(&mut self.given);
            self.carry_out(transfer, &mut data);
        }
    }

    fn start(&mut self, transfer: Transfer) -> bool {
        assert!(self.powered && self.pending.is_none() && !self.is_programming());
        assert!(transfer.count > 0 || !transfer.read && transfer.address < SYSTEM_AREA);
        assert!(!self.must_poll || self.at.wrapping_sub(self.replied_at) <= POLL_AT_ONCE_US);
        self.pending = Some(transfer);
        self.given.clear();
        self.step_ready = self.at.wrapping_add(self.byte_us * (Micros::from(transfer.count) + ADDRESS_OCTETS));
        self.transfers += 1;
        true
    }

    fn step(&mut self, data: &mut [u8]) -> Io {
        let transfer = self.pending.expect("a transfer");
        assert!(self.powered && data.len() == usize::from(transfer.count));
        if programs(transfer) {
            self.given = data.to_vec();
        }
        if self.stall || !reached(self.at, self.step_ready) {
            return Io::Busy;
        }
        if self.refuses() {
            return Io::Failed;
        }
        let result = self.carry_out(transfer, data);
        self.pending = None;
        let misreported = self.misreport_write && programs(transfer);
        self.misreport_write &= !misreported;
        if misreported { Io::Failed } else { result }
    }

    fn event(&mut self) -> bool {
        core::mem::take(&mut self.event)
    }
}
