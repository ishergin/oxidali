use core::cmp::Reverse;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use dali2rust_platform::slice_store::{SliceKey, SliceStore, SliceWriteSession, StoreError};

use crate::slice_layout::{
    choose_bank, slot_geometry, slot_index, BankChoice, SlotGeometry, BANK_HEADER_BYTES as HEADER_BYTES,
    TOTAL_SLOT_COUNT,
};

const BANK_MAGIC: u32 = 0x4453_4C31;

const ERASED_BYTE: u8 = 0xFF;

const ERASE_SCAN_CHUNK_BYTES: usize = 256;

const IO_CHUNK_BYTES: usize = 1024;

const LOAD_ATTEMPTS: u32 = 3;

pub trait RawFlash: Send + Sync {
    fn read(&self, offset: u32, buf: &mut [u8]) -> Result<(), StoreError>;
    fn write(&self, offset: u32, bytes: &[u8]) -> Result<(), StoreError>;
    fn erase(&self, offset: u32, len: u32) -> Result<(), StoreError>;
    fn crc32(&self, seed: u32, bytes: &[u8]) -> u32;
    fn note_commit(&self) {}
}

pub(crate) struct BankHeader {
    pub seq: u32,
    pub len: u32,
    pub crc: u32,
}

impl BankHeader {
    fn decode(raw: &[u8; HEADER_BYTES as usize]) -> Option<Self> {
        let word = |i: usize| u32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
        (word(0) == BANK_MAGIC).then(|| Self {
            seq: word(4),
            len: word(8),
            crc: word(12),
        })
    }

    fn encode(&self) -> [u8; HEADER_BYTES as usize] {
        let mut raw = [0u8; HEADER_BYTES as usize];
        raw[0..4].copy_from_slice(&BANK_MAGIC.to_le_bytes());
        raw[4..8].copy_from_slice(&self.seq.to_le_bytes());
        raw[8..12].copy_from_slice(&self.len.to_le_bytes());
        raw[12..16].copy_from_slice(&self.crc.to_le_bytes());
        raw
    }
}

#[derive(Default)]
struct SlotMemory {
    served: ServedBank,
    erased: AtomicU8,
    writing: AtomicBool,
}

const SERVED_BANK_BITS: u32 = 8;
const SERVED_BANK_MASK: u32 = (1 << SERVED_BANK_BITS) - 1;

#[derive(Default)]
struct ServedBank(AtomicU32);

impl ServedBank {
    fn snapshot(&self) -> u32 {
        self.0.load(Ordering::Acquire)
    }

    fn bank(&self) -> Option<u8> {
        match self.snapshot() & SERVED_BANK_MASK {
            0 => None,
            packed => u8::try_from(packed - 1).ok(),
        }
    }

    fn committed(&self, bank: u8) {
        let _ = self.0.fetch_update(Ordering::AcqRel, Ordering::Acquire, |word| {
            let generation = (word >> SERVED_BANK_BITS).wrapping_add(1);
            Some(generation << SERVED_BANK_BITS | (u32::from(bank) + 1))
        });
    }

    fn read_unless_moved(&self, seen: u32, bank: u8) {
        let read = (seen & !SERVED_BANK_MASK) | (u32::from(bank) + 1);
        let _ = self.0.compare_exchange(seen, read, Ordering::AcqRel, Ordering::Relaxed);
    }
}

struct WriteClaim<'a>(&'a AtomicBool);

impl<'a> WriteClaim<'a> {
    fn take(writing: &'a AtomicBool) -> Result<Self, StoreError> {
        writing
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self(writing))
            .map_err(|_| StoreError::Deferred)
    }
}

impl Drop for WriteClaim<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SlotMemory {
    fn get(cell: &AtomicU8) -> Option<u8> {
        match cell.load(Ordering::Relaxed) {
            0 => None,
            packed => Some(packed - 1),
        }
    }

    fn set(cell: &AtomicU8, bank: u8) {
        cell.store(bank + 1, Ordering::Relaxed);
    }

    fn clear(cell: &AtomicU8) {
        cell.store(0, Ordering::Relaxed);
    }

}

#[derive(Default)]
struct PassedOver {
    failed_crc: Vec<(u8, u32)>,
    unread: Vec<(u8, StoreError)>,
}

impl PassedOver {
    fn report(&self, key: SliceKey) {
        for (bank, seq) in &self.failed_crc {
            log::warn!("slice store: {} bank {bank} (seq {seq}) failed CRC; the other bank answers if it can", key.label());
        }
        for (bank, error) in &self.unread {
            log::warn!("slice store: {} bank {bank} could not be read: {error}; the other bank answers if it can", key.label());
        }
    }

    fn cause(mut self) -> StoreError {
        self.unread.pop().map_or(StoreError::Missing, |(_, error)| error)
    }
}

pub struct SliceStoreCore<F: RawFlash> {
    flash: F,
    slots: Vec<SlotMemory>,
}

impl<F: RawFlash> SliceStoreCore<F> {
    pub fn new(flash: F) -> Self {
        Self {
            flash,
            slots: (0..TOTAL_SLOT_COUNT).map(|_| SlotMemory::default()).collect(),
        }
    }

    fn memory(&self, key: SliceKey) -> Option<&SlotMemory> {
        slot_index(key).and_then(|index| self.slots.get(index as usize))
    }

    fn erase_bank(&self, slot: &SlotGeometry, bank: u8) -> Result<(), StoreError> {
        self.flash.erase(slot.bank_offset(bank), slot.bank_bytes)
    }

    fn header(&self, slot: &SlotGeometry, bank: u8) -> Result<Option<BankHeader>, StoreError> {
        let mut raw = [0u8; HEADER_BYTES as usize];
        self.flash.read(slot.bank_offset(bank), &mut raw)?;
        Ok(BankHeader::decode(&raw))
    }

    fn banks_that_read(&self, slot: &SlotGeometry) -> (Vec<(u8, BankHeader)>, PassedOver) {
        let (mut found, mut passed_over) = (Vec::new(), PassedOver::default());
        for bank in 0..2u8 {
            match self.header(slot, bank) {
                Ok(Some(header)) if header.len <= slot.bank_bytes - HEADER_BYTES => found.push((bank, header)),
                Ok(_) => {}
                Err(error) => passed_over.unread.push((bank, error)),
            }
        }
        found.sort_unstable_by_key(|(_, header)| Reverse(header.seq));
        (found, passed_over)
    }

    fn candidate_banks(&self, slot: &SlotGeometry) -> Result<Vec<(u8, BankHeader)>, StoreError> {
        let (found, passed_over) = self.banks_that_read(slot);
        if passed_over.unread.is_empty() { Ok(found) } else { Err(passed_over.cause()) }
    }

    fn payload(&self, slot: &SlotGeometry, bank: u8, len: u32) -> Result<Vec<u8>, StoreError> {
        let mut payload = vec![0u8; len as usize];
        let base = slot.bank_offset(bank) + HEADER_BYTES;
        for (index, chunk) in payload.chunks_mut(IO_CHUNK_BYTES).enumerate() {
            self.flash.read(base + (index * IO_CHUNK_BYTES) as u32, chunk)?;
        }
        Ok(payload)
    }

    fn newest_that_passes(&self, slot: &SlotGeometry) -> (Option<(u8, Vec<u8>)>, PassedOver) {
        let (banks, mut passed_over) = self.banks_that_read(slot);
        for (bank, header) in banks {
            match self.payload(slot, bank, header.len) {
                Ok(payload) if self.flash.crc32(0, &payload) == header.crc => return (Some((bank, payload)), passed_over),
                Ok(_) => passed_over.failed_crc.push((bank, header.seq)),
                Err(error) => passed_over.unread.push((bank, error)),
            }
        }
        (None, passed_over)
    }

    fn current_bank(&self, slot: &SlotGeometry) -> Result<Option<(u8, BankHeader)>, StoreError> {
        Ok(self.candidate_banks(slot)?.into_iter().next())
    }

    fn is_erased(&self, slot: &SlotGeometry, bank: u8) -> Result<bool, StoreError> {
        let mut buf = [0u8; ERASE_SCAN_CHUNK_BYTES];
        let base = slot.bank_offset(bank);
        let mut offset = 0u32;
        while offset < slot.bank_bytes {
            let take = ERASE_SCAN_CHUNK_BYTES.min((slot.bank_bytes - offset) as usize);
            let chunk = &mut buf[..take];
            self.flash.read(base + offset, chunk)?;
            if chunk.iter().any(|b| *b != ERASED_BYTE) {
                return Ok(false);
            }
            offset += take as u32;
        }
        Ok(true)
    }
}

impl<F: RawFlash> SliceStore for SliceStoreCore<F> {
    fn load(&self, key: SliceKey) -> Result<Vec<u8>, StoreError> {
        let (Some(slot), Some(memory)) = (slot_geometry(key), self.memory(key)) else {
            return Err(StoreError::Missing);
        };
        for _ in 0..LOAD_ATTEMPTS {
            let seen = memory.served.snapshot();
            let (read, passed_over) = self.newest_that_passes(&slot);
            if read.is_none() && memory.served.snapshot() != seen {
                continue;
            }
            passed_over.report(key);
            let (bank, payload) = read.ok_or_else(|| passed_over.cause())?;
            memory.served.read_unless_moved(seen, bank);
            return Ok(payload);
        }
        Err(StoreError::Deferred)
    }

    fn begin_write(&self, key: SliceKey) -> Result<Box<dyn SliceWriteSession + '_>, StoreError> {
        let slot = slot_geometry(key)
            .ok_or_else(|| StoreError::Backend(format!("no slot reserved for {}", key.label())))?;
        let memory = self.memory(key);
        let claim = memory.map(|m| WriteClaim::take(&m.writing)).transpose()?;
        let current = self.current_bank(&slot)?;
        let seq = current.as_ref().map_or(1, |(_, header)| header.seq + 1);
        let BankChoice { keep, target } = choose_bank(
            memory.and_then(|m| m.served.bank()),
            current.as_ref().map(|(bank, _)| *bank),
        );

        let known_erased = memory
            .and_then(|m| SlotMemory::get(&m.erased))
            .is_some_and(|bank| bank == target);
        if !known_erased && !self.is_erased(&slot, target)? {
            self.erase_bank(&slot, target)?;
        }
        if let Some(memory) = memory {
            SlotMemory::clear(&memory.erased);
        }
        Ok(Box::new(CoreWriteSession {
            store: self,
            _claim: claim,
            slot,
            key,
            target,
            stale: keep,
            seq,
            written: 0,
            crc: 0,
            failed: false,
        }))
    }
}

struct CoreWriteSession<'a, F: RawFlash> {
    store: &'a SliceStoreCore<F>,
    _claim: Option<WriteClaim<'a>>,
    slot: SlotGeometry,
    key: SliceKey,
    target: u8,
    stale: Option<u8>,
    seq: u32,
    written: u32,
    crc: u32,
    failed: bool,
}

impl<F: RawFlash> CoreWriteSession<'_, F> {
    fn capacity(&self) -> u32 {
        self.slot.bank_bytes - HEADER_BYTES
    }
}

impl<F: RawFlash> SliceWriteSession for CoreWriteSession<'_, F> {
    fn append(&mut self, chunk: &[u8]) -> Result<(), StoreError> {
        if self.failed {
            return Err(StoreError::Backend("session already failed".to_string()));
        }
        let end = self.written + chunk.len() as u32;
        if end > self.capacity() {
            self.failed = true;
            return Err(StoreError::TooLarge {
                len: end as usize,
                capacity: self.capacity() as usize,
            });
        }
        let offset = self.slot.bank_offset(self.target) + HEADER_BYTES + self.written;
        if let Err(e) = self.store.flash.write(offset, chunk) {
            self.failed = true;
            return Err(e);
        }
        self.crc = self.store.flash.crc32(self.crc, chunk);
        self.written = end;
        Ok(())
    }

    fn commit(self: Box<Self>) -> Result<(), StoreError> {
        if self.failed {
            return Err(StoreError::Backend("commit after failed append".to_string()));
        }
        let header = BankHeader {
            seq: self.seq,
            len: self.written,
            crc: self.crc,
        };
        self.store.flash.note_commit();
        self.store
            .flash
            .write(self.slot.bank_offset(self.target), &header.encode())?;

        if let Some(memory) = self.store.memory(self.key) {
            memory.served.committed(self.target);
        }
        if let Some(stale) = self.stale {
            match self.store.erase_bank(&self.slot, stale) {
                Ok(()) => {
                    if let Some(memory) = self.store.memory(self.key) {
                        SlotMemory::set(&memory.erased, stale);
                    }
                }
                Err(e) => log::warn!("slice store: stale bank erase deferred: {e}"),
            }
        }
        Ok(())
    }

    fn abort(self: Box<Self>) {
    }
}

#[cfg(test)]
mod tests;
