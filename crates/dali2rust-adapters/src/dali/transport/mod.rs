#[cfg(not(target_os = "espidf"))]
pub mod control_device_banks;
#[cfg(not(target_os = "espidf"))]
pub mod mock;

#[cfg(not(target_os = "espidf"))]
pub mod sim;

#[cfg(target_os = "espidf")]
pub mod esp_idf;

#[cfg_attr(
    not(target_os = "espidf"),
    allow(dead_code, reason = "only the ESP sniffer thread runs it; host tests exercise it")
)]
mod sniffer_diagnostics;

#[cfg_attr(
    not(target_os = "espidf"),
    allow(dead_code, reason = "only the ESP sniffer thread runs it; host tests exercise it")
)]
mod answer_path;

#[cfg_attr(
    not(target_os = "espidf"),
    allow(dead_code, reason = "only the ESP sniffer thread runs it; host tests exercise it")
)]
mod own_frames;

pub mod bus_unit_wire;

#[cfg(target_os = "espidf")]
pub mod phy_interrupt;

use dali2rust_dali_codec::rx_decode::{RxDecode, SniffedFrame};
use dali2rust_dali_phy::isr::BUS_FAILURE_POWER_DOWN;
use dali2rust_domain::dali::dev103::bus_unit::is_newer;
use dali2rust_dali_phy::{
    restart_gate_for, RxCompletedEvent, SessionEvent, WindowClose, WindowId,
    BUS_POWER_DOWN_TICKS, LINE_HELD_TICKS, PHY_TICK_US, RECEIVER_SETTLE_MIN_US,
    RX_IDLE_LINE_HIGH_TICKS,
};
use dali2rust_platform::dali::{DaliWireCounters, TransferOutcome};

pub const WIRE_LOAD_WINDOW_TICKS: u32 = 1_000_000 / PHY_TICK_US;

pub(crate) const MICROS_PER_MILLI: u32 = 1_000;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct IsrTickLedger {
    origin_us: Option<i64>,
    last_ticks: u32,
    counted_ticks: u64,
    last_check_us: i64,
    deficit_accounted: u64,
    surplus_accounted: u64,
}

impl IsrTickLedger {
    pub(crate) fn account(&mut self, now_us: i64, ticks: u32) -> (u32, u32, u32, u32) {
        let Some(origin_us) = self.origin_us else {
            self.origin_us = Some(now_us);
            self.last_ticks = ticks;
            self.last_check_us = now_us;
            return (0, 0, 0, 0);
        };
        if now_us.saturating_sub(self.last_check_us) < 1_000_000 {
            return (0, 0, 0, 0);
        }
        self.last_check_us = now_us;
        self.counted_ticks = self
            .counted_ticks
            .saturating_add(u64::from(ticks.wrapping_sub(self.last_ticks)));
        self.last_ticks = ticks;
        let elapsed = now_us.saturating_sub(origin_us) as u64;
        let expected = elapsed / u64::from(PHY_TICK_US);
        let counted = self.counted_ticks;
        let deficit = expected.saturating_sub(counted);
        let surplus = counted.saturating_sub(expected);
        let raw_deficit = deficit.saturating_sub(self.deficit_accounted);
        let raw_surplus = surplus.saturating_sub(self.surplus_accounted);
        let missing = deficit
            .saturating_sub(1)
            .saturating_sub(self.deficit_accounted.saturating_sub(1));
        let extra = surplus
            .saturating_sub(1)
            .saturating_sub(self.surplus_accounted.saturating_sub(1));
        self.deficit_accounted = self.deficit_accounted.max(deficit);
        self.surplus_accounted = self.surplus_accounted.max(surplus);
        (
            u32::try_from(missing).unwrap_or(u32::MAX),
            u32::try_from(extra).unwrap_or(u32::MAX),
            u32::try_from(raw_deficit).unwrap_or(u32::MAX),
            u32::try_from(raw_surplus).unwrap_or(u32::MAX),
        )
    }
}

// IEC 62386-101 Table 20, §8.2.5
pub const BACKWARD_ACCEPTANCE_LIMIT_US: u32 = 13_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackwardTiming {
    TooEarly,
    InWindow,
    TooLate,
}

pub fn backward_timing(pre_idle_ticks: u8) -> BackwardTiming {
    let settling_us = u32::from(pre_idle_ticks) * PHY_TICK_US;
    if settling_us < RECEIVER_SETTLE_MIN_US {
        BackwardTiming::TooEarly
    } else if settling_us >= BACKWARD_ACCEPTANCE_LIMIT_US {
        BackwardTiming::TooLate
    } else {
        BackwardTiming::InWindow
    }
}

pub fn arrived_too_late_for_a_backward_frame(ev: &RxCompletedEvent) -> bool {
    backward_timing(ev.pre_idle_ticks) == BackwardTiming::TooLate
}

pub fn settled_past_backward_acceptance(pre_idle_ticks: u8) -> bool {
    backward_timing(pre_idle_ticks) == BackwardTiming::TooLate
}

pub fn foreign_forward_outcome(pre_idle_ticks: u8) -> TransferOutcome {
    match backward_timing(pre_idle_ticks) {
        BackwardTiming::TooLate => TransferOutcome::NoAnswer,
        BackwardTiming::TooEarly | BackwardTiming::InWindow => TransferOutcome::ForeignInWindow,
    }
}

pub fn incomplete_reception_outcome(rx_pre_idle_ticks: u8) -> TransferOutcome {
    match backward_timing(rx_pre_idle_ticks) {
        BackwardTiming::TooEarly | BackwardTiming::InWindow => TransferOutcome::CorruptedInWindow,
        BackwardTiming::TooLate => TransferOutcome::NoAnswer,
    }
}

pub fn arrived_too_early_for_a_backward_frame(ev: &RxCompletedEvent) -> bool {
    backward_timing(ev.pre_idle_ticks) == BackwardTiming::TooEarly
}

// IEC 62386-101 §8.2.1, Table 18, Table 19, §8.2.5
pub fn held_capture_outcome(dominant_run_ticks: u16) -> TransferOutcome {
    if dominant_run_ticks >= BUS_POWER_DOWN_TICKS {
        TransferOutcome::BusBusy
    } else {
        TransferOutcome::CorruptedInWindow
    }
}

// IEC 62386-101 §8.2.1, Table 18, Table 19, §8.2.5
pub fn incomplete_reception_verdict(
    bus_failure_flags: u32,
    frame_active: bool,
) -> Option<TransferOutcome> {
    if bus_failure_flags & BUS_FAILURE_POWER_DOWN != 0 {
        Some(TransferOutcome::BusBusy)
    } else if frame_active {
        None
    } else {
        Some(TransferOutcome::CorruptedInWindow)
    }
}

pub trait BackwardWindow {
    fn take_late_outcome(&mut self) -> Option<TransferOutcome>;
    fn reception_began(&self) -> Option<u8>;
    fn bus_failure_flags(&self) -> u32;
    fn frame_active(&self) -> bool;
    fn wait_a_step(&mut self) -> bool;
    fn close(&mut self) -> WindowClose;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleStep {
    Wait,
    LastLook,
    Done,
}

// IEC 62386-101 §8.2.5
pub fn settle_step(began: Option<u8>, bus_failure_flags: u32, was_awaited: bool) -> SettleStep {
    let in_window =
        began.map(incomplete_reception_outcome) == Some(TransferOutcome::CorruptedInWindow);
    if in_window && bus_failure_flags & BUS_FAILURE_POWER_DOWN == 0 {
        SettleStep::Wait
    } else if was_awaited {
        SettleStep::LastLook
    } else {
        SettleStep::Done
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GiveUp {
    Named(TransferOutcome),
    Incomplete { rx_pre_idle: u8, outcome: TransferOutcome },
    Silent,
}

pub fn settle_then_close(window: &mut impl BackwardWindow) -> GiveUp {
    let mut was_awaited = false;
    loop {
        if let Some(outcome) = window.take_late_outcome() {
            return GiveUp::Named(outcome);
        }
        let step = settle_step(window.reception_began(), window.bus_failure_flags(), was_awaited);
        was_awaited = step == SettleStep::Wait;
        if step == SettleStep::Done || !window.wait_a_step() {
            return close_settled(window);
        }
    }
}

fn close_settled(window: &mut impl BackwardWindow) -> GiveUp {
    let line = incomplete_reception_verdict(window.bus_failure_flags(), window.frame_active());
    let rx_pre_idle = match window.close() {
        WindowClose::Closed(Some(rx_pre_idle)) => rx_pre_idle,
        WindowClose::Closed(None) => return GiveUp::Silent,
        WindowClose::NotOpen => return left_by_the_interrupt(window),
    };
    let outcome = match incomplete_reception_outcome(rx_pre_idle) {
        TransferOutcome::CorruptedInWindow => line.unwrap_or(TransferOutcome::CorruptedInWindow),
        other => other,
    };
    GiveUp::Incomplete { rx_pre_idle, outcome }
}

fn left_by_the_interrupt(window: &mut impl BackwardWindow) -> GiveUp {
    if let Some(outcome) = window.take_late_outcome() {
        return GiveUp::Named(outcome);
    }
    window.wait_a_step();
    window.take_late_outcome().map_or(GiveUp::Silent, GiveUp::Named)
}

pub fn sniffed_is_new_foreign_activity(
    ev: &RxCompletedEvent,
    frame: SniffedFrame,
    exchange_floor: u32,
) -> bool {
    !ev.reported_to_session
        && is_newer(ev.sniff_seq, exchange_floor)
        && matches!(frame, SniffedFrame::Forward16(_) | SniffedFrame::Forward24(_) | SniffedFrame::Forward32(_))
}

const ANCHOR_LEAD_TICKS: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickAnchor {
    tick: u32,
    mono_ms: u32,
}

impl TickAnchor {
    #[must_use]
    pub fn sample(read_ms: impl FnOnce() -> u32, read_tick: impl FnOnce() -> u32) -> Self {
        let mono_ms = read_ms();
        let tick = read_tick().wrapping_add(ANCHOR_LEAD_TICKS);
        Self { tick, mono_ms }
    }

    #[must_use]
    pub fn mono_ms_at(self, rx_tick: u32) -> u32 {
        let last_low_sample = rx_tick.wrapping_sub(u32::from(RX_IDLE_LINE_HIGH_TICKS));
        let behind = self.tick.wrapping_sub(last_low_sample);
        if behind <= u32::MAX / 2 {
            self.mono_ms.wrapping_sub(ms_of_ticks(behind, Rounding::Up))
        } else {
            let ahead = last_low_sample.wrapping_sub(self.tick);
            self.mono_ms.wrapping_add(ms_of_ticks(ahead, Rounding::Down))
        }
    }
}

#[derive(Clone, Copy)]
enum Rounding {
    Up,
    Down,
}

fn ms_of_ticks(ticks: u32, rounding: Rounding) -> u32 {
    let us = u64::from(ticks) * u64::from(PHY_TICK_US);
    let ms = match rounding {
        Rounding::Up => us.div_ceil(u64::from(MICROS_PER_MILLI)),
        Rounding::Down => us / u64::from(MICROS_PER_MILLI),
    };
    u32::try_from(ms).unwrap_or(u32::MAX)
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxAttemptOutcome {
    Sent { pre_idle_ticks: u16, sniff_seq: u32, window: WindowId },
    Collision,
    BusBusy(BusyCause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusyCause {
    Rejected,
    Voided,
    AcquireDeadline,
    PowerDown,
}

pub fn note_busy_cause(counters: &DaliWireCounters, cause: BusyCause) {
    let part = match cause {
        BusyCause::Rejected => &counters.bus_busy_rejected,
        BusyCause::Voided => &counters.bus_busy_voided,
        BusyCause::AcquireDeadline => &counters.bus_busy_acquire_deadline,
        BusyCause::PowerDown => &counters.bus_busy_power_down,
    };
    part.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
}

// IEC 62386-101 §8.2.1, Table 18
pub fn busy_cause_of_backward(outcome: TransferOutcome) -> Option<BusyCause> {
    (outcome == TransferOutcome::BusBusy).then_some(BusyCause::PowerDown)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxEventCause {
    Completed,
    Collision,
    Rejected,
    Voided,
    UnexpectedBackward,
}

pub fn classify_tx_event(event: &SessionEvent) -> (Option<TxAttemptOutcome>, TxEventCause) {
    match event {
        SessionEvent::TxComplete { pre_idle_ticks, sniff_seq, window } => (
            Some(TxAttemptOutcome::Sent {
                pre_idle_ticks: *pre_idle_ticks,
                sniff_seq: *sniff_seq,
                window: *window,
            }),
            TxEventCause::Completed,
        ),
        SessionEvent::TxCollision => (Some(TxAttemptOutcome::Collision), TxEventCause::Collision),
        SessionEvent::TxRejected => {
            (Some(TxAttemptOutcome::BusBusy(BusyCause::Rejected)), TxEventCause::Rejected)
        }
        SessionEvent::TxVoided => {
            (Some(TxAttemptOutcome::BusBusy(BusyCause::Voided)), TxEventCause::Voided)
        }
        SessionEvent::RxComplete(_) | SessionEvent::ForeignForward { .. } => {
            (None, TxEventCause::UnexpectedBackward)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackwardCause {
    Undecodable,
    FrameSize,
    Incomplete,
    EarlyRejected,
    LateRejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowTally {
    ForeignFrame,
    Backward(BackwardCause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UndecodableCause {
    ForeignForward16 { raw: u16 },
    ForeignForward24 { bytes: [u8; 3] },
    ForeignForward32 { bytes: [u8; 4] },
    Backward8,
    FrameSize { bits: u8 },
    BusPowerDown { run_ticks: u16 },
    LineHeld { run_ticks: u16 },
    BitTiming { run_ticks: u16 },
}

impl UndecodableCause {
    pub fn tally(self) -> WindowTally {
        match self {
            Self::ForeignForward16 { .. }
            | Self::ForeignForward24 { .. }
            | Self::ForeignForward32 { .. } => WindowTally::ForeignFrame,
            Self::Backward8
            | Self::BusPowerDown { .. }
            | Self::LineHeld { .. }
            | Self::BitTiming { .. } => WindowTally::Backward(BackwardCause::Undecodable),
            Self::FrameSize { .. } => WindowTally::Backward(BackwardCause::FrameSize),
        }
    }
}

pub fn classify_undecodable_in_window(
    ev: &RxCompletedEvent,
    frame: SniffedFrame,
) -> (TransferOutcome, UndecodableCause) {
    match frame {
        SniffedFrame::Forward16(raw) => (
            TransferOutcome::ForeignInWindow,
            UndecodableCause::ForeignForward16 { raw },
        ),
        SniffedFrame::Forward24(bytes) => (
            TransferOutcome::ForeignInWindow,
            UndecodableCause::ForeignForward24 { bytes },
        ),
        SniffedFrame::Forward32(bytes) => (
            TransferOutcome::ForeignInWindow,
            UndecodableCause::ForeignForward32 { bytes },
        ),
        SniffedFrame::Backward8(_) => (
            TransferOutcome::CorruptedInWindow,
            UndecodableCause::Backward8,
        ),
        SniffedFrame::UnsupportedLength(bits) => (
            TransferOutcome::CorruptedInWindow,
            UndecodableCause::FrameSize { bits },
        ),
        SniffedFrame::DecodeFailed => classify_held_capture(ev.longest_dominant_run_ticks()),
    }
}

fn classify_held_capture(run_ticks: u16) -> (TransferOutcome, UndecodableCause) {
    let outcome = held_capture_outcome(run_ticks);
    let cause = if outcome == TransferOutcome::BusBusy {
        UndecodableCause::BusPowerDown { run_ticks }
    } else if run_ticks >= LINE_HELD_TICKS {
        UndecodableCause::LineHeld { run_ticks }
    } else {
        UndecodableCause::BitTiming { run_ticks }
    };
    (outcome, cause)
}

// IEC 62386-101 §9.1.4, Table 25
const RESTART_FIRST_EDGE_TICKS: u8 = 40;
const RESTART_SPREAD_TICKS: u32 = 4;

pub fn collision_restart_ticks(draw: u32) -> u8 {
    RESTART_FIRST_EDGE_TICKS + (draw % RESTART_SPREAD_TICKS) as u8
}

// IEC 62386-101 §9.1.4, §9.3
pub fn collision_restart_gate(frame_key: u32, previous_key: Option<u32>, draw: u32) -> u8 {
    if previous_key == Some(frame_key) {
        return 0;
    }
    restart_gate_for(collision_restart_ticks(draw))
}

#[cfg(test)]
mod collision_restart_tests {
    use super::*;

    // IEC 62386-101 Table 25
    const T_RECOVER_US: (u32, u32) = (4_000, 4_600);

    #[test]
    fn every_drawn_restart_lands_inside_t_recover_with_a_tick_to_spare() {
        let mut seen = std::collections::BTreeSet::new();
        for draw in 0..64u32 {
            let ticks = u32::from(collision_restart_ticks(draw));
            seen.insert(ticks);
            assert!((ticks - 1) * PHY_TICK_US >= T_RECOVER_US.0, "{ticks} ticks");
            assert!((ticks + 1) * PHY_TICK_US <= T_RECOVER_US.1, "{ticks} ticks");
        }
        assert_eq!(seen.len(), 4, "footnote a: the restart point is spread over the window");
    }

    #[test]
    fn a_frame_repeating_its_predecessor_is_never_restarted_alone() {
        assert_eq!(
            collision_restart_gate(0x01A5, Some(0x01A5), 7),
            0,
            "101 §9.3: a break splits a send-twice pair, so its second copy is not restarted"
        );
        assert_ne!(collision_restart_gate(0x01A5, Some(0x01A4), 7), 0);
        assert_ne!(collision_restart_gate(0x01A5, None, 7), 0);
    }
}

#[cfg(test)]
mod settle_then_close_tests {
    use super::*;

    const IN_WINDOW: u8 = (5_500 / PHY_TICK_US) as u8;
    const PAST_THE_WINDOW: u8 = BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US) as u8;
    const BOUND_STEPS: usize = 45;

    #[derive(Default)]
    struct ScriptedWindow {
        began: Option<u8>,
        routed_at_step: Option<usize>,
        posted_at_step: Option<usize>,
        capture: Option<TransferOutcome>,
        power_down_at_step: Option<usize>,
        released: bool,
        steps: usize,
        closed_after_steps: Option<usize>,
    }

    impl ScriptedWindow {
        fn receiving() -> Self {
            Self { began: Some(IN_WINDOW), ..Self::default() }
        }

        fn capture_after(mut self, routed: usize, posted: usize, outcome: TransferOutcome) -> Self {
            self.routed_at_step = Some(routed);
            self.posted_at_step = Some(posted);
            self.capture = Some(outcome);
            self
        }

        fn routed(&self) -> bool {
            self.routed_at_step.is_some_and(|at| self.steps >= at)
        }
    }

    impl BackwardWindow for ScriptedWindow {
        fn take_late_outcome(&mut self) -> Option<TransferOutcome> {
            if self.posted_at_step.is_some_and(|at| self.steps >= at) {
                self.capture.take()
            } else {
                None
            }
        }

        fn reception_began(&self) -> Option<u8> {
            if self.routed() || self.closed_after_steps.is_some() {
                None
            } else {
                self.began
            }
        }

        fn bus_failure_flags(&self) -> u32 {
            if self.power_down_at_step.is_some_and(|at| self.steps >= at) {
                BUS_FAILURE_POWER_DOWN
            } else {
                0
            }
        }

        fn frame_active(&self) -> bool {
            self.began.is_some() && !self.routed() && !self.released
        }

        fn wait_a_step(&mut self) -> bool {
            if self.steps >= BOUND_STEPS {
                return false;
            }
            self.steps += 1;
            true
        }

        fn close(&mut self) -> WindowClose {
            self.closed_after_steps = Some(self.steps);
            if self.routed() {
                WindowClose::NotOpen
            } else {
                WindowClose::Closed(self.began)
            }
        }
    }

    #[test]
    fn a_capture_that_completes_after_the_wait_names_the_reception() {
        let mut window =
            ScriptedWindow::receiving().capture_after(3, 3, TransferOutcome::ForeignInWindow);
        assert_eq!(
            settle_then_close(&mut window),
            GiveUp::Named(TransferOutcome::ForeignInWindow)
        );
        assert_eq!(
            window.closed_after_steps, None,
            "the window stayed open until the capture arrived, and the capture closed it"
        );
    }

    #[test]
    fn a_capture_posted_after_the_reception_was_cleared_is_still_read() {
        let mut window =
            ScriptedWindow::receiving().capture_after(3, 4, TransferOutcome::ForeignInWindow);
        assert_eq!(
            settle_then_close(&mut window),
            GiveUp::Named(TransferOutcome::ForeignInWindow),
            "the interrupt clears the reception a moment before it posts the capture"
        );
    }

    #[derive(Default)]
    struct ClosedByTheInterrupt {
        posted_after_waits: usize,
        waits: usize,
        bound_spent: bool,
        capture: Option<TransferOutcome>,
    }

    impl BackwardWindow for ClosedByTheInterrupt {
        fn take_late_outcome(&mut self) -> Option<TransferOutcome> {
            if self.waits >= self.posted_after_waits {
                self.capture.take()
            } else {
                None
            }
        }
        fn reception_began(&self) -> Option<u8> {
            None
        }
        fn bus_failure_flags(&self) -> u32 {
            0
        }
        fn frame_active(&self) -> bool {
            false
        }
        fn wait_a_step(&mut self) -> bool {
            self.waits += 1;
            !self.bound_spent
        }
        fn close(&mut self) -> WindowClose {
            WindowClose::NotOpen
        }
    }

    #[test]
    fn a_capture_routed_under_the_closing_hand_is_read_after_the_failed_close() {
        for (posted_after_waits, bound_spent) in [(0, false), (1, false), (1, true)] {
            let mut window = ClosedByTheInterrupt {
                posted_after_waits,
                bound_spent,
                capture: Some(TransferOutcome::ForeignInWindow),
                ..ClosedByTheInterrupt::default()
            };
            assert_eq!(
                settle_then_close(&mut window),
                GiveUp::Named(TransferOutcome::ForeignInWindow),
                "posted after {posted_after_waits} waits, bound spent {bound_spent}: the \
                 interrupt closes the window a moment before it posts the capture"
            );
            assert_eq!(window.waits, posted_after_waits);
        }
    }

    #[test]
    fn a_window_the_interrupt_closed_without_a_capture_is_silent_after_one_look() {
        let mut window = ClosedByTheInterrupt::default();
        assert_eq!(settle_then_close(&mut window), GiveUp::Silent);
        assert_eq!(window.waits, 1, "one step for a capture on its way, and no more");
    }

    #[test]
    fn a_window_nothing_began_in_closes_at_once_and_is_silent() {
        let mut window = ScriptedWindow::default();
        assert_eq!(settle_then_close(&mut window), GiveUp::Silent);
        assert_eq!(window.closed_after_steps, Some(0), "silence costs no wait");
        assert_eq!(window.steps, 0, "nor after the close we won ourselves");
    }

    #[test]
    fn a_sniffed_forward_frame_is_foreign_activity_once() {
        let fresh = RxCompletedEvent { sniff_seq: 1, ..RxCompletedEvent::new() };
        let reported = RxCompletedEvent { reported_to_session: true, ..fresh.clone() };
        for frame in [
            SniffedFrame::Forward16(0x1390),
            SniffedFrame::Forward24([0xFF, 0xFE, 0x3D]),
            SniffedFrame::Forward32([0xBD, 0x01, 0x02, 0x03]),
        ] {
            assert!(sniffed_is_new_foreign_activity(&fresh, frame, 0));
            assert!(
                !sniffed_is_new_foreign_activity(&reported, frame, 0),
                "the session that saw it in its window has already counted it"
            );
        }
        for frame in [SniffedFrame::Backward8(0xFF), SniffedFrame::DecodeFailed] {
            assert!(!sniffed_is_new_foreign_activity(&fresh, frame, 0));
        }
    }

    #[test]
    fn a_frame_that_ended_before_the_exchange_opened_is_not_its_foreign_activity() {
        let frame = SniffedFrame::Forward16(0x1390);
        let capture = |sniff_seq| RxCompletedEvent { sniff_seq, ..RxCompletedEvent::new() };
        assert!(
            !sniffed_is_new_foreign_activity(&capture(7), frame, 7),
            "captured before the exchange opened, however late the sniffer decodes it"
        );
        assert!(!sniffed_is_new_foreign_activity(&capture(6), frame, 7));
        assert!(sniffed_is_new_foreign_activity(&capture(8), frame, 7), "captured during it");
        assert!(sniffed_is_new_foreign_activity(&capture(0), frame, u32::MAX), "across the wrap");
        assert!(!sniffed_is_new_foreign_activity(&capture(u32::MAX), frame, 0), "behind the wrap");
    }

    #[test]
    fn a_reception_past_table_20_is_not_waited_for() {
        let mut window = ScriptedWindow { began: Some(PAST_THE_WINDOW), ..ScriptedWindow::default() };
        assert_eq!(
            settle_then_close(&mut window),
            GiveUp::Incomplete { rx_pre_idle: PAST_THE_WINDOW, outcome: TransferOutcome::NoAnswer }
        );
        assert_eq!(window.closed_after_steps, Some(0));
    }

    #[test]
    fn a_bus_power_down_ends_the_wait_as_bus_busy() {
        let mut window = ScriptedWindow::receiving();
        window.power_down_at_step = Some(20);
        assert_eq!(
            settle_then_close(&mut window),
            GiveUp::Incomplete { rx_pre_idle: IN_WINDOW, outcome: TransferOutcome::BusBusy }
        );
        assert_eq!(
            window.closed_after_steps,
            Some(21),
            "one look after the power down, then the close"
        );
    }

    #[test]
    fn a_reception_that_gives_no_capture_within_the_bound_is_the_incomplete_one() {
        for released in [false, true] {
            let mut window = ScriptedWindow::receiving();
            window.released = released;
            assert_eq!(
                settle_then_close(&mut window),
                GiveUp::Incomplete {
                    rx_pre_idle: IN_WINDOW,
                    outcome: TransferOutcome::CorruptedInWindow
                },
                "released {released}"
            );
            assert_eq!(window.closed_after_steps, Some(BOUND_STEPS), "released {released}");
        }
    }
}

#[cfg(test)]
mod backward_window_tests {
    use super::*;
    use dali2rust_dali_phy::LINE_HELD_TICKS;

    fn arriving_after(ticks: u8) -> RxCompletedEvent {
        RxCompletedEvent {
            pre_idle_ticks: ticks,
            ..RxCompletedEvent::new()
        }
    }

    const FIRST_ACCEPTED_TICK: u8 = RECEIVER_SETTLE_MIN_US.div_ceil(PHY_TICK_US) as u8;
    const PAST_THE_WINDOW_TICK: u8 = BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US) as u8;

    #[test]
    fn every_answer_a_conforming_gear_can_send_is_accepted() {
        for us in [5_500u32, 8_000, 10_500, 12_400] {
            let ticks = (us / PHY_TICK_US) as u8;
            let ev = arriving_after(ticks);
            assert!(
                !arrived_too_late_for_a_backward_frame(&ev)
                    && !arrived_too_early_for_a_backward_frame(&ev),
                "{us} µs is inside the Table 20 acceptance window"
            );
        }
    }

    const SHARED_INTERFACE_CORRUPTION_US: [u32; 2] = [1_300, 2_000];

    #[test]
    fn an_active_state_short_of_45_ms_is_a_bit_timing_violation_and_so_an_answer() {
        let shared = SHARED_INTERFACE_CORRUPTION_US.map(|us| (us / PHY_TICK_US) as u16);
        for run in [shared[0], shared[1], LINE_HELD_TICKS, 200, BUS_POWER_DOWN_TICKS - 1] {
            assert_eq!(
                held_capture_outcome(run),
                TransferOutcome::CorruptedInWindow,
                "{run} ticks of active state: 101 Tables 18 and 19 call it a bit-timing \
                 violation, and §8.2.5 reads a violation in the window as a backward frame"
            );
        }
    }

    #[test]
    fn an_active_state_past_45_ms_is_bus_power_down_and_answers_nothing() {
        for run in [BUS_POWER_DOWN_TICKS, BUS_POWER_DOWN_TICKS + 1, u16::MAX] {
            assert_eq!(
                held_capture_outcome(run),
                TransferOutcome::BusBusy,
                "{run} ticks: footnote b of Tables 18 and 19 makes it bus power down, not a frame"
            );
        }
    }

    #[test]
    fn a_reception_still_active_at_the_deadline_waits_for_its_verdict() {
        assert_eq!(incomplete_reception_verdict(0, true), None);
        assert_eq!(
            incomplete_reception_verdict(0, false),
            Some(TransferOutcome::CorruptedInWindow),
            "released before 45 ms: the hold was a violation, so a backward frame"
        );
        assert_eq!(
            incomplete_reception_verdict(BUS_FAILURE_POWER_DOWN, false),
            Some(TransferOutcome::BusBusy),
            "still active at 45 ms: bus power down, not an answer"
        );
    }

    #[test]
    fn a_reception_is_waited_for_only_while_it_began_in_time_on_a_powered_bus() {
        let in_window = Some(FIRST_ACCEPTED_TICK);
        assert_eq!(settle_step(in_window, 0, false), SettleStep::Wait);
        assert_eq!(
            settle_step(Some(0), 0, false),
            SettleStep::Wait,
            "an early start is still a reception in our window, named by its capture"
        );
        assert_eq!(
            settle_step(None, 0, false),
            SettleStep::Done,
            "nothing began in the window, so nothing is waited for"
        );
        assert_eq!(
            settle_step(Some(PAST_THE_WINDOW_TICK), 0, false),
            SettleStep::Done,
            "a reception that began past Table 20 is later traffic"
        );
        assert_eq!(
            settle_step(in_window, BUS_FAILURE_POWER_DOWN, false),
            SettleStep::Done,
            "a bus power down is not a frame"
        );
    }

    #[test]
    fn a_wait_that_just_ended_is_owed_one_more_look() {
        assert_eq!(
            settle_step(None, 0, true),
            SettleStep::LastLook,
            "the interrupt clears the reception before it posts the capture"
        );
        assert_eq!(
            settle_step(Some(FIRST_ACCEPTED_TICK), BUS_FAILURE_POWER_DOWN, true),
            SettleStep::LastLook
        );
        assert_eq!(settle_step(Some(FIRST_ACCEPTED_TICK), 0, true), SettleStep::Wait);
    }

    #[test]
    fn an_incomplete_reception_is_an_answer_only_while_table_20_says_it_could_be() {
        for ticks in [0, 16, FIRST_ACCEPTED_TICK - 1] {
            assert_eq!(
                incomplete_reception_outcome(ticks),
                TransferOutcome::CorruptedInWindow,
                "{ticks} ticks in: preserve the re-probe path until bench evidence decides it"
            );
        }
        for us in [5_500u32, 8_000, 10_500, 12_400] {
            let ticks = (us / PHY_TICK_US) as u8;
            assert_eq!(
                incomplete_reception_outcome(ticks),
                TransferOutcome::CorruptedInWindow,
                "{us} µs in: a gear could still have been answering us"
            );
        }
        const FIRST_LATE_TICK: u8 = BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US) as u8;
        for ticks in [FIRST_LATE_TICK, 192, 209, 252] {
            assert_eq!(
                incomplete_reception_outcome(ticks),
                TransferOutcome::NoAnswer,
                "{ticks} ticks in: Table 22 gives that slot to another master, \
                 and our query's answer is silence — NO (102 §3.13)"
            );
        }
    }

    #[test]
    fn a_late_frame_means_the_same_whether_or_not_it_finished() {
        for ticks in [
            BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US) as u8,
            192,
            252,
        ] {
            assert_eq!(
                incomplete_reception_outcome(ticks),
                foreign_forward_outcome(ticks),
                "{ticks} ticks in: completed or not, it is somebody else's frame"
            );
        }
    }

    #[test]
    fn a_frame_below_the_table_20_floor_is_not_our_answer() {
        assert!(arrived_too_early_for_a_backward_frame(&arriving_after(16)));
        assert!(
            arrived_too_early_for_a_backward_frame(&arriving_after(FIRST_ACCEPTED_TICK - 1)),
            "tick {} reads back as {} µs, below the {RECEIVER_SETTLE_MIN_US} µs floor",
            FIRST_ACCEPTED_TICK - 1,
            u32::from(FIRST_ACCEPTED_TICK - 1) * PHY_TICK_US,
        );
        assert!(
            !arrived_too_early_for_a_backward_frame(&arriving_after(FIRST_ACCEPTED_TICK)),
            "tick {FIRST_ACCEPTED_TICK} is the first at or above the floor and must be accepted"
        );
    }

    #[test]
    fn the_two_ends_of_table_20_leave_the_legal_window_open() {
        for us in [5_500u32, 8_000, 10_500, 12_400] {
            let ticks = (us / PHY_TICK_US) as u8;
            let ev = arriving_after(ticks);
            assert!(
                !arrived_too_early_for_a_backward_frame(&ev)
                    && !arrived_too_late_for_a_backward_frame(&ev),
                "{us} µs is what a conforming gear does — both ends must accept it"
            );
        }
        const { assert!(RECEIVER_SETTLE_MIN_US < BACKWARD_ACCEPTANCE_LIMIT_US) };
    }

    #[test]
    fn a_frame_at_or_past_the_limit_is_not_our_answer() {
        let at_limit = (BACKWARD_ACCEPTANCE_LIMIT_US / PHY_TICK_US) as u8;
        assert!(arrived_too_late_for_a_backward_frame(&arriving_after(
            at_limit + 1
        )));
        assert!(arrived_too_late_for_a_backward_frame(&arriving_after(240)));
    }

    #[test]
    fn waiting_stops_exactly_where_accepting_stops() {
        let closes_at_ticks = BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US);
        let before = (closes_at_ticks - 1) as u8;
        assert!(
            !arrived_too_late_for_a_backward_frame(&arriving_after(before)),
            "the wait may not close while a legal answer can still arrive"
        );
        assert!(arrived_too_late_for_a_backward_frame(&arriving_after(
            closes_at_ticks as u8
        )));
    }

    #[test]
    fn a_foreign_forward_frame_inside_the_window_is_foreign_in_window() {
        for ticks in [0, 16, FIRST_ACCEPTED_TICK - 1] {
            assert_eq!(
                foreign_forward_outcome(ticks),
                TransferOutcome::ForeignInWindow,
                "{ticks} ticks in: the early marker preserves the existing contention path"
            );
        }
        assert_eq!(
            foreign_forward_outcome(60),
            TransferOutcome::ForeignInWindow
        );
        let last_inside = ((BACKWARD_ACCEPTANCE_LIMIT_US - 1) / PHY_TICK_US) as u8;
        assert_eq!(
            foreign_forward_outcome(last_inside),
            TransferOutcome::ForeignInWindow
        );
    }

    #[test]
    fn a_foreign_forward_frame_past_the_acceptance_limit_is_no_answer() {
        let at_limit = BACKWARD_ACCEPTANCE_LIMIT_US.div_ceil(PHY_TICK_US) as u8;
        assert_eq!(foreign_forward_outcome(at_limit), TransferOutcome::NoAnswer);
        assert_eq!(foreign_forward_outcome(u8::MAX), TransferOutcome::NoAnswer);
        assert!(arrived_too_late_for_a_backward_frame(&arriving_after(
            at_limit
        )));
        assert!(!arrived_too_late_for_a_backward_frame(&arriving_after(
            at_limit - 1
        )));
    }

    #[test]
    fn the_boundary_falls_between_two_adjacent_ticks() {
        let last_accepted = (BACKWARD_ACCEPTANCE_LIMIT_US - 1) / PHY_TICK_US;
        assert!(!arrived_too_late_for_a_backward_frame(&arriving_after(
            last_accepted as u8
        )));
        assert!(arrived_too_late_for_a_backward_frame(&arriving_after(
            last_accepted as u8 + 1
        )));
    }
}

#[cfg(test)]
mod outcome_classification_tests {
    use super::*;
    use dali2rust_dali_phy::DALI_RX_SAMPLE_BUF_LEN;

    fn classified_tx(event: SessionEvent) -> (Option<TxAttemptOutcome>, TxEventCause) {
        classify_tx_event(&event)
    }

    fn capture_with_dominant_run(run: u16) -> RxCompletedEvent {
        let mut ev = RxCompletedEvent::new();
        ev.samples = [0xFF; DALI_RX_SAMPLE_BUF_LEN];
        let full = usize::from(run / 8);
        ev.samples[..full].fill(0);
        let rest = run % 8;
        if rest > 0 {
            ev.samples[full] = 0xFF >> rest;
        }
        ev.sample_count = run.div_ceil(8);
        ev
    }

    fn classified_rx(
        ev: &RxCompletedEvent,
        frame: SniffedFrame,
    ) -> (TransferOutcome, UndecodableCause) {
        classify_undecodable_in_window(ev, frame)
    }

    #[test]
    fn a_completed_transmission_is_sent_and_keeps_its_settle_ticks_capture_count_and_window() {
        for (ticks, sniff_seq) in [(0u16, 0u32), (1, 1), (40, 7), (u16::MAX, u32::MAX)] {
            let window = WindowId(sniff_seq);
            assert_eq!(
                classified_tx(SessionEvent::TxComplete {
                    pre_idle_ticks: ticks,
                    sniff_seq,
                    window
                }),
                (
                    Some(TxAttemptOutcome::Sent { pre_idle_ticks: ticks, sniff_seq, window }),
                    TxEventCause::Completed
                )
            );
        }
    }

    #[test]
    fn a_collision_is_a_collision() {
        assert_eq!(
            classified_tx(SessionEvent::TxCollision),
            (Some(TxAttemptOutcome::Collision), TxEventCause::Collision)
        );
    }

    #[test]
    fn a_rejected_start_and_a_voided_frame_are_both_bus_busy_for_different_reasons() {
        assert_eq!(
            classified_tx(SessionEvent::TxRejected),
            (Some(TxAttemptOutcome::BusBusy(BusyCause::Rejected)), TxEventCause::Rejected)
        );
        assert_eq!(
            classified_tx(SessionEvent::TxVoided),
            (Some(TxAttemptOutcome::BusBusy(BusyCause::Voided)), TxEventCause::Voided)
        );
    }

    const BUSY_CAUSES: [BusyCause; 4] =
        [BusyCause::Rejected, BusyCause::Voided, BusyCause::AcquireDeadline, BusyCause::PowerDown];

    fn busy_parts(counters: &DaliWireCounters) -> [u32; 4] {
        [
            &counters.bus_busy_rejected,
            &counters.bus_busy_voided,
            &counters.bus_busy_acquire_deadline,
            &counters.bus_busy_power_down,
        ]
        .map(|part| part.load(core::sync::atomic::Ordering::Relaxed))
    }

    #[test]
    fn each_busy_cause_adds_to_its_own_part_and_to_no_other() {
        for (index, cause) in BUSY_CAUSES.into_iter().enumerate() {
            let counters = DaliWireCounters::default();
            note_busy_cause(&counters, cause);
            let mut expected = [0; 4];
            expected[index] = 1;
            assert_eq!(busy_parts(&counters), expected, "{cause:?}");
        }
    }

    #[test]
    fn only_a_busy_backward_outcome_names_a_cause_and_it_is_a_power_down() {
        assert_eq!(busy_cause_of_backward(TransferOutcome::BusBusy), Some(BusyCause::PowerDown));
        for other in [
            TransferOutcome::NoAnswer,
            TransferOutcome::Answer(0),
            TransferOutcome::Collision,
            TransferOutcome::ForeignInWindow,
            TransferOutcome::CorruptedInWindow,
        ] {
            assert_eq!(busy_cause_of_backward(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_backward_event_while_waiting_for_transmit_completion_is_not_an_outcome() {
        assert_eq!(
            classified_tx(SessionEvent::RxComplete(RxCompletedEvent::new())),
            (None, TxEventCause::UnexpectedBackward)
        );
        for (pre_idle_ticks, sample_count) in [(0u8, 0u16), (60, 19), (u8::MAX, u16::MAX)] {
            assert_eq!(
                classified_tx(SessionEvent::ForeignForward { pre_idle_ticks, sample_count }),
                (None, TxEventCause::UnexpectedBackward)
            );
        }
    }

    #[test]
    fn a_decoded_foreign_forward16_in_the_window_is_foreign_and_counted_as_a_frame() {
        let (outcome, cause) = classified_rx(&RxCompletedEvent::new(), SniffedFrame::Forward16(0x82A9));
        assert_eq!(outcome, TransferOutcome::ForeignInWindow);
        assert_eq!(cause, UndecodableCause::ForeignForward16 { raw: 0x82A9 });
        assert_eq!(cause.tally(), WindowTally::ForeignFrame);
    }

    #[test]
    fn a_decoded_foreign_forward24_in_the_window_is_foreign_and_counted_as_a_frame() {
        let frame = SniffedFrame::Forward24([0xFF, 0xFE, 0x3D]);
        let (outcome, cause) = classified_rx(&RxCompletedEvent::new(), frame);
        assert_eq!(outcome, TransferOutcome::ForeignInWindow);
        assert_eq!(cause, UndecodableCause::ForeignForward24 { bytes: [0xFF, 0xFE, 0x3D] });
        assert_eq!(cause.tally(), WindowTally::ForeignFrame);
    }

    #[test]
    fn a_decoded_foreign_forward32_in_the_window_is_foreign_and_counted_as_a_frame() {
        let frame = SniffedFrame::Forward32([0xBF, 0xFB, 0x08, 0x00]);
        let (outcome, cause) = classified_rx(&RxCompletedEvent::new(), frame);
        assert_eq!(outcome, TransferOutcome::ForeignInWindow);
        assert_eq!(cause, UndecodableCause::ForeignForward32 { bytes: [0xBF, 0xFB, 0x08, 0x00] });
        assert_eq!(cause.tally(), WindowTally::ForeignFrame);
    }

    #[test]
    fn a_decoded_backward_byte_that_reached_this_path_is_corrupted_whatever_the_line_did() {
        for run in [0u16, LINE_HELD_TICKS, BUS_POWER_DOWN_TICKS, 512] {
            let ev = capture_with_dominant_run(run);
            let (outcome, cause) = classified_rx(&ev, SniffedFrame::Backward8(0x55));
            assert_eq!(outcome, TransferOutcome::CorruptedInWindow, "run {run}");
            assert_eq!(cause, UndecodableCause::Backward8, "run {run}");
            assert_eq!(
                cause.tally(),
                WindowTally::Backward(BackwardCause::Undecodable)
            );
        }
    }

    #[test]
    fn an_unsupported_frame_length_is_a_size_violation_whatever_the_line_did() {
        for run in [0u16, LINE_HELD_TICKS, BUS_POWER_DOWN_TICKS, 512] {
            let ev = capture_with_dominant_run(run);
            let (outcome, cause) = classified_rx(&ev, SniffedFrame::UnsupportedLength(12));
            assert_eq!(outcome, TransferOutcome::CorruptedInWindow, "run {run}");
            assert_eq!(cause, UndecodableCause::FrameSize { bits: 12 }, "run {run}");
            assert_eq!(
                cause.tally(),
                WindowTally::Backward(BackwardCause::FrameSize)
            );
        }
    }

    fn assert_held_capture(run: u16, outcome: TransferOutcome, cause: UndecodableCause) {
        let ev = capture_with_dominant_run(run);
        assert_eq!(ev.longest_dominant_run_ticks(), run, "the fixture measures its own run");
        assert_eq!(classified_rx(&ev, SniffedFrame::DecodeFailed), (outcome, cause), "run {run}");
        assert_eq!(
            cause.tally(),
            WindowTally::Backward(BackwardCause::Undecodable),
            "run {run}"
        );
    }

    #[test]
    fn a_dominant_run_short_of_a_hold_is_a_bit_timing_violation_and_so_an_answer() {
        for run in [0, 1, LINE_HELD_TICKS - 1] {
            let cause = UndecodableCause::BitTiming { run_ticks: run };
            assert_held_capture(run, TransferOutcome::CorruptedInWindow, cause);
        }
    }

    #[test]
    fn a_hold_short_of_45_ms_is_a_held_line_and_still_an_answer() {
        for run in [LINE_HELD_TICKS, 100, BUS_POWER_DOWN_TICKS - 1] {
            let cause = UndecodableCause::LineHeld { run_ticks: run };
            assert_held_capture(run, TransferOutcome::CorruptedInWindow, cause);
        }
    }

    #[test]
    fn a_dominant_run_of_45_ms_or_more_is_bus_power_down_and_no_answer() {
        for run in [BUS_POWER_DOWN_TICKS, BUS_POWER_DOWN_TICKS + 1, 512] {
            let cause = UndecodableCause::BusPowerDown { run_ticks: run };
            assert_held_capture(run, TransferOutcome::BusBusy, cause);
        }
    }

    #[test]
    fn a_held_line_the_sniffer_cannot_decode_is_classified_from_its_own_decode() {
        for (run, outcome) in [
            (LINE_HELD_TICKS, TransferOutcome::CorruptedInWindow),
            (100, TransferOutcome::CorruptedInWindow),
            (BUS_POWER_DOWN_TICKS, TransferOutcome::BusBusy),
        ] {
            let ev = capture_with_dominant_run(run);
            let decoded = ev.decode_sniffed_with_phase();
            assert_eq!(decoded.frame, SniffedFrame::DecodeFailed, "run {run}");
            assert_eq!(classified_rx(&ev, decoded.frame).0, outcome, "run {run}");
        }
    }

    #[test]
    fn the_hold_split_agrees_with_the_codec_and_the_outcome_with_the_held_capture_rule() {
        for run in 0..=512u16 {
            let ev = capture_with_dominant_run(run);
            let (outcome, cause) = classified_rx(&ev, SniffedFrame::DecodeFailed);
            assert_eq!(outcome, held_capture_outcome(run), "run {run}");
            let held = matches!(
                cause,
                UndecodableCause::LineHeld { .. } | UndecodableCause::BusPowerDown { .. }
            );
            assert_eq!(held, ev.is_line_held(), "run {run}");
        }
    }
}

#[cfg(test)]
mod tick_anchor_tests {
    use super::*;
    use std::cell::Cell;
    use std::ops::RangeInclusive;

    const READ_AT_US: u64 = 1_000_000;
    const PHASE_PERIOD_US: u64 = 13_000;
    const _: () = assert!(PHASE_PERIOD_US % PHY_TICK_US as u64 == 0);
    const _: () = assert!(PHASE_PERIOD_US % MICROS_PER_MILLI as u64 == 0);
    const ROUNDINGS_US: u32 = 2 * MICROS_PER_MILLI;
    const TICKS_BEHIND: RangeInclusive<i64> = -130..=0;
    const TICKS_AHEAD: RangeInclusive<i64> = 0..=30;
    const UNDER_A_MS: RangeInclusive<i64> = -10..=0;
    const SLOW_READ_US: u64 = 600;
    const COUNT_LAGS_US: [u64; 2] = [0, PHY_TICK_US as u64 - 1];

    #[derive(Clone, Copy)]
    struct Wire {
        tick_origin: u32,
        ms_origin: u32,
        count_lag_us: u64,
    }

    impl Wire {
        fn at(tick_origin: u32, ms_origin: u32, count_lag_us: u64) -> Self {
            Self { tick_origin, ms_origin, count_lag_us }
        }

        fn ticks_counted(self, at_us: u64) -> u64 {
            (at_us - self.count_lag_us) / u64::from(PHY_TICK_US)
        }

        fn counter_at(self, at_us: u64) -> u32 {
            self.tick_origin.wrapping_add(self.ticks_counted(at_us) as u32)
        }

        fn ms_at(self, at_us: u64) -> u32 {
            self.ms_origin.wrapping_add((at_us / u64::from(MICROS_PER_MILLI)) as u32)
        }

        fn rx_tick_of_edge(self, edge_us: u64) -> u32 {
            let last_low_sample = (edge_us - 1) / u64::from(PHY_TICK_US);
            self.tick_origin
                .wrapping_add(last_low_sample as u32)
                .wrapping_add(u32::from(RX_IDLE_LINE_HIGH_TICKS))
        }

        fn anchor(self, read_at_us: u64, read_cost_us: u64) -> TickAnchor {
            let now = Cell::new(read_at_us);
            let read = |clock: &dyn Fn(u64) -> u32| {
                let value = clock(now.get());
                now.set(now.get() + read_cost_us);
                value
            };
            TickAnchor::sample(|| read(&|t| self.ms_at(t)), || read(&|t| self.counter_at(t)))
        }
    }

    fn early_us(wire: Wire, edge_us: u64, stamp: u32) -> i64 {
        let whole_ms_early = i64::from(wire.ms_at(edge_us).wrapping_sub(stamp) as i32);
        whole_ms_early * i64::from(MICROS_PER_MILLI) + (edge_us % u64::from(MICROS_PER_MILLI)) as i64
    }

    fn assert_early_within_bound(wire: Wire, anchor: TickAnchor, edge_us: u64, read_cost_us: u64) {
        let stamp = anchor.mono_ms_at(wire.rx_tick_of_edge(edge_us));
        let early = early_us(wire, edge_us, stamp);
        let phase = (ANCHOR_LEAD_TICKS + 1) * PHY_TICK_US;
        let bound = i64::from(ROUNDINGS_US + phase) + read_cost_us as i64;
        assert!(
            (0..bound).contains(&early),
            "edge at {edge_us} µs stamped {stamp} ms: early by {early} µs, bound {bound} µs"
        );
    }

    fn sweep(wire: Wire, read_cost_us: u64, last_low_from_read: &RangeInclusive<i64>) {
        for read_at_us in READ_AT_US..READ_AT_US + PHASE_PERIOD_US {
            let anchor = wire.anchor(read_at_us, read_cost_us);
            let read_tick = wire.ticks_counted(read_at_us + read_cost_us);
            for offset in last_low_from_read.clone() {
                let last_low = read_tick.checked_add_signed(offset).unwrap_or_default();
                let earliest_edge = last_low * u64::from(PHY_TICK_US) + 1;
                let latest_edge = (last_low + 1) * u64::from(PHY_TICK_US);
                for edge_us in [earliest_edge, latest_edge] {
                    assert_early_within_bound(wire, anchor, edge_us, read_cost_us);
                }
            }
        }
    }

    fn sweep_every_isr_lag(tick_origin: u32, ms_origin: u32, read_cost_us: u64, offsets: RangeInclusive<i64>) {
        for count_lag_us in COUNT_LAGS_US {
            sweep(Wire::at(tick_origin, ms_origin, count_lag_us), read_cost_us, &offsets);
        }
    }

    #[test]
    fn a_capture_behind_the_anchor_is_never_stamped_after_its_last_edge() {
        sweep_every_isr_lag(0, 0, 0, TICKS_BEHIND);
    }

    #[test]
    fn a_capture_after_the_anchor_is_never_stamped_after_its_last_edge() {
        sweep_every_isr_lag(0, 0, 0, TICKS_AHEAD);
    }

    #[test]
    fn a_capture_under_a_millisecond_old_is_never_stamped_after_its_last_edge() {
        sweep_every_isr_lag(0, 0, 0, UNDER_A_MS);
    }

    #[test]
    fn no_stamp_is_late_across_both_counters_wraps() {
        let read_tick = READ_AT_US / u64::from(PHY_TICK_US);
        let tick_origin = 0u32.wrapping_sub(read_tick as u32);
        let ms_origin = 0u32.wrapping_sub((READ_AT_US / u64::from(MICROS_PER_MILLI)) as u32);
        sweep_every_isr_lag(tick_origin, ms_origin, 0, TICKS_BEHIND);
        sweep_every_isr_lag(tick_origin, ms_origin, 0, TICKS_AHEAD);
    }

    #[test]
    fn a_clock_read_that_takes_time_cannot_make_the_stamp_late() {
        sweep_every_isr_lag(0, 0, SLOW_READ_US, TICKS_BEHIND);
    }
}

#[cfg(test)]
mod isr_tick_ledger_tests {
    use super::IsrTickLedger;

    #[test]
    fn cumulative_accounting_does_not_rebook_an_open_deficit() {
        let mut ledger = IsrTickLedger::default();
        assert_eq!(ledger.account(0, 0), (0, 0, 0, 0));
        assert_eq!(ledger.account(1_040_000, 9_998), (1, 0, 2, 0));
        assert_eq!(
            ledger.account(2_080_000, 19_998),
            (0, 0, 0, 0),
            "the same cumulative deficit is not another lost tick"
        );
        assert_eq!(ledger.account(3_120_000, 29_997), (1, 0, 1, 0));
    }

    #[test]
    fn subsecond_samples_leave_the_ledger_unchanged() {
        let mut ledger = IsrTickLedger::default();
        assert_eq!(ledger.account(100, 7), (0, 0, 0, 0));
        assert_eq!(ledger.account(999_999, 1), (0, 0, 0, 0));
        assert_eq!(ledger.account(1_040_100, 10_007), (0, 0, 0, 0));
    }

    #[test]
    fn periodic_accounting_stays_correct_across_the_u32_tick_wrap() {
        let mut ledger = IsrTickLedger::default();
        let before_wrap = u32::MAX - 10_000;
        assert_eq!(ledger.account(0, 0), (0, 0, 0, 0));
        assert_eq!(
            ledger.account(i64::from(before_wrap) * 104, before_wrap),
            (0, 0, 0, 0)
        );
        assert_eq!(
            ledger.account(i64::from(u32::MAX) * 104 + 1_040_000, 9_999),
            (0, 0, 0, 0),
            "a normal u32 wrap is not a multi-billion-tick deficit"
        );
    }
}

#[cfg_attr(not(target_os = "espidf"), allow(dead_code, reason = "only the ESP build calls this"))]
pub(crate) const LATE_REPORT_BYTES: usize = 768;

#[cfg_attr(not(target_os = "espidf"), allow(dead_code, reason = "only the ESP build calls this"))]
pub(crate) fn forward_addresses_single_gear(first_byte: u8) -> bool {
    first_byte & 0x80 == 0
}

#[cfg(test)]
mod forward_address_class_tests {
    use super::forward_addresses_single_gear;

    #[test]
    fn short_addresses_are_single_gear() {
        for first in [0x01u8, 0x7e, 0x09] {
            assert!(forward_addresses_single_gear(first), "{first:#04x}");
        }
    }

    #[test]
    fn group_special_and_broadcast_may_draw_several_answers() {
        for first in [0x81u8, 0xa9, 0xbb, 0xfd, 0xff] {
            assert!(!forward_addresses_single_gear(first), "{first:#04x}");
        }
    }
}

pub(crate) struct LateReportLine<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl<'a> LateReportLine<'a> {
    pub(crate) fn over(bytes: &'a mut [u8]) -> Self {
        Self { bytes, len: 0 }
    }

    pub(crate) fn as_str(&self) -> &str {
        match core::str::from_utf8(&self.bytes[..self.len]) {
            Ok(text) => text,
            Err(error) => {
                let good = error.valid_up_to();
                // SAFETY: `valid_up_to` is the length of a prefix that already validated as UTF-8.
                unsafe { core::str::from_utf8_unchecked(&self.bytes[..good]) }
            }
        }
    }
}

impl core::fmt::Write for LateReportLine<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let take = (self.bytes.len() - self.len).min(text.len());
        self.bytes[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

#[cfg(test)]
mod late_report_line_tests {
    use super::{LateReportLine, LATE_REPORT_BYTES};
    use core::fmt::Write;

    #[test]
    fn a_split_character_does_not_erase_everything_before_it() {
        let mut buffer = [0u8; LATE_REPORT_BYTES];
        let mut line = LateReportLine::over(&mut buffer);
        let filler = "a".repeat(766);
        let _ = line.write_str(&filler);
        let _ = write!(line, "€");
        assert_eq!(line.len, 768, "the buffer took everything it could hold");
        assert_eq!(line.as_str(), filler, "the whole prefix survives the split");
    }

    #[test]
    fn a_line_that_fits_is_returned_whole() {
        let mut buffer = [0u8; LATE_REPORT_BYTES];
        let mut line = LateReportLine::over(&mut buffer);
        let _ = write!(line, "census+isr щ");
        assert_eq!(line.as_str(), "census+isr щ");
    }
}
