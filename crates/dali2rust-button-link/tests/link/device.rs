use dali2rust_button_core::banks::Identity;
use dali2rust_button_core::core::{Core, Stored};
use dali2rust_button_link::wire::Board;

use crate::support::frame_high;

const STEP: u32 = 8;
const HALF: u32 = 417;
const FRAME_BITS: u32 = 24;
const FRAME_US: u32 = (FRAME_BITS + 1) * 2 * HALF;
const GAP: u32 = 18_000;
const KEY_PERIOD: u32 = 4_000;
const QUIET_PASSED: u32 = 120_000;
const QUEUE: u32 = 8;
const INSTANCE_SHIFT: u32 = 10;
const EVENT_CODE_MASK: u32 = 0x3FF;
const LONG_STOP: u32 = 12;
const SHORT_PRESS_OF_7: u32 = 0x0E_8002;
const QUERY_CAPABILITIES: u32 = 0xFF_FE35;
const FOREIGN_FRAME: u32 = 0x11_6600;
const IDENTITY: Identity =
    Identity { gtin: [1, 2, 3, 4, 5, 6], firmware: [1, 0], serial: [1, 0, 0, 0, 0, 0, 0, 0], hardware: [1, 0] };

struct Line {
    unit: Board<Core>,
    observer: Board<Core>,
    now: u32,
    reply_at: u32,
}

fn unit(calibrated: bool, seed: u32) -> Board<Core> {
    Board::new(Core::new(IDENTITY, &Stored::default(), 0, seed), 0, calibrated, seed)
}

impl Line {
    fn new() -> Self {
        Self { unit: unit(true, 0x12_3456), observer: unit(false, 1), now: 0, reply_at: 0 }
    }

    fn commissioned() -> Self {
        let mut line = Self::new();
        line.send(0xC1_3007);
        line.send_twice(0xFF_FE14);
        line.idle(5_000, 0);
        line.send(0xC1_3002);
        line.send_twice(0x0F_0067);
        line.idle(5_000, 0);
        assert_eq!(line.unit.application.address(), 7);
        line.send(0x0F_008B);
        line.idle(25_000, 0);
        assert_eq!(line.heard(), (8, 2));
        line
    }

    fn heard(&self) -> (u32, u32) {
        (self.observer.rx.last.bits, self.observer.rx.last.data)
    }

    fn tick(&mut self, line_high: bool, keys: u8) {
        let high = line_high && !self.unit.drive;
        for board in [&mut self.unit, &mut self.observer] {
            board.rx_edge(self.now, high);
            board.rx_idle(self.now);
        }
        if self.now % KEY_PERIOD == 0 {
            self.unit.keys(self.now, keys);
        }
        let replied = self.unit.replying;
        self.unit.run(self.now, high);
        if !replied && self.unit.replying {
            self.reply_at = self.now;
        }
        self.now += STEP;
    }

    fn idle(&mut self, us: u32, keys: u8) {
        let end = self.now + us;
        while self.now < end {
            self.tick(true, keys);
        }
    }

    fn send(&mut self, data: u32) -> u32 {
        self.idle(GAP, 0);
        let (began, mut previous, mut last_edge) = (self.now, true, self.now);
        while self.now - began < FRAME_US {
            let high = frame_high(self.now - began, data, FRAME_BITS, HALF);
            if high != previous {
                last_edge = self.now;
            }
            previous = high;
            self.tick(high, 0);
        }
        last_edge
    }

    fn send_twice(&mut self, data: u32) {
        self.send(data);
        self.send(data);
    }

    fn press(&mut self) {
        self.idle(80_000, 1);
        self.idle(100_000, 0);
    }
}

#[test]
fn a_query_is_answered_in_the_backward_window() {
    let mut line = Line::new();
    let edge = line.send(QUERY_CAPABILITIES);
    line.idle(25_000, 0);
    assert!((5_500..=10_500).contains(&(line.reply_at - edge)));
    assert_eq!((line.observer.frames, line.heard()), (2, (8, 4)));
    assert_eq!((line.unit.replies, line.unit.tx.sent, line.unit.tx.collisions), (1, 0, 0));
    line.send(0xFF_008B);
    line.idle(25_000, 0);
    assert_eq!((line.observer.frames, line.heard()), (4, (8, 0)), "zero is an answer");
    line.send(0x0F_FE35);
    line.idle(25_000, 0);
    assert_eq!((line.observer.frames, line.unit.replies), (5, 2), "a query for another address is not answered");
}

#[test]
fn a_lost_supply_cancels_the_reply() {
    let mut line = Line::new();
    line.send(QUERY_CAPABILITIES);
    line.idle(3_000, 0);
    assert!(line.unit.reply_pending);
    line.unit.supply(true, false);
    line.idle(25_000, 0);
    assert!(!line.unit.reply_pending && !line.unit.drive);
    assert_eq!((line.unit.replies, line.unit.replies_dropped, line.observer.frames), (0, 1, 1));
}

#[test]
fn a_pair_is_kept_over_a_supply_dip_but_not_over_a_lost_clock() {
    for clock_ok in [true, false] {
        let mut line = Line::new();
        line.send(0xC1_3007);
        line.send(0xFF_FE14);
        line.idle(3_000, 0);
        line.unit.supply(clock_ok, false);
        line.idle(1_000, 0);
        line.unit.supply(true, true);
        line.send(0xFF_FE14);
        line.idle(3_000, 0);
        assert_eq!(line.unit.application.address() == 7, clock_ok);
        assert!(line.unit.replies == 0 && !line.unit.drive);
    }
}

#[test]
fn a_commissioned_button_reports_its_presses() {
    let mut line = Line::commissioned();
    line.press();
    assert_eq!((line.unit.tx.sent, line.heard()), (1, (24, SHORT_PRESS_OF_7)));
    line.idle(730_000, 1);
    line.idle(100_000, 0);
    assert_eq!((line.unit.tx.sent, line.heard()), (4, (24, 0x0E_800C)));
}

#[test]
fn a_bus_failure_discards_the_events_and_the_held_key() {
    let mut line = Line::commissioned();
    let began = line.now;
    while line.now - began < 850_000 {
        line.tick(false, 1);
    }
    assert!(line.unit.power_lost && !line.unit.has_work());
    line.idle(25_000, 1);
    line.idle(QUIET_PASSED, 0);
    assert!(!line.unit.has_work() && line.unit.tx.sent == 0);
    line.press();
    assert_eq!((line.unit.tx.sent, line.heard()), (1, (24, SHORT_PRESS_OF_7)));
}

#[test]
fn a_congested_bus_delays_the_last_event_of_every_key_and_loses_none() {
    let mut line = Line::commissioned();
    let began = line.now;
    while line.now - began < 1_800_000 {
        let keys = if line.now - began < 1_400_000 { 0b1111 } else { 0 };
        line.tick(frame_high((line.now - began) % (FRAME_US + 14_000), FOREIGN_FRAME, FRAME_BITS, HALF), keys);
    }
    assert!(line.unit.tx.sent == 0 && line.unit.has_work());
    let (mut stopped, mut before) = (0, line.observer.frames);
    let end = line.now + 500_000;
    while line.now < end {
        line.tick(true, 0);
        let (bits, data) = line.heard();
        if before != line.observer.frames && bits == FRAME_BITS && data & EVENT_CODE_MASK == LONG_STOP {
            stopped |= 1 << (data >> INSTANCE_SHIFT & 0b11);
        }
        before = line.observer.frames;
    }
    assert_eq!((stopped, line.unit.tx.sent), (0b1111, QUEUE));
    assert!(!line.unit.has_work());
}

fn answered_after_storing(storing_us: u32) -> (u32, u32) {
    let mut line = Line::new();
    line.send(QUERY_CAPABILITIES);
    line.idle(3_000, 0);
    line.unit.persistence_busy = true;
    line.idle(storing_us, 0);
    assert!(line.unit.replies == 0 && !line.unit.drive);
    line.unit.persistence_busy = false;
    line.idle(20_000, 0);
    assert!(!line.unit.reply_pending);
    (line.unit.replies, line.unit.replies_dropped)
}

#[test]
fn a_write_holds_the_reply_only_while_it_can_still_be_in_time() {
    assert_eq!(answered_after_storing(6_000), (1, 0));
    assert_eq!(answered_after_storing(10_000), (0, 1));
}

#[test]
fn a_frame_that_cannot_be_sent_yet_never_spins_the_core() {
    for (clock_ok, supply_good) in [(true, false), (false, true)] {
        let mut line = Line::commissioned();
        line.unit.supply(clock_ok, supply_good);
        line.press();
        assert!(line.unit.has_work() && line.unit.tx.sent == 0);
        assert_ne!(line.unit.deadline(line.now), line.now);
        line.send(0x0F_FE35);
        line.idle(20_000, 0);
        assert_ne!(line.unit.deadline(line.now), line.now);
        line.unit.supply(true, true);
        line.idle(100_000, 0);
        assert_eq!(line.unit.tx.sent, 1);
    }
}

#[test]
fn a_silent_line_stays_free_for_longer_than_the_clock_range_halves() {
    const MINUTE: u32 = 60_000_000;
    let mut line = Line::new();
    line.send(FOREIGN_FRAME);
    line.idle(20_000, 0);
    let edge = line.unit.edge_at;
    assert!(!line.unit.line_free(edge + 100) && !line.unit.line_free(edge - 100));
    for minute in 0..71 {
        assert!(line.unit.line_free((edge + 20_000).wrapping_add(minute * MINUTE)));
    }
}
