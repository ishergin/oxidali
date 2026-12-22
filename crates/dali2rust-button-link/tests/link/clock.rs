use dali2rust_button_link::bench::ShortPresses;
use dali2rust_button_link::capture::{Listener, CAPTURE_COUNT};
use dali2rust_button_link::clock::{AppClock, Reference, CLOCK_STALE_US, NOMINAL_SPAN, SPAN_MAX, SPAN_MIN};
use dali2rust_button_link::fast_tx::FastTx;
use dali2rust_button_link::store::{is_ready, millivolts, STORE_FRESH_US};
use dali2rust_button_link::wire::timing::RX_STOP_US;
use dali2rust_button_link::wire::{Board, TxState};
use crate::support::{frame_high, slot_high};

const NS_PER_US: u64 = 1_000;
const REFERENCE_INTERVAL_NS: u64 = 1_953_125;
const HALF: u32 = 416;

#[test]
fn a_frame_seen_through_the_input_filter_and_a_wrong_clock_is_received() {
    const FIRST_EDGE_NS: u64 = 5_000_000;
    const FILTER_TICKS: u64 = 16;
    const FILTER_SAMPLES: u64 = 5;
    for phase in 0..FILTER_TICKS {
        for span in (SPAN_MIN..=SPAN_MAX).step_by(100) {
            for half_ns in [333_334, 500_000] {
                for (data, bits) in [(0x01A0, 16), (0x12_3456, 24)] {
                    let mut clock = AppClock::NOMINAL;
                    clock.calibrate(0, span);
                    let mut b = Board::new(ShortPresses::default(), 0, true, 1);
                    for slot in 0..=2 * (bits + 1) {
                        let at_ns = FIRST_EDGE_NS + u64::from(slot) * half_ns;
                        let tick = (at_ns * u64::from(span)).div_ceil(REFERENCE_INTERVAL_NS) + phase;
                        let captured = (tick.div_ceil(FILTER_TICKS) + FILTER_SAMPLES) * FILTER_TICKS;
                        b.rx_edge(clock.micros(captured as u32), slot_high(slot, data, bits));
                    }
                    b.rx_idle(b.edge_at + RX_STOP_US);
                    let heard = (b.frames, b.rx.last.data, b.rx.last.bits, b.rx.errors);
                    assert_eq!(heard, (1, data, bits, 0), "span {span}, half {half_ns} ns, phase {phase}");
                }
            }
        }
    }
}

#[test]
fn a_rebased_clock_keeps_its_time_across_the_counter_wrap() {
    let mut clock = AppClock::NOMINAL;
    clock.raw = u32::MAX - 300;
    clock.us = 200;
    let raw = clock.ticks_at(616);
    let exact = 416 * u64::from(NOMINAL_SPAN) * NS_PER_US / REFERENCE_INTERVAL_NS;
    assert!(raw.wrapping_sub((exact as u32).wrapping_sub(301)).wrapping_add(1) <= 2);
    assert!((615..=616).contains(&clock.micros(raw)));
    let us = clock.micros(raw);
    clock.calibrate(raw, 8_000);
    assert_eq!(clock.micros(raw), us);
    assert!(clock.micros(clock.ticks_at(us + 416)) >= us + 415);
}

#[test]
fn an_expired_reference_stays_expired_until_the_next_measurement() {
    let mut reference = Reference { last: u32::MAX - 100, span: NOMINAL_SPAN, ..Reference::default() };
    let at = |last: u32, later: u32| last.wrapping_add(later);
    reference.expire(at(reference.last, CLOCK_STALE_US - 1));
    assert_eq!(reference.span, NOMINAL_SPAN);
    reference.expire(at(reference.last, CLOCK_STALE_US));
    assert_eq!(reference.span, 0);
    reference.expire(at(reference.last, 1));
    assert_eq!(reference.span, 0);
    let measured_at = at(reference.last, 20);
    assert!(!reference.accept(measured_at, SPAN_MAX + 1) && reference.span == 0);
    assert!(reference.accept(measured_at, NOMINAL_SPAN));
    reference.expire(at(measured_at, 1));
    assert_eq!((reference.span, reference.last), (NOMINAL_SPAN, measured_at));
}

#[test]
fn the_echo_reference_follows_the_clock() {
    for (span, expected) in [(SPAN_MIN, 118), (NOMINAL_SPAN, 121), (SPAN_MAX, 124)] {
        let mut clock = AppClock::NOMINAL;
        clock.calibrate(0, span);
        assert_eq!(clock.echo_reference(), expected);
        let timing = clock.fast_timing();
        let mut tx = FastTx::NEW;
        tx.plan.load(1, 1);
        tx.load(&timing);
        for phase in -8..=8 {
            tx.begin(1_000);
            assert!(tx.echo((1_000 + expected).wrapping_add_signed(phase)));
            assert_eq!(tx.trim(), phase);
            assert_eq!(tx.next, (1_000 + timing.half).wrapping_add_signed(phase));
        }
    }
}

#[test]
fn the_store_is_measured_against_the_factory_reference() {
    assert_eq!(millivolts(744, 1_500, 1_650), 6_595);
    for (sense, reference) in [(744, 0), (4_095, 1_500), (4_000, 1_500), (744, 1_000), (744, 1_900)] {
        assert_eq!(millivolts(sense, reference, 1_650), 0);
    }
}

#[test]
fn the_store_window_depends_on_what_the_transmitter_does() {
    let ready = |state, mv| is_ready(state, mv, 0);
    for state in [TxState::Idle, TxState::Arm] {
        assert!(ready(state, 6_000) && !ready(state, 5_999));
        assert!(ready(state, 20_999) && !ready(state, 21_000));
    }
    for state in [TxState::Bits, TxState::Stop, TxState::Break, TxState::Release, TxState::Verify] {
        assert!(ready(state, 4_950) && !ready(state, 4_949) && ready(state, 5_600));
        assert!(ready(state, 21_499) && !ready(state, 21_500) && !ready(state, 25_000));
    }
    assert!(ready(TxState::Recovery, 7_200) && !ready(TxState::Recovery, 7_199));
    assert!(!ready(TxState::Idle, 0));
    assert!(is_ready(TxState::Arm, 6_500, STORE_FRESH_US - 1) && !is_ready(TxState::Arm, 6_500, STORE_FRESH_US));
    assert!(!is_ready(TxState::Bits, 7_000, STORE_FRESH_US));
}

fn capture(listener: &mut Listener<ShortPresses>, clock: &AppClock, base: u32, bits: u32, word: u32) {
    let ticks = |us: u32| base.wrapping_add(clock.ticks_at(us));
    let end = (bits + 1) * 2 * HALF;
    for offset in (0..=end).step_by(HALF as usize) {
        listener.board.rx_edge(clock.micros(ticks(offset)), frame_high(offset, word, bits, HALF));
    }
    let before = listener.board.frames;
    let now = clock.micros(ticks(end + RX_STOP_US + 1));
    listener.board.rx_idle(now);
    listener.record(before, now);
}

#[test]
fn the_history_keeps_the_last_frames_and_counts_the_overwritten() {
    const EXTRA: u32 = 3;
    let clock = AppClock::NOMINAL;
    let mut listener = Listener::new(ShortPresses::default(), true, 1);
    let mut base = u32::MAX - 17_000;
    listener.board.edge_at = clock.micros(base.wrapping_sub(clock.ticks_at(4_000)));
    for number in 0..CAPTURE_COUNT as u32 + EXTRA {
        capture(&mut listener, &clock, base, 24, 0x00_8000 + number);
        base = base.wrapping_add(clock.ticks_at(30_000));
    }
    let written = CAPTURE_COUNT as u32 + EXTRA;
    assert_eq!((listener.written, listener.overwritten), (written, EXTRA));
    assert_eq!((listener.history[2].frame.bits, listener.history[2].frame.data), (24, 0x8022));
    let now = clock.micros(base);
    listener.board.rx_edge(now, false);
    listener.board.missed_edge(now + 5, true);
    listener.board.rx_idle(now + 5 + RX_STOP_US);
    assert_eq!(listener.written, written, "a frame with a missed edge is not recorded");
    capture(&mut listener, &clock, base.wrapping_add(clock.ticks_at(4_000)), 16, 0x01A0);
    assert_eq!((listener.history[3].frame.bits, listener.history[3].frame.data), (16, 0x01A0));
}
