use dali2rust_button_link::tag::{Opcode, Outcome};
use dali2rust_button_link::time::{reached, Micros, SECOND};

use super::chip::MAILBOX_ENABLED;
use super::{Bench, Letter, ACCEPTED, UNPROTECTED};

const FIRST_BLOCK: usize = 61;
const OTHER_BLOCK: usize = 145;
const HEAD: usize = 4;
const REPLY_US: Micros = 200_000;
const GENERATION: u16 = 0x0102;

fn block(number: u32) -> Vec<u8> {
    let length = if number == 0 { FIRST_BLOCK } else { OTHER_BLOCK };
    let [_, head @ ..] = number.to_be_bytes();
    let content = (0..length).map(|index| (number * 7) as u8 ^ index as u8);
    [Opcode::SendBlock as u8].into_iter().chain(head).chain(content).collect()
}

impl Bench {
    pub(super) fn mailbox() -> Self {
        let mut bench = Self::guarded();
        bench.chip().byte_us = 200;
        bench.request_mailbox(GENERATION);
        bench.run(SECOND);
        assert!(bench.is_open());
        bench.assert_status(None, Some((GENERATION, ACCEPTED)));
        bench
    }

    pub(super) fn is_open(&mut self) -> bool {
        self.chip().powered && self.chip().mail_control == MAILBOX_ENABLED
    }

    pub(super) fn wait_reply(&mut self, limit: Micros) -> Vec<u8> {
        let end = self.chip().at.wrapping_add(limit);
        while !reached(self.chip().at, end) {
            self.pass();
            if let Some(reply) = self.chip().phone_reads_reply() {
                return reply;
            }
        }
        panic!("no reply");
    }

    pub(super) fn send_block(&mut self, number: u32, outcome: Outcome) {
        let (data, before) = (block(number), self.letters.len());
        self.answer = outcome;
        assert!(self.chip().phone_sends(&data));
        assert_eq!(self.wait_reply(REPLY_US), reply(Opcode::SendBlock as u8, outcome, number));
        assert_eq!(self.letters.len(), before + 1);
        let letter = Letter { opcode: Opcode::SendBlock, number, bytes: data[HEAD..].to_vec() };
        assert_eq!(self.letters.last(), Some(&letter));
    }
}

fn reply(opcode: u8, outcome: Outcome, number: u32) -> Vec<u8> {
    let [_, high, middle, low] = number.to_be_bytes();
    vec![opcode | 0x80, outcome as u8, high, middle, low]
}

#[test]
fn firmware_blocks_are_answered() {
    let mut bench = Bench::mailbox();
    bench.send_block(0, Outcome::Accepted);
    bench.send_block(1, Outcome::Busy);
    bench.send_block(1, Outcome::Accepted);
    bench.chip().poll_refusals = 5;
    bench.send_block(0x01_2345, Outcome::Refused);
    assert_eq!(bench.chip().poll_refusals, 0);
    for number in 2..300 {
        bench.send_block(number, Outcome::Accepted);
    }
    for opcode in [Opcode::Query, Opcode::Install] {
        bench.answer = Outcome::Complete;
        assert!(bench.chip().phone_sends(&[opcode as u8]));
        assert_eq!(bench.wait_reply(REPLY_US), reply(opcode as u8, Outcome::Complete, 0));
        assert_eq!(bench.letters.last(), Some(&Letter { opcode, number: 0, bytes: Vec::new() }));
    }
    let transfers = bench.chip().counts.transfers;
    bench.run(5 * SECOND);
    assert!(bench.chip().powered && bench.chip().counts.transfers == transfers);
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.chip().counts.status_writes, 1);
}

#[test]
fn malformed_messages_are_refused() {
    let cases = [
        (1, 0, 64), (1, 0, 66), (1, 0, 149), (1, 1, 65), (1, 1, 148), (1, 1, 150), (1, 1, 256), (1, 1, 3), (1, 0, 1),
        (3, 0, 2), (2, 0, 5), (0, 0, 1), (4, 0, 1), (0x81, 0, 65),
    ];
    let mut bench = Bench::mailbox();
    for (opcode, number, length) in cases {
        let mut data = [0; 256];
        data[0] = opcode;
        data[3] = number;
        assert!(bench.chip().phone_sends(&data[..length]));
        let reply = bench.wait_reply(300_000);
        assert_eq!((reply.len(), reply[1]), (5, Outcome::Refused as u8), "{opcode} {number} {length}");
        assert!(reply[0] & 0x80 != 0);
    }
    assert!(bench.letters.is_empty());
    bench.send_block(1, Outcome::Accepted);
}

#[test]
fn the_mailbox_needs_a_fresh_request() {
    let mut bench = Bench::mailbox();
    bench.rest_quietly(12 * SECOND);
    bench.chip().event = true;
    bench.rest_quietly(SECOND);
    bench.reboot();
    bench.rest_quietly(5 * SECOND);
    assert_eq!((bench.chip().counts.status_writes, bench.chip().counts.openings), (1, 1));
    bench.request_mailbox(GENERATION + 1);
    bench.run(SECOND);
    assert!(bench.is_open() && bench.chip().counts.openings == 2);
    bench.send_block(0, Outcome::Accepted);
}

#[test]
fn generation_zero_opens_the_mailbox() {
    let mut bench = Bench::guarded();
    bench.request_mailbox(0);
    bench.run(SECOND);
    assert!(bench.is_open());
    bench.assert_status(None, Some((0, ACCEPTED)));
}

#[test]
fn a_resumed_session_ends_for_good() {
    let mut bench = Bench::mailbox();
    for number in 1..10 {
        bench.send_block(number, Outcome::Accepted);
        bench.lose_supply(30_000);
        bench.run(SECOND);
        assert!(bench.is_open() && bench.chip().counts.openings == number + 1);
    }
    bench.rest_quietly(12 * SECOND);
    bench.chip().event = true;
    bench.rest_quietly(10 * SECOND);
    assert_eq!(bench.chip().counts.openings, 10);
}

#[test]
fn an_open_tag_never_opens_the_mailbox() {
    let mut bench = Bench::open();
    bench.chip().registers[0x0D] = 1;
    bench.rest_quietly(5 * SECOND);
    bench.request_mailbox(7);
    bench.chip().event = true;
    bench.rest_quietly(SECOND);
    bench.assert_status(None, Some((7, UNPROTECTED)));
    assert_eq!(bench.chip().counts.openings, 0);
}

#[test]
fn a_lost_message_is_repeated() {
    for passes in (0..1_200).step_by(3) {
        let mut bench = Bench::mailbox();
        bench.deaf = passes % 2 != 0;
        assert!(bench.chip().phone_sends(&block(6)));
        bench.passes(passes);
        bench.lose_supply(30_000);
        assert!(!bench.chip().phone_sends(&block(6)));
        bench.deaf = false;
        bench.run(3 * SECOND);
        assert!(bench.is_open(), "after {passes} passes");
        bench.send_block(6, Outcome::Accepted);
        assert_eq!(bench.chip().counts.status_writes, 1);
    }
}

#[test]
fn a_low_store_while_the_mailbox_opens_only_delays_it() {
    for passes in 0..1_200 {
        let mut bench = Bench::guarded();
        bench.chip().byte_us = 200;
        bench.request_mailbox(0x0A0B);
        bench.passes(passes);
        bench.lose_supply(10_000);
        bench.run(2 * SECOND);
        assert!(bench.is_open(), "after {passes} passes");
        bench.assert_status(None, Some((0x0A0B, ACCEPTED)));
        bench.send_block(0, Outcome::Accepted);
    }
}

#[test]
fn unexplained_events_do_not_hold_the_session() {
    let mut bench = Bench::mailbox();
    for _ in 0..9 {
        bench.chip().event = true;
        bench.run(SECOND);
        assert!(bench.chip().powered);
    }
    bench.run(2 * SECOND);
    assert!(!bench.chip().powered && bench.letters.is_empty());
}

#[test]
fn a_phone_may_close_the_mailbox() {
    let mut bench = Bench::mailbox();
    bench.chip().mail_control = 0;
    bench.write_settings(0x0200, 3);
    bench.rest_quietly(2 * SECOND);
    assert_eq!(bench.settings.len(), 1);
    bench.assert_status(Some((0x0200, ACCEPTED)), Some((GENERATION, ACCEPTED)));
}

#[test]
fn a_silent_application_means_busy() {
    let mut bench = Bench::mailbox();
    bench.deaf = true;
    bench.meddling = true;
    assert!(bench.chip().phone_sends(&block(2)));
    assert_eq!(bench.wait_reply(2 * SECOND), reply(Opcode::SendBlock as u8, Outcome::Busy, 2));
    bench.deaf = false;
    bench.meddling = false;
    bench.send_block(2, Outcome::Accepted);
}
