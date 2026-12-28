use serde::{Deserialize, Serialize};

use super::codec::{put, EncodeError, Rejection};
use super::command::BirthMark;
use super::limits::{is_node, is_record_number};

pub const SWITCHES_PER_FRAME: usize = 32;

const MAX_CLOCK_MS: u64 = 1 << 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchEntry {
    pub number: u8,
    pub mark: BirthMark,
    pub on: bool,
    pub at_ms: u64,
    pub by: u8,
}

impl SwitchEntry {
    const fn in_range(&self) -> bool {
        is_record_number(self.number) && is_node(self.by) && self.at_ms <= MAX_CLOCK_MS
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchPage<'a> {
    pub clock_ms: u64,
    packed: &'a [u8],
}

impl<'a> SwitchPage<'a> {
    #[must_use]
    pub fn pack(entries: &[SwitchEntry]) -> Vec<u8> {
        entries.iter().take(SWITCHES_PER_FRAME).fold(Vec::new(), |mut packed, entry| {
            packed.extend(postcard::to_allocvec(entry).unwrap_or_default());
            packed
        })
    }

    #[must_use]
    pub const fn of(clock_ms: u64, packed: &'a [u8]) -> Self {
        Self { clock_ms, packed }
    }

    pub fn entries(&self) -> impl Iterator<Item = SwitchEntry> + 'a {
        let mut rest = self.packed;
        core::iter::from_fn(move || {
            let (entry, after) = postcard::take_from_bytes::<SwitchEntry>(rest).ok()?;
            rest = after;
            Some(entry)
        })
    }

    pub(super) fn in_range(&self) -> bool {
        self.clock_ms <= MAX_CLOCK_MS && self.entries().all(|entry| entry.in_range())
    }

    pub(super) fn write(&self, out: &mut [u8]) -> Result<usize, EncodeError> {
        let at = put(&self.clock_ms, out)?;
        let place = out.get_mut(at..).and_then(|rest| rest.get_mut(..self.packed.len())).ok_or(EncodeError::TooLarge)?;
        place.copy_from_slice(self.packed);
        Ok(at + self.packed.len())
    }

    pub(super) fn decode(body: &'a [u8]) -> Result<Self, Rejection> {
        let (clock_ms, packed) = postcard::take_from_bytes::<u64>(body).map_err(|_| Rejection::Malformed)?;
        let mut rest = packed;
        while !rest.is_empty() {
            (_, rest) = postcard::take_from_bytes::<SwitchEntry>(rest).map_err(|_| Rejection::Malformed)?;
        }
        Ok(Self { clock_ms, packed })
    }
}
