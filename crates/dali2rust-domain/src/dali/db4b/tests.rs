use super::*;

const IDENTITY_BYTES: [u8; IDENTITY_LEN] =
    [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30, 1, 2, 1, 2, 3, 4, 5, 6, 7, 8, 4, 1];
const GENERATION: u16 = 0x0107;

fn header_of(record: &[u8]) -> SettingsHeader {
    SettingsHeader { state: RecordState::Applied, generation: GENERATION, checksum: crc16(record) }
}

fn record_in(mode: ButtonPortMode) -> [u8; RECORD_LEN] {
    let mut record = [0; RECORD_LEN];
    record[PORT_MODE_AT] = port_mode_code(mode);
    record
}

fn identity() -> ButtonIdentity {
    parse_identity(&IDENTITY_BYTES).expect("a whole identity")
}

#[test]
fn crc16_matches_both_vectors_of_the_standard() {
    assert_eq!(crc16(&[0x1A, 0x2B, 0x3C, 0x4D]), 0x01A6);
    assert_eq!(crc16(&[0x12, 0x34, 0x56, 0x78]), 0x107B);
}

#[test]
fn the_record_ends_the_bank_at_0x83() {
    assert_eq!(LAST_LOCATION, 0x83);
}

#[test]
fn a_header_reads_back_what_the_button_shows() {
    let bytes = [0x83, 0, 0xFF, 1, 0x01, 0x07, 0xAB, 0xCD];
    let header = SettingsHeader { state: RecordState::Applied, generation: 0x0107, checksum: 0xABCD };
    assert_eq!(SettingsHeader::parse(&bytes), Some(header));
    assert_eq!(header.to_bytes(), bytes);
}

#[test]
fn every_state_the_button_names_is_told_apart_from_one_nobody_read() {
    for state in [RecordState::Applied, RecordState::Staged, RecordState::Refused, RecordState::Unread] {
        let header = SettingsHeader { state, generation: 1, checksum: 2 };
        assert_eq!(SettingsHeader::parse(&header.to_bytes()), Some(header));
    }
}

#[test]
fn another_length_or_format_is_not_this_contract() {
    let ours = header_of(&[]).to_bytes();
    for (location, value) in [(0, 0x82), (3, 0), (3, 2)] {
        let mut other = ours;
        other[location] = value;
        assert_eq!(SettingsHeader::parse(&other), None, "location {location} = {value}");
    }
    assert_eq!(SettingsHeader::parse(&ours[..HEADER_LEN - 1]), None, "the bank ended inside its header");
    assert_eq!(SettingsHeader::parse(&[]), None);
}

#[test]
fn an_unlocked_bank_is_still_a_button() {
    let mut bytes = header_of(&[]).to_bytes();
    bytes[2] = 0x55;
    assert!(SettingsHeader::parse(&bytes).is_some());
}

#[test]
fn a_record_that_matches_its_checksum_makes_a_button_in_each_port_mode() {
    for mode in [ButtonPortMode::FourKeys, ButtonPortMode::EncoderAndTwoKeys, ButtonPortMode::EncoderWithPushAndKey] {
        let record = record_in(mode);
        let expected = ButtonReadout { identity: identity(), port_mode: Some(mode), generation: GENERATION };
        assert_eq!(readout(identity(), &header_of(&record), &record), Some(expected));
    }
}

#[test]
fn one_changed_byte_or_a_short_record_makes_no_button() {
    let record = record_in(ButtonPortMode::FourKeys);
    let header = header_of(&record);
    for location in 0..RECORD_LEN {
        let mut torn = record;
        torn[location] ^= 1;
        assert_eq!(readout(identity(), &header, &torn), None, "byte {location}");
    }
    let short = &record[..RECORD_LEN - 1];
    assert_eq!(readout(identity(), &header_of(short), short), None);
}

#[test]
fn a_port_mode_without_a_name_leaves_the_button_recognised() {
    let mut record = record_in(ButtonPortMode::FourKeys);
    record[PORT_MODE_AT] = 3;
    let button = readout(identity(), &header_of(&record), &record).expect("the checksum decides");
    assert_eq!(button.port_mode, None);
}

#[test]
fn the_identity_splits_into_its_four_fields_and_back() {
    let expected = ButtonIdentity {
        gtin: Some([0x04, 0x65, 0x2A, 0x10, 0x20, 0x30]),
        firmware: Some([1, 2]),
        serial: Some([1, 2, 3, 4, 5, 6, 7, 8]),
        hardware: Some([4, 1]),
    };
    assert_eq!(identity(), expected);
    assert_eq!(identity_bytes(&expected), IDENTITY_BYTES);
    assert_eq!(parse_identity(&IDENTITY_BYTES[..IDENTITY_LEN - 1]), None);
}

#[test]
fn a_masked_field_is_no_value() {
    let unknown = ButtonIdentity { gtin: None, firmware: None, serial: None, hardware: None };
    assert_eq!(parse_identity(&[MASK; IDENTITY_LEN]), Some(unknown));
    assert_eq!(identity_bytes(&unknown), [MASK; IDENTITY_LEN]);
    let mut one_real_byte = [MASK; IDENTITY_LEN];
    one_real_byte[GTIN_LEN + VERSION_LEN] = 0;
    let serial = parse_identity(&one_real_byte).expect("a whole identity").serial;
    assert_eq!(serial, Some([0, MASK, MASK, MASK, MASK, MASK, MASK, MASK]));
}
