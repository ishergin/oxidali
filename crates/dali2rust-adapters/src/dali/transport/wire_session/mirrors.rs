use core::sync::atomic::Ordering;

use dali2rust_dali_phy::isr::{BUS_FAILURE_POWER_DOWN, BUS_FAILURE_SYSTEM};
use dali2rust_platform::dali::WireLoadWindow;

use super::super::answer_path::{arbitration_answers, mirror_answer_counts};
use super::captures::SnifferTask;
use super::{SessionHost, WireSession};

impl<H: SessionHost> WireSession<H> {
    fn mirror_bus_failure_counters(&self) {
        let Some(w) = self.wire_counters.get() else {
            return;
        };
        let flags = self.isr.bus_failure_flags();
        w.bus_power_down_active.store(
            u32::from(flags & BUS_FAILURE_POWER_DOWN != 0),
            Ordering::Relaxed,
        );
        w.system_failure_active.store(
            u32::from(flags & BUS_FAILURE_SYSTEM != 0),
            Ordering::Relaxed,
        );
        w.bus_power_down_entries.store(
            self.isr.bus_power_down_entries(),
            Ordering::Relaxed,
        );
        w.system_failure_entries.store(
            self.isr.system_failure_entries(),
            Ordering::Relaxed,
        );
    }

    fn mirror_collision_restarts(&self) {
        let Some(w) = self.wire_counters.get() else {
            return;
        };
        w.collision_restarts
            .store(self.isr.collision_restarts(), Ordering::Relaxed);
    }

    fn tell_line_watch(&self, deaf_latch_told: &mut bool) {
        let watch = self.isr.take_line_watch();
        if watch.breaks_on_pulse > 0 {
            log::warn!("DALI TX: {} frame(s) broken off on a foreign pulse shorter than a tick", watch.breaks_on_pulse);
        }
        if watch.echoes_missed > 0 && !*deaf_latch_told {
            *deaf_latch_told = true;
            log::error!("DALI TX: the edge latch missed our own edge: pulses shorter than a tick go unnoticed");
        }
    }

    fn mirror_arbitration_counters(&self) {
        let (c, t) = (self.isr.answer_counts(), self.isr.answer_table_counts());
        if let Some(sink) = self.sniffer_counters.get() {
            mirror_answer_counts(sink, &c, &t);
        }
        if let Some(inputs) = self.answer_inputs.get() {
            inputs.mirror_answers(arbitration_answers(&c, &t));
        }
    }

    fn mirror_wire_occupancy(&self, window: &mut WireLoadWindow) {
        let Some(w) = self.wire_counters.get() else {
            return;
        };
        let (total, active, tx) = self.isr.wire_tick_counts();
        w.wire_ticks_total.store(total, Ordering::Relaxed);
        w.wire_ticks_active.store(active, Ordering::Relaxed);
        w.wire_ticks_tx.store(tx, Ordering::Relaxed);
        if let Some(load) = window.sample(total, active, tx) {
            w.load_permille
                .store(u32::from(load.permille), Ordering::Relaxed);
            w.load_own_permille
                .store(u32::from(load.own_permille), Ordering::Relaxed);
        }
    }

    pub fn mirror_isr_state(&self, task: &mut SnifferTask) {
        let SnifferTask { diagnostics, load_window, deaf_latch_told, .. } = task;
        self.mirror_bus_failure_counters();
        self.mirror_wire_occupancy(load_window);
        self.mirror_arbitration_counters();
        let (runs, max_ticks) = self.isr.take_line_held_counts();
        diagnostics.note_line_held(runs, max_ticks);
        self.mirror_collision_restarts();
        self.tell_line_watch(deaf_latch_told);
        let holds = (self.isr.tx_yields(), self.isr.tx_voided());
        diagnostics.note_tx_holds(holds.0, holds.1);
        let dropped = self.isr.take_sniff_dropped();
        if dropped > 0 {
            log::warn!("DALI sniff: {dropped} frame(s) dropped (RX ring full)");
            diagnostics.record_dropped(dropped);
            if let Some(sink) = self.sniffer_counters.get() {
                sink.dropped
                    .fetch_add(dropped, Ordering::Relaxed);
            }
        }
    }
}
