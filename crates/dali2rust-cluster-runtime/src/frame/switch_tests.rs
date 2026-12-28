use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;

use super::*;

const SWITCH_STATE_KIND: u8 = 9;
const CLOCK_MS: u64 = 300;
const ENTRY: SwitchEntry = SwitchEntry { number: 4, mark: BirthMark { generation: 1, nonce: 7 }, on: true, at_ms: 200, by: 1 };
const WIDEST: SwitchEntry = SwitchEntry {
    number: RECORD_NUMBER_COUNT - 1,
    mark: BirthMark { generation: u32::MAX, nonce: u32::MAX },
    on: true,
    at_ms: 1 << 48,
    by: NODE_COUNT - 1,
};

fn header() -> Header {
    Header { cluster_tag: u32::MAX, sender_mac: [u8::MAX; 6], boot_epoch: u32::MAX, node_no: NODE_COUNT - 1, seq: u32::MAX }
}

fn encoded(clock_ms: u64, entries: &[SwitchEntry]) -> Result<Vec<u8>, EncodeError> {
    let packed = SwitchPage::pack(entries);
    let mut buffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
    let len = encode(&header(), &Frame::SwitchState(SwitchPage::of(clock_ms, &packed)), &mut buffer)?;
    Ok(buffer[..len].to_vec())
}

#[test]
fn a_switch_frame_keeps_its_bytes() {
    let bytes = encoded(CLOCK_MS, &[ENTRY]).expect("encodes");
    assert_eq!(bytes[PREAMBLE_BYTES - 2..PREAMBLE_BYTES], [PROTOCOL_VERSION, SWITCH_STATE_KIND]);
    assert!(bytes.ends_with(&[0xac, 0x02, 0x04, 0x01, 0x07, 0x01, 0xc8, 0x01, 0x01]), "{bytes:02x?}");
}

#[test]
fn every_switch_of_a_full_page_comes_out_as_it_went_in() {
    let entries = [WIDEST; SWITCHES_PER_FRAME];
    let bytes = encoded(CLOCK_MS, &entries).expect("the widest page fits one datagram");
    let Ok(Decoded { frame: Frame::SwitchState(page), .. }) = decode(&bytes) else {
        panic!("a switch page decodes");
    };
    assert_eq!((page.clock_ms, page.entries().collect::<Vec<_>>()), (CLOCK_MS, entries.to_vec()));
}

#[test]
fn a_switch_page_cut_short_or_out_of_range_is_refused() {
    let bytes = encoded(CLOCK_MS, &[ENTRY, ENTRY]).expect("encodes");
    assert_eq!(decode(&bytes[..bytes.len() - 1]), Err(Rejection::Malformed));
    let broken = [
        SwitchEntry { number: RECORD_NUMBER_COUNT, ..ENTRY },
        SwitchEntry { by: NODE_COUNT, ..ENTRY },
        SwitchEntry { at_ms: u64::MAX, ..ENTRY },
    ];
    for entry in broken {
        assert_eq!(encoded(CLOCK_MS, &[ENTRY, entry]), Err(EncodeError::OutOfRange), "{entry:?}");
    }
    assert_eq!(encoded(u64::MAX, &[ENTRY]), Err(EncodeError::OutOfRange));
}
