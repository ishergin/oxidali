use super::format::{copy, FIELD_REGISTER, RF_REGISTER};
use super::protect::Protect;
use super::{read, write, Access, Phase, Place, Tag, TagBus, TagResult, Task, RELEASE_US};
use crate::time::Micros;

pub const TEXT_CAPACITY: usize = 55;

const FIELD_ON: u8 = 4;
const SUPPLY_ON: u8 = 8;
const RF_SLEEP: u8 = 2;
const RF_OCCUPIED: u8 = 7;
const CC_BYTES: usize = 4;
const TLV_OFFSET: usize = 4;
const LENGTH_OFFSET: usize = 5;
const RECORD_OFFSET: usize = 6;
const CC_MAGIC: u8 = 0xE1;
const CC_WRITABLE: u8 = 0x40;
const CC_READ_ONLY: u8 = 0x43;
const CC_LENGTH: u8 = 0x3F;
const CC_LEGACY_LENGTH: u8 = 0x40;
const TLV_NDEF: u8 = 3;
const TLV_END: u8 = 0xFE;
const NDEF_SHORT_WELL_KNOWN: u8 = 0xD1;
const PREFIX: usize = 7;
const HEAD_AND_PAYLOAD_LENGTH: usize = 4;
const RECORD_CAPACITY: usize = PREFIX + TEXT_CAPACITY + 1;
const EEPROM_ROW: usize = 16;
const EEPROM_CHUNK: usize = 8;
const CAPABILITY: [u8; CC_BYTES] = [CC_MAGIC, CC_WRITABLE, CC_LENGTH, 0];
const EMPTY_TLV: [u8; 3] = [TLV_NDEF, 0, TLV_END];
const IDENTITY: &[u8; 17] = b"OXIDALI DB4B UID=";
const UID_WORDS: usize = 3;
const HEX_DIGITS: usize = 8;
const NIBBLE_BITS: usize = 4;

pub(super) const HEADER_BYTES: usize = RECORD_OFFSET;

const READ_BACK: Place = Place::Bytes(0);
const RECORD_AT: usize = RECORD_CAPACITY;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Radio {
    CheckField,
    ReadRf,
    SleepRf,
    VerifySleep,
    ResetPointer,
    Release,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Text {
    ReadHeader,
    ReadRecord,
    WriteEmpty,
    WriteCapabilityBody,
    WriteCapabilityMagic,
    WriteRecord,
    VerifyRecord,
    WriteLength,
    CheckLength,
}

const fn is_erased(byte: u8) -> bool {
    byte == 0 || byte == u8::MAX
}

const fn is_text(byte: u8) -> bool {
    matches!(byte, b' '..=b'~')
}

const fn prefix(text_length: usize) -> [u8; PREFIX] {
    [NDEF_SHORT_WELL_KNOWN, 1, (text_length + PREFIX - HEAD_AND_PAYLOAD_LENGTH) as u8, b'T', 2, b'e', b'n']
}

const fn hex(nibble: u32) -> u8 {
    let digit = (nibble & 0xF) as u8;
    if digit < 10 { b'0' + digit } else { b'A' + digit - 10 }
}

const _: () = assert!(2 * RECORD_CAPACITY <= super::SETTINGS_RECORD);

impl<B, const PROVISION: bool> Tag<B, PROVISION> {
    pub(super) fn prepare(&mut self, task: Task) -> bool {
        if !PROVISION || self.is_pending() {
            return false;
        }
        self.result = TagResult::Busy;
        self.task = task;
        self.phase = Phase::Start;
        self.offset = 0;
        true
    }

    #[must_use]
    pub fn text(&self) -> &[u8] {
        let end = self.text.iter().position(|&byte| byte == 0).unwrap_or(TEXT_CAPACITY);
        self.text.get(..end).filter(|_| self.result == TagResult::Ok).unwrap_or_default()
    }

    pub fn request_read(&mut self) -> bool {
        let taken = self.prepare(Task::Read);
        if taken {
            self.text = [0; TEXT_CAPACITY];
        }
        taken
    }

    pub fn request_text(&mut self, text: &[u8]) -> bool {
        let fits = (1..=TEXT_CAPACITY).contains(&text.len()) && text.iter().copied().all(is_text);
        if !fits || !self.prepare(Task::Publish) {
            return false;
        }
        self.text = [0; TEXT_CAPACITY];
        copy(&mut self.text, text);
        self.length = (PREFIX + text.len()) as u8;
        let record = &mut self.cells.bytes[RECORD_AT..];
        copy(record, &prefix(text.len()));
        copy(&mut record[PREFIX..], text);
        copy(record.get_mut(PREFIX + text.len()..).unwrap_or_default(), &[TLV_END]);
        true
    }

    pub fn request_device_info(&mut self, uid: [u32; UID_WORDS]) -> bool {
        let mut text = [0; IDENTITY.len() + UID_WORDS * HEX_DIGITS];
        copy(&mut text, IDENTITY);
        let digits = uid.iter().flat_map(|word| (0..HEX_DIGITS).rev().map(move |digit| word >> (digit * NIBBLE_BITS)));
        for (to, digit) in text[IDENTITY.len()..].iter_mut().zip(digits) {
            *to = hex(digit);
        }
        self.request_text(&text)
    }

    fn is_header_empty(&self) -> bool {
        let [magic, body @ .., tlv, length] = self.cells.header;
        let known = body.iter().zip(&CAPABILITY[1..]).all(|(&byte, &wanted)| is_erased(byte) || byte == wanted);
        is_erased(magic) && known && is_erased(length) && (is_erased(tlv) || tlv == TLV_NDEF)
    }

    const fn is_capability_readable(&self) -> bool {
        let header = &self.cells.header;
        header[0] == CC_MAGIC
            && matches!(header[1], CC_WRITABLE | CC_READ_ONLY)
            && matches!(header[2], CC_LENGTH | CC_LEGACY_LENGTH)
            && header[TLV_OFFSET] == TLV_NDEF
    }

    fn matches_record(&self) -> bool {
        let count = usize::from(self.length) + 1;
        self.cells.bytes.get(..count) == self.cells.bytes.get(RECORD_AT..RECORD_AT + count)
    }

    fn decode_text(&mut self) -> bool {
        let stored = self.cells.bytes.get(..=usize::from(self.stored_length)).unwrap_or_default();
        let Some((text, [TLV_END])) = stored.split_last_chunk().map(|(text, end)| (text, *end)) else {
            return false;
        };
        let Some((head, text)) = text.split_at_checked(PREFIX) else {
            return false;
        };
        if text.is_empty() || head != prefix(text.len()) || !text.iter().copied().all(is_text) {
            return false;
        }
        self.text = [0; TEXT_CAPACITY];
        copy(&mut self.text, text);
        true
    }

    fn write_literal(&mut self, offset: usize, bytes: &[u8]) -> Access {
        copy(&mut self.cells.bytes, bytes);
        write(offset as u16, READ_BACK, bytes.len())
    }

    fn write_chunk(&self) -> Access {
        let offset = usize::from(self.offset);
        let remaining = usize::from(self.length) + 1 - offset;
        let row = EEPROM_ROW - (RECORD_OFFSET + offset) % EEPROM_ROW;
        let count = remaining.min(row).min(EEPROM_CHUNK);
        write((RECORD_OFFSET + offset) as u16, Place::Bytes((RECORD_AT + offset) as u8), count)
    }

    pub(super) fn radio_access(&mut self, phase: Radio) -> Access {
        match phase {
            Radio::CheckField => read(FIELD_REGISTER, Place::Single, 1),
            Radio::ReadRf | Radio::VerifySleep | Radio::ResetPointer => read(RF_REGISTER, Place::Single, 1),
            Radio::SleepRf => {
                self.cells.single = [self.rf | RF_SLEEP];
                write(RF_REGISTER, Place::Single, 1)
            }
            Radio::Release => {
                self.cells.single = [self.rf];
                write(RF_REGISTER, Place::Single, 1)
            }
        }
    }

    pub(super) fn text_access(&mut self, phase: Text) -> Access {
        match phase {
            Text::ReadHeader | Text::CheckLength => read(0, Place::Header, HEADER_BYTES),
            Text::ReadRecord => read(RECORD_OFFSET as u16, READ_BACK, usize::from(self.stored_length) + 1),
            Text::WriteEmpty => self.write_literal(TLV_OFFSET, &EMPTY_TLV),
            Text::WriteCapabilityBody => self.write_literal(1, &CAPABILITY[1..]),
            Text::WriteCapabilityMagic => self.write_literal(0, &CAPABILITY[..1]),
            Text::WriteRecord => self.write_chunk(),
            Text::VerifyRecord => read(RECORD_OFFSET as u16, READ_BACK, usize::from(self.length) + 1),
            Text::WriteLength => {
                self.cells.single = [self.length];
                write(LENGTH_OFFSET as u16, Place::Single, 1)
            }
        }
    }
}

impl<B: TagBus, const PROVISION: bool> Tag<B, PROVISION> {
    pub(super) fn power_off(&mut self, result: TagResult) {
        self.shut();
        self.result = result;
    }

    pub(super) fn finish(&mut self, result: TagResult, now: Micros) {
        if !self.restore_rf {
            self.power_off(result);
            return;
        }
        self.outcome = result;
        let presenting = self.phase == Phase::Protect(Protect::PresentPassword);
        self.phase = Phase::Radio(if presenting { Radio::ResetPointer } else { Radio::Release });
        self.session_end = now.wrapping_add(RELEASE_US);
    }

    fn field_checked(&mut self, now: Micros) {
        let [field] = self.cells.single;
        if field & FIELD_ON != 0 {
            self.finish(TagResult::RfActive, now);
        } else if field & SUPPLY_ON == 0 {
            self.finish(TagResult::IoError, now);
        } else {
            self.phase = Phase::Radio(Radio::ReadRf);
        }
    }

    fn rf_read(&mut self, now: Micros) {
        [self.rf] = self.cells.single;
        if self.rf & RF_OCCUPIED != 0 {
            self.finish(TagResult::RfActive, now);
        } else {
            self.restore_rf = true;
            self.phase = Phase::Radio(Radio::SleepRf);
        }
    }

    fn sleep_verified(&mut self, now: Micros) {
        if self.cells.single[0] & RF_SLEEP == 0 {
            self.finish(TagResult::IoError, now);
        } else if matches!(self.task, Task::Protect(_)) {
            self.phase = Phase::Protect(Protect::PresentPassword);
        } else {
            self.phase = Phase::Text(Text::ReadHeader);
        }
    }

    pub(super) fn radio_complete(&mut self, phase: Radio, now: Micros) {
        match phase {
            Radio::CheckField => self.field_checked(now),
            Radio::ReadRf => self.rf_read(now),
            Radio::SleepRf => self.phase = Phase::Radio(Radio::VerifySleep),
            Radio::VerifySleep => self.sleep_verified(now),
            Radio::ResetPointer => self.phase = Phase::Radio(Radio::Release),
            Radio::Release => self.power_off(self.outcome),
        }
    }

    fn header_read(&mut self, now: Micros) {
        let publishing = self.task == Task::Publish;
        let length = self.cells.header[LENGTH_OFFSET];
        let next = if self.is_header_empty() {
            if publishing { Ok(Text::WriteEmpty) } else { Err(TagResult::Empty) }
        } else if !self.is_capability_readable() || usize::from(length) >= RECORD_CAPACITY {
            Err(TagResult::Format)
        } else if length != 0 {
            self.stored_length = length;
            Ok(Text::ReadRecord)
        } else if !publishing {
            Err(TagResult::Empty)
        } else if self.cells.header.starts_with(&CAPABILITY) {
            Ok(Text::WriteRecord)
        } else {
            Err(TagResult::Occupied)
        };
        self.follow(next, now);
    }

    fn follow(&mut self, next: Result<Text, TagResult>, now: Micros) {
        match next {
            Ok(phase) => self.phase = Phase::Text(phase),
            Err(result) => self.finish(result, now),
        }
    }

    fn record_read(&mut self, now: Micros) {
        let result = if self.task == Task::Publish {
            let identical = self.length == self.stored_length && self.matches_record();
            if identical { TagResult::Ok } else { TagResult::Occupied }
        } else if self.decode_text() {
            TagResult::Ok
        } else {
            TagResult::Format
        };
        self.finish(result, now);
    }

    fn chunk_written(&mut self) {
        self.offset += self.access.transfer.count;
        if self.offset == self.length + 1 {
            self.phase = Phase::Text(Text::VerifyRecord);
        }
    }

    fn length_checked(&mut self, now: Micros) {
        let published = self.is_capability_readable() && self.cells.header[LENGTH_OFFSET] == self.length;
        self.finish(if published { TagResult::Ok } else { TagResult::IoError }, now);
    }

    pub(super) fn text_complete(&mut self, phase: Text, now: Micros) {
        match phase {
            Text::ReadHeader => self.header_read(now),
            Text::ReadRecord => self.record_read(now),
            Text::WriteEmpty => self.phase = Phase::Text(Text::WriteCapabilityBody),
            Text::WriteCapabilityBody => self.phase = Phase::Text(Text::WriteCapabilityMagic),
            Text::WriteCapabilityMagic => self.phase = Phase::Text(Text::WriteRecord),
            Text::WriteRecord => self.chunk_written(),
            Text::VerifyRecord => {
                let next = if self.matches_record() { Ok(Text::WriteLength) } else { Err(TagResult::IoError) };
                self.follow(next, now);
            }
            Text::WriteLength => self.phase = Phase::Text(Text::CheckLength),
            Text::CheckLength => self.length_checked(now),
        }
    }
}
