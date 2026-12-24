use dali2rust_button_link::bench::{ShortPresses, INSTANCE_SHIFT, KEYS, PRIORITY, SHORT_PRESS};
use dali2rust_button_link::wire::timing::settle;
use dali2rust_button_link::wire::{Board, TxState};
use crate::support::frame_high;

const STEP: u32 = 8;
const HALF: u32 = 416;
const END: u32 = 140_000;
const KEYS_DOWN: std::ops::Range<u32> = 24_000..60_000;
const PEER_START: u32 = 72_000;
const PEER_FRAME: u32 = 0x01A0;
const SEED: u32 = 0x12345;
const KEY_BITS: u32 = 0b11 << INSTANCE_SHIFT;

struct Unit {
    board: Board<ShortPresses>,
    now: u32,
    fall_delay: u32,
    rise_delay: u32,
    echo: bool,
    echo_due: Option<(u32, bool)>,
    first_low: Option<u32>,
    break_at: Option<u32>,
    released_at: Option<u32>,
    retried_at: Option<u32>,
}

impl Unit {
    fn new() -> Self {
        Self::starting(0, true, SEED)
    }

    fn starting(now: u32, calibrated: bool, seed: u32) -> Self {
        Self {
            board: Board::new(ShortPresses::default(), now, calibrated, seed),
            now,
            fall_delay: 8,
            rise_delay: 16,
            echo: true,
            echo_due: None,
            first_low: None,
            break_at: None,
            released_at: None,
            retried_at: None,
        }
    }

    fn advance(&mut self, line_high: bool, pressed: u8) {
        if let Some((_, level)) = self.echo_due.filter(|(at, _)| *at == self.now) {
            self.echo = level;
        }
        let (drove, was) = (self.board.drive, self.board.tx.state);
        self.board.step(self.now, self.echo && line_high, pressed);
        let state = self.board.tx.state;
        if !drove && self.board.drive {
            self.first_low.get_or_insert(self.now);
        }
        if self.released_at.is_some() && was != TxState::Bits && state == TxState::Bits {
            self.retried_at = Some(self.now);
        }
        if was != TxState::Break && state == TxState::Break {
            self.break_at = Some(self.now);
        }
        if was == TxState::Break && state != TxState::Break {
            self.released_at = Some(self.now);
        }
        if drove != self.board.drive {
            let delay = if drove { self.rise_delay } else { self.fall_delay };
            self.echo_due = Some((self.now + delay, drove));
        }
        self.now = self.now.wrapping_add(STEP);
    }
}

fn pressed_at(now: u32, keys: u8) -> u8 {
    if KEYS_DOWN.contains(&now) { keys } else { 0 }
}

fn peer_high(now: u32, start: u32, word: u32, bits: u32, half: u32) -> bool {
    now < start || frame_high(now - start, word, bits, half)
}

#[test]
fn frames_of_every_length_are_captured_over_the_whole_half_bit_window() {
    for phase in (0..STEP).step_by(2) {
        for half in (336..=496).step_by(8) {
            for (bits, data) in [(8, 0x55), (16, 0x01A0), (24, 0x00_8C02), (32, 0x8001_0001)] {
                let mut unit = Unit::new();
                while unit.now < 45_000 {
                    unit.advance(peer_high(unit.now, 4096 + phase, data, bits, half), 0);
                }
                assert_eq!(unit.board.frames, 1, "{bits} bits, half {half}, phase {phase}");
                assert_eq!((unit.board.rx.last.bits, unit.board.rx.last.data), (bits, data));
            }
        }
    }
}

#[test]
fn a_glitch_is_filtered_and_a_stray_pulse_is_no_frame() {
    let mut unit = Unit::new();
    while unit.now < 50_000 {
        let glitch = (5_104..5_120).contains(&unit.now);
        let stray = (25_000..25_800).contains(&unit.now);
        unit.advance((peer_high(unit.now, 4096, 0x3512, 16, HALF) != glitch) && !stray, 0);
    }
    assert_eq!((unit.board.frames, unit.board.rx.last.data), (1, 0x3512));
    assert!(unit.board.rx.errors >= 1);
}

#[test]
fn a_frame_right_after_the_stop_condition_is_received() {
    let mut unit = Unit::new();
    let second = 4096 + 18 * HALF + 2400;
    while unit.now < 40_000 {
        let line = peer_high(unit.now, 4096, 0x56, 8, HALF) && peer_high(unit.now, second, 0x5A, 8, HALF);
        unit.advance(line, 0);
    }
    assert_eq!((unit.board.frames, unit.board.rx.last.data), (2, 0x5A));
}

#[test]
fn a_frame_inside_the_stop_condition_spoils_the_one_before() {
    let mut unit = Unit::new();
    let second = 4096 + 18 * HALF + 2000;
    while unit.now < 40_000 {
        let line = peer_high(unit.now, 4096, 0x56, 8, HALF) && peer_high(unit.now, second, 0x5A, 8, HALF);
        unit.advance(line, 0);
    }
    assert_eq!((unit.board.frames, unit.board.rx.errors), (0, 1));
}

#[test]
fn only_the_echo_of_its_own_frame_counts_as_heard() {
    let mut unit = Unit::new();
    while unit.now < 20_000 {
        unit.advance(peer_high(unit.now, 4096, 0x56, 8, HALF), 0);
    }
    assert_eq!((unit.board.frames, unit.board.heard_itself), (1, false));
    while unit.now < END {
        unit.advance(true, pressed_at(unit.now, 1));
    }
    assert_eq!((unit.board.tx.sent, unit.board.frames, unit.board.heard_itself), (1, 1, true));
}

fn four_keys_wait_for_the_master(fall_delay: u32, rise_delay: u32) {
    let (mut unit, mut observer) = (Unit::new(), Unit::new());
    unit.fall_delay = fall_delay;
    unit.rise_delay = rise_delay;
    let mut seen = [0; KEYS];
    let mut before = 0;
    while unit.now < 260_000 {
        let peer = peer_high(unit.now, PEER_START, PEER_FRAME, 16, HALF);
        observer.advance(!unit.board.drive && peer, 0);
        unit.advance(peer, pressed_at(unit.now, 0b1111));
        if observer.board.frames == before || observer.board.rx.last.bits != 24 {
            continue;
        }
        before = observer.board.frames;
        let event = observer.board.rx.last.data;
        assert_eq!(event & !KEY_BITS, SHORT_PRESS);
        seen[(event >> INSTANCE_SHIFT & 0b11) as usize] += 1;
    }
    let peer_end = PEER_START + 17 * 2 * HALF;
    let first_low = unit.first_low.expect("the queue was sent");
    assert!((peer_end - HALF + 16_300..=peer_end + 17_700).contains(&first_low), "{first_low}");
    assert_eq!((unit.board.frames, unit.board.tx.sent, observer.board.frames), (1, 4, 5));
    assert_eq!(seen, [1; KEYS]);
}

#[test]
fn simultaneous_keys_wait_for_the_master_and_are_each_sent_once() {
    for fall_delay in [8, 16, 24] {
        for rise_delay in [8, 16] {
            four_keys_wait_for_the_master(fall_delay, rise_delay);
        }
    }
}

fn collide(lasting: bool, fall_delay: u32) -> (Unit, Unit) {
    let (mut unit, mut observer) = (Unit::new(), Unit::new());
    unit.fall_delay = fall_delay;
    while unit.now < END {
        let peer = unit.first_low.is_some_and(|start| {
            (start + HALF + HALF / 2..start + if lasting { 4_200 } else { 1_450 }).contains(&unit.now)
        });
        observer.advance(!unit.board.drive && !peer, 0);
        unit.advance(!peer, pressed_at(unit.now, 1));
    }
    (unit, observer)
}

#[test]
fn a_destroyed_frame_is_broken_and_sent_again() {
    for lasting in [false, true] {
        let (unit, observer) = collide(lasting, 8);
        let tx = &unit.board.tx;
        assert_eq!((tx.collisions, tx.sent, tx.recovered), (1, 1, u32::from(!lasting)));
        let (broken, released) = (unit.break_at.expect("a break"), unit.released_at.expect("a release"));
        assert!((1_200..=1_400).contains(&(released - broken)));
        if !lasting {
            let idle = unit.retried_at.expect("a retry") - released - unit.rise_delay;
            assert!((4_000..=4_600).contains(&idle), "{idle}");
        }
        assert_eq!((observer.board.frames, observer.board.rx.last.data), (1, SHORT_PRESS));
    }
}

#[test]
fn a_transmitter_that_does_not_pull_the_line_is_a_fault() {
    let (unit, _) = collide(false, 800);
    assert!(unit.first_low.is_some() && unit.break_at.is_none());
    assert_eq!((unit.board.tx.faults, unit.board.tx.sent), (2, 0));
    assert_eq!(unit.board.application.pending, 0, "the event is given up");
}

fn share_a_bus(second_key: u8) {
    let (mut one, mut two, mut observer) = (Unit::new(), Unit::new(), Unit::new());
    let (mut captured, mut events) = (0, 0);
    while one.now < 210_000 {
        let peer = peer_high(one.now, PEER_START, PEER_FRAME, 16, HALF);
        let (one_low, two_low) = (one.board.drive, two.board.drive);
        observer.advance(peer && !one_low && !two_low, 0);
        one.advance(peer && !two_low, pressed_at(one.now, 1));
        two.advance(peer && !one_low, pressed_at(two.now, 1 << second_key));
        let last = observer.board.rx.last;
        if captured != observer.board.frames && last.bits == 24 {
            assert_eq!(last.data & !KEY_BITS, SHORT_PRESS);
            events |= 1 << (last.data >> INSTANCE_SHIFT & 0b11);
        }
        captured = observer.board.frames;
    }
    let differences = u32::from(second_key != 0);
    let (a, b) = (&one.board.tx, &two.board.tx);
    assert_eq!(one.first_low, two.first_low);
    assert!(one.first_low.is_some_and(|start| start > PEER_START));
    assert_eq!((a.collisions + b.collisions, a.yielded + b.yielded), (differences, differences));
    assert!(one.break_at.is_none() && two.break_at.is_none());
    assert_eq!((a.sent, b.sent), (1, 1));
    assert_eq!((observer.board.frames, observer.board.rx.last.bits), (2 + differences, 24));
    assert_eq!(events, 1 | 1 << second_key);
}

#[test]
fn two_masters_that_start_together_both_deliver() {
    share_a_bus(0);
    share_a_bus(3);
}

#[test]
fn a_dead_bus_or_an_uncalibrated_clock_sends_nothing() {
    let mut dead = Unit::new();
    while dead.now < END {
        dead.advance(dead.now >= 65_000, pressed_at(dead.now, 1));
    }
    assert!(dead.first_low.is_none() && dead.board.power_losses == 1);
    let mut uncalibrated = Unit::starting(0, false, 3);
    while uncalibrated.now < END {
        uncalibrated.advance(true, pressed_at(uncalibrated.now, 1));
    }
    assert!(uncalibrated.first_low.is_none());
}

#[test]
fn a_frame_is_received_across_the_clock_wrap() {
    let mut unit = Unit::starting(u32::MAX - 4_991, true, 5);
    for offset in (0..END).step_by(STEP as usize) {
        unit.advance(peer_high(offset, 4_800, 0x5A, 8, HALF), 0);
    }
    assert_eq!((unit.board.frames, unit.board.rx.last.data), (1, 0x5A));
}

#[test]
fn a_frame_that_lost_the_line_draws_another_settling_time_every_time() {
    const LOSSES: u32 = 8;
    const PEER_BITS: u32 = 16;
    const ROUND_US: u32 = 24_000;
    const FIRST_US: u32 = 14_000;
    let window = settle(PRIORITY);
    let mut unit = Unit::new();
    unit.board.application.push(0);
    unit.board.keys(0, 0);
    let mut drawn = vec![unit.board.tx.settle];
    for start in (1..=LOSSES).map(|round| round * ROUND_US - FIRST_US) {
        while unit.now < start + ROUND_US {
            let high = peer_high(unit.now, start, PEER_FRAME, PEER_BITS, HALF);
            unit.advance(high, 0);
        }
        drawn.push(unit.board.tx.settle);
    }
    assert_eq!((unit.board.frames, unit.board.tx.sent, unit.board.application.pending), (LOSSES, 0, 1));
    assert!(drawn.iter().all(|&time| (window.min..=window.min + window.span).contains(&time)), "{drawn:?}");
    assert!(drawn.windows(2).all(|two| two[0] != two[1]), "{drawn:?}");
}
