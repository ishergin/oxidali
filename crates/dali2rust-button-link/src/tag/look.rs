use dali2rust_button_record::bank::crc16;
use dali2rust_button_record::settings::SETTINGS_BYTES;

use super::format::{
    copy, head, is_valid, CRC_BYTES, GENERATION, GENERATION_BYTES, HEAD_BYTES, KEY_BYTES, REQUEST_AREA, REQUEST_KIND,
    ROWS_BYTES, SETTINGS_AREA, SETTINGS_KIND, SETTINGS_RECORD, STATUS_AREA, STATUS_BODY, STATUS_BYTES, STATUS_KIND,
    STORED_STATUS,
};
use super::mail::Mail;
use super::protect::read_static;
use super::{read, write, Access, Phase, Place, Tag, TagBus, SESSION_US};
use crate::time::Micros;

const STATUS_REQUEST: usize = 10;
const STATUS_SETTINGS: usize = 12;
const STATUS_UPDATE: usize = 13;
const STATUS_CRC: usize = STATUS_BYTES - CRC_BYTES;
const SETTINGS_CRC: usize = SETTINGS_RECORD - CRC_BYTES;
const AREA_PROTECTED: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    ReadStatic,
    ReadRows,
    ReadSettings,
    Offered,
    WriteStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Verdict {
    Accepted = 1,
    Refused = 2,
    Unprotected = 3,
}

pub(super) const fn access(phase: Look) -> Option<Access> {
    Some(match phase {
        Look::ReadStatic => read_static(),
        Look::ReadRows => read(REQUEST_AREA, Place::Bytes(0), ROWS_BYTES),
        Look::ReadSettings => read(SETTINGS_AREA, Place::Bytes(0), SETTINGS_RECORD),
        Look::WriteStatus => write(STATUS_AREA, Place::Status, STATUS_BYTES),
        Look::Offered => return None,
    })
}

impl<B, const PROVISION: bool> Tag<B, PROVISION> {
    fn seal_status(&mut self) {
        let status = &mut self.cells.status;
        status[STATUS_UPDATE] &= !AREA_PROTECTED;
        if self.guarded {
            status[STATUS_UPDATE] |= AREA_PROTECTED;
        }
        copy(status, &head(STATUS_KIND, STATUS_BODY));
        let crc = crc16(&status[..STATUS_CRC]);
        copy(&mut status[STATUS_CRC..], &crc.to_be_bytes());
    }

    const fn update_verdict(&self) -> u8 {
        self.cells.status[STATUS_UPDATE] & !AREA_PROTECTED
    }

    fn judge_request(&mut self) {
        if !is_valid(&self.cells.bytes, REQUEST_KIND, 0) {
            return;
        }
        let answered = self.update_verdict() != 0;
        let generation = &self.cells.bytes[GENERATION..GENERATION + GENERATION_BYTES];
        let known = &mut self.cells.status[STATUS_REQUEST..STATUS_REQUEST + GENERATION_BYTES];
        let seen = answered && *generation == *known;
        if !seen {
            copy(known, generation);
            let verdict = if self.guarded { Verdict::Accepted } else { Verdict::Unprotected };
            self.cells.status[STATUS_UPDATE] = verdict as u8;
            self.found = true;
        }
        self.open_mailbox = self.guarded && (!seen || self.mailbox_lost);
    }

    fn rows_read(&mut self) {
        let stored = &self.cells.bytes[STORED_STATUS..STORED_STATUS + STATUS_BYTES];
        if !self.status_known && is_valid(stored, STATUS_KIND, STATUS_BODY) {
            copy(&mut self.cells.status, stored);
        }
        self.status_known = true;
        self.judge_request();
        self.seal_status();
        self.stale = self.cells.bytes[STORED_STATUS..STORED_STATUS + STATUS_BYTES] != self.cells.status;
        self.phase = Phase::Look(Look::ReadSettings);
    }

    fn record_settings(&mut self, verdict: Verdict) {
        copy(&mut self.cells.status[GENERATION..], &self.offered);
        self.cells.status[STATUS_SETTINGS] = verdict as u8;
        self.seal_status();
        self.stale = true;
    }

    fn has_new_settings(&mut self) -> bool {
        if !is_valid(&self.cells.bytes, SETTINGS_KIND, SETTINGS_BYTES) {
            return false;
        }
        copy(&mut self.offered, &self.cells.bytes[GENERATION..GENERATION + GENERATION_BYTES]);
        copy(&mut self.offered[GENERATION_BYTES..], &self.cells.bytes[SETTINGS_CRC..]);
        self.cells.status[STATUS_SETTINGS] == 0
            || self.cells.status[GENERATION..GENERATION + KEY_BYTES] != self.offered
    }

    pub fn take_settings(&mut self) -> Option<&[u8; SETTINGS_BYTES]> {
        if !self.settings_wait() {
            return None;
        }
        self.settings_taken = true;
        self.cells.bytes[HEAD_BYTES..].first_chunk()
    }

    pub fn settings_outcome(&mut self, accepted: bool) {
        if !self.settings_taken {
            return;
        }
        self.settings_taken = false;
        self.record_settings(if accepted { Verdict::Accepted } else { Verdict::Refused });
        self.answered = self.phase == Phase::Look(Look::Offered);
    }
}

impl<B: TagBus, const PROVISION: bool> Tag<B, PROVISION> {
    fn open_or_leave(&mut self, now: Micros) {
        if self.open_mailbox {
            self.phase = Phase::Mail(Mail::Open);
        } else {
            self.look_done(now);
        }
    }

    pub(super) fn conclude_look(&mut self, now: Micros) {
        let news = self.cells.status[STATUS_SETTINGS] != 0 || self.update_verdict() != 0;
        self.session_end = now.wrapping_add(SESSION_US);
        if self.stale && news {
            self.phase = Phase::Look(Look::WriteStatus);
        } else {
            self.open_or_leave(now);
        }
    }

    fn settings_read(&mut self, now: Micros) {
        let fresh = self.has_new_settings();
        self.found |= fresh;
        if fresh && self.guarded {
            self.offer(Phase::Look(Look::Offered), now);
            return;
        }
        if fresh {
            self.record_settings(Verdict::Unprotected);
        }
        self.conclude_look(now);
    }

    pub(super) fn look_complete(&mut self, phase: Look, now: Micros) {
        match phase {
            Look::ReadStatic => {
                self.static_read();
                self.phase = Phase::Look(Look::ReadRows);
            }
            Look::ReadRows => self.rows_read(),
            Look::ReadSettings => self.settings_read(now),
            Look::WriteStatus => {
                self.stale = false;
                self.open_or_leave(now);
            }
            Look::Offered => {}
        }
    }
}
