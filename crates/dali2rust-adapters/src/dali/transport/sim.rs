use std::convert::Infallible;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Instant;

use dali2rust_contracts::msg::ButtonIdentity;
use dali2rust_dali_codec::overlap::{overlapping_backward_capture, OverlappingAnswer};
use dali2rust_dali_codec::rx_decode::RxDecode;
use dali2rust_dali_phy::{PHY_TICK_US, TX_HALF_BIT_TICKS};
use dali2rust_domain::dali::db4b::identity_bytes;
use dali2rust_domain::dali::db4b::record::PortMode;
use dali2rust_gear_model::{GearFleet, Rng};
use dali2rust_platform::dali::{
    DaliTransport, DaliWireCounters, ObservedFrameSender, ObservedRawFrameKind, TransferOutcome,
    WireLoadWindow, FORWARD32_HALF_BITS,
};

use super::bus_unit_wire::InjectedWire;

use super::{held_capture_outcome, WIRE_LOAD_WINDOW_TICKS};

use dali2rust_gear_model::device_memory::ButtonSpec;
pub use dali2rust_gear_model::{GearSpec, DEFAULT_RESERVED_SHORT_ADDRESSES};
use dali2rust_gear_model::input_device::{
    DeviceFleet, FeedbackDialect, FeedbackSpec, InputDeviceSpec, InstanceSpec,
};
use dali2rust_gear_model::manual_config::ManualConfigSpec;

const HOST_RNG_SEED: u32 = 0x00C0_FFEE;

const FORWARD16_TICKS: u32 = 38 * TX_HALF_BIT_TICKS;
const FORWARD24_TICKS: u32 = 54 * TX_HALF_BIT_TICKS;
const FORWARD32_TICKS: u32 = FORWARD32_HALF_BITS * TX_HALF_BIT_TICKS;
const BACKWARD8_TICKS: u32 = 22 * TX_HALF_BIT_TICKS;

const ANSWER_SPREAD_NS: u32 = 1_000_000;
const OVERLAP_RNG_SEED: u32 = 0x0124_5EED;
const TICK_NS: u32 = PHY_TICK_US * 1_000;

#[derive(Debug)]
pub struct SimDaliTransport {
    fleet: GearFleet,
    input_fleet: dali2rust_gear_model::input_device::DeviceFleet,
    sent_frames: Vec<u16>,
    sent_frame_min_idle_us: Vec<u32>,
    sent_frame24_min_idle_us: Vec<u32>,
    sent_frame_times: Vec<Instant>,
    wire: InjectedWire,
    wire_counters: Option<Arc<DaliWireCounters>>,
    wire_load: WireLoadWindow,
    born: Instant,
    active_ticks: u32,
    tx_ticks: u32,
    overlap_rng: Rng,
    paced: bool,
}

impl SimDaliTransport {
    pub fn new(specs: Vec<GearSpec>) -> Self {
        Self {
            fleet: GearFleet::new(specs, 0, HOST_RNG_SEED),
            input_fleet: dali2rust_gear_model::input_device::DeviceFleet::new(Vec::new()),
            wire: InjectedWire::default(),
            sent_frames: Vec::new(),
            sent_frame_min_idle_us: Vec::new(),
            sent_frame24_min_idle_us: Vec::new(),
            sent_frame_times: Vec::new(),
            wire_counters: None,
            wire_load: WireLoadWindow::new(WIRE_LOAD_WINDOW_TICKS),
            born: Instant::now(),
            active_ticks: 0,
            tx_ticks: 0,
            overlap_rng: Rng::new(OVERLAP_RNG_SEED),
            paced: true,
        }
    }

    #[must_use]
    pub fn with_demo_input_devices(mut self) -> Self {
        self.input_fleet = demo_input_devices();
        self
    }

    pub fn demo_bus() -> Self {
        Self {
            fleet: GearFleet::demo_bus(),
            input_fleet: demo_input_devices(),
            wire: InjectedWire::default(),
            sent_frames: Vec::new(),
            sent_frame_min_idle_us: Vec::new(),
            sent_frame24_min_idle_us: Vec::new(),
            sent_frame_times: Vec::new(),
            wire_counters: None,
            wire_load: WireLoadWindow::new(WIRE_LOAD_WINDOW_TICKS),
            born: Instant::now(),
            active_ticks: 0,
            tx_ticks: 0,
            overlap_rng: Rng::new(OVERLAP_RNG_SEED),
            paced: true,
        }
    }

    #[must_use]
    pub fn unpaced(mut self) -> Self {
        self.paced = false;
        self
    }

    pub fn input_fleet_mut(&mut self) -> &mut dali2rust_gear_model::input_device::DeviceFleet {
        &mut self.input_fleet
    }

    pub fn fleet(&self) -> &GearFleet {
        &self.fleet
    }

    pub fn fleet_mut(&mut self) -> &mut GearFleet {
        &mut self.fleet
    }

    pub fn sent_frames(&self) -> Vec<u16> {
        self.sent_frames.clone()
    }

    pub fn sent_frame_settle_us(&self) -> Vec<u32> {
        self.sent_frame_min_idle_us.clone()
    }

    pub fn sent_frame24_settle_us(&self) -> Vec<u32> {
        self.sent_frame24_min_idle_us.clone()
    }

    pub fn forward_frame_gap_ms(&self, a: usize, b: usize) -> Option<u128> {
        let first = self.sent_frame_times.get(a)?;
        let second = self.sent_frame_times.get(b)?;
        Some(second.saturating_duration_since(*first).as_millis())
    }

    pub fn inject_observed_frame(&mut self, bytes: [u8; 3], kind: ObservedRawFrameKind) -> bool {
        let ticks = match kind {
            ObservedRawFrameKind::Forward16 => FORWARD16_TICKS,
            ObservedRawFrameKind::Forward24 => FORWARD24_TICKS,
            ObservedRawFrameKind::Forward32 => FORWARD32_TICKS,
            ObservedRawFrameKind::Backward8 => BACKWARD8_TICKS,
        };
        self.charge_foreign_wire(ticks);
        self.wire.inject(bytes, kind)
    }

    pub fn inject_forward32(&mut self, bytes: [u8; 4]) -> bool {
        self.charge_foreign_wire(FORWARD32_TICKS);
        self.wire.inject_forward32(bytes)
    }

    pub fn inject_foreign_frame(&mut self, frame: u16) -> bool {
        let bytes = [(frame >> 8) as u8, (frame & 0xFF) as u8, 0];
        self.inject_observed_frame(bytes, ObservedRawFrameKind::Forward16)
    }

    pub fn press_button(&mut self, device: usize, instance: usize, pressed: bool) -> usize {
        let frames = self.input_fleet.button_edge(device, instance, pressed);
        self.inject_all(&frames)
    }

    pub fn occupancy_transition(
        &mut self,
        device: usize,
        instance: usize,
        input_value: u8,
        event_info: u16,
    ) -> usize {
        let frames = self
            .input_fleet
            .occupancy_transition(device, instance, input_value, event_info);
        self.inject_all(&frames)
    }

    fn inject_all(&mut self, frames: &[[u8; 3]]) -> usize {
        frames
            .iter()
            .filter(|bytes| self.inject_observed_frame(**bytes, ObservedRawFrameKind::Forward24))
            .count()
    }

    fn charge_foreign_wire(&mut self, ticks: u32) {
        self.active_ticks = self.active_ticks.wrapping_add(ticks);
        self.publish_wire();
    }

    fn record_and_exchange(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> TransferOutcome {
        self.sent_frames.push(frame);
        self.sent_frame_min_idle_us.push(min_idle_us);
        self.sent_frame_times.push(Instant::now());
        self.wire.note_own_forward();
        self.wire.report_own_forward16(frame);
        self.input_fleet.hear_another_length();
        self.fleet.advance_to_ms(elapsed_ms(self.born));
        let outcome = self.fleet.exchange(frame, expects_backward);
        let outcome = self.merged_on_the_wire(outcome);
        self.charge_wire(FORWARD16_TICKS, &outcome);
        outcome
    }

    fn merged_on_the_wire(&mut self, outcome: TransferOutcome) -> TransferOutcome {
        let values = self.fleet.last_answers().to_vec();
        if outcome != TransferOutcome::CorruptedInWindow || values.len() < 2 {
            return outcome;
        }
        let answers: Vec<OverlappingAnswer> = values
            .iter()
            .enumerate()
            .map(|(index, &value)| OverlappingAnswer {
                value,
                start_ns: if index == 0 { 0 } else { self.answer_offset_ns() },
            })
            .collect();
        let phase = u64::from(self.overlap_rng.next_u32() % TICK_NS);
        let event = overlapping_backward_capture(&answers, phase);
        event.decode_backward_byte().map_or_else(
            || held_capture_outcome(event.longest_dominant_run_ticks()),
            TransferOutcome::Answer,
        )
    }

    fn answer_offset_ns(&mut self) -> u64 {
        u64::from(self.overlap_rng.next_u32() % ANSWER_SPREAD_NS)
    }

    fn charge_wire(&mut self, forward_ticks: u32, outcome: &TransferOutcome) {
        let answered = matches!(outcome, TransferOutcome::Answer(_));
        let ticks = forward_ticks + if answered { BACKWARD8_TICKS } else { 0 };
        self.active_ticks = self.active_ticks.wrapping_add(ticks);
        self.tx_ticks = self.tx_ticks.wrapping_add(forward_ticks);
        self.publish_wire();
    }

    fn publish_wire(&mut self) {
        let Some(w) = self.wire_counters.as_ref() else {
            return;
        };
        let total = elapsed_ticks(self.born);
        w.wire_ticks_total.store(total, Relaxed);
        w.wire_ticks_active.store(self.active_ticks, Relaxed);
        w.wire_ticks_tx.store(self.tx_ticks, Relaxed);
        if let Some(load) = self
            .wire_load
            .sample(total, self.active_ticks, self.tx_ticks)
        {
            w.load_permille.store(u32::from(load.permille), Relaxed);
            w.load_own_permille
                .store(u32::from(load.own_permille), Relaxed);
        }
    }
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn elapsed_ticks(since: Instant) -> u32 {
    (since.elapsed().as_micros() / u128::from(PHY_TICK_US)) as u32
}

fn demo_input_devices() -> dali2rust_gear_model::input_device::DeviceFleet {
    let button = |dialect| InstanceSpec {
        instance_type: 1,
        feedback: Some(FeedbackSpec {
            dialect,
            capability: 0x07,
            colour_capability: 0x1F,
        }),
    };
    let mut fleet = DeviceFleet::new(vec![
        InputDeviceSpec {
            short_address: Some(0),
            random_address: 0x0A11CE,
            application_controller: false,
            manual_config: None,
            button: None,
            instances: (0..8).map(|_| button(FeedbackDialect::DiiaCorrected)).collect(),
        },
        InputDeviceSpec {
            short_address: Some(1),
            random_address: 0x0B0B00,
            application_controller: true,
            manual_config: Some(SWITCH_LOCAL_CONTROL),
            button: None,
            instances: (0..4).map(|_| button(FeedbackDialect::Ed1)).collect(),
        },
        demo_db4b(),
    ]);
    fleet.set_application_active(SWITCH_WITH_CONTROLLER, false);
    fleet.set_application_active(DB4B, false);
    for (device, instances) in [(0usize, 8usize), (SWITCH_WITH_CONTROLLER, 4), (DB4B, DB4B_KEYS)] {
        for instance in 0..instances {
            fleet.commission_instance(device, instance, EVENT_SCHEME_DEVICE_INSTANCE,
                                      EVENT_FILTER_BUTTON_EDGES);
        }
    }
    fleet
}

fn demo_db4b() -> InputDeviceSpec {
    let identity = ButtonIdentity {
        gtin: Some([0x04, 0x65, 0x2A, 0x10, 0x20, 0x30]),
        firmware: Some([1, 0]),
        serial: [0xDB, 0x4B, 0x42, 0x7A, 0x90, 0x13, 0x5C, 0xE8],
        hardware: Some([4, 1]),
    };
    InputDeviceSpec {
        short_address: Some(2),
        random_address: 0x0DB4B0,
        application_controller: true,
        manual_config: None,
        button: Some(ButtonSpec {
            identity: identity_bytes(&identity),
            port_mode: PortMode::FourKeys,
            generation: 1,
        }),
        instances: vec![InstanceSpec { instance_type: 1, feedback: None }; DB4B_KEYS],
    }
}

const DB4B: usize = 2;
const DB4B_KEYS: usize = 4;
const SWITCH_WITH_CONTROLLER: usize = 1;
// IEC 62386-333 Table 5, Table 6
const SWITCH_LOCAL_CONTROL: ManualConfigSpec =
    ManualConfigSpec { device: 0x10, instance_103: 0x10, instance_3xx: 0x01, feature: 0x00 };
const EVENT_SCHEME_DEVICE_INSTANCE: u8 = 2;
const EVENT_FILTER_BUTTON_EDGES: u8 = 0x03;

impl DaliTransport for SimDaliTransport {
    type Error = Infallible;

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<
        dali2rust_platform::dali::TransferOutcome,
        dali2rust_platform::dali::Frame24Error<Self::Error>,
    > {
        self.sent_frame24_min_idle_us.push(min_idle_us);
        self.wire.note_own_forward();
        self.wire.report_own_forward24();
        let outcome = self.input_fleet.exchange24(frame, expects_backward);
        self.charge_wire(FORWARD24_TICKS, &outcome);
        Ok(outcome)
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame32_with_settle(
        &mut self,
        frame: [u8; 4],
        expects_backward: bool,
        _min_idle_us: u32,
    ) -> Result<TransferOutcome, dali2rust_platform::dali::Frame32Error<Self::Error>> {
        self.wire.note_own_forward();
        self.wire.report_own_forward32();
        let outcome = self.input_fleet.exchange32(frame);
        self.charge_wire(FORWARD32_TICKS, &outcome);
        Ok(if expects_backward { outcome } else { TransferOutcome::NoAnswer })
    }

    fn honours_settle(&self) -> bool {
        !self.paced
    }

    fn supports_frame32(&self) -> bool {
        true
    }

    fn set_wire_counters(&mut self, sink: Arc<DaliWireCounters>) {
        self.wire_counters = Some(sink);
    }

    fn set_observed_frame_sender(&mut self, sender: ObservedFrameSender) {
        self.wire.set_sender(sender);
    }

    fn set_answer_inputs(&mut self, inputs: Arc<dali2rust_platform::arbitration::AnswerInputs>) {
        self.wire.set_answer_inputs(inputs);
    }

    fn set_bus_unit_identity(&mut self, identity: dali2rust_platform::bus_unit::BusUnitIdentity) {
        self.wire.set_identity(&identity);
    }

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        Ok(self.record_and_exchange(frame, expects_backward, min_idle_us))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_test_support::UNPACED_SETTLE_US;

    #[test]
    fn a_button_press_reaches_the_observed_channel() {
        let mut sim = SimDaliTransport::demo_bus();
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        sim.set_observed_frame_sender(tx);

        let sent = sim.press_button(0, 3, true);

        assert_eq!(sent, 1, "the demo panel's button instance emits one event");
        let Ok(dali2rust_platform::dali::ObservedItem::Frame(frame)) = rx.try_recv() else {
            panic!("the event reaches the translator as a frame");
        };
        assert_eq!(frame.kind, ObservedRawFrameKind::Forward24);
        assert_ne!(frame.bytes, [0, 0, 0, 0]);
        assert_eq!(sim.press_button(0, 3, false), 1, "and so does the release");
    }

    #[test]
    fn an_injection_with_no_listener_says_so() {
        let mut sim = SimDaliTransport::demo_bus();

        assert!(!sim.inject_foreign_frame(0xFE80));
        assert_eq!(sim.press_button(0, 0, true), 0);
    }

    #[test]
    fn foreign_traffic_is_active_wire_but_not_our_own() {
        let mut sim = SimDaliTransport::demo_bus();
        let counters = Arc::new(DaliWireCounters::default());
        sim.set_wire_counters(Arc::clone(&counters));
        let (tx, _rx) = std::sync::mpsc::sync_channel(8);
        sim.set_observed_frame_sender(tx);

        assert!(sim.inject_foreign_frame(0xFE80));

        assert_eq!(counters.wire_ticks_active.load(Relaxed), FORWARD16_TICKS);
        assert_eq!(counters.wire_ticks_tx.load(Relaxed), 0,
                   "another master's frame must never count as ours");
    }

    #[test]
    fn both_host_transports_report_a_thirty_two_bit_frame_of_ours_as_our_own() {
        fn reported<T: DaliTransport>(mut transport: T) -> Option<dali2rust_platform::dali::ObservedItem> {
            let (tx, rx) = std::sync::mpsc::sync_channel(8);
            transport.set_observed_frame_sender(tx);
            drop(transport.exchange_frame32_with_settle([0xBD, 1, 2, 3], false, UNPACED_SETTLE_US));
            rx.try_recv().ok()
        }
        let ours = Some(dali2rust_platform::dali::ObservedItem::OwnForward32);
        assert_eq!(reported(SimDaliTransport::demo_bus()), ours);
        assert_eq!(reported(super::super::mock::MockDaliTransport::new()), ours);
    }

    #[test]
    fn an_answer_nobody_listens_for_is_not_heard() {
        const START: [u8; 4] = [0x05, 0xFB, 0x00, 0x00];
        for (expects_backward, heard) in [(true, TransferOutcome::Answer(0xFF)), (false, TransferOutcome::NoAnswer)] {
            let mut sim = SimDaliTransport::demo_bus();
            let _ = sim.exchange_frame32_with_settle(START, false, UNPACED_SETTLE_US);
            let second = sim.exchange_frame32_with_settle(START, expects_backward, UNPACED_SETTLE_US);
            assert_eq!(second.expect("the simulator carries 32-bit frames"), heard);
        }
    }

    #[test]
    fn a_foreign_thirty_two_bit_frame_charges_its_own_length() {
        let mut sim = SimDaliTransport::demo_bus();
        let counters = Arc::new(DaliWireCounters::default());
        sim.set_wire_counters(Arc::clone(&counters));
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        sim.set_observed_frame_sender(tx);

        assert!(sim.inject_forward32([0xBD, 1, 2, 3]));

        let wire_length = dali2rust_dali_codec::codec::encode_forward32_raw([0xBD, 1, 2, 3]).length;
        assert_eq!(counters.wire_ticks_active.load(Relaxed), u32::from(wire_length) * TX_HALF_BIT_TICKS);
        let Ok(dali2rust_platform::dali::ObservedItem::Frame(frame)) = rx.try_recv() else {
            panic!("the frame reaches the translator");
        };
        assert_eq!((frame.kind, frame.bytes), (ObservedRawFrameKind::Forward32, [0xBD, 1, 2, 3]));
    }

    #[test]
    fn two_gear_at_one_address_sometimes_read_as_one_clean_answer() {
        const LEVELS: [u8; 2] = [0x00, 0x80];
        const QUERY_ACTUAL_LEVEL_SA3: u16 = 0x07A0;
        const ASKS: usize = 200;
        let mut sim = SimDaliTransport::new(vec![
            GearSpec::dt6(Some(3), 0x00_0100),
            GearSpec::dt6(Some(3), 0x00_0200),
        ]);
        for (gear, level) in sim.fleet.gears_mut().iter_mut().zip(LEVELS) {
            gear.level = level;
        }
        let outcomes: Vec<TransferOutcome> =
            (0..ASKS).map(|_| match sim.exchange_frame_with_settle(QUERY_ACTUAL_LEVEL_SA3, true, UNPACED_SETTLE_US) {
                Ok(outcome) => outcome,
                Err(never) => match never {},
            }).collect();
        let clean = outcomes
            .iter()
            .filter(|o| matches!(o, TransferOutcome::Answer(_)))
            .count();
        assert!(
            clean > 0 && clean < ASKS,
            "answers up to 1 ms apart merge on the wire: some read clean, some violate \
             (09 §Reading answers); got {clean} clean of {ASKS}"
        );
        assert!(
            outcomes.iter().all(|o| matches!(
                o,
                TransferOutcome::Answer(_) | TransferOutcome::CorruptedInWindow
            )),
            "a merge is an answer or a violation, never silence"
        );
    }

    #[test]
    fn exchanges_charge_the_simulated_wire() {
        let mut sim = SimDaliTransport::demo_bus();
        let counters = Arc::new(DaliWireCounters::default());
        sim.set_wire_counters(Arc::clone(&counters));

        let _ = sim.exchange_frame_with_settle(0xFE80, false, UNPACED_SETTLE_US);
        assert_eq!(counters.wire_ticks_tx.load(Relaxed), FORWARD16_TICKS);
        assert_eq!(counters.wire_ticks_active.load(Relaxed), FORWARD16_TICKS);

        let outcome = sim.exchange_frame_with_settle(0x0190, true, UNPACED_SETTLE_US);
        assert!(matches!(outcome, Ok(TransferOutcome::Answer(_))), "{outcome:?}");
        assert_eq!(counters.wire_ticks_tx.load(Relaxed), 2 * FORWARD16_TICKS);
        assert_eq!(
            counters.wire_ticks_active.load(Relaxed),
            2 * FORWARD16_TICKS + BACKWARD8_TICKS
        );

        let _ = sim.exchange_frame24_with_settle([0xFF, 0xFE, 0x00], false, UNPACED_SETTLE_US);
        assert_eq!(
            counters.wire_ticks_tx.load(Relaxed),
            2 * FORWARD16_TICKS + FORWARD24_TICKS
        );

        let _ = sim.exchange_frame32_with_settle([0xBF, 0xFB, 0x07, 0x00], true, UNPACED_SETTLE_US);
        assert_eq!(
            counters.wire_ticks_tx.load(Relaxed),
            2 * FORWARD16_TICKS + FORWARD24_TICKS + FORWARD32_TICKS
        );
    }
}
