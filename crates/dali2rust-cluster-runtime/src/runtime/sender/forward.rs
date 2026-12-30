use core::sync::atomic::Ordering::Relaxed;

use dali2rust_contracts::msg::BusEventPayload;
use dali2rust_contracts::{is_cluster_repeat, CORRELATION_NONE};
use dali2rust_platform::liveness::monotonic_ms;

use crate::frame::{encode, Frame};
use crate::presence::OwnMode;

use super::super::counters::bump;
use super::super::forwarding::{forwarding, Fact, ForeignStanding, Skip};
use super::super::hold::{Held, Observed};
use super::super::outgoing::{is_relative, Queued};
use super::{NodeSender, Reading};

const NOTE_COPIES: usize = 2;

impl NodeSender<'_> {
    pub(super) fn forward(&mut self, payload: &BusEventPayload, correlation_id: u64) {
        self.landing.ran(correlation_id);
        if self.mode != OwnMode::Running {
            return;
        }
        if let Some(fact) = Fact::of(payload, correlation_id) {
            self.forward_fact(&fact, is_cluster_repeat(correlation_id));
        }
    }

    fn forward_fact(&mut self, fact: &Fact, repeat: bool) {
        let now_ms = monotonic_ms();
        let wire = self.ports.presence.foreign_standing(now_ms);
        let reading = Reading::of(self.ports);
        match forwarding(fact, &reading.settings, &*self.ports.parts, wire) {
            Ok(request) => {
                let observed = Observed { request, turn: self.landing.ran_now() };
                if fact.foreign() {
                    self.hold_foreign(&reading, observed, wire.shared, now_ms);
                } else {
                    self.send_forwarded(&reading, observed);
                }
            }
            Err(skip) => {
                bump(self.ports.counters.skipped(skip));
                if repeat || matches!(skip, Skip::SourceOff | Skip::NotSent) {
                    self.note_wire(&reading, fact, wire);
                }
            }
        }
    }

    fn note_wire(&mut self, reading: &Reading, fact: &Fact, wire: ForeignStanding) {
        if fact.foreign() || !wire.shared || wire.forwards {
            return;
        }
        let header = self.next_header(reading);
        let written = encode(&header, &Frame::WireNote(fact.note(reading.wire())), &mut self.buffer).ok();
        for _ in 0..NOTE_COPIES {
            self.transmit(written);
        }
        bump(&self.ports.counters.wire_notes_sent_total);
    }

    fn send_forwarded(&mut self, reading: &Reading, Observed { request, turn }: Observed) {
        bump(&self.ports.counters.commands_forwarded_total);
        let queued = Queued { correlation_id: CORRELATION_NONE, request, forwarded: true, ran_here: false, turn };
        self.admit_request(reading, queued);
    }

    fn hold_foreign(&mut self, reading: &Reading, observed: Observed, shared: bool, now_ms: u32) {
        let held = self.hold.line().hold(observed, shared, now_ms);
        let counters = &self.ports.counters;
        match held {
            Held::Cancelled => bump(&counters.foreign_cancelled_total),
            Held::Queued { held, pushed_out } => {
                if held {
                    bump(&counters.foreign_held_total);
                }
                if let Some(early) = pushed_out {
                    bump(&counters.foreign_hold_full_total);
                    self.send_foreign(reading, early);
                }
            }
        }
        self.release_foreign(reading, now_ms);
    }

    pub(super) fn release_foreign(&mut self, reading: &Reading, now_ms: u32) {
        if self.mode != OwnMode::Running {
            let relative = self.hold.line().clear().filter(|observed| is_relative(&observed.request.action)).count();
            let relative = u32::try_from(relative).unwrap_or(u32::MAX);
            self.ports.counters.relative_verbs_dropped_total.fetch_add(relative, Relaxed);
            return;
        }
        loop {
            let due = self.hold.line().take_due(now_ms);
            let Some(observed) = due else {
                return;
            };
            self.send_foreign(reading, observed);
        }
    }

    fn send_foreign(&mut self, reading: &Reading, observed: Observed) {
        bump(&self.ports.counters.foreign_forwarded_total);
        self.send_forwarded(reading, observed);
    }
}
