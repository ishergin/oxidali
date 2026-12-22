mod format;
mod look;
mod mail;
mod protect;
mod text;

use dali2rust_button_record::settings::SETTINGS_BYTES;

use crate::io::Io;
use crate::time::{reached, Micros};
use format::{DYNAMIC_AREA, KEY_BYTES, SETTINGS_RECORD, STATUS_BYTES};
use look::Look;
use mail::Mail;
use protect::Protect;
use text::{Radio, Text, HEADER_BYTES, TEXT_CAPACITY};

pub use format::SYSTEM_AREA;
pub use mail::{Message, Opcode, Outcome};
pub use protect::{Password, PASSWORD_BYTES};

const RESET_US: Micros = 2_000;
const BOOT_US: Micros = 2_000;
const POLL_US: Micros = 40;
const TRANSFER_US: Micros = 20_000;
const BYTE_US: Micros = 500;
const SESSION_US: Micros = 250_000;
const RELEASE_US: Micros = 25_000;
const EEPROM_US: Micros = 6_000;
const IDLE_US: Micros = 1_000_000;
const RETRY_US: Micros = 5_000;
const WAIT_US: Micros = 4_000;
const ANSWER_US: Micros = 1_000_000;
const BOOT_LOOK_US: Micros = 1_000_000;
const QUIET_US: Micros = 150_000;
const BURST_US: Micros = 2_000_000;
const REST_US: Micros = 500_000;
const REST_MAX_US: Micros = 8_000_000;
const LOOK_ATTEMPTS: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub address: u16,
    pub count: u8,
    pub read: bool,
}

impl Transfer {
    const fn programs_eeprom(self) -> bool {
        !self.read && (self.address < DYNAMIC_AREA || self.address >= SYSTEM_AREA)
    }
}

pub trait TagBus {
    fn power(&mut self, on: bool);
    fn cancel(&mut self);
    fn start(&mut self, transfer: Transfer) -> bool;
    fn step(&mut self, data: &mut [u8]) -> Io;
    fn event(&mut self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TagResult {
    Idle,
    Busy,
    Ok,
    Empty,
    Format,
    RfActive,
    IoError,
    Occupied,
    PowerLow,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Off,
    Start,
    HoldReset,
    Settle,
    Radio(Radio),
    Text(Text),
    Protect(Protect),
    Look(Look),
    Mail(Mail),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    Read,
    Publish,
    Protect(Password),
    Look,
}

#[derive(Debug, Clone, Copy)]
enum Place {
    Single,
    Header,
    Status,
    Bytes(u8),
}

#[derive(Debug, Clone, Copy)]
struct Access {
    transfer: Transfer,
    place: Place,
}

const fn read(address: u16, place: Place, count: usize) -> Access {
    Access { transfer: Transfer { address, count: count as u8, read: true }, place }
}

const fn write(address: u16, place: Place, count: usize) -> Access {
    Access { transfer: Transfer { address, count: count as u8, read: false }, place }
}

#[derive(Debug, Clone, Copy)]
struct Cells {
    single: [u8; 1],
    header: [u8; HEADER_BYTES],
    status: [u8; STATUS_BYTES],
    bytes: [u8; SETTINGS_RECORD],
}

impl Cells {
    const EMPTY: Self = Self {
        single: [0],
        header: [0; HEADER_BYTES],
        status: [0; STATUS_BYTES],
        bytes: [0; SETTINGS_RECORD],
    };

    fn at(&mut self, access: &Access) -> &mut [u8] {
        let (cells, first): (&mut [u8], usize) = match access.place {
            Place::Single => (&mut self.single, 0),
            Place::Header => (&mut self.header, 0),
            Place::Status => (&mut self.status, 0),
            Place::Bytes(first) => (&mut self.bytes, first.into()),
        };
        let end = first + usize::from(access.transfer.count);
        cells.get_mut(first..end).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
struct Letter {
    opcode: u8,
    length: u16,
    number: u32,
}

impl Letter {
    const NONE: Self = Self { opcode: 0, length: 0, number: 0 };
}

#[derive(Debug)]
pub struct Tag<B, const PROVISION: bool> {
    pub bus: B,
    phase: Phase,
    task: Task,
    result: TagResult,
    outcome: TagResult,
    answer: Outcome,
    active: bool,
    restore_rf: bool,
    programming: bool,
    booting: bool,
    burst: bool,
    found: bool,
    guarded: bool,
    status_known: bool,
    stale: bool,
    settings_taken: bool,
    message_taken: bool,
    answered: bool,
    open_mailbox: bool,
    mailbox_lost: bool,
    length: u8,
    stored_length: u8,
    rf: u8,
    offset: u8,
    looks: u8,
    offered: [u8; KEY_BYTES],
    letter: Letter,
    due: Micros,
    transfer_end: Micros,
    session_end: Micros,
    look_due: Micros,
    burst_end: Micros,
    rest: Micros,
    rest_end: Micros,
    mail_end: Micros,
    access: Access,
    text: [u8; TEXT_CAPACITY],
    cells: Cells,
}

const fn ahead(now: Micros, target: Micros, horizon: Micros) -> bool {
    target.wrapping_sub(now).wrapping_sub(1) < horizon
}

impl<B, const PROVISION: bool> Tag<B, PROVISION> {
    pub const fn new(bus: B) -> Self {
        Self {
            bus,
            phase: Phase::Off,
            task: Task::Look,
            result: TagResult::Idle,
            outcome: TagResult::Idle,
            answer: Outcome::Refused,
            active: false,
            restore_rf: false,
            programming: false,
            booting: true,
            burst: false,
            found: false,
            guarded: false,
            status_known: false,
            stale: false,
            settings_taken: false,
            message_taken: false,
            answered: false,
            open_mailbox: false,
            mailbox_lost: false,
            length: 0,
            stored_length: 0,
            rf: 0,
            offset: 0,
            looks: LOOK_ATTEMPTS,
            offered: [0; KEY_BYTES],
            letter: Letter::NONE,
            due: 0,
            transfer_end: 0,
            session_end: 0,
            look_due: 0,
            burst_end: 0,
            rest: 0,
            rest_end: 0,
            mail_end: 0,
            access: read(0, Place::Single, 0),
            text: [0; TEXT_CAPACITY],
            cells: Cells::EMPTY,
        }
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.phase != Phase::Off
    }

    pub fn bus_mut(&mut self) -> &mut B {
        &mut self.bus
    }

    #[must_use]
    pub const fn result(&self) -> TagResult {
        self.result
    }

    #[must_use]
    pub const fn is_protected(&self) -> bool {
        self.guarded
    }

    #[must_use]
    pub fn offers(&self) -> bool {
        self.settings_wait() || self.message_waits()
    }

    fn settings_wait(&self) -> bool {
        self.phase == Phase::Look(Look::Offered) && !self.settings_taken && !self.answered
    }

    fn message_waits(&self) -> bool {
        self.phase == Phase::Mail(Mail::Offered) && !self.message_taken
    }

    fn offer(&mut self, phase: Phase, now: Micros) {
        self.settings_taken = false;
        self.message_taken = false;
        self.answered = false;
        self.phase = phase;
        self.session_end = now.wrapping_add(ANSWER_US);
    }

    fn rest(&mut self, now: Micros) {
        self.rest = if self.rest == 0 { REST_US } else { REST_MAX_US.min(self.rest * 2) };
        self.rest_end = now.wrapping_add(self.rest);
    }

    fn note_arrival(&mut self, now: Micros) {
        if !self.burst {
            self.burst_end = now.wrapping_add(BURST_US);
        }
        self.burst = true;
        self.looks = LOOK_ATTEMPTS;
        self.look_due = now.wrapping_add(QUIET_US);
        if reached(self.look_due, self.burst_end) {
            self.look_due = self.burst_end;
        }
        if self.rest != 0 && ahead(self.look_due, self.rest_end, REST_MAX_US) {
            self.look_due = self.rest_end;
        }
    }

    fn begin_look(&mut self) {
        self.looks -= 1;
        self.burst = false;
        self.found = false;
        self.open_mailbox = false;
        self.task = Task::Look;
        self.phase = Phase::Start;
    }
}

impl<B: TagBus, const PROVISION: bool> Tag<B, PROVISION> {
    fn shut(&mut self) {
        self.bus.power(false);
        self.active = false;
        self.restore_rf = false;
        self.programming = false;
        self.phase = Phase::Off;
    }

    fn end_look(&mut self, now: Micros) {
        if self.programming {
            self.phase = Phase::Settle;
            self.due = now.wrapping_add(EEPROM_US);
        } else {
            self.shut();
        }
    }

    fn look_done(&mut self, now: Micros) {
        self.looks = 0;
        self.mailbox_lost = false;
        if self.found {
            self.rest = 0;
        } else {
            self.rest(now);
        }
        self.end_look(now);
    }

    fn look_failed(&mut self, now: Micros) {
        self.mailbox_lost |= self.open_mailbox;
        self.rest(now);
        self.look_due = self.rest_end;
        self.end_look(now);
    }

    const fn is_leaving(&self) -> bool {
        matches!(self.phase, Phase::Settle | Phase::Radio(Radio::Release | Radio::ResetPointer))
    }

    pub fn cancel_low_power(&mut self, now: Micros) {
        if self.phase == Phase::Off || self.is_leaving() {
            return;
        }
        if self.active {
            self.bus.cancel();
        }
        self.active = false;
        if !PROVISION || self.task == Task::Look {
            self.look_failed(now);
            return;
        }
        self.finish(TagResult::PowerLow, now);
        self.due = now.wrapping_add(EEPROM_US);
    }

    pub fn watch(&mut self, now: Micros) -> Micros {
        let idle = now.wrapping_add(IDLE_US);
        if self.phase != Phase::Off {
            return idle;
        }
        if self.booting {
            self.look_due = now.wrapping_add(BOOT_LOOK_US);
        }
        self.booting = false;
        if self.bus.event() {
            self.note_arrival(now);
        }
        if self.looks == 0 {
            return idle;
        }
        if ahead(now, self.look_due, REST_MAX_US) {
            return self.look_due;
        }
        self.begin_look();
        now
    }

    fn start_session(&mut self, now: Micros) -> Micros {
        self.bus.power(false);
        self.phase = Phase::HoldReset;
        self.due = now.wrapping_add(RESET_US);
        self.due
    }

    fn boot_tag(&mut self, now: Micros) -> Micros {
        self.bus.power(true);
        self.phase = if PROVISION && self.task != Task::Look {
            Phase::Radio(Radio::CheckField)
        } else {
            self.bus.event();
            Phase::Look(Look::ReadStatic)
        };
        self.session_end = now.wrapping_add(SESSION_US);
        self.due = now.wrapping_add(BOOT_US);
        self.due
    }

    fn next_access(&mut self) -> Option<Access> {
        match self.phase {
            Phase::Look(phase) => look::access(phase),
            Phase::Mail(phase) => self.mail_access(phase),
            Phase::Radio(phase) if PROVISION => Some(self.radio_access(phase)),
            Phase::Text(phase) if PROVISION => Some(self.text_access(phase)),
            Phase::Protect(phase) if PROVISION => self.protect_access(phase),
            _ => None,
        }
    }

    fn phase_complete(&mut self, now: Micros) {
        match self.phase {
            Phase::Look(phase) => self.look_complete(phase, now),
            Phase::Mail(phase) => self.mail_complete(phase, now),
            Phase::Radio(phase) if PROVISION => self.radio_complete(phase, now),
            Phase::Text(phase) if PROVISION => self.text_complete(phase, now),
            Phase::Protect(phase) if PROVISION => self.protect_complete(phase, now),
            _ => {}
        }
    }

    fn fail_transfer(&mut self, now: Micros) {
        self.bus.cancel();
        self.active = false;
        let looking = !PROVISION || self.task == Task::Look;
        if looking && reached(now, self.session_end) {
            self.look_failed(now);
            return;
        }
        let delay = if self.programming {
            EEPROM_US
        } else if !looking || self.phase == Phase::Mail(Mail::PollReply) {
            POLL_US
        } else {
            RETRY_US
        };
        self.due = now.wrapping_add(delay);
        if !looking {
            self.give_up(now);
        }
    }

    fn give_up(&mut self, now: Micros) {
        if self.is_leaving() {
            self.power_off(TagResult::IoError);
        } else {
            self.finish(TagResult::IoError, now);
        }
    }

    fn start_transfer(&mut self, now: Micros) {
        self.programming = false;
        let access = self.next_access().filter(|access| self.bus.start(access.transfer));
        let Some(access) = access else {
            self.fail_transfer(now);
            return;
        };
        self.access = access;
        self.active = true;
        self.programming = access.transfer.programs_eeprom();
        let limit = TRANSFER_US + Micros::from(access.transfer.count) * BYTE_US;
        self.transfer_end = now.wrapping_add(limit);
    }

    fn service_transfer(&mut self, now: Micros) {
        match self.bus.step(self.cells.at(&self.access)) {
            Io::Busy if !reached(now, self.transfer_end) => {}
            Io::Done => {
                self.active = false;
                self.phase_complete(now);
                if self.access.transfer.programs_eeprom() {
                    self.due = now.wrapping_add(EEPROM_US);
                }
            }
            Io::Busy | Io::Failed => self.fail_transfer(now),
        }
    }

    fn wait_over(&mut self, now: Micros) {
        self.due = now;
        if self.phase == Phase::Look(Look::Offered) {
            self.conclude_look(now);
            return;
        }
        self.session_end = now.wrapping_add(SESSION_US);
        let idle = self.phase == Phase::Mail(Mail::Idle);
        self.phase = Phase::Mail(if idle { Mail::ReadControl } else { Mail::WriteReply });
    }

    fn wait_expired(&mut self, now: Micros) {
        match self.phase {
            Phase::Mail(Mail::Idle) => self.look_done(now),
            Phase::Mail(_) => {
                self.answer = Outcome::Busy;
                self.wait_over(now);
            }
            _ => self.look_failed(now),
        }
    }

    fn service_wait(&mut self, now: Micros) -> Micros {
        self.due = now.wrapping_add(WAIT_US);
        let idle = self.phase == Phase::Mail(Mail::Idle);
        if if idle { self.bus.event() } else { self.answered } {
            self.wait_over(now);
        } else if reached(now, self.session_end) {
            self.wait_expired(now);
        }
        self.due
    }

    fn service_session(&mut self, now: Micros) -> Micros {
        self.due = now.wrapping_add(POLL_US);
        if self.phase == Phase::Settle {
            self.shut();
        } else if reached(now, self.session_end) {
            self.fail_transfer(now);
        } else if self.active {
            self.service_transfer(now);
        } else {
            self.start_transfer(now);
        }
        self.due
    }

    pub fn service(&mut self, now: Micros) -> Micros {
        match self.phase {
            Phase::Off => now.wrapping_add(IDLE_US),
            Phase::Start => self.start_session(now),
            Phase::Look(Look::Offered) | Phase::Mail(Mail::Idle | Mail::Offered) => self.service_wait(now),
            _ if !reached(now, self.due) => self.due,
            Phase::HoldReset => self.boot_tag(now),
            _ => self.service_session(now),
        }
    }
}

const _: () = assert!(mail::MESSAGE_CAPACITY <= SETTINGS_RECORD);
const _: () = assert!(SETTINGS_BYTES < u8::MAX as usize);
