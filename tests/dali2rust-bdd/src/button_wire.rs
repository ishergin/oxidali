use std::convert::Infallible;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use dali2rust_adapters::dali::transport::bus_unit_wire::InjectedWire;
use dali2rust_button_sim::line::{Heard, Speaker, STOP_US};
use dali2rust_platform::arbitration::AnswerInputs;
use dali2rust_platform::bus_unit::BusUnitIdentity;
use dali2rust_platform::dali::{
    DaliTransport, Frame24Error, Frame32Error, ObservedFrameSender, ObservedRawFrameKind, TransferOutcome,
};
use dali2rust_test_support::spend_line_time;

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

pub(crate) const FIRST_SEAT: usize = 0;

pub struct ButtonWire {
    pub(crate) rig: ButtonRig,
    seats: Vec<Seat>,
    reported: usize,
    walked: Instant,
    event_told: Option<(Instant, u64)>,
    _pump: Sender<()>,
}

struct Seat {
    speaker: Speaker,
    wire: InjectedWire,
    line: Line,
    heard_until: usize,
    between: Between,
}

#[derive(Debug, Clone, Copy, Default)]
struct Between {
    captures: u32,
    commands: u32,
}

impl Between {
    fn of(others: &[Heard]) -> Self {
        let commands = others.iter().filter(|heard| heard.frame.is_none_or(|(_, bits)| bits != BACKWARD)).count();
        Self { captures: others.len() as u32, commands: commands as u32 }
    }
}

impl Seat {
    fn number(index: usize) -> Self {
        let speaker = if index == FIRST_SEAT { Speaker::Controller } else { Speaker::Member(OTHER_MASTER + index) };
        Self { speaker, wire: InjectedWire::default(), line: Line::Whole, heard_until: 0, between: Between::default() }
    }

    fn hears(&self, heard: &Heard) -> bool {
        !matches!(self.line, Line::Cut) && !heard.speakers.contains(&self.speaker)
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
        matches!(self.line, Line::Lost | Line::Cut)
    }
}

#[derive(Debug, Clone, Copy)]
enum Line {
    Whole,
    HeldFor { frames: usize, moved: bool },
    Lost,
    Cut,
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
        let seats = vec![Seat::number(FIRST_SEAT)];
        let wire = Self { rig, seats, reported, walked: Instant::now(), event_told: None, _pump: stop };
        let shared = Arc::new(Mutex::new(wire));
        let pumped = Arc::downgrade(&shared);
        thread::spawn(move || pump(&pumped, &stopped));
        shared
    }

    pub(crate) fn add_a_seat(&mut self) -> usize {
        let index = self.seats.len();
        self.seats.push(Seat::number(index));
        index
    }

    pub fn meet_new_controller(&mut self) {
        self.meet_new_controller_at(FIRST_SEAT);
    }

    pub(crate) fn meet_new_controller_at(&mut self, seat: usize) {
        self.seats[seat].wire = InjectedWire::default();
    }

    pub(crate) fn cut_off(&mut self, seat: usize) {
        self.seats[seat].line = Line::Cut;
    }

    pub(crate) fn join_again(&mut self, seat: usize) {
        self.seats[seat].line = Line::Whole;
    }

    pub(crate) fn sent_from(&self, seat: usize) -> Vec<(u32, u8)> {
        let speaker = self.seats[seat].speaker;
        let heard = self.rig.bus.heard.iter().filter(|heard| heard.speakers.contains(&speaker));
        heard.filter_map(|heard| heard.frame).collect()
    }

    pub(crate) fn lose_the_line_after_a_move(&mut self, frames: usize) {
        self.seats[FIRST_SEAT].line = Line::HeldFor { frames, moved: false };
    }

    pub(crate) fn plug_in(&mut self) {
        self.join_again(FIRST_SEAT);
    }

    pub(crate) fn another_master_sends(&mut self, data: u32) {
        assert!(self.await_idle(FOREIGN_SETTLE_US), "the bus falls idle");
        let start = self.rig.bus.now;
        let end = self.rig.bus.source(Speaker::Member(OTHER_MASTER)).frame(start, data, FORWARD_24);
        self.run_for(end + STOP_US + 1 - start);
    }

    pub(crate) fn run_until_a_button_speaks(&mut self) {
        let heard_before = self.reported;
        let by_a_button = |heard: &Heard| heard.speakers.iter().any(|speaker| matches!(speaker, Speaker::Button(_)));
        while !self.rig.bus.heard[heard_before..].iter().any(by_a_button) {
            self.run_for(STEP_US);
        }
        self.walked = Instant::now();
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
            self.tell(&heard, None);
        }
    }

    fn tell(&mut self, heard: &Heard, asking: Option<usize>) {
        let from_a_seat = self.seats.iter().any(|seat| heard.speakers.contains(&seat.speaker));
        if !from_a_seat && heard.frame.is_some_and(|(_, bits)| bits == FORWARD_24) {
            self.event_told = Some((Instant::now(), heard.end));
        }
        for seat in 0..self.seats.len() {
            if asking != Some(seat) && self.seats[seat].hears(heard) {
                self.hear(seat, heard);
            }
        }
    }

    fn hear(&mut self, seat: usize, heard: &Heard) {
        let Some((data, bits)) = heard.frame else {
            return;
        };
        if bits == FORWARD_32 {
            self.seats[seat].wire.inject_forward32(data.to_be_bytes());
            return;
        }
        let [_, high, middle, low] = data.to_be_bytes();
        let (bytes, kind) = match bits {
            FORWARD_16 => ([middle, low, 0], ObservedRawFrameKind::Forward16),
            FORWARD_24 => ([high, middle, low], ObservedRawFrameKind::Forward24),
            BACKWARD => ([low, 0, 0], ObservedRawFrameKind::Backward8),
            _ => return,
        };
        let Seat { speaker, wire, .. } = &mut self.seats[seat];
        if let Some(answer) = (bits == FORWARD_24).then(|| wire.answer(bytes)).flatten() {
            let at = heard.end + ANSWER_DELAY_US;
            self.rig.bus.source(*speaker).frame(at, u32::from(answer), BACKWARD);
        }
        wire.inject(bytes, kind);
    }

    fn exchange(&mut self, seat: usize, data: u32, bits: u8, expects: bool, min_idle_us: u32) -> TransferOutcome {
        if !self.await_idle(u64::from(min_idle_us)) {
            return TransferOutcome::BusBusy;
        }
        if self.seats[seat].lost_the_line(data, bits) {
            return TransferOutcome::NoAnswer;
        }
        let (start, speaker) = (self.rig.bus.now, self.seats[seat].speaker);
        let end = self.rig.bus.source(speaker).frame(start, data, bits);
        self.let_the_others_decide(end);
        self.run_for(end + STOP_US + 1 - start);
        if !self.await_idle(STOP_US) {
            return TransferOutcome::BusBusy;
        }
        let is_own = |heard: &Heard| heard.start == start && heard.speakers.contains(&speaker) && heard.frame == Some((data, bits));
        let own = self.rig.bus.heard.iter().rposition(is_own);
        let outcome = own.map_or(TransferOutcome::Collision, |own| self.what_came_of(seat, own, expects));
        self.walked = Instant::now();
        outcome
    }

    fn what_came_of(&mut self, seat: usize, own: usize, expects: bool) -> TransferOutcome {
        self.count_who_came_between(seat, own);
        if expects { self.answer(seat, self.rig.bus.heard[own].end) } else { TransferOutcome::NoAnswer }
    }

    fn count_who_came_between(&mut self, seat: usize, own: usize) {
        let Seat { heard_until, between, .. } = &mut self.seats[seat];
        *between = Between::of(&self.rig.bus.heard[(*heard_until).min(own)..own]);
        *heard_until = own + 1;
    }

    fn let_the_others_decide(&mut self, end: u64) {
        if let Some((told, at)) = self.event_told.take().filter(|_| self.seats.len() > 1) {
            let on_the_wire = Duration::from_micros(end.saturating_sub(at));
            spend_line_time(on_the_wire.saturating_sub(told.elapsed()));
        }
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

    fn answer(&mut self, seat: usize, end: u64) -> TransferOutcome {
        let before = self.rig.bus.heard.len();
        self.rig.bus.run_until(end + ANSWER_WINDOW_US);
        if !self.rig.bus.finish_capture() {
            return TransferOutcome::BusBusy;
        }
        match self.rig.bus.heard.get(before).cloned() {
            None => TransferOutcome::NoAnswer,
            Some(Heard { frame: Some((_, FORWARD_16 | FORWARD_24 | FORWARD_32)), .. }) => {
                self.report();
                TransferOutcome::ForeignInWindow
            }
            Some(answer) => {
                self.reported = before + 1;
                self.seats[seat].heard_until = before + 1;
                self.tell(&answer, Some(seat));
                self.report();
                read(&answer)
            }
        }
    }
}

fn read(answer: &Heard) -> TransferOutcome {
    match answer.frame {
        Some((byte, BACKWARD)) => TransferOutcome::Answer(byte as u8),
        _ => TransferOutcome::CorruptedInWindow,
    }
}

fn pump(wire: &Weak<Mutex<ButtonWire>>, stopped: &Receiver<()>) {
    while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(PUMP) {
        if let Some(wire) = wire.upgrade() {
            wire.lock().unwrap_or_else(PoisonError::into_inner).walk();
        }
    }
}

pub struct ControllerSeat {
    line: Arc<Mutex<ButtonWire>>,
    seat: usize,
}

impl ControllerSeat {
    pub fn first(line: Arc<Mutex<ButtonWire>>) -> Arc<Mutex<Self>> {
        Self::at(line, FIRST_SEAT)
    }

    pub fn at(line: Arc<Mutex<ButtonWire>>, seat: usize) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self { line, seat }))
    }

    fn shared(&self) -> MutexGuard<'_, ButtonWire> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with_unit(&self, act: impl FnOnce(&mut InjectedWire)) {
        act(&mut self.shared().seats[self.seat].wire);
    }

    fn exchange(&self, data: u32, bits: u8, expects: bool, min_idle_us: u32) -> TransferOutcome {
        self.shared().exchange(self.seat, data, bits, expects, min_idle_us)
    }
}

impl DaliTransport for ControllerSeat {
    type Error = Infallible;

    fn captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.shared().seats[self.seat].between.captures)
    }

    fn forward_captures_between_last_two_tx(&self) -> Option<u32> {
        Some(self.shared().seats[self.seat].between.commands)
    }

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.with_unit(|unit| {
            unit.note_own_forward();
            unit.report_own_forward16(frame);
        });
        Ok(self.exchange(u32::from(frame), FORWARD_16, expects_backward, min_idle_us))
    }

    fn exchange_frame24_with_settle(
        &mut self,
        [high, middle, low]: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        self.with_unit(|unit| {
            unit.note_own_forward();
            unit.report_own_forward24();
        });
        let data = u32::from_be_bytes([0, high, middle, low]);
        Ok(self.exchange(data, FORWARD_24, expects_backward, min_idle_us))
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame32Error<Self::Error>> {
        self.with_unit(|unit| {
            unit.note_own_forward();
            unit.report_own_forward32();
        });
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
        self.with_unit(|unit| unit.set_sender(sender));
    }

    fn set_answer_inputs(&mut self, inputs: Arc<AnswerInputs>) {
        self.with_unit(|unit| unit.set_answer_inputs(inputs));
    }

    fn set_bus_unit_identity(&mut self, identity: BusUnitIdentity) {
        self.with_unit(|unit| unit.set_identity(&identity));
    }
}
