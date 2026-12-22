use dali2rust_button_link::time::SECOND;
use dali2rust_button_record::bank::crc16;
use dali2rust_button_record::settings::SETTINGS_BYTES;

use super::chip::{BLOCK, ROW, SETTINGS, STATUS};
use super::{
    body, seal, settings_record, Bench, ACCEPTED, HEADER, KEY_POLL_US, REFUSED, SETTINGS_BLOCKS, SETTINGS_RECORD,
    UNPROTECTED,
};

#[test]
fn the_check_word_matches_both_vectors_of_the_standard() {
    assert_eq!(crc16(&[0x1A, 0x2B, 0x3C, 0x4D]), 0x01A6);
    assert_eq!(crc16(&[0x12, 0x34, 0x56, 0x78]), 0x107B);
}

#[test]
fn settings_are_applied_once() {
    let mut bench = Bench::guarded();
    bench.write_settings(0x1234, 5);
    bench.rest_quietly(SECOND);
    assert_eq!(bench.settings.len(), 1);
    assert_eq!(bench.settings[0][..], *body(&settings_record(0x1234, 5)));
    bench.assert_status(Some((0x1234, ACCEPTED)), None);
    bench.chip().event = true;
    bench.rest_quietly(SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (1, 1));
    bench.reboot();
    bench.rest_quietly(5 * SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (0, 1));
    bench.write_settings(0x1235, 5);
    bench.rest_quietly(SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (1, 2));
    bench.write_settings(0x1235, 6);
    bench.rest_quietly(SECOND);
    assert_eq!(bench.settings.len(), 2);
    bench.assert_status(Some((0x1235, ACCEPTED)), None);
}

#[test]
fn settings_written_without_supply_are_found_a_second_after_the_start() {
    let mut bench = Bench::protected();
    bench.write_settings(9, 1);
    bench.chip().event = false;
    bench.run(SECOND - 2 * KEY_POLL_US);
    assert!(bench.chip().counts.transfers == 0 && !bench.tag.is_pending());
    bench.rest_quietly(5 * SECOND);
    assert_eq!(bench.settings.len(), 1);
    bench.assert_status(Some((9, ACCEPTED)), None);
}

#[test]
fn refused_settings_are_reported() {
    let mut bench = Bench::guarded();
    bench.refuse_settings = true;
    bench.write_settings(3, 1);
    bench.rest_quietly(SECOND);
    assert_eq!(bench.settings.len(), 1);
    bench.assert_status(Some((3, REFUSED)), None);
    bench.reboot();
    bench.rest_quietly(5 * SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (0, 1));
}

#[test]
fn corrupt_settings_are_ignored() {
    let mut bench = Bench::guarded();
    let good = settings_record(77, 9);
    let mut damaged: Vec<_> = (0..SETTINGS_RECORD * 8)
        .map(|bit| {
            let mut bad = good;
            bad[bit / 8] ^= 1 << (bit % 8);
            bad
        })
        .collect();
    damaged.extend((0..6).map(|index| {
        let mut bad = good;
        bad[index] += 1;
        seal(&mut bad, SETTINGS_BYTES);
        bad
    }));
    for bad in damaged {
        assert!(bench.chip().phone_writes(SETTINGS, &bad));
        bench.run(10 * SECOND);
    }
    assert!(bench.settings.is_empty() && bench.chip().counts.status_writes == 0 && !bench.tag.is_pending());
    assert!(bench.chip().phone_writes(SETTINGS, &good));
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.settings.len(), 1);
}

#[test]
fn torn_settings_are_never_applied() {
    for blocks in 1..SETTINGS_BLOCKS {
        let mut bench = Bench::guarded();
        bench.write_settings(1, 1);
        bench.rest_quietly(SECOND);
        let next = settings_record(2, 101);
        let (first, rest) = next.split_at(blocks * BLOCK);
        assert!(bench.chip().phone_writes(SETTINGS, first));
        bench.rest_quietly(SECOND);
        assert_eq!(bench.settings.len(), 1);
        assert!(bench.chip().phone_writes(SETTINGS + first.len(), rest));
        bench.rest_quietly(5 * SECOND);
        assert_eq!(bench.settings.len(), 2);
        assert_eq!(bench.settings[1][..], *body(&next));
    }
}

#[test]
fn a_slow_phone_gets_one_look() {
    let mut bench = Bench::guarded();
    let transfers = bench.chip().counts.transfers;
    for (index, block) in settings_record(4, 4).chunks_exact(BLOCK).enumerate() {
        assert!(bench.chip().counts.transfers == transfers && !bench.chip().powered);
        assert!(bench.chip().phone_writes(SETTINGS + index * BLOCK, block));
        bench.run(30_000);
    }
    bench.rest_quietly(SECOND);
    assert_eq!(bench.settings.len(), 1);
}

fn settings_are_unprotected(mut bench: Bench, generation: u16) {
    bench.write_settings(generation, 6);
    bench.chip().event = true;
    bench.rest_quietly(SECOND);
    assert!(bench.settings.is_empty() && !bench.tag.is_protected());
    bench.assert_status(Some((generation, UNPROTECTED)), None);
}

#[test]
fn an_open_tag_is_reported_and_refused() {
    let mut open = Bench::open();
    open.rest_quietly(5 * SECOND);
    settings_are_unprotected(open, 5);
    let gaps = [(5, 0x10), (6, 0), (6, 4), (7, 0x20), (9, 0x20), (0, 0x11), (0x0D, 0), (0x0F, 0)];
    for (register, value) in gaps {
        let mut bench = Bench::guarded();
        bench.chip().registers[register] = value;
        settings_are_unprotected(bench, 6);
    }
}

#[test]
fn strangers_cannot_write() {
    let mut bench = Bench::guarded();
    bench.chip().rf_session = false;
    assert!(!bench.chip().phone_writes(SETTINGS, &settings_record(1, 1)));
    bench.rest_quietly(SECOND);
    assert!(bench.settings.is_empty());
}

#[test]
fn a_failed_status_write_is_retried() {
    let mut bench = Bench::guarded();
    bench.chip().write_limit = bench.chip().counts.writes;
    bench.write_settings(8, 8);
    bench.rest_quietly(10 * SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (1, 0));
    bench.chip().write_limit = u32::MAX;
    bench.chip().event = true;
    bench.rest_quietly(10 * SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (1, 1));
    bench.assert_status(Some((8, ACCEPTED)), None);
}

#[test]
fn a_failed_status_write_does_not_repeat_the_settings() {
    let mut bench = Bench::guarded();
    bench.write_settings(1, 1);
    bench.rest_quietly(SECOND);
    bench.chip().write_limit = bench.chip().counts.writes;
    bench.write_settings(2, 2);
    bench.rest_quietly(10 * SECOND);
    bench.chip().write_limit = u32::MAX;
    bench.chip().event = true;
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.settings.len(), 2);
    bench.assert_status(Some((2, ACCEPTED)), None);
    bench.chip().faults.misreport_write = true;
    bench.write_settings(3, 3);
    bench.rest_quietly(SECOND);
    assert!(bench.settings.len() == 3 && !bench.chip().faults.misreport_write);
    bench.assert_status(Some((3, ACCEPTED)), None);
}

#[test]
fn a_damaged_status_is_not_believed() {
    let mut bench = Bench::guarded();
    bench.write_settings(1, 1);
    bench.rest_quietly(SECOND);
    bench.chip().memory[STATUS + ROW - 1] ^= 1;
    bench.reboot();
    bench.rest_quietly(5 * SECOND);
    assert_eq!((bench.settings.len(), bench.chip().counts.status_writes), (1, 2));
    bench.assert_status(Some((1, ACCEPTED)), None);
}

#[test]
fn a_record_of_generation_and_check_zero_is_still_news() {
    let mut bench = Bench::guarded();
    let record = (0..=u16::MAX).find_map(|seed| {
        let mut record = settings_record(0, 1);
        record[HEADER..HEADER + 2].copy_from_slice(&seed.to_le_bytes());
        seal(&mut record, SETTINGS_BYTES);
        (record[SETTINGS_RECORD - 2..SETTINGS_RECORD] == [0, 0]).then_some(record)
    });
    assert!(bench.chip().phone_writes(SETTINGS, &record.expect("a record with a zero check")));
    bench.rest_quietly(SECOND);
    assert_eq!(bench.settings.len(), 1);
}

fn taken_by_a_slow_application() -> Bench {
    let mut bench = Bench::guarded();
    bench.chip().byte_us = 500;
    bench.deaf = true;
    bench.write_settings(1, 1);
    bench.pass();
    while bench.tag.take_settings().is_none() {
        bench.pass();
    }
    bench
}

#[test]
fn a_late_answer_is_still_written_back() {
    let mut bench = taken_by_a_slow_application();
    bench.run(SECOND - 2 * KEY_POLL_US);
    let looks = bench.chip().counts.looks;
    bench.tag.settings_outcome(true);
    bench.rest_quietly(SECOND);
    assert_eq!(bench.chip().counts.looks, looks);
    bench.assert_status(Some((1, ACCEPTED)), None);
}

#[test]
fn unanswered_settings_are_offered_again() {
    let mut bench = taken_by_a_slow_application();
    bench.lose_supply(30_000);
    bench.deaf = false;
    bench.rest_quietly(5 * SECOND);
    assert_eq!(bench.settings.len(), 1);
    bench.assert_status(Some((1, ACCEPTED)), None);
}

#[test]
fn a_silent_application_is_bounded() {
    let mut bench = Bench::guarded();
    bench.deaf = true;
    bench.meddling = true;
    bench.write_settings(8, 8);
    bench.rest_quietly(20 * SECOND);
    assert_eq!(bench.chip().counts.status_writes, 0);
    bench.deaf = false;
    bench.meddling = false;
    bench.chip().event = true;
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.settings.len(), 1);
}
