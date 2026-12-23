use super::format::{copy, PASSWORD_AREA, SESSION_REGISTER, SYSTEM_AREA};
use super::{read, write, Access, Phase, Place, Tag, TagBus, TagResult, Task};
use crate::time::Micros;

pub const PASSWORD_BYTES: usize = 8;

pub type Password = [u8; PASSWORD_BYTES];

const PRESENT_CODE: u8 = 9;
const PRESENT_BYTES: usize = 2 * PASSWORD_BYTES + 1;
const SESSION_OPEN: u8 = 1;
const STATIC_BYTES: usize = 16;
const GPO: usize = 0;
const AREA_1_ENDS: usize = 5;
const AREA_2_ACCESS: usize = 6;
const AREA_2_ENDS: usize = 7;
const AREA_3_ENDS: usize = 9;
const MAILBOX_MODE: usize = 0x0D;
const CONFIGURATION_LOCK: usize = 0x0F;
const GPO_ENABLED: u8 = 0x01;
const GPO_ON_MESSAGE: u8 = 0x20;
const GPO_ON_WRITE: u8 = 0x80;
const WRITE_WITH_PASSWORD_1: u8 = 0x05;
const TEXT_ENDS: u8 = 0x0F;
const MEMORY_ENDS: u8 = 0xFF;

const GUARD: [(usize, u8); 5] = [
    (AREA_1_ENDS, TEXT_ENDS),
    (AREA_2_ACCESS, WRITE_WITH_PASSWORD_1),
    (GPO, GPO_ENABLED | GPO_ON_MESSAGE | GPO_ON_WRITE),
    (MAILBOX_MODE, 1),
    (CONFIGURATION_LOCK, 1),
];
const NO_GUARD: u8 = GUARD.len() as u8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Protect {
    PresentPassword,
    CheckSession,
    WriteStatic,
    ReadStatic,
}

pub(super) const fn read_static() -> Access {
    read(SYSTEM_AREA, Place::Bytes(0), STATIC_BYTES)
}

impl<B, const PROVISION: bool> Tag<B, PROVISION> {
    fn first_gap(&self) -> Option<u8> {
        let gap = GUARD.iter().position(|(register, value)| self.cells.bytes.get(*register) != Some(value));
        gap.map(|gap| gap as u8)
    }

    const fn layout_known(&self) -> bool {
        let bytes = &self.cells.bytes;
        bytes[AREA_2_ENDS] == MEMORY_ENDS
            && bytes[AREA_3_ENDS] == MEMORY_ENDS
            && matches!(bytes[AREA_1_ENDS], MEMORY_ENDS | TEXT_ENDS)
    }

    pub(super) fn static_read(&mut self) {
        self.guarded = self.layout_known() && self.first_gap().is_none();
    }

    fn present_password(&mut self) -> Access {
        if let Task::Protect(password) = self.task {
            let bytes = &mut self.cells.bytes;
            copy(bytes, &password);
            bytes[PASSWORD_BYTES] = PRESENT_CODE;
            copy(&mut bytes[PASSWORD_BYTES + 1..], &password);
        }
        write(PASSWORD_AREA, Place::Bytes(0), PRESENT_BYTES)
    }

    pub(super) fn protect_access(&mut self, phase: Protect) -> Option<Access> {
        Some(match phase {
            Protect::PresentPassword => self.present_password(),
            Protect::CheckSession => read(SESSION_REGISTER, Place::Single, 1),
            Protect::ReadStatic => read_static(),
            Protect::WriteStatic => {
                let (register, value) = *GUARD.get(usize::from(self.offset))?;
                self.cells.single = [value];
                write(SYSTEM_AREA | register as u16, Place::Single, 1)
            }
        })
    }

    pub fn request_protection(&mut self, password: Password) -> bool {
        self.prepare(Task::Protect(password))
    }
}

impl<B: TagBus, const PROVISION: bool> Tag<B, PROVISION> {
    fn protect_next(&mut self, now: Micros) {
        self.static_read();
        let gap = self.first_gap();
        if !self.layout_known() {
            self.finish(TagResult::Occupied, now);
        } else if gap.is_some_and(|gap| self.offset != NO_GUARD && gap <= self.offset) {
            self.finish(TagResult::IoError, now);
        } else if let Some(gap) = gap {
            self.offset = gap;
            self.phase = Phase::Protect(Protect::WriteStatic);
        } else {
            self.finish(TagResult::Ok, now);
        }
    }

    pub(super) fn protect_complete(&mut self, phase: Protect, now: Micros) {
        match phase {
            Protect::PresentPassword => self.phase = Phase::Protect(Protect::CheckSession),
            Protect::CheckSession => {
                self.offset = NO_GUARD;
                if self.cells.single[0] & SESSION_OPEN != 0 {
                    self.phase = Phase::Protect(Protect::ReadStatic);
                } else {
                    self.finish(TagResult::Locked, now);
                }
            }
            Protect::WriteStatic => self.phase = Phase::Protect(Protect::ReadStatic),
            Protect::ReadStatic => self.protect_next(now),
        }
    }
}
