use std::convert::Infallible;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::bus_unit_wire::InjectedWire;
use dali2rust_button_sim::line::{Heard, Speaker, STOP_US};
use dali2rust_platform::arbitration::AnswerInputs;
use dali2rust_platform::bus_unit::BusUnitIdentity;
use dali2rust_platform::dali::{
    DaliTransport, Frame24Error, Frame32Error, ObservedFrameSender, ObservedRawFrameKind, TransferOutcome,
};

use crate::steps::button_steps::ButtonRig;

const FORWARD_16: u8 = 16;
const FORWARD_24: u8 = 24;
const FORWARD_32: u8 = 32;
const BACKWARD: u8 = 8;
const STEP_US: u64 = 1_000;
const IDLE_TRIES: u32 = 1_000;
// IEC 62386-101 Table 20
const ANSWER_DELAY_US: u64 = 7_000;
const ANSWER_WINDOW_US: u64 = 12_400;
const FOREIGN_SETTLE_US: u64 = 14_000;
const OTHER_MASTER: usize = 0;
const MOVES_A_DEVICE: [u8; 2] = [0xFE, 0x14];
const PUMP: Duration = Duration::from_millis(2);
const LONGEST_LEAP: Duration = Duration::from_millis(20);

pub struct ButtonWire {
    pub(crate) rig: ButtonRig,
    wire: InjectedWire,
    reported: usize,
    walked: Instant,
    line: Line,
    _pump: Sender<()>,
}

#[derive(Debug, Clone, Copy)]
enum Line {
    Whole,
    HeldFor { frames: usize, moved: bool },
    Lost,
}

impl std::fmt::Debug for ButtonWire {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ButtonWire").field("reported", &self.reported).finish_non_exhaustive()
    }
}

impl ButtonWire {
    pub fn start(rig: ButtonRig) -> Arc<Mutex<Self>> {
        let reported = rig.bus.heard.len();
        let (stop, stopped) = channel();
        let wire = Self { rig, wire: InjectedWire::default(), reported, walked: Instant::now(), line: Line::Whole, _pump: stop };
        let shared = Arc::new(Mutex::new(wire));
        let pumped = Arc::downgrade(&shared);
        thread::spawn(move || pump(&pumped, &stopped));
        shared
    }

    pub fn meet_new_controller(&mut self) {
        self.wire = InjectedWire::default();
    }

    pub(crate) fn lose_the_line_after_a_move(&mut self, frames: usize) {
        self.line = Line::HeldFor { frames, moved: false };
    }

    pub(crate) fn plug_in(&mut self) {
        self.line = Line::Whole;
    }

    fn lost_the_line(&mut self, data: u32, bits: u8) -> bool {
        let [_, _, instance, opcode] = data.to_be_bytes();
        let moves = bits == FORWARD_24 && [instance, opcode] == MOVES_A_DEVICE;
        self.line = match self.line {
            Line::HeldFor { frames, .. } if moves => Line::HeldFor { frames, moved: true },
            Line::HeldFor { frames: 0, moved: true } => Line::Lost,
            Line::HeldFor { frames, moved: true } => Line::HeldFor { frames: frames - 1, moved: true },
            line => line,
        };
        matches!(self.line, Line::Lost)
    }

    pub(crate) fn another_master_sends(&mut self, data: u32) {
        assert!(self.await_idle(FOREIGN_SETTLE_US), "the bus falls idle");
        let start = self.rig.bus.now;
        let end = self.rig.bus.source(Speaker::Member(OTHER_MASTER)).frame(start, data, FORWARD_24);
        self.run_for(end + STOP_US + 1 - start);
    }

    fn walk(&mut self) {
        let elapsed = self.walked.elapsed().min(LONGEST_LEAP);
        self.walked = Instant::now();
        self.run_for(elapsed.as_micros() as u64);
    }

    fn run_for(&mut self, duration: u64) {
        let end = self.rig.bus.now + duration;
        while self.rig.bus.now < end {
            self.rig.bus.run_until(end.min(self.rig.bus.now + STEP_US));
            self.report();
        }
    }

    fn report(&mut self) {
        while let Some(heard) = self.rig.bus.heard.get(self.reported).cloned() {
            self.reported += 1;
            if !heard.speakers.contains(&Speaker::Controller) {
                self.hear(&heard);
            }
        }
    }

    fn hear(&mut self, heard: &Heard) {
        let Some((data, bits)) = heard.frame else {
            return;
        };
        if bits == FORWARD_32 {
            self.wire.inject_forward32(data.to_be_bytes());
            return;
        }
        let [_, high, middle, low] = data.to_be_bytes();
        let (bytes, kind) = match bits {
            FORWARD_16 => ([middle, low, 0], ObservedRawFrameKind::Forward16),
            FORWARD_24 => ([high, middle, low], ObservedRawFrameKind::Forward24),
            BACKWARD => ([low, 0, 0], ObservedRawFrameKind::Backward8),
            _ => return,
        };
        if let Some(answer) = (bits == FORWARD_24).then(|| self.wire.answer(bytes)).flatten() {
            let at = heard.end + ANSWER_DELAY_US;
            self.rig.bus.source(Speaker::Controller).frame(at, u32::from(answer), BACKWARD);
        }
        self.wire.inject(bytes, kind);
    }

    fn exchange(&mut self, data: u32, bits: u8, expects: bool, min_idle_us: u32) -> TransferOutcome {
        if !self.await_idle(u64::from(min_idle_us)) {
            return TransferOutcome::BusBusy;
        }
        if self.lost_the_line(data, bits) {
            return TransferOutcome::NoAnswer;
        }
        let start = self.rig.bus.now;
        let end = self.rig.bus.source(Speaker::Controller).frame(start, data, bits);
        self.run_for(end + STOP_US + 1 - start);
        if !self.await_idle(STOP_US) {
            return TransferOutcome::BusBusy;
        }
        let own = self.rig.bus.heard.last().filter(|heard| heard.start == start && heard.speakers.contains(&Speaker::Controller));
        let sent = own.filter(|heard| heard.frame == Some((data, bits))).map(|heard| heard.end);
        let outcome = match sent {
            None => TransferOutcome::Collision,
            Some(_) if !expects => TransferOutcome::NoAnswer,
            Some(end) => self.answer(end),
        };
        self.walked = Instant::now();
        outcome
    }

    fn await_idle(&mut self, min_idle_us: u64) -> bool {
        for _ in 0..IDLE_TRIES {
            let now = self.rig.bus.now;
            match self.rig.bus.idle_since().map(|since| since + min_idle_us) {
                Some(ready) if ready <= now => return true,
                Some(ready) => self.run_for(STEP_US.min(ready - now)),
                None => self.run_for(STEP_US),
            }
        }
        false
    }

    fn answer(&mut self, end: u64) -> TransferOutcome {
        let before = self.rig.bus.heard.len();
        self.rig.bus.run_until(end + ANSWER_WINDOW_US);
        if !self.rig.bus.finish_capture() {
            return TransferOutcome::BusBusy;
        }
        match self.rig.bus.heard.get(before).map(|heard| heard.frame) {
            None => TransferOutcome::NoAnswer,
            Some(Some((_, FORWARD_16 | FORWARD_24 | FORWARD_32))) => {
                self.report();
                TransferOutcome::ForeignInWindow
            }
            Some(frame) => {
                self.reported = before + 1;
                self.report();
                match frame {
                    Some((byte, BACKWARD)) => TransferOutcome::Answer(byte as u8),
                    _ => TransferOutcome::CorruptedInWindow,
                }
            }
        }
    }
}

fn pump(wire: &Weak<Mutex<ButtonWire>>, stopped: &Receiver<()>) {
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(PUMP) {
        if let Some(wire) = wire.upgrade() {
            wire.lock().unwrap_or_else(PoisonError::into_inner).walk();
        }
    }
}

impl DaliTransport for ButtonWire {
    type Error = Infallible;

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.wire.note_own_forward();
        self.wire.report_own_forward16(frame);
        Ok(self.exchange(u32::from(frame), FORWARD_16, expects_backward, min_idle_us))
    }

    fn exchange_frame24_with_settle(
        &mut self,
        [high, middle, low]: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        self.wire.note_own_forward();
        self.wire.report_own_forward24();
        let data = u32::from_be_bytes([0, high, middle, low]);
        Ok(self.exchange(data, FORWARD_24, expects_backward, min_idle_us))
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame32Error<Self::Error>> {
        self.wire.note_own_forward();
        self.wire.report_own_forward32();
        Ok(self.exchange(u32::from_be_bytes(frame), FORWARD_32, expects_backward, min_idle_us))
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn honours_settle(&self) -> bool {
        true
    }

    fn set_observed_frame_sender(&mut self, sender: ObservedFrameSender) {
        self.wire.set_sender(sender);
    }

    fn set_answer_inputs(&mut self, inputs: Arc<AnswerInputs>) {
        self.wire.set_answer_inputs(inputs);
    }

    fn set_bus_unit_identity(&mut self, identity: BusUnitIdentity) {
        self.wire.set_identity(&identity);
    }
}
