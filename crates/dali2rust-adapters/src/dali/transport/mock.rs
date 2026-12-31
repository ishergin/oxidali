use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dali2rust_platform::dali::{
    DaliTransport, ObservedFrameSender, ObservedRawFrameKind, TransferOutcome,
};

use dali2rust_gear_model::device_memory::ButtonMemory;

use super::control_device_banks::{BankLocations, ControlDeviceBanks};
pub use super::gear_fades::GearFade;
use super::gear_fades::GearFades;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptedOutcome {
    NoBackward,
    Backward(u8),
    NoBackwardContended,
    BackwardContended(u8),
    SendError,
    ReceiveError,
    Collision,
    BusBusy,
    ForeignInWindow,
    CorruptedInWindow,
    NoAnswerContended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScriptedExchange {
    expected_frame: u16,
    outcome: ScriptedOutcome,
    foreign_before: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusFrameSource {
    Ours,
    Foreign,
}

#[derive(Debug)]
struct MockInner {
    sent_frames: Vec<u16>,
    sent_frames24: Vec<[u8; 3]>,
    sent_frames32: Vec<[u8; 4]>,
    sent_frame32_min_idle_us: Vec<u32>,
    frame32_answers: std::collections::HashMap<[u8; 4], u8>,
    frame32_outcomes: VecDeque<TransferOutcome>,
    frame24_answers: std::collections::HashMap<[u8; 3], u8>,
    banks24: ControlDeviceBanks,
    frame_answers: std::collections::HashMap<u16, Option<u8>>,
    fades: GearFades,
    frame24_outcomes: std::collections::VecDeque<TransferOutcome>,
    sent_frame_min_idle_us: Vec<u32>,
    sent_frame24_min_idle_us: Vec<u32>,
    sent_frame_times: Vec<Instant>,
    responses: VecDeque<u8>,
    persistent_response: Option<u8>,
    scripted_exchanges: VecDeque<ScriptedExchange>,
    script_error: Option<String>,
    pending_foreign_before: Option<u16>,
    foreign_frames_before: Vec<(usize, u16)>,
    block_send: bool,
    block_at_send: Option<usize>,
    blocked: Arc<AtomicBool>,
    block_timeout_ms: u64,
    foreign_activity: u32,
    wire: super::bus_unit_wire::InjectedWire,
    dtr: [u8; 3],
    last_tx_settle_ticks: Option<u16>,
    captures_before_next_tx: u32,
    captures_between_last_two_tx: Option<u32>,
}

impl Default for MockInner {
    fn default() -> Self {
        Self {
            sent_frames: Vec::new(),
            sent_frames24: Vec::new(),
            sent_frames32: Vec::new(),
            sent_frame32_min_idle_us: Vec::new(),
            frame32_answers: std::collections::HashMap::new(),
            frame32_outcomes: VecDeque::new(),
            frame24_answers: std::collections::HashMap::new(),
            banks24: ControlDeviceBanks::default(),
            frame_answers: std::collections::HashMap::new(),
            fades: GearFades::default(),
            frame24_outcomes: std::collections::VecDeque::new(),
            sent_frame_min_idle_us: Vec::new(),
            sent_frame24_min_idle_us: Vec::new(),
            sent_frame_times: Vec::new(),
            responses: VecDeque::new(),
            persistent_response: None,
            scripted_exchanges: VecDeque::new(),
            script_error: None,
            pending_foreign_before: None,
            foreign_frames_before: Vec::new(),
            block_send: false,
            block_at_send: None,
            blocked: Arc::new(AtomicBool::new(false)),
            block_timeout_ms: INDEFINITE_BLOCK_MS,
            foreign_activity: 0,
            wire: super::bus_unit_wire::InjectedWire::default(),
            dtr: [0; 3],
            last_tx_settle_ticks: None,
            captures_before_next_tx: 0,
            captures_between_last_two_tx: None,
        }
    }
}

pub const NO_HELD_SEND: usize = usize::MAX;
const INDEFINITE_BLOCK_MS: u64 = 60_000;

#[derive(Debug)]
pub struct MockDaliTransport {
    inner: Mutex<MockInner>,
    unblock_flag: Arc<AtomicBool>,
    held_send: Arc<AtomicUsize>,
}

impl Default for MockDaliTransport {
    fn default() -> Self {
        let unblock_flag = Arc::new(AtomicBool::new(false));
        let inner = MockInner {
            blocked: Arc::clone(&unblock_flag),
            ..MockInner::default()
        };
        Self {
            inner: Mutex::new(inner),
            unblock_flag,
            held_send: Arc::new(AtomicUsize::new(NO_HELD_SEND)),
        }
    }
}

impl MockDaliTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue_response(&self, value: u8) {
        self.inner.lock().unwrap().responses.push_back(value);
    }

    pub fn set_persistent_response(&self, value: u8) {
        self.inner.lock().unwrap().persistent_response = Some(value);
    }

    pub fn set_last_tx_settle_ticks(&self, ticks: Option<u16>) {
        self.inner.lock().unwrap().last_tx_settle_ticks = ticks;
    }

    pub fn expect_forward_frame(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::NoBackward);
    }

    pub fn expect_forward_frame_with_backward(&self, frame: u16, backward: Option<u8>) {
        let outcome = match backward {
            Some(value) => ScriptedOutcome::Backward(value),
            None => ScriptedOutcome::NoBackward,
        };
        enqueue_scripted(&self.inner, frame, outcome);
    }

    pub fn expect_forward_frame_with_backward_contended(&self, frame: u16, backward: Option<u8>) {
        let outcome = match backward {
            Some(value) => ScriptedOutcome::BackwardContended(value),
            None => ScriptedOutcome::NoBackwardContended,
        };
        enqueue_scripted(&self.inner, frame, outcome);
    }

    pub fn expect_forward_frame_send_error(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::SendError);
    }

    pub fn expect_forward_frame_receive_error(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::ReceiveError);
    }

    pub fn expect_forward_frame_collision(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::Collision);
    }

    pub fn expect_forward_frame_bus_busy(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::BusBusy);
    }

    pub fn expect_forward_frame_foreign_in_window(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::ForeignInWindow);
    }

    pub fn expect_forward_frame_corrupted_in_window(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::CorruptedInWindow);
    }

    pub fn expect_query_no_answer_contended(&self, frame: u16) {
        enqueue_scripted(&self.inner, frame, ScriptedOutcome::NoAnswerContended);
    }

    pub fn scripted_exchanges_remaining(&self) -> usize {
        self.inner.lock().unwrap().scripted_exchanges.len()
    }

    pub fn script_error(&self) -> Option<String> {
        self.inner.lock().unwrap().script_error.clone()
    }

    pub fn sent_frames(&self) -> Vec<u16> {
        self.inner.lock().unwrap().sent_frames.clone()
    }

    pub fn script_frame24_outcome(&self, outcome: TransferOutcome) {
        self.inner.lock().unwrap().frame24_outcomes.push_back(outcome);
    }

    pub fn script_frame24_answer(&self, frame: [u8; 3], answer: u8) {
        self.inner
            .lock()
            .unwrap()
            .frame24_answers
            .insert(frame, answer);
    }

    pub fn unscript_frame24_answer(&self, frame: [u8; 3]) {
        self.inner.lock().unwrap().frame24_answers.remove(&frame);
    }

    pub fn hold_memory_bank24(&self, short_address: u8, bank: u8, locations: BankLocations) {
        self.inner.lock().unwrap().banks24.hold(short_address, bank, locations);
    }

    pub fn hold_button_settings24(&self, short_address: u8, button: ButtonMemory) {
        self.inner.lock().unwrap().banks24.hold_button(short_address, button);
    }

    pub fn hold_event_schemes24(&self, short_address: u8, scheme: u8) {
        self.inner.lock().unwrap().banks24.hold_event_schemes(short_address, scheme);
    }

    pub fn button_settings24(&self, short_address: u8) -> Option<ButtonMemory> {
        self.inner.lock().unwrap().banks24.button(short_address).cloned()
    }

    pub fn forget_memory_banks24(&self, short_address: u8) {
        self.inner.lock().unwrap().banks24.forget(short_address);
    }

    pub fn sent_frames24(&self) -> Vec<[u8; 3]> {
        self.inner.lock().unwrap().sent_frames24.clone()
    }

    pub fn script_frame32_answer(&self, frame: [u8; 4], answer: u8) {
        self.inner.lock().unwrap().frame32_answers.insert(frame, answer);
    }

    pub fn script_frame32_outcome(&self, outcome: TransferOutcome) {
        self.inner.lock().unwrap().frame32_outcomes.push_back(outcome);
    }

    pub fn sent_frames32(&self) -> Vec<[u8; 4]> {
        self.inner.lock().unwrap().sent_frames32.clone()
    }

    pub fn sent_frame32_settle_us(&self) -> Vec<u32> {
        self.inner.lock().unwrap().sent_frame32_min_idle_us.clone()
    }

    pub fn clear_sent_frames24(&self) {
        let mut g = self.inner.lock().unwrap();
        g.sent_frames24.clear();
        g.sent_frame24_min_idle_us.clear();
    }

    pub fn clear_frame24_answers(&self) {
        self.inner.lock().unwrap().frame24_answers.clear();
    }

    pub fn hold_fade(&self, short_address: u8, fade: GearFade) {
        self.inner.lock().unwrap().fades.hold(short_address, fade);
    }

    pub fn held_fade(&self, short_address: u8) -> Option<GearFade> {
        self.inner.lock().unwrap().fades.of(short_address)
    }

    pub fn answer_frame(&self, frame: u16, answer: Option<u8>) {
        self.inner.lock().unwrap().frame_answers.insert(frame, answer);
    }

    pub fn clear_frame_answers(&self) {
        self.inner.lock().unwrap().frame_answers.clear();
    }

    pub fn sent_frame_settle_us(&self) -> Vec<u32> {
        self.inner.lock().unwrap().sent_frame_min_idle_us.clone()
    }

    pub fn sent_frame24_settle_us(&self) -> Vec<u32> {
        self.inner.lock().unwrap().sent_frame24_min_idle_us.clone()
    }

    pub fn forward_frame_gap_ms(&self, a: usize, b: usize) -> Option<u128> {
        let g = self.inner.lock().unwrap();
        let first = g.sent_frame_times.get(a)?;
        let second = g.sent_frame_times.get(b)?;
        Some(second.saturating_duration_since(*first).as_millis())
    }

    pub fn forward_frame_gaps_ms(&self) -> Vec<u128> {
        let g = self.inner.lock().unwrap();
        g.sent_frame_times
            .windows(2)
            .map(|pair| pair[1].saturating_duration_since(pair[0]).as_millis())
            .collect()
    }

    pub fn expect_foreign_frame_before_next(&self, foreign: u16) {
        self.inner.lock().unwrap().pending_foreign_before = Some(foreign);
    }

    pub fn foreign_frames_before(&self) -> Vec<(usize, u16)> {
        self.inner.lock().unwrap().foreign_frames_before.clone()
    }

    pub fn bus_trace(&self) -> Vec<(BusFrameSource, u16)> {
        let g = self.inner.lock().unwrap();
        let mut trace = Vec::with_capacity(g.sent_frames.len() + g.foreign_frames_before.len());
        for (index, frame) in g.sent_frames.iter().enumerate() {
            for (before, foreign) in &g.foreign_frames_before {
                if *before == index {
                    trace.push((BusFrameSource::Foreign, *foreign));
                }
            }
            trace.push((BusFrameSource::Ours, *frame));
        }
        trace
    }

    pub fn clear(&self) {
        let mut g = self.inner.lock().unwrap();
        g.sent_frames.clear();
        g.sent_frames24.clear();
        g.sent_frames32.clear();
        g.sent_frame32_min_idle_us.clear();
        g.sent_frame_min_idle_us.clear();
        g.sent_frame24_min_idle_us.clear();
        g.sent_frame_times.clear();
        g.responses.clear();
        g.persistent_response = None;
        g.scripted_exchanges.clear();
        g.script_error = None;
        g.pending_foreign_before = None;
        g.foreign_frames_before.clear();
        g.foreign_activity = 0;
        g.captures_before_next_tx = 0;
        g.captures_between_last_two_tx = None;
    }

    pub fn set_foreign_activity(&self, value: u32) {
        self.inner.lock().unwrap().foreign_activity = value;
    }

    pub fn get_unblock_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.unblock_flag)
    }

    pub fn held_send(&self) -> Arc<AtomicUsize> {
        Arc::clone(&self.held_send)
    }

    pub fn block_next_send(&self) {
        let mut g = self.inner.lock().unwrap();
        g.block_send = true;
        g.block_timeout_ms = INDEFINITE_BLOCK_MS;
        g.blocked.store(true, Ordering::Release);
    }

    pub fn block_next_send_for(&self, timeout_ms: u64) {
        let mut g = self.inner.lock().unwrap();
        g.block_send = true;
        g.block_timeout_ms = timeout_ms;
        g.blocked.store(true, Ordering::Release);
    }

    pub fn block_send_at(&self, nth: usize) {
        let mut g = self.inner.lock().unwrap();
        g.block_at_send = Some(nth);
        g.blocked.store(true, Ordering::Release);
    }
}

fn enqueue_scripted(inner: &Mutex<MockInner>, frame: u16, outcome: ScriptedOutcome) {
    let mut g = inner.lock().unwrap();
    let foreign_before = g.pending_foreign_before.take();
    g.scripted_exchanges.push_back(ScriptedExchange {
        expected_frame: frame,
        outcome,
        foreign_before,
    });
}

const DTR_WRITE_ADDRESS_BYTES: [u16; 3] = [0xA3, 0xC3, 0xC5];
const DTR_QUERY_OPCODES: [u16; 3] = [0x98, 0x9C, 0x9D];

fn note_own_transmission(g: &mut MockInner) {
    g.captures_between_last_two_tx = Some(std::mem::take(&mut g.captures_before_next_tx));
    g.wire.note_own_forward();
}

fn scripted_answer24(g: &mut MockInner, frame: [u8; 3]) -> TransferOutcome {
    let scripted = g.frame24_answers.get(&frame).copied();
    scripted
        .or_else(|| g.responses.pop_front())
        .or(g.persistent_response)
        .map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer)
}

fn report_own_frame24(g: &mut MockInner, outcome: TransferOutcome) {
    match outcome {
        TransferOutcome::BusBusy | TransferOutcome::Overtaken => {}
        TransferOutcome::Collision => {
            g.wire.report_unseen();
        }
        _ => g.wire.report_own_forward24(),
    }
}

fn report_own_frame32(g: &mut MockInner, outcome: TransferOutcome) {
    match outcome {
        TransferOutcome::BusBusy | TransferOutcome::Overtaken => {}
        TransferOutcome::Collision => {
            g.wire.report_unseen();
        }
        _ => g.wire.report_own_forward32(),
    }
}

fn report_scripted_own_frame(g: &mut MockInner, frame: u16, outcome: ScriptedOutcome) {
    match outcome {
        ScriptedOutcome::BusBusy | ScriptedOutcome::SendError => {}
        ScriptedOutcome::Collision => {
            g.wire.report_unseen();
        }
        _ => g.wire.report_own_forward16(frame),
    }
}

fn record_forward_send(g: &mut MockInner, frame: u16, min_idle_us: u32) {
    g.sent_frames.push(frame);
    note_own_transmission(g);
    g.sent_frame_min_idle_us.push(min_idle_us);
    g.sent_frame_times.push(Instant::now());
    if let Some(index) = DTR_WRITE_ADDRESS_BYTES
        .iter()
        .position(|addr| *addr == frame >> 8)
    {
        g.dtr[index] = (frame & 0xFF) as u8;
    }
}

fn dtr_query_answer(g: &MockInner, frame: u16) -> Option<u8> {
    DTR_QUERY_OPCODES
        .iter()
        .position(|opcode| *opcode == frame & 0xFF)
        .map(|index| g.dtr[index])
}

fn check_scripted_frame(g: &mut MockInner, expected: u16, actual: u16) -> Result<(), ()> {
    if expected == actual {
        return Ok(());
    }
    g.script_error = Some(format!(
        "expected scripted frame 0x{expected:04X}, got 0x{actual:04X}",
    ));
    Err(())
}

fn note_foreign_activity(g: &mut MockInner) {
    g.foreign_activity = g.foreign_activity.saturating_add(1);
    note_capture(g);
}

fn note_capture(g: &mut MockInner) {
    g.captures_before_next_tx = g.captures_before_next_tx.saturating_add(1);
}

fn record_foreign_before(g: &mut MockInner, step: ScriptedExchange) {
    let Some(foreign) = step.foreign_before else {
        return;
    };
    let before_index = g.sent_frames.len();
    g.foreign_frames_before.push((before_index, foreign));
    note_foreign_activity(g);
}

fn window_capture(
    g: &mut MockInner,
    expects_backward: bool,
    in_window: TransferOutcome,
) -> TransferOutcome {
    note_window_capture(g, in_window, expects_backward);
    backward_window_outcome(expects_backward, in_window)
}

fn note_window_capture(g: &mut MockInner, outcome: TransferOutcome, expects_backward: bool) {
    let session_took_it = expects_backward && outcome == TransferOutcome::CorruptedInWindow;
    let captured = matches!(
        outcome,
        TransferOutcome::ForeignInWindow | TransferOutcome::CorruptedInWindow
    );
    if captured && !session_took_it {
        note_capture(g);
    }
}

fn backward_window_outcome(expects_backward: bool, in_window: TransferOutcome) -> TransferOutcome {
    if expects_backward {
        in_window
    } else {
        TransferOutcome::NoAnswer
    }
}

fn scripted_exchange_outcome(
    g: &mut MockInner,
    frame: u16,
    expects_backward: bool,
    min_idle_us: u32,
    step: ScriptedExchange,
) -> Result<TransferOutcome, ()> {
    check_scripted_frame(g, step.expected_frame, frame)?;
    record_foreign_before(g, step);
    let captures = (g.captures_between_last_two_tx, g.captures_before_next_tx);
    if step.outcome != ScriptedOutcome::BusBusy {
        record_forward_send(g, frame, min_idle_us);
    }
    if step.outcome == ScriptedOutcome::Collision {
        (g.captures_between_last_two_tx, g.captures_before_next_tx) = captures;
    }
    report_scripted_own_frame(g, frame, step.outcome);
    scripted_transfer_outcome(g, expects_backward, step.outcome)
}

fn scripted_transfer_outcome(
    g: &mut MockInner,
    expects_backward: bool,
    outcome: ScriptedOutcome,
) -> Result<TransferOutcome, ()> {
    match outcome {
        ScriptedOutcome::NoBackward => Ok(TransferOutcome::NoAnswer),
        ScriptedOutcome::Backward(value) => Ok(TransferOutcome::Answer(value)),
        ScriptedOutcome::NoBackwardContended | ScriptedOutcome::NoAnswerContended => {
            note_foreign_activity(g);
            Ok(TransferOutcome::NoAnswer)
        }
        ScriptedOutcome::BackwardContended(value) => {
            note_foreign_activity(g);
            Ok(TransferOutcome::Answer(value))
        }
        ScriptedOutcome::SendError => Err(()),
        ScriptedOutcome::ReceiveError => {
            if expects_backward {
                Err(())
            } else {
                Ok(TransferOutcome::NoAnswer)
            }
        }
        ScriptedOutcome::Collision => Ok(TransferOutcome::Collision),
        ScriptedOutcome::BusBusy => Ok(TransferOutcome::BusBusy),
        ScriptedOutcome::ForeignInWindow => Ok(window_capture(
            g,
            expects_backward,
            TransferOutcome::ForeignInWindow,
        )),
        ScriptedOutcome::CorruptedInWindow => Ok(window_capture(
            g,
            expects_backward,
            TransferOutcome::CorruptedInWindow,
        )),
    }
}

impl MockDaliTransport {
    pub fn inject_observed_frame(&self, bytes: [u8; 3], kind: ObservedRawFrameKind) -> bool {
        self.inner.lock().unwrap().wire.inject(bytes, kind)
    }

    pub fn inject_forward32(&self, bytes: [u8; 4]) -> bool {
        self.inner.lock().unwrap().wire.inject_forward32(bytes)
    }

    pub fn answer_to(&self, frame: [u8; 3]) -> Option<u8> {
        self.inner.lock().unwrap().wire.answer(frame)
    }

    pub fn inject_unseen_frame(&self) -> bool {
        self.inner.lock().unwrap().wire.report_unseen()
    }
}

impl MockDaliTransport {
    fn wait_if_blocked<'a>(
        &'a self,
        g: std::sync::MutexGuard<'a, MockInner>,
    ) -> std::sync::MutexGuard<'a, MockInner> {
        if !(g.block_send || g.block_at_send.is_some_and(|n| g.sent_frames.len() == n)) {
            return g;
        }
        let blocked = Arc::clone(&g.blocked);
        let timeout_ms = g.block_timeout_ms;
        self.held_send.store(g.sent_frames.len(), Ordering::Release);
        drop(g);
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while blocked.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                break;
            }
            // sleep-ok: mock blocked-send harness polls its own deadline
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut g = self.inner.lock().unwrap();
        self.held_send.store(NO_HELD_SEND, Ordering::Release);
        g.block_send = false;
        g.block_at_send = None;
        g
    }
}

impl DaliTransport for MockDaliTransport {
    type Error = ();

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, dali2rust_platform::dali::Frame24Error<Self::Error>> {
        let g = self.inner.lock().unwrap();
        let mut g = self.wait_if_blocked(g);
        g.sent_frames24.push(frame);
        g.sent_frame24_min_idle_us.push(min_idle_us);
        note_own_transmission(&mut g);
        if let Some(outcome) = g.frame24_outcomes.pop_front() {
            report_own_frame24(&mut g, outcome);
            note_window_capture(&mut g, outcome, expects_backward);
            return Ok(outcome);
        }
        g.wire.report_own_forward24();
        let banked = g.banks24.hear(frame);
        if !expects_backward {
            return Ok(TransferOutcome::NoAnswer);
        }
        Ok(banked.unwrap_or_else(|| scripted_answer24(&mut g, frame)))
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, dali2rust_platform::dali::Frame32Error<Self::Error>> {
        let g = self.inner.lock().unwrap();
        let mut g = self.wait_if_blocked(g);
        g.sent_frames32.push(frame);
        g.sent_frame32_min_idle_us.push(min_idle_us);
        note_own_transmission(&mut g);
        let scripted = g.frame32_outcomes.pop_front();
        let answered = g.frame32_answers.get(&frame).filter(|_| expects_backward);
        let outcome = scripted
            .or(answered.copied().map(TransferOutcome::Answer))
            .unwrap_or(TransferOutcome::NoAnswer);
        report_own_frame32(&mut g, outcome);
        note_window_capture(&mut g, outcome, expects_backward);
        Ok(outcome)
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        let g = self.inner.lock().unwrap();
        let mut g = self.wait_if_blocked(g);
        if let Some(answer) = g.frame_answers.get(&frame).copied() {
            record_forward_send(&mut g, frame, min_idle_us);
            g.wire.report_own_forward16(frame);
            return Ok(answer
                .filter(|_| expects_backward)
                .map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer));
        }
        if let Some(step) = g.scripted_exchanges.pop_front() {
            return scripted_exchange_outcome(&mut g, frame, expects_backward, min_idle_us, step);
        }
        record_forward_send(&mut g, frame, min_idle_us);
        g.wire.report_own_forward16(frame);
        let dtr0 = g.dtr[0];
        if let Some(outcome) = g.fades.hear(frame, dtr0) {
            return Ok(outcome);
        }
        if !expects_backward {
            return Ok(TransferOutcome::NoAnswer);
        }
        if let Some(v) = g.responses.pop_front() {
            return Ok(TransferOutcome::Answer(v));
        }
        if g.persistent_response.is_some() {
            if let Some(v) = dtr_query_answer(&g, frame) {
                return Ok(TransferOutcome::Answer(v));
            }
        }
        Ok(match g.persistent_response {
            Some(v) => TransferOutcome::Answer(v),
            None => TransferOutcome::NoAnswer,
        })
    }

    fn last_tx_settle_ticks(&self) -> Option<u16> {
        self.inner.lock().unwrap().last_tx_settle_ticks
    }

    fn captures_between_last_two_tx(&self) -> Option<u32> {
        self.inner.lock().unwrap().captures_between_last_two_tx
    }

    fn foreign_activity(&self) -> u32 {
        self.inner.lock().unwrap().foreign_activity
    }

    fn set_observed_frame_sender(&mut self, sender: ObservedFrameSender) {
        self.inner.lock().unwrap().wire.set_sender(sender);
    }

    fn set_answer_inputs(&mut self, inputs: Arc<dali2rust_platform::arbitration::AnswerInputs>) {
        self.inner.lock().unwrap().wire.set_answer_inputs(inputs);
    }

    fn set_bus_unit_identity(&mut self, identity: dali2rust_platform::bus_unit::BusUnitIdentity) {
        self.inner.lock().unwrap().wire.set_identity(&identity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_test_support::UNPACED_SETTLE_US;

    #[test]
    fn mock_transport_send_and_read() {
        let mut transport = MockDaliTransport::new();
        transport.enqueue_response(0x42);

        let resp = transport.exchange_frame_with_settle(0x02FE, true, UNPACED_SETTLE_US).unwrap();
        assert_eq!(transport.sent_frames(), vec![0x02FE]);
        assert_eq!(resp, TransferOutcome::Answer(0x42));
    }

    #[test]
    fn mock_transport_no_response() {
        let mut transport = MockDaliTransport::new();
        assert_eq!(
            transport.exchange_frame_with_settle(0x02FE, true, UNPACED_SETTLE_US).unwrap(),
            TransferOutcome::NoAnswer
        );
    }

    #[test]
    fn a_held_send_names_its_index_while_the_transport_lock_is_taken() {
        let transport = Arc::new(Mutex::new(MockDaliTransport::new()));
        let (unblock, held) = {
            let mock = transport.lock().unwrap();
            mock.block_send_at(1);
            (mock.get_unblock_flag(), mock.held_send())
        };
        let sender = Arc::clone(&transport);
        let worker = std::thread::spawn(move || {
            let mut mock = sender.lock().unwrap();
            mock.exchange_frame_with_settle(0x01FE, false, UNPACED_SETTLE_US).unwrap();
            mock.exchange_frame_with_settle(0x03FE, false, UNPACED_SETTLE_US).unwrap();
        });

        dali2rust_test_support::wait_until(
            || held.load(Ordering::Acquire) == 1,
            Duration::from_secs(2),
        );
        assert!(
            transport.try_lock().is_err(),
            "the held send keeps the transport lock, so only the signal can say where it waits"
        );
        unblock.store(false, Ordering::Release);
        worker.join().unwrap();

        assert_eq!(held.load(Ordering::Acquire), NO_HELD_SEND);
        assert_eq!(transport.lock().unwrap().sent_frames(), vec![0x01FE, 0x03FE]);
    }

    #[test]
    fn mock_transport_queue() {
        let mut transport = MockDaliTransport::new();
        transport.enqueue_response(1);
        transport.enqueue_response(2);
        transport.enqueue_response(3);

        for expected in [TransferOutcome::Answer(1), TransferOutcome::Answer(2), TransferOutcome::Answer(3)] {
            assert_eq!(transport.exchange_frame_with_settle(0x02FE, true, UNPACED_SETTLE_US).unwrap(), expected);
        }
        assert_eq!(
            transport.exchange_frame_with_settle(0x02FE, true, UNPACED_SETTLE_US).unwrap(),
            TransferOutcome::NoAnswer
        );
    }

    #[test]
    fn traffic_an_exchange_saw_counts_between_it_and_the_next_frame() {
        let mut transport = MockDaliTransport::new();
        transport.expect_forward_frame_with_backward_contended(0x0120, None);
        transport.expect_forward_frame(0x0120);
        transport.expect_forward_frame_foreign_in_window(0x0190);
        transport.expect_forward_frame_corrupted_in_window(0x0120);
        transport.expect_forward_frame_corrupted_in_window(0x0190);
        transport.expect_forward_frame(0x0120);

        transport.exchange_frame_with_settle(0x0120, false, UNPACED_SETTLE_US).unwrap();
        transport.exchange_frame_with_settle(0x0120, false, UNPACED_SETTLE_US).unwrap();
        assert_eq!(transport.captures_between_last_two_tx(), Some(1), "contended traffic");
        transport.exchange_frame_with_settle(0x0190, true, UNPACED_SETTLE_US).unwrap();
        transport.exchange_frame_with_settle(0x0120, false, UNPACED_SETTLE_US).unwrap();
        assert_eq!(transport.captures_between_last_two_tx(), Some(1), "a frame in the window");
        transport.exchange_frame_with_settle(0x0190, true, UNPACED_SETTLE_US).unwrap();
        assert_eq!(transport.captures_between_last_two_tx(), Some(1), "a violation nobody awaited");
        transport.exchange_frame_with_settle(0x0120, false, UNPACED_SETTLE_US).unwrap();
        assert_eq!(
            transport.captures_between_last_two_tx(),
            Some(0),
            "the violation the open window took is its answer"
        );

        let frame24 = [0xFF, 0xFE, 0x3D];
        transport.script_frame24_outcome(TransferOutcome::ForeignInWindow);
        transport.exchange_frame24_with_settle(frame24, true, UNPACED_SETTLE_US).unwrap();
        transport.exchange_frame24_with_settle(frame24, false, UNPACED_SETTLE_US).unwrap();
        assert_eq!(transport.captures_between_last_two_tx(), Some(1), "a 24-bit window too");
    }

    #[test]
    fn a_frame_answer_bypasses_the_script_and_outlives_a_clear() {
        let mut transport = MockDaliTransport::new();
        transport.expect_forward_frame_with_backward(0x0190, Some(0x01));
        transport.answer_frame(0xFF9B, Some(0xFF));
        transport.answer_frame(0xFF92, None);
        assert_eq!(transport.exchange_frame_with_settle(0xFF9B, true, UNPACED_SETTLE_US).unwrap(), TransferOutcome::Answer(0xFF));
        assert_eq!(transport.exchange_frame_with_settle(0xFF92, true, UNPACED_SETTLE_US).unwrap(), TransferOutcome::NoAnswer);
        assert_eq!(transport.scripted_exchanges_remaining(), 1, "the script is still waiting");
        assert_eq!(transport.exchange_frame_with_settle(0x0190, true, UNPACED_SETTLE_US).unwrap(), TransferOutcome::Answer(0x01));
        transport.clear();
        assert_eq!(transport.exchange_frame_with_settle(0xFF9B, true, UNPACED_SETTLE_US).unwrap(), TransferOutcome::Answer(0xFF));
        transport.clear_frame_answers();
        assert_eq!(transport.exchange_frame_with_settle(0xFF9B, true, UNPACED_SETTLE_US).unwrap(), TransferOutcome::NoAnswer);
        assert_eq!(transport.sent_frames(), vec![0xFF9B, 0xFF9B]);
    }

    #[test]
    fn an_indefinite_block_after_a_timed_park_takes_no_timeout_from_it() {
        let mut transport = MockDaliTransport::new();
        transport.block_next_send_for(1);
        transport.exchange_frame_with_settle(0x01FE, false, UNPACED_SETTLE_US).unwrap();
        transport.block_next_send();
        assert_eq!(transport.inner.lock().unwrap().block_timeout_ms, INDEFINITE_BLOCK_MS);
    }

    #[test]
    fn mock_transport_clear() {
        let mut transport = MockDaliTransport::new();
        transport.exchange_frame_with_settle(0x1234, false, UNPACED_SETTLE_US).unwrap();
        transport.enqueue_response(0xFF);
        transport.clear();
        assert!(transport.sent_frames().is_empty());
        assert_eq!(
            transport.exchange_frame_with_settle(0x1234, true, UNPACED_SETTLE_US).unwrap(),
            TransferOutcome::NoAnswer
        );
    }
}
