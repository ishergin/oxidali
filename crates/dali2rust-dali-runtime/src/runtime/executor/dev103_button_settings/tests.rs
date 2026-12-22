use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_domain::dali::db4b::record::bank::{FORMAT_AT, FORMAT_VERSION, LOCKED};
use dali2rust_domain::dali::db4b::record::{PortMode, SettingsWriter};
use dali2rust_domain::dali::db4b::SETTINGS_BANK;
use dali2rust_platform::dali::{DaliTransport, Frame24Error, TransferOutcome};

use super::*;
use crate::runtime::clock::StdClock;
use crate::runtime::controller::DaliController;

const BUTTON: u8 = 5;
const READ_LOCATION: [u8; 3] = [0x0B, 0xFE, 0x3C];
const HEADER_READS: usize = HEADER.length as usize;

fn settings(indicators: bool) -> Settings {
    SettingsWriter::new(PortMode::FourKeys).indicators(indicators).finish().expect("a valid record")
}

fn applied(generation: u16, record: &[u8; SETTINGS_BYTES]) -> SettingsHeader {
    SettingsHeader { state: RecordState::Applied, lock: LOCKED, generation, checksum: crc16(record) }
}

fn bank(header: SettingsHeader, record: &[u8; SETTINGS_BYTES]) -> Vec<Option<u8>> {
    let mut locations: Vec<Option<u8>> = header.to_bytes().into_iter().map(Some).collect();
    locations.resize(usize::from(RECORD.start), None);
    locations.extend(record.iter().copied().map(Some));
    locations
}

fn whole(header: SettingsHeader, settings: Settings) -> SettingsRead {
    SettingsRead { header, changed: Some(settings) }
}

struct Edited {
    mock: MockDaliTransport,
    after_reads: usize,
    bank: Option<Vec<Option<u8>>>,
}

impl DaliTransport for Edited {
    type Error = ();

    fn exchange_frame_with_settle(&mut self, _: u16, _: bool, _: u32) -> Result<TransferOutcome, ()> {
        Ok(TransferOutcome::NoAnswer)
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<()>> {
        if location_reads(&self.mock.sent_frames24()) >= self.after_reads {
            if let Some(bank) = self.bank.take() {
                self.mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, bank);
            }
        }
        self.mock.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)
    }

    fn supports_frame24(&self) -> bool {
        true
    }
}

fn location_reads(frames: &[[u8; 3]]) -> usize {
    frames.iter().filter(|frame| **frame == READ_LOCATION).count()
}

type Outcome = (Result<SettingsRead, SemanticDaliError>, usize);

fn read_edited(
    first: Vec<Option<u8>>,
    (after_reads, bank): (usize, Option<Vec<Option<u8>>>),
    known: Option<&ButtonSettingsCopy>,
) -> Outcome {
    let mock = MockDaliTransport::new();
    mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, first);
    let transport = Arc::new(Mutex::new(Edited { mock, after_reads, bank }));
    let mut controller = DaliController::new(Arc::clone(&transport), Box::new(StdClock::new()));
    let read = read_button_settings(&mut controller, BUTTON, known);
    let frames = transport.lock().expect("transport lock").mock.sent_frames24();
    (read, location_reads(&frames))
}

fn read(bank: Vec<Option<u8>>, known: Option<&ButtonSettingsCopy>) -> Outcome {
    read_edited(bank, (0, None), known)
}

#[test]
fn a_record_is_read_whole_between_two_equal_headers() {
    let record = settings(true);
    let header = applied(7, record.bytes());
    let (outcome, reads) = read(bank(header, record.bytes()), None);
    assert_eq!(outcome, Ok(whole(header, record)));
    assert_eq!(reads, 2 * HEADER_READS + SETTINGS_BYTES);
}

#[test]
fn a_record_the_registry_holds_costs_only_the_header() {
    let record = settings(true);
    let header = applied(7, record.bytes());
    let known = |generation, settings| ButtonSettingsCopy { generation, read_at_ms: 0, settings };
    let (outcome, reads) = read(bank(header, record.bytes()), Some(&known(7, record)));
    assert_eq!((outcome, reads), (Ok(SettingsRead { header, changed: None }), HEADER_READS));
    for stale in [known(6, record), known(7, settings(false))] {
        let (outcome, _) = read(bank(header, record.bytes()), Some(&stale));
        assert_eq!(outcome, Ok(whole(header, record)), "{stale:?}");
    }
}

#[test]
fn a_known_record_is_known_whatever_another_tool_has_staged_over_it() {
    let record = settings(true);
    let header = SettingsHeader { state: RecordState::Staged, ..applied(7, record.bytes()) };
    let known = ButtonSettingsCopy { generation: 7, read_at_ms: 0, settings: record };
    let (outcome, _) = read(bank(header, settings(false).bytes()), Some(&known));
    assert_eq!(outcome, Ok(SettingsRead { header, changed: None }));
}

#[test]
fn a_record_changed_while_it_is_read_is_read_again() {
    let (old, new) = (settings(false), settings(true));
    let after = applied(8, new.bytes());
    let edit = (HEADER_READS + SETTINGS_BYTES / 2, Some(bank(after, new.bytes())));
    let (outcome, _) = read_edited(bank(applied(7, old.bytes()), old.bytes()), edit, None);
    assert_eq!(outcome, Ok(whole(after, new)));
}

#[test]
fn a_new_generation_of_the_same_bytes_is_read_again() {
    let record = settings(true);
    let after = applied(8, record.bytes());
    let edit = (HEADER_READS + SETTINGS_BYTES, Some(bank(after, record.bytes())));
    let (outcome, reads) = read_edited(bank(applied(7, record.bytes()), record.bytes()), edit, None);
    assert_eq!(outcome, Ok(whole(after, record)));
    assert_eq!(reads, 3 * HEADER_READS + 2 * SETTINGS_BYTES);
}

#[test]
fn a_record_that_never_matches_its_checksum_is_not_believed() {
    let mut spoilt = *settings(true).bytes();
    let header = applied(7, &spoilt);
    spoilt[SETTINGS_BYTES - 1] = 1;
    let (outcome, _) = read(bank(header, &spoilt), None);
    assert_eq!(outcome, Err(SemanticDaliError::Conflict(RECORD_IN_CHANGE)));
}

#[test]
fn a_record_somebody_is_writing_is_left_alone() {
    let record = settings(true);
    for state in [RecordState::Staged, RecordState::Refused] {
        let header = SettingsHeader { state, ..applied(7, record.bytes()) };
        let (outcome, reads) = read(bank(header, record.bytes()), None);
        assert_eq!((outcome, reads), (Err(SemanticDaliError::Conflict(RECORD_IN_CHANGE)), HEADER_READS));
    }
}

#[test]
fn a_bank_of_another_format_and_a_record_no_button_would_take_are_named_apart() {
    let record = settings(true);
    let mut foreign = bank(applied(7, record.bytes()), record.bytes());
    foreign[usize::from(FORMAT_AT)] = Some(FORMAT_VERSION + 1);
    assert_eq!(read(foreign, None).0, Err(SemanticDaliError::Conflict(NOT_A_BUTTON)));
    let impossible = [u8::MAX; SETTINGS_BYTES];
    let (outcome, _) = read(bank(applied(7, &impossible), &impossible), None);
    assert_eq!(outcome, Err(SemanticDaliError::Conflict(RECORD_UNKNOWN)));
}
