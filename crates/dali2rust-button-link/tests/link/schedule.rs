use dali2rust_button_link::bench::{ShortPresses, INSTANCE_SHIFT, KEYS, PRIORITY, SHORT_PRESS};
use dali2rust_button_link::fast_tx::{is_ahead, FastTiming, FastTx};
use dali2rust_button_link::store::{self, STORE_RECHARGE_US};
use dali2rust_button_link::wire::timing::{
    settle, CHECK_US, EARLY_US, ECHO_REFERENCE_US, LATE_US, RETRY, RX_STOP_US, TX_HALF_US,
};
use dali2rust_button_link::wire::{Board, Compare, TxPlan, TxState, PLAN_EDGES};
use crate::support::slot_high;

const STEP: u32 = 8;
const START_BIT: u32 = 1 << 24;
const ARM_US: u32 = 64;
const TX_START: u32 = 1_000;
const TX_HALVES: u32 = 50;
const SETTLE_MIN_US: u32 = 16_600;
const FOREIGN_HALF_US: u32 = 332;
const BREAK_RELEASED_AT: u32 = 5_000;
const RECOVERY_FRAME_AFTER_US: u32 = 3_000;
const MICROSECONDS: FastTiming = FastTiming {
    half: TX_HALF_US as u16,
    twice: 2 * TX_HALF_US as u16,
    check: CHECK_US as u16,
    reference: ECHO_REFERENCE_US as u16,
    early: EARLY_US as u16,
    late: LATE_US as u16,
};

type Bench = Board<ShortPresses>;

fn board(now: u32) -> Bench {
    Board::new(ShortPresses::default(), now, true, 1)
}

fn with_event(now: u32, key: u8) -> Bench {
    let mut b = board(now);
    b.application.push(key);
    b.keys(now, 0);
    b
}

fn recovering(now: u32) -> Bench {
    let mut b = with_event(now, 0);
    b.tx.attempts = 1;
    b.tx.settle = SETTLE_MIN_US;
    b.tx.state = TxState::Recovery;
    b
}

fn started(key: u8) -> Bench {
    let mut b = with_event(0, key);
    b.tx.settle = 0;
    b.run(TX_START - ARM_US, true);
    b.run(TX_START, true);
    assert!(b.tx.state == TxState::Bits && b.drive);
    b
}

fn compare(b: &Bench) -> Compare {
    b.compare().expect("a transition is due")
}

fn play_foreign(b: &mut Bench, start: u32, data: u32, bits: u32) -> u32 {
    let (mut high, mut last) = (true, start);
    for slot in 0..=2 * (bits + 1) {
        if slot_high(slot, data, bits) == high {
            continue;
        }
        high = !high;
        last = start + slot * FOREIGN_HALF_US;
        b.rx_edge(last, high);
        b.run(last, high);
        assert!(!b.drive);
    }
    last
}

fn sends_after(b: &mut Bench, last_edge: u32) {
    let mut now = last_edge + RX_STOP_US;
    b.rx_idle(now);
    while !b.drive {
        b.run(now, true);
        now += STEP;
    }
    assert!(now - last_edge >= SETTLE_MIN_US);
    assert!(b.tx.state == TxState::Bits && b.application.pending == 1);
}

#[test]
fn a_foreign_edge_while_arming_and_a_lost_supply_both_stop_the_frame() {
    let mut b = Board::new(ShortPresses::default(), 0, false, 1);
    b.supply(true, true);
    for (at, pressed) in [(20_000, 0), (24_000, 1), (45_000, 1), (55_000, 0), (76_000, 0)] {
        b.keys(at, pressed);
    }
    b.run(76_000, true);
    assert!(b.tx.state == TxState::Arm && !b.drive);
    b.rx_edge(76_016, false);
    b.run(76_016, false);
    assert!(b.tx.state == TxState::Idle && !b.drive && b.application.pending == 1);
    b.rx_edge(76_700, true);
    let armed_at = b.deadline(76_700);
    b.run(armed_at, true);
    let now = b.deadline(armed_at);
    b.run(now, true);
    assert!(b.drive);
    assert_eq!(b.compare(), Some(Compare { at: now + TX_HALF_US, low: false }));
    b.supply(true, false);
    assert!(!b.drive && b.tx.state == TxState::Idle);
    b.run(now + STEP, true);
    assert!(!b.drive, "nothing starts without supply");
}

#[test]
fn the_first_echo_trims_the_release_within_its_limits() {
    for delay in 17..=64 {
        let mut b = with_event(0, 0);
        let start = u32::MAX - 20;
        b.run(start - ARM_US, true);
        b.run(start, true);
        assert!(b.tx.state == TxState::Bits && b.drive);
        b.rx_edge(start.wrapping_add(delay), false);
        let release = compare(&b);
        let width = match delay {
            0..29 => 414,
            59.. => 443,
            _ => 385 + delay,
        };
        assert!(!release.low);
        assert_eq!(release.at.wrapping_sub(start), width);
        b.compare_done(release.at);
        let pull = compare(&b);
        assert!(pull.low);
        assert_eq!(pull.at.wrapping_sub(start), 3 * TX_HALF_US);
    }
}

#[test]
fn a_retry_waits_for_the_store_to_recharge() {
    let start = u32::MAX - 100;
    let mut b = recovering(0);
    assert!(!store::apply(&mut b, true, 6_200, 900, start));
    assert!(b.tx.state == TxState::Recharge && !b.drive && b.application.pending == 1);
    assert!(!store::apply(&mut b, true, 6_200, 2_900, start.wrapping_add(2_000)), "a sample from before the wait");
    assert!(store::apply(&mut b, true, 6_300, 100, start.wrapping_add(10_000)));
    assert!(b.tx.state == TxState::Idle && b.application.pending == 1 && b.tx.settle >= SETTLE_MIN_US);
    b.tx.state = TxState::Recovery;
    assert!(!store::apply(&mut b, true, 5_800, 1, start));
    assert!(!store::apply(&mut b, true, 6_300, 1, start.wrapping_add(STORE_RECHARGE_US)));
    assert!(b.tx.state == TxState::Idle && !b.supply_good);
}

#[test]
fn a_recharged_retry_arbitrates_for_the_bus_again() {
    let mut b = recovering(0);
    assert!(!store::apply(&mut b, true, 5_610, 10, 1_000));
    for now in (2_000..44_000).step_by(1_000) {
        assert!(!store::apply(&mut b, true, 5_999, 50, now));
        b.run(now, true);
        assert!(b.application.pending == 1 && !b.drive && b.tx.state == TxState::Recharge);
    }
    b.rx_edge(44_000, false);
    assert!(store::apply(&mut b, true, 6_000, 50, 44_000));
    b.run(44_000, false);
    assert!(b.application.pending == 1 && !b.drive && b.tx.state == TxState::Idle);
    b.rx_edge(44_417, true);
    b.run(50_000, true);
    assert!(b.tx.state == TxState::Idle && !b.drive);
    b.run(62_000, true);
    assert!(b.tx.state == TxState::Arm && !b.drive);
    b.run(62_064, true);
    assert!(b.tx.state == TxState::Bits && b.drive && b.tx.attempts == 2);
}

#[test]
fn a_frame_replaced_during_the_recharge_wait_goes_out_in_its_new_form() {
    let mut b = recovering(0);
    assert!(!store::apply(&mut b, true, 5_610, 10, 1_000));
    assert_eq!(b.tx.state, TxState::Recharge);
    b.application = ShortPresses::default();
    b.application.push(2);
    b.keys(20_000, 0);
    assert_eq!(b.tx.state, TxState::Recharge);
    b.rx_edge(43_000, false);
    b.rx_edge(43_417, true);
    assert!(store::apply(&mut b, true, 6_300, 50, 44_000));
    sends_after(&mut b, 43_417);
    assert_eq!(b.tx.frame, START_BIT | SHORT_PRESS | 2 << INSTANCE_SHIFT);
}

#[test]
fn a_supply_lost_while_arming_keeps_the_event_and_the_line() {
    let mut b = with_event(0, 0);
    b.run(18_000, true);
    assert!(b.tx.state == TxState::Arm && !b.drive);
    b.supply(true, store::is_ready(b.tx.state, 5_999, 500));
    b.run(18_064, true);
    assert!(!b.drive && b.tx.state == TxState::Idle && b.application.pending == 1);
}

#[test]
fn a_frame_received_while_arming_is_heard_and_starts_the_wait_again() {
    for offset in (0..ARM_US).step_by(STEP as usize) {
        for (data, bits) in [(0x01A0, 16), (0x12_3456, 24)] {
            let mut b = with_event(0, 0);
            b.tx.settle = SETTLE_MIN_US;
            b.run(SETTLE_MIN_US, true);
            assert!(b.tx.state == TxState::Arm && !b.drive);
            let last = play_foreign(&mut b, SETTLE_MIN_US + offset, data, bits);
            assert!(b.tx.state == TxState::Idle && b.tx.attempts == 0);
            sends_after(&mut b, last);
            assert_eq!((b.frames, b.rx.last.data, b.rx.last.bits, b.tx.attempts), (1, data, bits, 1));
        }
    }
}

#[test]
fn a_frame_received_in_recovery_ends_the_recovery() {
    for (data, bits) in [(0x01A0, 16), (0x12_3456, 24)] {
        let mut b = recovering(BREAK_RELEASED_AT);
        let peer_at = BREAK_RELEASED_AT + RECOVERY_FRAME_AFTER_US;
        b.run(peer_at, true);
        assert_eq!(b.tx.state, TxState::Recovery);
        let last = play_foreign(&mut b, peer_at, data, bits);
        assert!(b.tx.state == TxState::Idle && b.tx.recovered == 0);
        sends_after(&mut b, last);
        assert_eq!((b.frames, b.rx.last.data, b.rx.last.bits, b.tx.recovered), (1, data, bits, 0));
    }
}

#[test]
fn a_frame_that_took_the_line_in_recovery_restores_the_wait_of_the_priority() {
    let mut b = recovering(BREAK_RELEASED_AT);
    b.tx.settle = RETRY.min;
    let last = play_foreign(&mut b, BREAK_RELEASED_AT + RECOVERY_FRAME_AFTER_US, 0x01A0, 16);
    b.rx_idle(last + RX_STOP_US);
    let wait = settle(PRIORITY);
    assert_eq!((b.tx.state, b.frames), (TxState::Idle, 1));
    assert!((wait.min..=wait.min + wait.span).contains(&b.tx.settle));
    sends_after(&mut b, last);
}

#[test]
fn a_missed_edge_during_the_recharge_wait_keeps_the_frame() {
    let mut b = recovering(0);
    assert!(!store::apply(&mut b, true, 5_610, 10, 1_000));
    b.missed_edge(2_000, true);
    assert_eq!((b.tx.state, b.tx.dropped, b.application.pending), (TxState::Recharge, 0, 1));
}

#[test]
fn frames_are_received_during_the_recharge_wait() {
    let mut b = recovering(BREAK_RELEASED_AT);
    let peer_at = BREAK_RELEASED_AT + RECOVERY_FRAME_AFTER_US;
    assert!(!store::apply(&mut b, true, 5_610, 50, peer_at));
    assert_eq!(b.tx.state, TxState::Recharge);
    let first = play_foreign(&mut b, peer_at, 0x01A0, 16);
    let last = play_foreign(&mut b, first + RX_STOP_US + FOREIGN_HALF_US, 0x12_3456, 24);
    assert!(b.tx.state == TxState::Recharge && b.frames == 1);
    b.rx_idle(last + RX_STOP_US);
    assert_eq!((b.frames, b.rx.last.data, b.rx.last.bits), (2, 0x12_3456, 24));
    assert!(store::apply(&mut b, true, 6_000, 50, last + RX_STOP_US));
    assert_eq!(b.tx.state, TxState::Idle);
    sends_after(&mut b, last);
    assert_eq!(b.tx.attempts, 2);
}

#[test]
fn a_level_the_captures_missed_is_reconciled_after_it_lasts() {
    let mut b = board(0);
    b.rx_edge(5_000, false);
    assert!(b.rx.active);
    assert!(!b.reconcile_level(5_417, true));
    assert!(b.deadline(5_417) - 5_417 <= 32);
    assert!(!b.reconcile_level(5_429, false));
    assert!(b.rx.active && b.tx.faults == 0);
    assert!(!b.reconcile_level(7_500, true));
    assert!(b.reconcile_level(7_532, true));
    assert!(!b.rx.active && b.high && b.raw);
    assert_eq!((b.edge_at, b.tx.faults), (7_532, 1));
    let last = play_foreign(&mut b, 11_000, 0x12_3456, 24);
    b.rx_idle(last + RX_STOP_US);
    assert_eq!((b.frames, b.rx.last.data), (1, 0x12_3456));
}

#[test]
fn a_start_bit_held_low_by_another_unit_becomes_a_break() {
    let mut b = started(0);
    b.rx_edge(TX_START + 32, false);
    let release = compare(&b);
    assert!(!release.low);
    b.compare_done(release.at);
    b.run(release.at + CHECK_US, false);
    assert_eq!(b.tx.state, TxState::Verify);
    b.run(TX_START + 32 + 492, false);
    assert!(b.tx.state == TxState::Break && b.drive);
}

fn planned(b: &Bench) -> TxPlan {
    let (frame, length) = b.plan_frame();
    let mut plan = TxPlan::EMPTY;
    plan.load(frame, length);
    plan
}

#[test]
fn the_plan_follows_the_wire() {
    for key in 0..KEYS as u8 {
        let mut b = started(key);
        let plan = planned(&b);
        let widths: Vec<u32> = plan.halves().iter().map(|&halves| u32::from(halves)).collect();
        assert!((2..=PLAN_EDGES).contains(&widths.len()) && widths.len() % 2 == 0);
        assert_eq!(b.tx.half, plan.half_after(0));
        let mut halves = 0;
        for (edge, width) in widths[..widths.len() - 1].iter().enumerate() {
            halves += width;
            let expected = Compare { at: TX_START + halves * TX_HALF_US, low: edge % 2 != 0 };
            assert!((1..=2).contains(width));
            assert_eq!(b.compare(), Some(expected));
            b.compare_done(expected.at);
            assert_eq!(b.tx.half, plan.half_after(edge as u32 + 1));
        }
        assert_eq!(halves + widths.last().expect("an edge"), TX_HALVES);
        assert!(b.tx.state == TxState::Stop && !b.drive);
    }
}

fn fast(b: &Bench, start: u16) -> FastTx {
    let mut fast = FastTx::NEW;
    fast.plan = planned(b);
    fast.load(&MICROSECONDS);
    fast.begin(start);
    fast
}

fn schedules_agree(key: u8, delay: u32) {
    let mut b = started(key);
    let mut fast = fast(&b, TX_START as u16);
    let mut high = true;
    for edge in 0..fast.plan.count() - 1 {
        let at = fast.at.wrapping_add(delay as u16);
        assert!(fast.is_low() == (edge % 2 == 0) && !fast.is_last());
        assert_eq!(fast.echo(at), delay <= CHECK_US);
        if delay > CHECK_US {
            return;
        }
        high = !high;
        b.rx_edge(u32::from(at), high);
        assert_eq!((fast.echoes, fast.is_echo_high(), fast.edge), (edge + 1, high, at));
        let due = compare(&b).at;
        assert_eq!(due as u16, fast.next);
        b.compare_done(due);
        assert!(fast.fired());
        assert_eq!((fast.at, fast.done), (due as u16, edge + 1));
    }
    assert!(fast.is_last() && b.tx.state == TxState::Stop);
}

#[test]
fn the_fast_transmitter_keeps_the_schedule_of_the_state_machine() {
    for key in 0..KEYS as u8 {
        for delay in 0..=70 {
            schedules_agree(key, delay);
        }
    }
}

#[test]
fn the_fast_transmitter_needs_an_echo_inside_the_window() {
    const NEAR_WRAP: u16 = u16::MAX - 10;
    let mut tx = fast(&started(0), NEAR_WRAP);
    assert!(!tx.fired() && tx.done == 0);
    assert!(tx.echo(NEAR_WRAP.wrapping_add(MICROSECONDS.reference)));
    assert_eq!((tx.trim(), tx.next), (0, NEAR_WRAP.wrapping_add(MICROSECONDS.half)));
    assert!(!tx.echo(NEAR_WRAP.wrapping_add(MICROSECONDS.reference + 1)), "one echo per edge");
    tx.begin(100);
    assert!(tx.echo(100));
    assert_eq!((tx.trim(), tx.next), (-(EARLY_US as i16), 100 + MICROSECONDS.half - MICROSECONDS.early));
    tx.begin(100);
    assert!(tx.echo(100 + MICROSECONDS.check) && tx.trim() == LATE_US as i16);
    tx.begin(100);
    assert!(!tx.echo(100 + MICROSECONDS.check + 1) && !tx.echoed && tx.echoes == 0);
}

#[test]
fn a_reply_is_trimmed_by_its_first_echo_alone() {
    let mut tx = FastTx::NEW;
    tx.plan.load(0b10, 2);
    tx.load(&FastTiming { reference: 29, ..MICROSECONDS });
    assert_eq!(tx.plan.halves(), [1, 2, 1, 0]);
    tx.begin(65_530);
    assert_eq!(tx.reply_next(), 411);
    assert!(!tx.reply_adjust(60, 63), "outside the echo window");
    assert!(!tx.reply_adjust(49, 310), "too late to move the edge");
    assert!(tx.reply_adjust(49, 64));
    assert_eq!(tx.next, 437);
    assert!(!tx.reply_adjust(50, 65));
    assert!(tx.fired());
    assert_eq!(tx.reply_next(), 1_245);
}

#[test]
fn a_compare_is_ahead_of_the_counter_across_the_wrap() {
    const HALF_RANGE: u16 = 1 << 15;
    assert!(is_ahead(10, 0) && !is_ahead(0, 0) && !is_ahead(0, 10));
    assert!(is_ahead(5, u16::MAX - 4) && !is_ahead(u16::MAX - 4, 5));
    assert!(is_ahead(HALF_RANGE - 1, 0) && !is_ahead(HALF_RANGE, 0));
}

#[test]
fn the_state_machine_takes_a_frame_back_from_the_fast_transmitter() {
    let mut b = started(1);
    b.tx_sync(7, 5_000, 5_417, false);
    assert_eq!((b.tx.half, b.tx.due, b.tx.check_at, b.drive), (7, 5_417, 5_000 + CHECK_US, false));
    b.echo_sync(5_020, 417, true);
    assert_eq!((b.edge_at, b.edge_width), (5_020, 417));
    assert!(b.high && b.raw && !b.rx.active);
    assert!(b.compare().is_none_or(|next| next.low && next.at == 5_417));
}
