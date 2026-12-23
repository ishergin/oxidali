pub use dali2rust_button_core::settings::SETTINGS_BYTES;

const MEMORY_BYTES: usize = 8192;
const STATIC_BYTES: usize = 32;
const SYSTEM_AREA: u16 = 0x8000;
const DYNAMIC_AREA: u16 = 0x2000;
const MAIL_CONTROL: u16 = 0x2006;
const MAILBOX: u16 = 0x2008;
const MAIL_ENABLED: u8 = 1;
const HOST_PUT: u8 = 2;
const PHONE_PUT: u8 = 4;
const PROTECTED: [(usize, u8); 7] =
    [(0x00, 0xA1), (0x05, 0x0F), (0x06, 0x05), (0x07, 0xFF), (0x09, 0xFF), (0x0D, 1), (0x0F, 1)];
const OPEN: [(usize, u8); 3] = [(0x05, 0xFF), (0x07, 0xFF), (0x09, 0xFF)];

const SETTINGS_AT: usize = 0x0200;
const REQUEST_AT: usize = 0x0300;
const STATUS_AT: usize = 0x0310;
const RECORD_VERSION: u8 = 1;
const GENERATION_AT: usize = 6;
const SETTINGS_VERDICT: usize = 12;
const UPDATE_VERDICT: usize = 13;
const VERDICT_MASK: u8 = 0x7F;

const OCTET_US: u64 = 200;
const EEPROM_US: u64 = 5_500;

const STEP_BUSY: u32 = 0;
const STEP_DONE: u32 = 1;
pub const STEP_FAILED: u32 = 2;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TagIo {
    address: u16,
    count: u8,
    read: bool,
    data: *mut u8,
}

// SAFETY: the buffer it points into belongs to the same button and moves with it.
unsafe impl Send for TagIo {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    None,
    Accepted,
    Refused,
    Unprotected,
}

impl Verdict {
    fn from_byte(byte: u8) -> Self {
        match byte & VERDICT_MASK {
            0 => Self::None,
            1 => Self::Accepted,
            2 => Self::Refused,
            3 => Self::Unprotected,
            other => panic!("the button never writes the verdict {other}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tag {
    memory: Vec<u8>,
    registers: [u8; STATIC_BYTES],
    mail: Vec<u8>,
    mail_control: u8,
    powered: bool,
    arrived: bool,
    programmed_at: u64,
    transfer: Option<(u64, TagIo)>,
}

impl Tag {
    #[must_use]
    pub fn new(protected: bool) -> Self {
        let mut registers = [0; STATIC_BYTES];
        for &(at, value) in if protected { PROTECTED.as_slice() } else { OPEN.as_slice() } {
            registers[at] = value;
        }
        Self {
            memory: vec![0; MEMORY_BYTES],
            registers,
            mail: Vec::new(),
            mail_control: 0,
            powered: false,
            arrived: false,
            programmed_at: 0,
            transfer: None,
        }
    }

    pub fn power(&mut self, on: bool) {
        self.powered = on;
        if !on {
            self.transfer = None;
            self.mail_control = 0;
        }
    }

    pub fn take_arrival(&mut self) -> bool {
        core::mem::take(&mut self.arrived)
    }

    pub fn cancel(&mut self) {
        self.transfer = None;
    }

    pub fn start(&mut self, now: u64, io: TagIo) -> bool {
        assert!(self.powered && self.transfer.is_none(), "one transfer at a time on a powered tag");
        self.transfer = Some((now + OCTET_US * (u64::from(io.count) + 3), io));
        true
    }

    pub fn step(&mut self, now: u64) -> u32 {
        let Some((ready, io)) = self.transfer else {
            return STEP_FAILED;
        };
        if now < ready {
            return STEP_BUSY;
        }
        self.transfer = None;
        let done = now >= self.programmed_at && self.carry_out(now, io);
        if done { STEP_DONE } else { STEP_FAILED }
    }

    fn carry_out(&mut self, now: u64, io: TagIo) -> bool {
        if io.count == 0 {
            return true;
        }
        // SAFETY: the firmware lends `count` bytes at `data` until the transfer ends.
        let data = unsafe { core::slice::from_raw_parts_mut(io.data, usize::from(io.count)) };
        match io.address {
            SYSTEM_AREA.. => self.read_register(usize::from(io.address - SYSTEM_AREA), data, io.read),
            MAILBOX.. => self.mail_access(usize::from(io.address - MAILBOX), data, io.read),
            MAIL_CONTROL => self.mail_switch(data, io.read),
            DYNAMIC_AREA.. => false,
            _ => self.memory_access(now, usize::from(io.address), data, io.read),
        }
    }

    fn read_register(&self, at: usize, data: &mut [u8], read: bool) -> bool {
        if read {
            data.copy_from_slice(&self.registers[at..][..data.len()]);
        }
        read
    }

    fn memory_access(&mut self, now: u64, at: usize, data: &mut [u8], read: bool) -> bool {
        let stored = &mut self.memory[at..][..data.len()];
        if read {
            data.copy_from_slice(stored);
        } else if self.mail_control & MAIL_ENABLED == 0 {
            stored.copy_from_slice(data);
            self.programmed_at = now + EEPROM_US;
        }
        read || self.mail_control & MAIL_ENABLED == 0
    }

    fn mail_switch(&mut self, data: &mut [u8], read: bool) -> bool {
        if read {
            let length = self.mail.len().saturating_sub(1) as u8;
            data.copy_from_slice(&[self.mail_control, length][..data.len()]);
            return true;
        }
        self.mail_control = data[0] & self.registers[0x0D] & MAIL_ENABLED;
        self.mail_control & MAIL_ENABLED != 0
    }

    fn mail_access(&mut self, at: usize, data: &mut [u8], read: bool) -> bool {
        if read {
            data.copy_from_slice(&self.mail[at..][..data.len()]);
            if at + data.len() == self.mail.len() {
                self.mail_control &= !PHONE_PUT;
            }
            return true;
        }
        let free = self.mail_control == MAIL_ENABLED;
        if free {
            self.mail = data.to_vec();
            self.mail_control |= HOST_PUT;
        }
        free
    }

    fn phone_writes(&mut self, at: usize, bytes: &[u8]) {
        self.memory[at..][..bytes.len()].copy_from_slice(bytes);
        self.arrived = true;
    }

    pub fn leave_settings(&mut self, generation: u16, settings: &[u8; SETTINGS_BYTES]) {
        self.phone_writes(SETTINGS_AT, &record(b'S', generation, settings));
    }

    pub fn request_update(&mut self, generation: u16) {
        self.phone_writes(REQUEST_AT, &record(b'U', generation, &[]));
    }

    fn verdict(&self, generation_at: usize, generation: u16, verdict_at: usize) -> Verdict {
        let status = &self.memory[STATUS_AT..];
        let ours = status[..4] == *b"DB4R" && status[generation_at..][..2] == generation.to_be_bytes();
        if ours { Verdict::from_byte(status[verdict_at]) } else { Verdict::None }
    }

    #[must_use]
    pub fn settings_verdict(&self, generation: u16) -> Verdict {
        self.verdict(GENERATION_AT, generation, SETTINGS_VERDICT)
    }

    #[must_use]
    pub fn update_verdict(&self, generation: u16) -> Verdict {
        self.verdict(GENERATION_AT + 4, generation, UPDATE_VERDICT)
    }

    pub fn put_message(&mut self, message: &[u8]) -> bool {
        let free = self.mail_control == MAIL_ENABLED;
        if free {
            self.mail = message.to_vec();
            self.mail_control |= PHONE_PUT;
            self.arrived = true;
        }
        free
    }

    pub fn take_reply(&mut self) -> Option<Vec<u8>> {
        let waits = self.mail_control & HOST_PUT != 0;
        self.mail_control &= !HOST_PUT;
        waits.then(|| self.mail.clone())
    }
}

fn record(kind: u8, generation: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![b'D', b'B', b'4', kind, RECORD_VERSION, body.len() as u8];
    bytes.extend(generation.to_be_bytes());
    bytes.extend(body);
    let crc = dali2rust_button_record::bank::crc16(&bytes);
    bytes.extend(crc.to_be_bytes());
    bytes
}
