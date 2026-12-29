use core::sync::atomic::Ordering;
use std::sync::Arc;

use dali2rust_dali_codec::rx_decode::{RxDecode, SniffedDecode, SniffedFrame};
use dali2rust_dali_phy::{frame_length_class, FrameLengthClass, RxCompletedEvent, MIN_SAMPLES_FOR_DECODE};
use dali2rust_platform::dali::{
    send_observed, ObservedBytes, ObservedFrameSender, ObservedItem, ObservedRawFrame, ObservedRawFrameKind,
    WireLoadWindow,
};

use super::super::answer_path::{AnswerPublisher, PUBLISH_BUDGET_TICKS};
use super::super::bus_unit_wire::{sniffed_unit_frame, Capture, TickClock, UnitReports, UnitTap};
use super::super::own_frames::CaptureMark;
use super::super::sniffer_diagnostics::SnifferDiagnostics;
use super::super::{sniffed_is_new_foreign_activity, TickAnchor, WIRE_LOAD_WINDOW_TICKS};
use super::log_lines::{log_sniff_capture, log_sniffed_forward16, maybe_dump_calibration_capture};
use super::{SessionHost, WireSession};

pub struct SnifferTask {
    pub(crate) diagnostics: Box<SnifferDiagnostics>,
    pub(super) load_window: WireLoadWindow,
    pub(super) deaf_latch_told: bool,
    publisher: AnswerPublisher,
    unit: UnitTap,
    clock: TickClock,
}

impl Default for SnifferTask {
    fn default() -> Self {
        Self {
            diagnostics: Box::new(SnifferDiagnostics::new()),
            load_window: WireLoadWindow::new(WIRE_LOAD_WINDOW_TICKS),
            deaf_latch_told: false,
            publisher: AnswerPublisher::default(),
            unit: UnitTap::default(),
            clock: TickClock::default(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Heard {
    at_mono_ms: u32,
    passive: bool,
}

impl<H: SessionHost> WireSession<H> {
    pub fn drain_captures(&self, task: &mut SnifferTask) {
        self.process_sniffed_captures(task);
        self.publish_answer_table(task);
    }

    fn mirror_sniffer_counters(&self, frame: SniffedFrame) {
        let Some(sink) = self.sniffer_counters.get() else {
            return;
        };
        sink.frames.fetch_add(1, Ordering::Relaxed);
        let counter = match frame {
            SniffedFrame::Backward8(_) => &sink.backward8,
            SniffedFrame::Forward16(_) => &sink.forward16,
            SniffedFrame::Forward24(_) => &sink.forward24,
            SniffedFrame::Forward32(_) => &sink.forward32,
            SniffedFrame::UnsupportedLength(_) => &sink.unsupported_len,
            SniffedFrame::DecodeFailed => &sink.decode_failed,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    fn push_observed_raw_frame(&self, bytes: ObservedBytes, kind: ObservedRawFrameKind, heard: Heard) {
        let Some(tx) = self.observed_tx.get() else {
            return;
        };
        let frame = ObservedRawFrame {
            bytes,
            kind,
            observed_at_ms: self.host.unix_ms(),
            observed_at_mono_ms: heard.at_mono_ms,
            heard_passive: heard.passive,
        };
        self.push_observed_item(tx, ObservedItem::Frame(frame));
    }

    fn push_observed_item(&self, tx: &ObservedFrameSender, item: ObservedItem) {
        if !send_observed(tx, &self.observed_lost, item) {
            log::warn!("DALI sniff: observed-frame channel full; frame dropped");
            self.count_sniff_drop();
        }
    }

    fn hand_over_own_frames(&self, mark: Option<CaptureMark>) {
        let Some(tx) = self.observed_tx.get() else {
            return;
        };
        let emit = |item| self.push_observed_item(tx, item);
        let mut queue = self.lock_own_frames();
        match mark {
            Some(mark) => queue.before_capture(mark, emit),
            None => queue.hand_over_rest(emit),
        }
    }

    fn push_unseen_if_forward(&self, ev: &RxCompletedEvent) {
        if frame_length_class(ev.sample_count) == FrameLengthClass::Forward {
            self.push_unseen();
        }
    }

    fn push_unseen(&self) {
        if let Some(tx) = self.observed_tx.get() {
            self.push_observed_item(tx, ObservedItem::FrameUnseen);
        }
    }

    fn count_sniff_drop(&self) {
        if let Some(sink) = self.sniffer_counters.get() {
            sink.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn push_bus_unit_reports(&self, reports: UnitReports) {
        let Some(tx) = self.observed_tx.get() else {
            return;
        };
        for item in reports.items() {
            let resent = item.resent_until_acknowledged();
            if tx.try_send(item).is_ok() {
                continue;
            }
            if resent {
                log::warn!("DALI sniff: observed-frame channel full; bus-unit report waits for its resend");
                continue;
            }
            log::warn!("DALI sniff: observed-frame channel full; a bus-unit frame request dropped");
            self.count_sniff_drop();
        }
    }

    fn note_answer_published(
        &self,
        diagnostics: &mut SnifferDiagnostics,
        ticks: u32,
    ) {
        diagnostics.note_publish_delay(ticks, PUBLISH_BUDGET_TICKS);
        let Some(sink) = self.sniffer_counters.get() else {
            return;
        };
        sink.answer_table_publish_max_ticks.fetch_max(ticks, Ordering::Relaxed);
    }

    #[inline(never)]
    fn publish_answer_table(&self, task: &mut SnifferTask) {
        let inputs = self.answer_inputs.get().map(Arc::as_ref);
        let now_ms = self.host.lease_ms();
        let isr = &self.isr;
        let at_ms = task.clock.at(isr.wire_tick_counts().0);
        let caught_up = task.publisher.caught_up(isr);
        let (resend, table) = task.unit.on_poll(inputs, at_ms, caught_up);
        self.push_bus_unit_reports(resend);
        if let Some(ticks) = task.publisher.publish(isr, inputs, table.as_ref(), now_ms) {
            self.note_answer_published(&mut task.diagnostics, ticks);
        }
    }

    fn process_sniffed_captures(&self, task: &mut SnifferTask) {
        let SnifferTask { publisher, unit, clock, diagnostics, .. } = task;
        unit.attach(self.bus_unit_identity.get(), H::entropy);
        let anchor = self.tick_anchor();
        publisher.drain(
            || self.isr.pop_rx(),
            |ev, after_gap| {
                let forward_length = frame_length_class(ev.sample_count) == FrameLengthClass::Forward;
                self.short_captures.note(ev.sniff_seq, ev.sample_count);
                let mark = CaptureMark { sniff_seq: ev.sniff_seq, epoch: ev.rx_epoch, forward_length, after_gap };
                self.hand_over_own_frames(Some(mark));
                let at_ms = clock.at(ev.rx_tick);
                let heard = Heard { at_mono_ms: anchor.mono_ms_at(ev.rx_tick), passive: unit.hears_passive(at_ms) };
                let frame = (ev.sample_count >= MIN_SAMPLES_FOR_DECODE).then(|| {
                    let decoded = ev.decode_sniffed_with_phase();
                    diagnostics.record_frame(ev.sample_count, decoded);
                    self.mirror_sniffer_counters(decoded.frame);
                    self.dispatch_sniffed_capture(ev, decoded, heard, diagnostics);
                    sniffed_unit_frame(decoded.frame)
                });
                let capture = Capture { after_gap, epoch: ev.rx_epoch, forward_length, frame, at_ms };
                self.observe_unit_capture(unit, capture);
            },
        );
        self.hand_over_own_frames(None);
    }

    fn tick_anchor(&self) -> TickAnchor {
        TickAnchor::sample(|| self.host.observation_ms(), || self.isr.wire_tick_counts().0)
    }

    #[inline(never)]
    fn observe_unit_capture(&self, unit: &mut UnitTap, capture: Capture) {
        self.push_bus_unit_reports(unit.on_capture(capture, self.answer_inputs.get().map(Arc::as_ref)));
    }

    fn sniffed_forward24(&self, b: [u8; 3], heard: Heard) {
        log::info!(
            "DALI sniff: foreign forward24=0x{:02x}{:02x}{:02x} (addr=0x{:02x})",
            b[0],
            b[1],
            b[2],
            b[0]
        );
        self.push_observed_raw_frame([b[0], b[1], b[2], 0], ObservedRawFrameKind::Forward24, heard);
    }

    fn sniffed_forward32(&self, b: [u8; 4], heard: Heard) {
        log::info!("DALI sniff: foreign forward32=0x{:08x}", u32::from_be_bytes(b));
        self.push_observed_raw_frame(b, ObservedRawFrameKind::Forward32, heard);
    }

    fn sniffed_backward8(&self, b: u8, heard: Heard) {
        log::info!("DALI sniff: foreign backward8=0x{b:02x}");
        self.push_observed_raw_frame([b, 0, 0, 0], ObservedRawFrameKind::Backward8, heard);
    }

    fn note_if_heard_after_our_frame(&self, ev: &RxCompletedEvent, frame: SniffedFrame) {
        if !self.own_frame_sent.load(Ordering::Acquire) {
            return;
        }
        let floor = self.exchange_floor.load(Ordering::Relaxed);
        if sniffed_is_new_foreign_activity(ev, frame, floor) {
            self.note_foreign_activity();
        }
    }

    fn dispatch_sniffed_capture(
        &self,
        ev: &RxCompletedEvent,
        decoded: SniffedDecode,
        heard: Heard,
        diagnostics: &mut SnifferDiagnostics,
    ) {
        self.note_if_heard_after_our_frame(ev, decoded.frame);
        match decoded.frame {
            SniffedFrame::Forward16(v) => {
                log_sniffed_forward16(v, decoded.phase_ticks);
                self.push_observed_raw_frame([(v >> 8) as u8, (v & 0xFF) as u8, 0, 0], ObservedRawFrameKind::Forward16, heard);
            }
            SniffedFrame::Forward24(b) => self.sniffed_forward24(b, heard),
            SniffedFrame::Forward32(b) => self.sniffed_forward32(b, heard),
            SniffedFrame::Backward8(b) => self.sniffed_backward8(b, heard),
            SniffedFrame::UnsupportedLength(bits) => {
                self.push_unseen_if_forward(ev);
                log_sniff_capture(
                    ev,
                    &decoded,
                    format_args!("unsupported decoded length (bits={bits})"),
                );
            }
            SniffedFrame::DecodeFailed => {
                self.push_unseen_if_forward(ev);
                log_sniff_capture(ev, &decoded, "decode failed");
            }
        }
        maybe_dump_calibration_capture(ev, decoded, diagnostics);
    }
}
