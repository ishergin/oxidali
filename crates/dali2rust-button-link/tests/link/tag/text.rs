use dali2rust_button_link::tag::{Tag, TagResult};

use super::chip::{Chip, FIELD_ON, RF_SLEEP};

type Bench = Tag<Chip, true>;

const TEXT: &[u8] = b"OXIDALI DB4B UID=0123456789ABCDEF00A1B2C3";
const LENGTH_AT: usize = 5;
const RECORD_AT: usize = 6;
const PREFIX: usize = 7;
const PASSES: usize = 2_500;

pub fn complete(tag: &mut Bench) {
    for _ in 0..PASSES {
        if !tag.is_pending() {
            assert!(!tag.bus.powered);
            return;
        }
        let next = tag.service(tag.bus.at);
        assert!(next.wrapping_sub(tag.bus.at) <= 1_000_000);
        tag.bus.at = next;
    }
    panic!("the session does not end");
}

fn publish(tag: &mut Bench, text: &[u8]) -> TagResult {
    assert!(tag.request_text(text));
    complete(tag);
    tag.result()
}

fn read_back(tag: &mut Bench) -> TagResult {
    assert!(tag.request_read());
    complete(tag);
    tag.result()
}

#[test]
fn an_image_that_does_not_provision_takes_no_request() {
    let mut tag = Tag::<_, false>::new(Chip::new(0));
    assert!(!tag.request_text(b"text") && !tag.request_read() && !tag.request_protection([0; 8]));
    assert!(!tag.is_pending());
}

#[test]
fn the_text_is_published_once_and_read_back() {
    let mut tag = Bench::new(Chip::new(0xFF));
    assert!(tag.result() == TagResult::Idle && !tag.is_pending());
    assert!(tag.request_device_info([0x0123_4567, 0x89AB_CDEF, 0x00A1_B2C3]));
    assert!(!tag.request_read(), "one session at a time");
    complete(&mut tag);
    assert_eq!((tag.result(), tag.bus.writes_unlocked, tag.bus.control), (TagResult::Ok, false, 0));
    let record = &tag.bus.memory[RECORD_AT..];
    assert_eq!(tag.bus.memory[..3], [0xE1, 0x40, 0x3F]);
    assert_eq!(tag.bus.memory[4..RECORD_AT], [3, (TEXT.len() + PREFIX) as u8]);
    assert_eq!(record[..PREFIX], *b"\xD1\x01\x2CT\x02en");
    assert_eq!(&record[PREFIX..PREFIX + TEXT.len()], TEXT);
    assert_eq!(record[PREFIX + TEXT.len()], 0xFE);
    let writes = tag.bus.counts.writes;
    assert_eq!(publish(&mut tag, TEXT), TagResult::Ok);
    assert_eq!(read_back(&mut tag), TagResult::Ok);
    assert_eq!(tag.text(), TEXT);
    assert_eq!(publish(&mut tag, b"different"), TagResult::Occupied);
    assert_eq!(tag.bus.counts.writes, writes);
}

#[test]
fn a_text_outside_the_record_is_refused() {
    let mut tag = Bench::new(Chip::new(0));
    for text in [&[][..], &[b'a'; 56], b"a\nb", b"\x7F"] {
        assert!(!tag.request_text(text) && !tag.is_pending());
    }
    assert_eq!(publish(&mut tag, &[b'a'; 55]), TagResult::Ok);
    assert_eq!((read_back(&mut tag), tag.text()), (TagResult::Ok, &[b'a'; 55][..]));
}

#[test]
fn existing_data_is_left_alone() {
    let mut tag = Bench::new(Chip::new(0));
    assert_eq!(read_back(&mut tag), TagResult::Empty);
    tag.bus.field = FIELD_ON;
    assert_eq!((publish(&mut tag, b"info"), tag.bus.counts.writes), (TagResult::RfActive, 0));
    tag.bus.field = 0;
    tag.bus.memory[2] = 0xBC;
    let memory = tag.bus.memory;
    assert_eq!(publish(&mut tag, b"info"), TagResult::Format);
    assert_eq!(tag.bus.memory, memory);
}

#[test]
fn an_incomplete_write_is_finished_later() {
    let text = b"information";
    for cut in 0..9 {
        let mut tag = Bench::new(Chip::new(0xFF));
        tag.bus.write_limit = cut;
        tag.bus.faults.torn_write = true;
        assert!(matches!(publish(&mut tag, text), TagResult::Ok | TagResult::IoError));
        assert_eq!(tag.bus.control, 0);
        tag.bus.write_limit = u32::MAX;
        assert_eq!(publish(&mut tag, text), TagResult::Ok, "cut {cut}");
        assert_eq!(usize::from(tag.bus.memory[LENGTH_AT]), text.len() + PREFIX);
    }
    let mut tag = Bench::new(Chip::new(0));
    tag.bus.faults.fail_payload = true;
    assert_eq!(publish(&mut tag, text), TagResult::IoError);
    assert_eq!((tag.bus.memory[LENGTH_AT], tag.bus.control), (0, 0));
}

#[test]
fn a_low_supply_and_a_dead_bus_end_the_session() {
    let mut tag = Bench::new(Chip::new(0));
    assert!(tag.request_text(b"info"));
    for _ in 0..40 {
        if tag.bus.counts.writes == 0 {
            tag.bus.at = tag.service(tag.bus.at);
        }
    }
    assert!(tag.bus.counts.writes == 1 && tag.bus.control & RF_SLEEP != 0);
    tag.cancel_low_power(tag.bus.at);
    complete(&mut tag);
    assert_eq!(tag.result(), TagResult::PowerLow);
    assert_eq!((tag.bus.control, tag.bus.memory[LENGTH_AT]), (0, 0));
    tag.bus.faults.stall = true;
    assert_eq!((read_back(&mut tag), tag.bus.control), (TagResult::IoError, 0));
}
