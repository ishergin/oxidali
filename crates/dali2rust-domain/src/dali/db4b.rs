use dali2rust_button_record::PortMode;
use dali2rust_button_record::bank::{FORMAT_VERSION, SETTINGS_AT, SETTINGS_LAST, UNLOCKED};
pub use dali2rust_button_record::bank::{crc16, SETTINGS_BANK};
pub use dali2rust_button_record as record;
pub use dali2rust_button_record::statistics::STATISTICS_BANK;
use dali2rust_button_record::statistics::{Counter, COUNTERS, COUNTERS_AT, COUNTER_BYTES, FORMAT_AT};
pub use dali2rust_button_record::{Settings, SETTINGS_BYTES};
use dali2rust_contracts::msg::{
    ButtonCounters, ButtonIdentity, ButtonPortMode, ButtonSettingsChunk, BUTTON_COUNTERS, BUTTON_SETTINGS_CHUNK_BYTES,
};

use super::banks::identity::MASK;
use super::dev103::instance_type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BankSpan {
    pub bank: u8,
    pub start: u16,
    pub length: u16,
}

const IDENTITY_BANK: u8 = 0;

const GTIN_LEN: usize = 6;
const VERSION_LEN: usize = 2;
const SERIAL_LEN: usize = 8;
pub const IDENTITY_LEN: usize = GTIN_LEN + VERSION_LEN + SERIAL_LEN + VERSION_LEN;
pub type ButtonSerial = [u8; SERIAL_LEN];
const SERIAL_MARK: [u8; 2] = [0xDB, 0x4B];
pub const HEADER_LEN: usize = 8;

// IEC 62386-103 §9.10.6
pub const LAST_BANK: BankSpan = BankSpan { bank: IDENTITY_BANK, start: 0x02, length: 1 };
pub const IDENTITY: BankSpan = BankSpan { bank: IDENTITY_BANK, start: 0x03, length: IDENTITY_LEN as u16 };
pub const MARK: BankSpan = BankSpan {
    bank: IDENTITY_BANK,
    start: IDENTITY.start + (GTIN_LEN + VERSION_LEN) as u16,
    length: SERIAL_MARK.len() as u16,
};
pub const HEADER: BankSpan = BankSpan { bank: SETTINGS_BANK, start: 0x00, length: HEADER_LEN as u16 };
pub const RECORD: BankSpan = BankSpan { bank: SETTINGS_BANK, start: SETTINGS_AT as u16, length: SETTINGS_BYTES as u16 };
pub const PORT_MODE: BankSpan = BankSpan { length: 1, ..RECORD };
pub const STATISTICS_HEAD: BankSpan = BankSpan { bank: STATISTICS_BANK, start: FORMAT_AT as u16, length: 1 };
pub const STATISTICS: BankSpan =
    BankSpan { bank: STATISTICS_BANK, start: COUNTERS_AT as u16, length: COUNTERS as u16 * COUNTER_BYTES as u16 };
const _: () = assert!(COUNTERS == BUTTON_COUNTERS);

// IEC 62386-103 §9.10.4
#[must_use]
pub fn counter_start(bank: u8, location: u16) -> Option<u16> {
    let (counter, _) = Counter::at(u8::try_from(location).ok()?).filter(|_| bank == STATISTICS_BANK)?;
    Some(u16::from(counter.location()))
}

#[must_use]
pub fn parse_counters(bytes: &[u8]) -> Option<ButtonCounters> {
    const WORD: usize = COUNTER_BYTES as usize;
    let word = |index: usize| {
        bytes.iter().skip(index * WORD).take(WORD).fold(0, |word, byte| word << u8::BITS | u32::from(*byte))
    };
    (bytes.len() == BUTTON_COUNTERS * WORD).then(|| core::array::from_fn(word))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordState {
    Applied,
    Staged,
    Refused,
    Unread,
}

impl RecordState {
    const fn of(code: u8) -> Self {
        match code {
            0 => Self::Applied,
            1 => Self::Staged,
            2 => Self::Refused,
            _ => Self::Unread,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Applied => 0,
            Self::Staged => 1,
            Self::Refused => 2,
            Self::Unread => MASK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsHeader {
    pub state: RecordState,
    pub lock: u8,
    pub generation: u16,
    pub checksum: u16,
}

impl SettingsHeader {
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        match *bytes {
            [SETTINGS_LAST, state, lock, FORMAT_VERSION, generation_high, generation_low, checksum_high, checksum_low] => {
                Some(Self {
                    state: RecordState::of(state),
                    lock,
                    generation: u16::from_be_bytes([generation_high, generation_low]),
                    checksum: u16::from_be_bytes([checksum_high, checksum_low]),
                })
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.state == RecordState::Applied && self.lock != UNLOCKED
    }

    #[must_use]
    pub const fn to_bytes(self) -> [u8; HEADER_LEN] {
        let [generation_high, generation_low] = self.generation.to_be_bytes();
        let [checksum_high, checksum_low] = self.checksum.to_be_bytes();
        [
            SETTINGS_LAST, self.state.code(), self.lock, FORMAT_VERSION,
            generation_high, generation_low, checksum_high, checksum_low,
        ]
    }
}

pub const SETTINGS_CHUNKS: u8 = (SETTINGS_BYTES / BUTTON_SETTINGS_CHUNK_BYTES) as u8;
const _: () = assert!(SETTINGS_BYTES == SETTINGS_CHUNKS as usize * BUTTON_SETTINGS_CHUNK_BYTES);

pub fn settings_chunks(settings: &Settings) -> impl Iterator<Item = (u8, ButtonSettingsChunk)> + '_ {
    let chunks = settings.bytes().chunks(BUTTON_SETTINGS_CHUNK_BYTES);
    (0..).zip(chunks.map(|chunk| chunk.iter().copied().collect()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsAssembly {
    bytes: [u8; SETTINGS_BYTES],
    received: u8,
}

impl Default for SettingsAssembly {
    fn default() -> Self {
        Self { bytes: [0; SETTINGS_BYTES], received: 0 }
    }
}

impl SettingsAssembly {
    const COMPLETE: u8 = (1 << SETTINGS_CHUNKS) - 1;

    pub fn put(&mut self, chunk_index: u8, chunk: &ButtonSettingsChunk) {
        let place = self.bytes.chunks_exact_mut(BUTTON_SETTINGS_CHUNK_BYTES).nth(usize::from(chunk_index));
        if let Some(place) = place.filter(|place| place.len() == chunk.len()) {
            place.copy_from_slice(chunk);
            self.received |= 1 << chunk_index;
        }
    }

    #[must_use]
    pub const fn whole(&self) -> Option<&[u8; SETTINGS_BYTES]> {
        if self.received == Self::COMPLETE { Some(&self.bytes) } else { None }
    }
}

#[must_use]
pub fn bears_mark(serial: &[u8]) -> bool {
    serial.starts_with(&SERIAL_MARK)
}

// IEC 62386-103 §9.10.6
#[must_use]
pub fn parse_identity(bytes: &[u8]) -> Option<ButtonIdentity> {
    let bytes: &[u8; IDENTITY_LEN] = bytes.try_into().ok()?;
    let (gtin, rest) = bytes.split_first_chunk::<GTIN_LEN>()?;
    let (firmware, rest) = rest.split_first_chunk::<VERSION_LEN>()?;
    let (serial, rest) = rest.split_first_chunk::<SERIAL_LEN>()?;
    let (hardware, _) = rest.split_first_chunk::<VERSION_LEN>()?;
    bears_mark(serial).then(|| ButtonIdentity {
        gtin: unmasked(gtin),
        firmware: unmasked(firmware),
        serial: *serial,
        hardware: unmasked(hardware),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occupant<T> {
    Same(T),
    Another(T),
    Unread,
}

impl<T> Occupant<T> {
    pub fn believed(self) -> Option<T> {
        match self {
            Self::Same(found) | Self::Another(found) => Some(found),
            Self::Unread => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownButton {
    pub serial: ButtonSerial,
    pub port_mode: Option<ButtonPortMode>,
}

const READS_TO_SETTLE: u32 = 3;

pub fn settled<T, K: Copy + PartialEq, E>(
    first: T,
    (mark_of, is_known): (impl Fn(&T) -> K, impl Fn(K) -> bool),
    mut read_again: impl FnMut() -> Result<Option<T>, E>,
) -> Result<Occupant<T>, E> {
    let mut another = mark_of(&first);
    if is_known(another) {
        return Ok(Occupant::Same(first));
    }
    for _ in 1..READS_TO_SETTLE {
        let Some(found) = read_again()? else { break };
        let mark = mark_of(&found);
        if is_known(mark) {
            return Ok(Occupant::Same(found));
        }
        if mark == another {
            return Ok(Occupant::Another(found));
        }
        another = mark;
    }
    Ok(Occupant::Unread)
}

fn unmasked<const N: usize>(bytes: &[u8; N]) -> Option<[u8; N]> {
    (*bytes != [MASK; N]).then_some(*bytes)
}

#[must_use]
pub fn identity_bytes(identity: &ButtonIdentity) -> [u8; IDENTITY_LEN] {
    let fields = identity.gtin.unwrap_or([MASK; GTIN_LEN]).into_iter()
        .chain(identity.firmware.unwrap_or([MASK; VERSION_LEN]))
        .chain(identity.serial)
        .chain(identity.hardware.unwrap_or([MASK; VERSION_LEN]));
    let mut bytes = [MASK; IDENTITY_LEN];
    for (slot, byte) in bytes.iter_mut().zip(fields) {
        *slot = byte;
    }
    bytes
}

#[must_use]
pub const fn port_mode_code(mode: ButtonPortMode) -> u8 {
    match mode {
        ButtonPortMode::FourKeys => 0,
        ButtonPortMode::EncoderAndTwoKeys => 1,
        ButtonPortMode::EncoderWithPushAndKey => 2,
    }
}

#[must_use]
pub fn instance_type_of(mode: ButtonPortMode, instance: u8) -> Option<u8> {
    let mode = PortMode::from_byte(port_mode_code(mode))?;
    let kind = if mode.is_encoder(instance) { instance_type::ABSOLUTE_INPUT } else { instance_type::PUSH_BUTTON };
    (usize::from(instance) < mode.instances()).then_some(kind)
}

#[must_use]
pub const fn port_mode_from(code: u8) -> Option<ButtonPortMode> {
    match code {
        0 => Some(ButtonPortMode::FourKeys),
        1 => Some(ButtonPortMode::EncoderAndTwoKeys),
        2 => Some(ButtonPortMode::EncoderWithPushAndKey),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
