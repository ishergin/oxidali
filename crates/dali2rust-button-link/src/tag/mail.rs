use super::format::{copy, MAILBOX, MAILBOX_REGISTER};
use super::{read, write, Access, Phase, Place, Tag, TagBus, LOOK_ATTEMPTS};
use crate::time::Micros;

const IDLE_US: Micros = 10_000_000;
const ENABLED: u8 = 1;
const RF_PUT_MESSAGE: u8 = 4;
const CONTROL_BYTES: usize = 2;
const HEAD: usize = 4;
const FIRST_BLOCK_BYTES: usize = 61;
const BLOCK_BYTES: usize = 145;
const REPLY_FLAG: u8 = 0x80;
const REPLY_BYTES: usize = 5;

pub(super) const MESSAGE_CAPACITY: usize = HEAD + BLOCK_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mail {
    Open,
    Idle,
    ReadControl,
    ReadMessage,
    DropMessage,
    Offered,
    WriteReply,
    PollReply,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Opcode {
    SendBlock = 1,
    Install = 2,
    Query = 3,
}

impl Opcode {
    const fn of(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::SendBlock),
            2 => Some(Self::Install),
            3 => Some(Self::Query),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Outcome {
    Accepted = 1,
    Refused = 2,
    Busy = 3,
    Complete = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message<'a> {
    pub opcode: Opcode,
    pub number: u32,
    pub bytes: &'a [u8],
}

impl<B, const PROVISION: bool> Tag<B, PROVISION> {
    fn is_well_formed(&self) -> bool {
        let length = usize::from(self.letter.length);
        match Opcode::of(self.letter.opcode) {
            Some(Opcode::SendBlock) if self.letter.number == 0 => length == HEAD + FIRST_BLOCK_BYTES,
            Some(Opcode::SendBlock) => length == HEAD + BLOCK_BYTES,
            Some(Opcode::Install | Opcode::Query) => length == 1,
            None => false,
        }
    }

    fn mail_idle(&mut self) {
        self.phase = Phase::Mail(Mail::Idle);
        self.session_end = self.mail_end;
    }

    fn reply(&mut self, outcome: Outcome) {
        self.answer = outcome;
        self.phase = Phase::Mail(Mail::WriteReply);
    }

    fn message_read(&mut self, now: Micros) {
        let [opcode, high, middle, low, ..] = self.cells.bytes;
        self.letter.opcode = opcode;
        let numbered = usize::from(self.letter.length) >= HEAD;
        self.letter.number = if numbered { u32::from_be_bytes([0, high, middle, low]) } else { 0 };
        if self.is_well_formed() {
            self.offer(Phase::Mail(Mail::Offered), now);
        } else {
            self.reply(Outcome::Refused);
        }
    }

    fn message_dropped(&mut self) {
        self.letter.opcode = 0;
        self.letter.number = 0;
        self.reply(Outcome::Refused);
    }

    fn replied(&mut self, now: Micros) {
        self.looks = LOOK_ATTEMPTS;
        self.rest = 0;
        self.mail_end = now.wrapping_add(IDLE_US);
        self.mail_idle();
    }

    pub fn take_message(&mut self) -> Option<Message<'_>> {
        if !self.message_waits() {
            return None;
        }
        self.message_taken = true;
        let opcode = Opcode::of(self.letter.opcode)?;
        let end = usize::from(self.letter.length).max(HEAD);
        Some(Message { opcode, number: self.letter.number, bytes: self.cells.bytes.get(HEAD..end)? })
    }

    pub fn message_outcome(&mut self, outcome: Outcome) {
        if self.phase != Phase::Mail(Mail::Offered) || !self.message_taken || self.answered {
            return;
        }
        self.answer = outcome;
        self.answered = true;
    }

    fn write_reply(&mut self) -> Access {
        let [_, high, middle, low] = self.letter.number.to_be_bytes();
        let reply = [self.letter.opcode | REPLY_FLAG, self.answer as u8, high, middle, low];
        copy(&mut self.cells.bytes, &reply);
        write(MAILBOX, Place::Bytes(0), REPLY_BYTES)
    }

    pub(super) fn mail_access(&mut self, phase: Mail) -> Option<Access> {
        Some(match phase {
            Mail::Open => {
                self.cells.single = [ENABLED];
                write(MAILBOX_REGISTER, Place::Single, 1)
            }
            Mail::ReadControl => read(MAILBOX_REGISTER, Place::Bytes(0), CONTROL_BYTES),
            Mail::ReadMessage => read(MAILBOX, Place::Bytes(0), self.letter.length.into()),
            Mail::DropMessage => read(MAILBOX + self.letter.length - 1, Place::Single, 1),
            Mail::WriteReply => self.write_reply(),
            Mail::PollReply => write(MAILBOX, Place::Bytes(0), 0),
            Mail::Idle | Mail::Offered => return None,
        })
    }
}

impl<B: TagBus, const PROVISION: bool> Tag<B, PROVISION> {
    fn control_read(&mut self, now: Micros) {
        let [control, last, ..] = self.cells.bytes;
        self.letter.length = u16::from(last) + 1;
        if control & ENABLED == 0 {
            self.look_done(now);
            self.note_arrival(now);
        } else if control & RF_PUT_MESSAGE == 0 {
            self.mail_idle();
        } else {
            let fits = usize::from(self.letter.length) <= MESSAGE_CAPACITY;
            self.phase = Phase::Mail(if fits { Mail::ReadMessage } else { Mail::DropMessage });
        }
    }

    pub(super) fn mail_complete(&mut self, phase: Mail, now: Micros) {
        match phase {
            Mail::Open => {
                self.mail_end = now.wrapping_add(IDLE_US);
                self.mail_idle();
            }
            Mail::ReadControl => self.control_read(now),
            Mail::ReadMessage => self.message_read(now),
            Mail::DropMessage => self.message_dropped(),
            Mail::WriteReply => self.phase = Phase::Mail(Mail::PollReply),
            Mail::PollReply => self.replied(now),
            Mail::Idle | Mail::Offered => {}
        }
    }
}
