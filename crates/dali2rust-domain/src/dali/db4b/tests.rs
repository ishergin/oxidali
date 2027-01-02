use super::record::bank::LOCKED;
use super::record::{Condition, Gesture, NewAction, PortMode, SettingsWriter, Source, Step, Target};
use super::*;

const IDENTITY_BYTES: [u8; IDENTITY_LEN] =
    [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30, 1, 2, 0xDB, 0x4B, 3, 4, 5, 6, 7, 8, 4, 1];
const SERIAL_AT: usize = GTIN_LEN + VERSION_LEN;
const APPLIED: SettingsHeader =
    SettingsHeader { state: RecordState::Applied, lock: LOCKED, generation: 0x0107, checksum: 0xABCD };

#[test]
fn crc16_matches_both_vectors_of_the_standard() {
    assert_eq!(crc16(&[0x1A, 0x2B, 0x3C, 0x4D]), 0x01A6);
    assert_eq!(crc16(&[0x12, 0x34, 0x56, 0x78]), 0x107B);
}

#[test]
fn the_record_ends_the_bank_at_0xfb() {
    assert_eq!(SETTINGS_LAST, 0xFB);
}

#[test]
fn a_header_reads_back_what_the_button_shows() {
    let bytes = [0xFB, 0, 0xFF, 2, 0x01, 0x07, 0xAB, 0xCD];
    assert_eq!(SettingsHeader::parse(&bytes), Some(APPLIED));
    assert_eq!(APPLIED.to_bytes(), bytes);
}

#[test]
fn every_state_the_button_names_is_told_apart_from_one_nobody_read() {
    for state in [RecordState::Applied, RecordState::Staged, RecordState::Refused, RecordState::Unread] {
        let header = SettingsHeader { state, ..APPLIED };
        assert_eq!(SettingsHeader::parse(&header.to_bytes()), Some(header));
    }
}

#[test]
fn a_bank_is_settled_only_when_it_is_locked_with_nothing_staged() {
    assert!(APPLIED.is_settled());
    assert!(!SettingsHeader { lock: UNLOCKED, ..APPLIED }.is_settled());
    assert!(!SettingsHeader { state: RecordState::Staged, ..APPLIED }.is_settled());
    let opened = [0xFB, 0, 0x55, 2, 0x01, 0x07, 0xAB, 0xCD];
    assert_eq!(SettingsHeader::parse(&opened), Some(SettingsHeader { lock: UNLOCKED, ..APPLIED }));
}

#[test]
fn another_length_or_format_is_not_this_contract() {
    let ours = APPLIED.to_bytes();
    for (location, value) in [(0, 0xFA), (0, 0x83), (3, 1), (3, 3)] {
        let mut other = ours;
        other[location] = value;
        assert_eq!(SettingsHeader::parse(&other), None, "location {location} = {value}");
    }
    assert_eq!(SettingsHeader::parse(&ours[..HEADER_LEN - 1]), None, "the bank ended inside its header");
    assert_eq!(SettingsHeader::parse(&[]), None);
}

#[test]
fn an_unlocked_bank_is_still_a_button() {
    let mut bytes = APPLIED.to_bytes();
    bytes[2] = 0x55;
    assert!(SettingsHeader::parse(&bytes).is_some());
}

#[test]
fn each_port_mode_has_a_code_and_the_next_code_has_no_name() {
    let modes = [ButtonPortMode::FourKeys, ButtonPortMode::EncoderAndTwoKeys, ButtonPortMode::EncoderWithPushAndKey];
    assert_eq!(modes.map(port_mode_code), [0, 1, 2]);
    assert_eq!([0, 1, 2, 3].map(port_mode_from), [Some(modes[0]), Some(modes[1]), Some(modes[2]), None]);
}

// IEC 62386-103 §9.10.6
#[test]
fn the_spans_lie_where_the_button_keeps_them() {
    assert_eq!(MARK, BankSpan { bank: 0, start: 0x0B, length: 2 });
    assert_eq!(PORT_MODE, BankSpan { bank: 2, start: 0x10, length: 1 });
    let mark = SERIAL_AT..SERIAL_AT + usize::from(MARK.length);
    assert!(bears_mark(&IDENTITY_BYTES[mark]));
}

#[test]
fn an_identity_without_the_mark_is_of_another_make() {
    for location in [SERIAL_AT, SERIAL_AT + 1] {
        let mut other = IDENTITY_BYTES;
        other[location] ^= 1;
        assert_eq!(parse_identity(&other), None, "byte {location}");
    }
    assert_eq!(parse_identity(&[MASK; IDENTITY_LEN]), None);
}

#[test]
fn the_identity_splits_into_its_four_fields_and_back() {
    let expected = ButtonIdentity {
        gtin: Some([0x04, 0x65, 0x2A, 0x10, 0x20, 0x30]),
        firmware: Some([1, 2]),
        serial: [0xDB, 0x4B, 3, 4, 5, 6, 7, 8],
        hardware: Some([4, 1]),
    };
    assert_eq!(parse_identity(&IDENTITY_BYTES), Some(expected));
    assert_eq!(identity_bytes(&expected), IDENTITY_BYTES);
    assert_eq!(parse_identity(&IDENTITY_BYTES[..IDENTITY_LEN - 1]), None);
}

#[test]
fn a_masked_field_is_no_value() {
    let serial = [0xDB, 0x4B, MASK, MASK, MASK, MASK, MASK, MASK];
    let unknown = ButtonIdentity { gtin: None, firmware: None, serial, hardware: None };
    let mut bytes = [MASK; IDENTITY_LEN];
    bytes[SERIAL_AT..SERIAL_AT + SERIAL_LEN].copy_from_slice(&serial);
    assert_eq!(parse_identity(&bytes), Some(unknown));
    assert_eq!(identity_bytes(&unknown), bytes);
    bytes[GTIN_LEN] = 0;
    assert_eq!(parse_identity(&bytes).expect("a marked identity").firmware, Some([0, MASK]));
}

fn a_record() -> Settings {
    let mut writer = SettingsWriter::new(PortMode::FourKeys);
    let steps = [Step::Off(Target::Broadcast); 8];
    for instance in 0..4 {
        let action = NewAction {
            instance,
            source: Source::Key(Gesture::Short),
            repeats: false,
            condition: Condition::Remembered,
            lit: &steps,
            dark: &steps,
        };
        writer.action(&action).expect("room for four");
    }
    writer.finish().expect("a valid record")
}

#[test]
fn a_record_crosses_the_bus_in_chunks_and_is_whole_only_with_every_one() {
    let record = a_record();
    let chunks: Vec<_> = settings_chunks(&record).collect();
    assert_eq!(chunks.len(), usize::from(SETTINGS_CHUNKS));
    for missing in 0..SETTINGS_CHUNKS {
        let mut assembly = SettingsAssembly::default();
        chunks.iter().filter(|(index, _)| *index != missing).for_each(|(index, chunk)| assembly.put(*index, chunk));
        assert_eq!(assembly.whole(), None, "chunk {missing} never came");
        let (index, chunk) = &chunks[usize::from(missing)];
        assembly.put(*index, chunk);
        assert_eq!(assembly.whole(), Some(record.bytes()), "any order will do");
    }
}

#[test]
fn a_chunk_that_belongs_nowhere_completes_nothing() {
    let record = a_record();
    let mut assembly = SettingsAssembly::default();
    settings_chunks(&record).skip(1).for_each(|(index, chunk)| assembly.put(index, &chunk));
    let (_, first) = settings_chunks(&record).next().expect("a first chunk");
    assembly.put(SETTINGS_CHUNKS, &first);
    let short: ButtonSettingsChunk = first.iter().copied().skip(1).collect();
    assembly.put(0, &short);
    assert_eq!(assembly.whole(), None);
}

#[test]
fn another_serial_number_is_believed_when_two_readings_in_a_row_agree() {
    const KNOWN: u8 = 1;
    let serials = |bytes: &[u8]| -> Vec<ButtonSerial> { bytes.iter().map(|byte| [*byte; SERIAL_LEN]).collect() };
    let settled = |readings: &[u8]| {
        let mut left = serials(readings).into_iter();
        let first = left.next().expect("one reading");
        let judge = (|serial: &ButtonSerial| *serial, |serial| serial == [KNOWN; SERIAL_LEN]);
        let occupant = settled_identity(first, judge, || Ok::<_, ()>(left.next())).expect("the line is calm");
        (occupant, left.len())
    };
    assert_eq!(settled(&[1, 9]), (Occupant::Same([1; SERIAL_LEN]), 1), "a known one is read once");
    assert_eq!(settled(&[2, 1, 9]), (Occupant::Same([1; SERIAL_LEN]), 1));
    assert_eq!(settled(&[2, 2, 9]), (Occupant::Another([2; SERIAL_LEN]), 1));
    assert_eq!(settled(&[2, 3, 3]), (Occupant::Another([3; SERIAL_LEN]), 0));
    assert_eq!(settled(&[2, 3, 2]), (Occupant::Unread, 0));
    assert_eq!(settled(&[2]), (Occupant::Unread, 0), "silence proves nothing");
}
