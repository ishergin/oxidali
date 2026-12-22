use super::*;

const IDENTITY_BYTES: [u8; IDENTITY_LEN] =
    [0x04, 0x65, 0x2A, 0x10, 0x20, 0x30, 1, 2, 0xDB, 0x4B, 3, 4, 5, 6, 7, 8, 4, 1];
const SERIAL_AT: usize = GTIN_LEN + VERSION_LEN;
const APPLIED: SettingsHeader =
    SettingsHeader { state: RecordState::Applied, generation: 0x0107, checksum: 0xABCD };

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
