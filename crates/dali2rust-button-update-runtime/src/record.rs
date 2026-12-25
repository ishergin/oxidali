use std::sync::Arc;

use dali2rust_bsp::slice_layout::SECTOR_BYTES;
use dali2rust_bsp::slice_store_core::RawFlash;
use dali2rust_platform::slice_store::StoreError;
use serde::{Deserialize, Serialize};

use crate::package::{Serial, Version};
use crate::store::{JOURNAL_BYTES, JOURNAL_OFFSET};

const SLOT_BYTES: u32 = 1024;
const SLOTS: u32 = JOURNAL_BYTES / SLOT_BYTES;
const SLOTS_PER_SECTOR: u32 = SECTOR_BYTES / SLOT_BYTES;
const ERASED_BYTE: u8 = 0xFF;
const HEADER_WORDS: usize = 4;
const HEADER_BYTES: usize = HEADER_WORDS * size_of::<u32>();
const PAYLOAD_BYTES_MAX: usize = SLOT_BYTES as usize - HEADER_BYTES;
const SLOT_MAGIC: u32 = u32::from_le_bytes(*b"DBJ4");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonState {
    Waiting,
    Receiving,
    Left,
    Absent,
    Ready,
    Restarting,
    Trying,
    Updated,
    WentBack,
    NoAnswer,
    Refused,
    Incomplete,
    Cancelled,
    Interrupted,
    Unjudged,
    Replaced,
    UpToDate,
    NotStarted,
}

impl ButtonState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Receiving => "receiving",
            Self::Left => "left_the_transfer",
            Self::Absent => "not_answering",
            Self::Ready | Self::Restarting => "restarting",
            Self::Trying => "trying",
            Self::Updated => "updated",
            Self::WentBack => "went_back",
            Self::NoAnswer => "no_answer",
            Self::Refused => "refused",
            Self::Incomplete => "incomplete",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Unjudged => "verdict_unknown",
            Self::Replaced => "replaced",
            Self::UpToDate => "up_to_date",
            Self::NotStarted => "not_started",
        }
    }

    #[must_use]
    pub const fn wants_the_image(self) -> bool {
        matches!(self, Self::Waiting | Self::Receiving | Self::Left | Self::Absent)
    }

    #[must_use]
    pub const fn is_untried(self) -> bool {
        self.wants_the_image() || matches!(self, Self::Ready)
    }

    #[must_use]
    pub const fn is_on_trial(self) -> bool {
        matches!(self, Self::Restarting | Self::Trying)
    }

    #[must_use]
    pub const fn got_the_image(self) -> bool {
        self.is_on_trial() || matches!(self, Self::Updated | Self::WentBack | Self::Unjudged | Self::NotStarted)
    }

    #[must_use]
    pub const fn ends_on_the_new_image(self) -> bool {
        matches!(self, Self::Updated | Self::UpToDate)
    }

    #[must_use]
    pub const fn may_be_in_the_session(self) -> bool {
        self.wants_the_image() || matches!(self, Self::Incomplete | Self::NoAnswer | Self::Replaced)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Sending,
    Trying,
    Completed,
    Cancelled,
    Interrupted,
}

impl Phase {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sending => "sending",
            Self::Trying => "trying",
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    #[must_use]
    pub const fn is_running(self) -> bool {
        matches!(self, Self::Sending | Self::Trying)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonProgress {
    pub short_address: u8,
    pub serial: Serial,
    pub from_version: Option<Version>,
    pub state: ButtonState,
    pub joined: bool,
}

impl ButtonProgress {
    #[must_use]
    pub const fn waiting(short_address: u8, serial: Serial) -> Self {
        Self { short_address, serial, from_version: None, state: ButtonState::Waiting, joined: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRecord {
    pub operation_key: String,
    pub adapter_id: u8,
    pub version: Version,
    pub session: [u8; 8],
    pub pages: u32,
    pub next_block: u32,
    pub sent: u32,
    pub phase: Phase,
    pub session_open: bool,
    pub cancelled: bool,
    pub buttons: Vec<ButtonProgress>,
}

impl UpdateRecord {
    pub(crate) fn interrupt(&mut self) {
        let stopped = if self.cancelled { ButtonState::Cancelled } else { ButtonState::Interrupted };
        self.settle(ButtonState::is_untried, stopped);
        self.phase = self.phase_after_the_transfer();
    }

    pub(crate) fn phase_after_the_transfer(&self) -> Phase {
        if self.any(ButtonState::is_on_trial) { Phase::Trying } else { self.last_phase() }
    }

    pub(crate) fn last_phase(&self) -> Phase {
        if self.cancelled {
            Phase::Cancelled
        } else if self.any(|state| matches!(state, ButtonState::Interrupted | ButtonState::Unjudged)) {
            Phase::Interrupted
        } else {
            Phase::Completed
        }
    }

    pub(crate) fn settle(&mut self, wanted: impl Fn(ButtonState) -> bool, state: ButtonState) {
        self.buttons.iter_mut().filter(|button| wanted(button.state)).for_each(|button| button.state = state);
    }

    pub(crate) fn any(&self, wanted: impl Fn(ButtonState) -> bool) -> bool {
        self.buttons.iter().any(|button| wanted(button.state))
    }

    #[must_use]
    pub fn chose(&self, short_address: u8, serial: Serial) -> bool {
        self.buttons.iter().any(|button| (button.short_address, button.serial) == (short_address, serial))
    }

    #[must_use]
    pub fn percent(&self) -> u32 {
        let pages = self.pages.max(1);
        self.sent.min(pages) * 100 / pages
    }

    #[must_use]
    pub fn can_be_cancelled(&self) -> bool {
        self.phase == Phase::Sending && self.any(ButtonState::is_untried)
    }

    #[must_use]
    pub fn holds_the_bus(&self) -> bool {
        self.phase == Phase::Sending && self.any(|state| state.is_untried() && state != ButtonState::Absent)
    }
}

pub struct Journal {
    flash: Arc<dyn RawFlash>,
    slot: u32,
    sequence: u32,
}

const fn slot_offset(slot: u32) -> u32 {
    JOURNAL_OFFSET + slot * SLOT_BYTES
}

impl Journal {
    #[must_use]
    pub fn open(flash: Arc<dyn RawFlash>) -> (Self, Option<UpdateRecord>) {
        let mut journal = Self { flash, slot: SLOTS - 1, sequence: 0 };
        let mut newest = None;
        for slot in 0..SLOTS {
            let Some((sequence, record)) = journal.read(slot) else { continue };
            if newest.is_none() || sequence > journal.sequence {
                (journal.slot, journal.sequence) = (slot, sequence);
                newest = Some(record);
            }
        }
        (journal, newest)
    }

    fn read(&self, slot: u32) -> Option<(u32, UpdateRecord)> {
        let mut bytes = vec![0; SLOT_BYTES as usize];
        self.flash.read(slot_offset(slot), &mut bytes).ok()?;
        let (header, payload) = bytes.split_at(HEADER_BYTES);
        let word = |at: usize| u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
        let (sequence, length) = (word(4), word(8));
        let payload = payload.get(..length as usize).filter(|_| word(0) == SLOT_MAGIC)?;
        let intact = self.checksum(sequence, payload) == word(12);
        postcard::from_bytes(payload).ok().filter(|_| intact).map(|record| (sequence, record))
    }

    fn checksum(&self, sequence: u32, payload: &[u8]) -> u32 {
        self.flash.crc32(self.flash.crc32(0, &sequence.to_le_bytes()), payload)
    }

    fn is_blank(&self, slot: u32) -> bool {
        let mut bytes = vec![0; SLOT_BYTES as usize];
        self.flash.read(slot_offset(slot), &mut bytes).is_ok() && bytes.iter().all(|byte| *byte == ERASED_BYTE)
    }

    fn next_slot(&self) -> u32 {
        let next = self.slot + 1;
        let usable = next % SLOTS_PER_SECTOR == 0 || self.is_blank(next);
        (if usable { next } else { next.next_multiple_of(SLOTS_PER_SECTOR) }) % SLOTS
    }

    pub fn write(&mut self, record: &UpdateRecord) -> Result<(), StoreError> {
        let payload = postcard::to_allocvec(record).map_err(|error| StoreError::Backend(format!("{error}")))?;
        if payload.len() > PAYLOAD_BYTES_MAX {
            return Err(StoreError::TooLarge { len: payload.len(), capacity: PAYLOAD_BYTES_MAX });
        }
        self.slot = self.next_slot();
        self.sequence = self.sequence.wrapping_add(1);
        if self.slot % SLOTS_PER_SECTOR == 0 {
            self.flash.erase(slot_offset(self.slot), SECTOR_BYTES)?;
        }
        let words = [SLOT_MAGIC, self.sequence, payload.len() as u32, self.checksum(self.sequence, &payload)];
        let mut slot: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        slot.extend(payload);
        self.flash.write(slot_offset(self.slot), &slot)
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{FixedText32, OperationKey};
    use dali2rust_domain::dali::dev103::MAX_SHORT_ADDRESS;
    use dali2rust_test_support::NorFlash;

    use super::*;

    const WRITES_PAST_BOTH_SECTORS: u32 = 3 * SLOTS + 1;

    fn record(next_block: u32) -> UpdateRecord {
        let button = |short_address| ButtonProgress {
            short_address, serial: [255; 8], from_version: Some([255; 2]), state: ButtonState::NotStarted, joined: true,
        };
        UpdateRecord {
            operation_key: "k".repeat(32),
            adapter_id: u8::MAX,
            version: [255; 2],
            session: [255; 8],
            pages: u32::MAX,
            next_block,
            sent: u32::MAX,
            phase: Phase::Interrupted,
            session_open: true,
            cancelled: true,
            buttons: (0..=MAX_SHORT_ADDRESS).map(button).collect(),
        }
    }

    fn reopened(flash: &Arc<NorFlash>) -> (Journal, Option<u32>) {
        let (journal, found) = Journal::open(Arc::clone(flash) as _);
        let next_block = found.map(|found| {
            assert_eq!(found, record(found.next_block));
            found.next_block
        });
        (journal, next_block)
    }

    #[test]
    fn the_longest_record_fits_a_slot_and_its_key_the_bus() {
        let bytes = postcard::to_allocvec(&record(u32::MAX)).expect("a record");
        assert!(bytes.len() <= PAYLOAD_BYTES_MAX, "{} B", bytes.len());
        let longest = OperationKey::whole(&"k".repeat(64));
        assert_eq!(longest.as_str().len(), record(0).operation_key.len(), "{}", size_of::<FixedText32>());
    }

    #[test]
    fn every_write_is_the_one_a_restart_finds() {
        let flash = Arc::new(NorFlash::default());
        assert_eq!(reopened(&flash).1, None);
        for next_block in 0..WRITES_PAST_BOTH_SECTORS {
            reopened(&flash).0.write(&record(next_block)).expect("a write");
            assert_eq!(reopened(&flash).1, Some(next_block));
        }
    }

    #[test]
    fn a_damaged_record_is_passed_by() {
        let flash = Arc::new(NorFlash::default());
        let mut journal = reopened(&flash).0;
        (0..2).for_each(|next_block| journal.write(&record(next_block)).expect("a write"));
        flash.flip_a_bit(slot_offset(1) + HEADER_BYTES as u32 + 5);
        assert_eq!(Journal::open(Arc::clone(&flash) as _).1, Some(record(0)));
    }

    #[test]
    fn an_erase_the_power_cut_leaves_the_record_before_it() {
        let mut cut = 0;
        for write in 1..=2 * SLOTS {
            for erased in [0, SLOT_BYTES as usize, SECTOR_BYTES as usize / 2 + 1] {
                let flash = Arc::new(NorFlash::default());
                let mut journal = reopened(&flash).0;
                (0..write).for_each(|next_block| journal.write(&record(next_block)).expect("a write"));
                flash.cut_the_power_inside_an_erase(0, erased);
                let lost = u32::from(journal.write(&record(write)).is_err());
                cut += lost;
                flash.restore_the_power();
                let (mut journal, found) = reopened(&flash);
                assert_eq!(found, Some(write - lost), "write {write}, {erased} B erased");
                journal.write(&record(write + 1)).expect("a write after the restart");
                assert_eq!(reopened(&flash).1, Some(write + 1), "write {write}, {erased} B erased");
            }
        }
        assert_eq!(cut, 2 * SLOTS / SLOTS_PER_SECTOR * 3, "no erase was cut");
    }

    #[test]
    fn a_write_the_power_cut_leaves_the_record_before_it() {
        let whole = HEADER_BYTES + postcard::to_allocvec(&record(1)).expect("a record").len();
        for write in 1..=2 * SLOTS {
            for written in [0, HEADER_BYTES, whole - 1] {
                let flash = Arc::new(NorFlash::default());
                let mut journal = reopened(&flash).0;
                (0..write).for_each(|next_block| journal.write(&record(next_block)).expect("a write"));
                flash.cut_the_power_after(written);
                assert!(journal.write(&record(write)).is_err());
                flash.restore_the_power();
                let (mut journal, found) = reopened(&flash);
                assert_eq!(found, Some(write - 1), "write {write}, {written} B");
                journal.write(&record(write + 1)).expect("a write after the restart");
                assert_eq!(reopened(&flash).1, Some(write + 1), "write {write}, {written} B");
            }
        }
    }
}
