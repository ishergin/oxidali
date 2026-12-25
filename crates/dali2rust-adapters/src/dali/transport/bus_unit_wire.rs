use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dali2rust_dali_codec::rx_decode::SniffedFrame;
use dali2rust_dali_phy::{AnswerTableCell, PHY_TICK_US};
use dali2rust_domain::dali::dev103::bus_unit::{Device103Unit, TestFrame, UnitFrame};
use dali2rust_domain::dali::dev103::event::{decode_event, is_sensor, InputEvent};
use dali2rust_domain::dali::dev103::frame::ForwardFrame24;
use dali2rust_platform::answer_table::AnswerTableImage;
use dali2rust_platform::arbitration::AnswerInputs;
use dali2rust_platform::bus_unit::{
    BusUnitEvidence, BusUnitIdentification, BusUnitIdentity, BusUnitNvm, BusUnitQuiescence, PowerNotice,
};
use dali2rust_platform::dali::{
    send_observed, ObservedBytes, ObservedFrameSender, ObservedItem, ObservedRawFrame, ObservedRawFrameKind,
};

use super::MICROS_PER_MILLI;

pub const BUS_UNIT_RESEND_MS: u32 = 1_000;
pub const HARDWARE_VERSION: [u8; 2] = [1, 0];
const MAC_AT: usize = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnitReports {
    pub nvm: Option<BusUnitEvidence>,
    pub quiescence: Option<BusUnitQuiescence>,
    pub identification: Option<BusUnitIdentification>,
    pub test_frame: Option<TestFrame>,
    pub power_notification: Option<PowerNotice>,
}

impl UnitReports {
    pub fn items(self) -> impl Iterator<Item = ObservedItem> {
        let nvm = self.nvm.into_iter().map(ObservedItem::BusUnit);
        let quiescence = self.quiescence.into_iter().map(ObservedItem::BusUnitQuiescence);
        let identification = self.identification.into_iter().map(ObservedItem::BusUnitIdentification);
        let test_frame =
            self.test_frame.into_iter().map(|t| ObservedItem::BusUnitTestFrame { data: t.data, dtr: t.dtr });
        let power_notification =
            self.power_notification.into_iter().map(ObservedItem::BusUnitPowerNotification);
        nvm.chain(quiescence).chain(identification).chain(test_frame).chain(power_notification)
    }
}

#[derive(Debug, Default)]
struct DeadlineReport {
    sequence: u32,
    unacknowledged: bool,
    reported_at_ms: u32,
}

impl DeadlineReport {
    fn report(&mut self, at_ms: u32) -> u32 {
        self.sequence = self.sequence.wrapping_add(1);
        self.unacknowledged = true;
        self.reported_at_ms = at_ms;
        self.sequence
    }

    fn due_again(&mut self, now_ms: u32) -> Option<u32> {
        let resend = self.unacknowledged && due(self.reported_at_ms, now_ms);
        resend.then(|| {
            self.reported_at_ms = now_ms;
            self.sequence
        })
    }

    fn acknowledged(&mut self, sequence: u32) {
        if sequence == self.sequence {
            self.unacknowledged = false;
        }
    }
}

#[derive(Debug)]
pub struct BusUnitWire {
    unit: Device103Unit,
    adopted: Option<BusUnitNvm>,
    unacknowledged: Option<BusUnitEvidence>,
    reported_at_ms: u32,
    quiescence: DeadlineReport,
    identification: DeadlineReport,
    entropy: fn() -> u32,
}

impl BusUnitWire {
    #[must_use]
    pub fn new(identity: &BusUnitIdentity, entropy: fn() -> u32) -> Self {
        Self {
            unit: Device103Unit::new(identity),
            adopted: None,
            unacknowledged: None,
            reported_at_ms: 0,
            quiescence: DeadlineReport::default(),
            identification: DeadlineReport::default(),
            entropy,
        }
    }

    // IEC 62386-103 §9.2.3
    pub fn observe(&mut self, frame: UnitFrame, at_ms: u32) -> UnitReports {
        let entropy = self.entropy;
        let effects = self.unit.feed(frame, at_ms, &mut || entropy());
        UnitReports {
            nvm: if effects.nvm_changed { self.report_nvm(at_ms) } else { None },
            quiescence: effects.quiescent.map(|_| self.report_quiescence(at_ms)),
            identification: effects.identify.map(|_| self.report_identification(at_ms)),
            test_frame: effects.test_frame,
            power_notification: effects.power_notification,
        }
    }

    pub fn poll(&mut self, adopt: Option<&AnswerInputs>, now_ms: u32) -> UnitReports {
        if let Some(inputs) = adopt {
            self.hydrate(inputs);
        }
        let entropy = self.entropy;
        let effects = self.unit.tick(now_ms, &mut || entropy());
        let lapsed = effects.quiescent.is_some();
        let stopped = effects.identify.is_some();
        UnitReports {
            nvm: self.resend_nvm(now_ms),
            quiescence: if lapsed { Some(self.report_quiescence(now_ms)) } else { self.resend_quiescence(now_ms) },
            identification: if stopped {
                Some(self.report_identification(now_ms))
            } else {
                self.resend_identification(now_ms)
            },
            test_frame: effects.test_frame,
            power_notification: effects.power_notification,
        }
    }

    fn report_nvm(&mut self, at_ms: u32) -> Option<BusUnitEvidence> {
        self.unacknowledged = self.evidence();
        self.reported_at_ms = at_ms;
        self.unacknowledged
    }

    fn resend_nvm(&mut self, now_ms: u32) -> Option<BusUnitEvidence> {
        let resend = self.unacknowledged.filter(|_| due(self.reported_at_ms, now_ms))?;
        self.reported_at_ms = now_ms;
        Some(resend)
    }

    // IEC 62386-103 §9.9.3
    fn report_quiescence(&mut self, at_ms: u32) -> BusUnitQuiescence {
        let sequence = self.quiescence.report(at_ms);
        BusUnitQuiescence { sequence, remaining_ms: self.unit.quiescent_remaining_ms(at_ms) }
    }

    fn resend_quiescence(&mut self, now_ms: u32) -> Option<BusUnitQuiescence> {
        let sequence = self.quiescence.due_again(now_ms)?;
        Some(BusUnitQuiescence { sequence, remaining_ms: self.unit.quiescent_remaining_ms(now_ms) })
    }

    // IEC 62386-103 §9.14.3
    fn report_identification(&mut self, at_ms: u32) -> BusUnitIdentification {
        let sequence = self.identification.report(at_ms);
        BusUnitIdentification { sequence, remaining_ms: self.unit.identify_remaining_ms(at_ms) }
    }

    fn resend_identification(&mut self, now_ms: u32) -> Option<BusUnitIdentification> {
        let sequence = self.identification.due_again(now_ms)?;
        Some(BusUnitIdentification { sequence, remaining_ms: self.unit.identify_remaining_ms(now_ms) })
    }

    pub fn lost_capture(&mut self) {
        self.unit.lost_capture();
    }

    #[must_use]
    pub fn answer_table(&self) -> Option<AnswerTableImage> {
        self.unit.is_hydrated().then(|| self.unit.answer_table())
    }

    fn hydrate(&mut self, inputs: &AnswerInputs) {
        let Ok(Some(snapshot)) = inputs.try_bus_unit() else {
            return;
        };
        if snapshot.acknowledged_wire_sequence == self.unit.wire_sequence() {
            self.unacknowledged = None;
        }
        self.quiescence.acknowledged(snapshot.acknowledged_quiescence);
        self.identification.acknowledged(snapshot.acknowledged_identification);
        if self.unit.hydrate(&snapshot) {
            self.adopted = Some(self.unit.nvm());
        }
    }

    fn evidence(&self) -> Option<BusUnitEvidence> {
        Some(BusUnitEvidence {
            adopted: self.adopted?,
            adopted_revision: self.unit.adopted_revision()?,
            observed: self.unit.nvm(),
            wire_sequence: self.unit.wire_sequence(),
        })
    }
}

const fn due(reported_at_ms: u32, now_ms: u32) -> bool {
    let elapsed = now_ms.wrapping_sub(reported_at_ms);
    elapsed >= BUS_UNIT_RESEND_MS && elapsed < u32::MAX / 2
}

// IEC 62386-103 Table 18
#[must_use]
pub fn controller_identity(version: &str, hardware_address: Option<[u8; 6]>) -> BusUnitIdentity {
    let mut parts = version.split(['.', '+']).map(|part| part.parse::<u8>().unwrap_or(0));
    let firmware_version = [parts.next().unwrap_or(0), parts.next().unwrap_or(0)];
    let mut identification_number = [0; 8];
    if let Some(mac) = hardware_address {
        identification_number[MAC_AT..].copy_from_slice(&mac);
    }
    BusUnitIdentity { firmware_version, hardware_version: HARDWARE_VERSION, identification_number }
}

fn is_a_reading(frame: UnitFrame, inputs: Option<&AnswerInputs>) -> bool {
    let UnitFrame::Forward24(bytes) = frame else {
        return false;
    };
    let Some(InputEvent::Instance { source, .. }) = decode_event(ForwardFrame24::from_bytes(bytes)) else {
        return false;
    };
    let known = || inputs?.is_sensor(source.short_address?, source.instance_number?).then_some(());
    source.instance_type.map_or_else(|| known().is_some(), is_sensor)
}

#[must_use]
pub const fn unit_frame(kind: ObservedRawFrameKind, [first, second, third, _]: ObservedBytes) -> UnitFrame {
    match kind {
        ObservedRawFrameKind::Forward24 => UnitFrame::Forward24([first, second, third]),
        ObservedRawFrameKind::Forward16
        | ObservedRawFrameKind::Forward32
        | ObservedRawFrameKind::Backward8 => UnitFrame::Other,
    }
}

#[must_use]
pub const fn sniffed_unit_frame(frame: SniffedFrame) -> UnitFrame {
    match frame {
        SniffedFrame::Forward24(bytes) => UnitFrame::Forward24(bytes),
        SniffedFrame::Forward16(_)
        | SniffedFrame::Forward32(_)
        | SniffedFrame::Backward8(_)
        | SniffedFrame::UnsupportedLength(_)
        | SniffedFrame::DecodeFailed => UnitFrame::Other,
    }
}

pub fn host_entropy() -> u32 {
    let hash = RandomState::new().hash_one(0u8);
    u32::try_from(hash & u64::from(u32::MAX)).unwrap_or_default()
}

#[derive(Debug, Default)]
pub struct TickClock {
    last_tick: Option<u32>,
    micros: u32,
    millis: u32,
}

impl TickClock {
    pub fn at(&mut self, tick: u32) -> u32 {
        let Some(last) = self.last_tick else {
            self.last_tick = Some(tick);
            return self.millis;
        };
        let elapsed = tick.wrapping_sub(last);
        if elapsed > u32::MAX / 2 {
            return self.millis;
        }
        self.last_tick = Some(tick);
        let micros = u64::from(self.micros) + u64::from(elapsed) * u64::from(PHY_TICK_US);
        let whole = micros / u64::from(MICROS_PER_MILLI);
        self.millis = self.millis.wrapping_add(u32::try_from(whole & u64::from(u32::MAX)).unwrap_or_default());
        self.micros = u32::try_from(micros % u64::from(MICROS_PER_MILLI)).unwrap_or_default();
        self.millis
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    pub after_gap: bool,
    pub epoch: u8,
    pub forward_length: bool,
    pub frame: Option<UnitFrame>,
    pub at_ms: u32,
}

#[derive(Debug, Default)]
pub struct UnitTap {
    wire: Option<BusUnitWire>,
    last_epoch: Option<u8>,
}

impl UnitTap {
    pub fn attach(&mut self, identity: Option<&BusUnitIdentity>, entropy: fn() -> u32) {
        if let (None, Some(identity)) = (&self.wire, identity) {
            self.wire = Some(BusUnitWire::new(identity, entropy));
        }
    }

    pub fn hears_passive(&mut self, at_ms: u32) -> bool {
        self.wire.as_mut().is_some_and(|wire| !wire.unit.leads_at(at_ms))
    }

    // IEC 62386-101 §9.3
    pub fn on_capture(&mut self, capture: Capture, inputs: Option<&AnswerInputs>) -> UnitReports {
        let ours_between = self.ours_between(&capture);
        let Some(wire) = self.wire.as_mut() else {
            return UnitReports::default();
        };
        if capture.after_gap {
            wire.lost_capture();
        }
        if ours_between {
            wire.observe(UnitFrame::Other, capture.at_ms);
        }
        let heard = capture.frame.map(|frame| if is_a_reading(frame, inputs) { UnitFrame::Other } else { frame });
        heard.map_or_else(UnitReports::default, |frame| wire.observe(frame, capture.at_ms))
    }

    pub fn on_poll(
        &mut self,
        inputs: Option<&AnswerInputs>,
        now_ms: u32,
        caught_up: bool,
    ) -> (UnitReports, Option<AnswerTableImage>) {
        let Some(wire) = self.wire.as_mut() else {
            return (UnitReports::default(), None);
        };
        let resend = wire.poll(inputs.filter(|_| caught_up), now_ms);
        (resend, wire.answer_table())
    }

    fn ours_between(&mut self, capture: &Capture) -> bool {
        let ours = frames_of_ours_between(self.last_epoch, capture.epoch, capture.forward_length);
        self.last_epoch = Some(capture.epoch);
        ours != 0
    }
}

#[must_use]
pub fn frames_of_ours_between(last_epoch: Option<u8>, epoch: u8, forward_length: bool) -> u8 {
    last_epoch.map_or(0, |last| epoch.wrapping_sub(last).wrapping_sub(u8::from(forward_length)))
}

#[derive(Debug, Default)]
struct InjectedState {
    tx: Option<ObservedFrameSender>,
    lost: AtomicBool,
    inputs: Option<Arc<AnswerInputs>>,
    tap: UnitTap,
    epoch: u8,
}

impl InjectedState {
    fn poll(&mut self, at_ms: u32) -> Option<AnswerTableImage> {
        let (reports, table) = self.tap.on_poll(self.inputs.as_deref(), at_ms, true);
        self.send(reports);
        table
    }

    fn answer(&mut self, frame: [u8; 3], at_ms: u32) -> Option<u8> {
        let table = self.poll(at_ms)?;
        let cell = AnswerTableCell::new();
        cell.publish(&table, 0, 0);
        cell.set_lease_for_ms(0, self.inputs.as_ref()?.lease_remaining_ms(at_ms));
        cell.answer(frame, 0, 0)
    }

    fn hear(&mut self, capture: Capture) -> UnitReports {
        self.tap.on_capture(capture, self.inputs.as_deref())
    }

    fn send(&self, reports: UnitReports) {
        let Some(tx) = self.tx.as_ref() else {
            return;
        };
        for item in reports.items() {
            let _ = tx.try_send(item);
        }
    }
}

#[derive(Debug, Default)]
pub struct InjectedWire {
    state: Arc<Mutex<InjectedState>>,
    #[cfg(not(target_os = "espidf"))]
    pump: Option<std::sync::mpsc::Sender<()>>,
}

impl InjectedWire {
    pub fn set_sender(&mut self, tx: ObservedFrameSender) {
        self.state().tx = Some(tx);
    }

    pub fn set_answer_inputs(&mut self, inputs: Arc<AnswerInputs>) {
        self.state().inputs = Some(inputs);
    }

    // IEC 62386-103 §9.12.2
    pub fn set_identity(&mut self, identity: &BusUnitIdentity) {
        self.state().tap.attach(Some(identity), host_entropy);
        #[cfg(not(target_os = "espidf"))]
        if self.pump.is_none() {
            self.pump = Some(host_pump::start(Arc::clone(&self.state)));
        }
    }

    pub fn note_own_forward(&mut self) {
        let mut state = self.state();
        state.epoch = state.epoch.wrapping_add(1);
    }

    pub fn report_own_forward16(&mut self, frame: u16) {
        self.report(ObservedItem::OwnForward16(frame.to_be_bytes()));
    }

    pub fn report_own_forward24(&mut self) {
        self.report(ObservedItem::OwnForward24);
    }

    pub fn report_own_forward32(&mut self) {
        self.report(ObservedItem::OwnForward32);
    }

    pub fn report_unseen(&mut self) -> bool {
        self.report(ObservedItem::FrameUnseen)
    }

    fn report(&mut self, item: ObservedItem) -> bool {
        let state = self.state();
        state.tx.as_ref().is_some_and(|tx| send_observed(tx, &state.lost, item))
    }

    #[must_use]
    pub fn answer(&mut self, frame: [u8; 3]) -> Option<u8> {
        self.state().answer(frame, dali2rust_bsp::monotonic_clock::observation_stamp_ms())
    }

    pub fn inject(&mut self, [first, second, third]: [u8; 3], kind: ObservedRawFrameKind) -> bool {
        self.inject_bytes([first, second, third, 0], kind)
    }

    pub fn inject_forward32(&mut self, bytes: [u8; 4]) -> bool {
        self.inject_bytes(bytes, ObservedRawFrameKind::Forward32)
    }

    fn inject_bytes(&mut self, bytes: ObservedBytes, kind: ObservedRawFrameKind) -> bool {
        let mut state = self.state();
        let Some(tx) = state.tx.clone() else {
            return false;
        };
        let at_ms = dali2rust_bsp::monotonic_clock::observation_stamp_ms();
        let _ = state.poll(at_ms);
        let frame = ObservedRawFrame {
            bytes,
            kind,
            observed_at_ms: dali2rust_bsp::unix_clock::unix_wall_clock_millis(),
            observed_at_mono_ms: at_ms,
            heard_passive: state.tap.hears_passive(at_ms),
        };
        let sent = send_observed(&tx, &state.lost, ObservedItem::Frame(frame));
        let forward_length = !matches!(kind, ObservedRawFrameKind::Backward8);
        if forward_length {
            state.epoch = state.epoch.wrapping_add(1);
        }
        let frame = Some(unit_frame(kind, bytes));
        let capture = Capture { after_gap: false, epoch: state.epoch, forward_length, frame, at_ms };
        let observed = state.hear(capture);
        state.send(observed);
        sent
    }

    fn state(&self) -> MutexGuard<'_, InjectedState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(not(target_os = "espidf"))]
mod host_pump {
    use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::Duration;

    use super::InjectedState;

    const HOST_POLL: Duration = Duration::from_millis(10);

    pub(super) fn start(state: Arc<Mutex<InjectedState>>) -> Sender<()> {
        let (stop, stopped) = channel();
        std::thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(HOST_POLL) {
                let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = state.poll(dali2rust_bsp::monotonic_clock::observation_stamp_ms());
            }
        });
        stop
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    use dali2rust_domain::dali::dev103::bus_unit::{
        FACTORY_NVM, IDENTIFY_MS, POWER_NOTIFICATION_EARLIEST_MS, POWER_NOTIFICATION_LATEST_MS,
        QUIESCENT_MS,
    };
    use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, Special103Command};
    use dali2rust_platform::bus_unit::BusUnitSnapshot;
    use dali2rust_platform::dali::DaliTransport;
    use dali2rust_test_support::UNPACED_SETTLE_US;

    use super::super::mock::MockDaliTransport;
    use super::super::sim::SimDaliTransport;
    use super::*;

    const IDENTITY: BusUnitIdentity = BusUnitIdentity {
        firmware_version: [1, 4],
        hardware_version: HARDWARE_VERSION,
        identification_number: [0, 0, 0x30, 0xED, 0xA0, 0x12, 0x34, 0x56],
    };
    const START_MS: u32 = 1_000;
    const PAIR_GAP_MS: u32 = 20;
    const OPERATOR_SHORT: u8 = 7;
    const WIRE_SHORT: u8 = 5;
    const ADOPTED_REVISION: u32 = 3;
    const RESEND_WAIT_FACTOR: u64 = 3;
    const PUMP_STOP_DEADLINE: Duration = Duration::from_secs(2);

    const fn entropy() -> u32 {
        0x0012_3456
    }

    fn operator_nvm() -> BusUnitNvm {
        BusUnitNvm { short_address: Some(OPERATOR_SHORT), ..FACTORY_NVM }
    }

    fn inputs_at(nvm: BusUnitNvm, revision: u32, acknowledged_wire_sequence: u32) -> AnswerInputs {
        let inputs = AnswerInputs::new();
        inputs.publish_bus_unit(BusUnitSnapshot { nvm, revision, acknowledged_wire_sequence, acknowledged_quiescence: 0, acknowledged_identification: 0, boot_listen_ms: 0 });
        inputs
    }

    fn dtr0(value: u8) -> UnitFrame {
        UnitFrame::Forward24(Special103Command::Dtr0.frame(value).as_bytes())
    }

    fn broadcast(command: Device103Command) -> UnitFrame {
        UnitFrame::Forward24(command.frame(Device103Address::Broadcast).as_bytes())
    }

    fn set_short_address() -> UnitFrame {
        broadcast(Device103Command::SetShortAddress)
    }

    fn hydrated(inputs: &AnswerInputs) -> BusUnitWire {
        let mut wire = BusUnitWire::new(&IDENTITY, entropy);
        assert_eq!(wire.poll(Some(inputs), START_MS - 1).nvm, None);
        wire
    }

    fn readdress(wire: &mut BusUnitWire) -> Option<BusUnitEvidence> {
        assert_eq!(wire.observe(dtr0(WIRE_SHORT), START_MS).nvm, None);
        assert_eq!(wire.observe(set_short_address(), START_MS + PAIR_GAP_MS).nvm, None);
        wire.observe(set_short_address(), START_MS + 2 * PAIR_GAP_MS).nvm
    }

    fn reported_at() -> u32 {
        START_MS + 2 * PAIR_GAP_MS
    }

    fn short_address_of(wire: &BusUnitWire) -> Option<u8> {
        wire.answer_table().map(|table| table.short_address)
    }

    struct Tap {
        tap: UnitTap,
        epoch: u8,
        at_ms: u32,
    }

    impl Tap {
        fn hydrated(inputs: &AnswerInputs) -> Self {
            let mut tap = UnitTap::default();
            tap.attach(Some(&IDENTITY), entropy);
            assert_eq!(tap.on_poll(Some(inputs), START_MS - 1, true).0.nvm, None);
            Self { tap, epoch: 0, at_ms: START_MS }
        }

        fn capture(&mut self, frame: Option<UnitFrame>, after_gap: bool, forward_length: bool) -> Option<BusUnitEvidence> {
            if forward_length {
                self.epoch = self.epoch.wrapping_add(1);
            }
            self.at_ms += PAIR_GAP_MS;
            let capture = Capture { after_gap, epoch: self.epoch, forward_length, frame, at_ms: self.at_ms };
            self.tap.on_capture(capture, None).nvm
        }

        fn forward(&mut self, frame: UnitFrame) -> Option<BusUnitEvidence> {
            self.capture(Some(frame), false, true)
        }

        fn ours(&mut self) {
            self.epoch = self.epoch.wrapping_add(1);
        }

        fn short_address(&mut self, inputs: &AnswerInputs, caught_up: bool) -> Option<u8> {
            self.tap.on_poll(Some(inputs), self.at_ms, caught_up).1.map(|table| table.short_address)
        }
    }

    fn send(wire: &mut BusUnitWire, command: Device103Command, at_ms: u32) -> UnitReports {
        let frame = broadcast(command);
        assert!(command.metadata().send_twice);
        assert_eq!(wire.observe(frame, at_ms), UnitReports::default());
        wire.observe(frame, at_ms + PAIR_GAP_MS)
    }

    fn acknowledge_quiescence(inputs: &AnswerInputs, sequence: u32) {
        inputs.publish_bus_unit(BusUnitSnapshot {
            nvm: operator_nvm(),
            revision: ADOPTED_REVISION,
            acknowledged_wire_sequence: 0,
            acknowledged_quiescence: sequence, acknowledged_identification: 0,
            boot_listen_ms: 0,
        });
    }

    const fn quiescence(sequence: u32, remaining_ms: Option<u32>) -> Option<BusUnitQuiescence> {
        Some(BusUnitQuiescence { sequence, remaining_ms })
    }

    fn acknowledge_identification(inputs: &AnswerInputs, sequence: u32) {
        inputs.publish_bus_unit(BusUnitSnapshot {
            nvm: operator_nvm(),
            revision: ADOPTED_REVISION,
            acknowledged_wire_sequence: 0,
            acknowledged_quiescence: 0,
            acknowledged_identification: sequence,
            boot_listen_ms: 0,
        });
    }

    const fn identification(sequence: u32, remaining_ms: Option<u32>) -> Option<BusUnitIdentification> {
        Some(BusUnitIdentification { sequence, remaining_ms })
    }

    // IEC 62386-103 §9.14.3
    #[test]
    fn identification_reports_its_deadline_and_resends_what_is_left_until_acknowledged() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let reported = send(&mut wire, Device103Command::IdentifyDevice, START_MS);
        assert_eq!(reported, UnitReports { identification: identification(1, Some(IDENTIFY_MS)), ..UnitReports::default() });
        let started = START_MS + PAIR_GAP_MS;
        assert_eq!(wire.poll(Some(&inputs), started + BUS_UNIT_RESEND_MS - 1).identification, None);
        let left = IDENTIFY_MS - BUS_UNIT_RESEND_MS;
        assert_eq!(wire.poll(Some(&inputs), started + BUS_UNIT_RESEND_MS).identification, identification(1, Some(left)));
        acknowledge_identification(&inputs, 1);
        assert_eq!(wire.poll(Some(&inputs), started + 2 * BUS_UNIT_RESEND_MS).identification, None);
    }

    #[test]
    fn an_acknowledged_start_leaves_the_identification_stop_resending() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        send(&mut wire, Device103Command::IdentifyDevice, START_MS);
        let stopped_at = START_MS + 2 * PAIR_GAP_MS;
        let stop = wire.observe(UnitFrame::Forward24(Special103Command::Terminate.frame(0).as_bytes()), stopped_at);
        assert_eq!(stop.identification, identification(2, None));
        acknowledge_identification(&inputs, 1);
        assert_eq!(wire.poll(Some(&inputs), stopped_at + BUS_UNIT_RESEND_MS).identification, identification(2, None));
    }

    #[test]
    fn identification_lapsing_reports_the_end_under_a_new_sequence() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        send(&mut wire, Device103Command::IdentifyDevice, START_MS);
        acknowledge_identification(&inputs, 1);
        let started = START_MS + PAIR_GAP_MS;
        assert_eq!(wire.poll(Some(&inputs), started + IDENTIFY_MS - 1).identification, None);
        assert_eq!(wire.poll(Some(&inputs), started + IDENTIFY_MS).identification, identification(2, None));
    }

    #[test]
    fn a_start_reports_the_whole_deadline_and_resends_what_is_left_until_acknowledged() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let reported = send(&mut wire, Device103Command::StartQuiescentMode, START_MS);
        assert_eq!(reported, UnitReports { quiescence: quiescence(1, Some(QUIESCENT_MS)), ..UnitReports::default() });
        let started = START_MS + PAIR_GAP_MS;
        assert_eq!(wire.poll(Some(&inputs), started + BUS_UNIT_RESEND_MS - 1).quiescence, None);
        let left = QUIESCENT_MS - BUS_UNIT_RESEND_MS;
        assert_eq!(wire.poll(Some(&inputs), started + BUS_UNIT_RESEND_MS).quiescence, quiescence(1, Some(left)));
        assert_eq!(wire.poll(Some(&inputs), started + 2 * BUS_UNIT_RESEND_MS - 1).quiescence, None);
        acknowledge_quiescence(&inputs, 1);
        assert_eq!(wire.poll(Some(&inputs), started + 2 * BUS_UNIT_RESEND_MS).quiescence, None);
        assert_eq!(wire.poll(Some(&inputs), started + 3 * BUS_UNIT_RESEND_MS).quiescence, None);
    }

    #[test]
    fn an_acknowledgement_of_an_older_report_leaves_the_newer_one_resending() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        send(&mut wire, Device103Command::StartQuiescentMode, START_MS);
        let stopped_at = START_MS + 2 * PAIR_GAP_MS;
        assert_eq!(send(&mut wire, Device103Command::StopQuiescentMode, stopped_at).quiescence, quiescence(2, None));
        acknowledge_quiescence(&inputs, 1);
        let due = stopped_at + PAIR_GAP_MS + BUS_UNIT_RESEND_MS;
        assert_eq!(wire.poll(Some(&inputs), due).quiescence, quiescence(2, None));
    }

    #[test]
    fn a_lapse_and_a_restart_each_report_under_a_new_sequence() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        send(&mut wire, Device103Command::StartQuiescentMode, START_MS);
        acknowledge_quiescence(&inputs, 1);
        let started = START_MS + PAIR_GAP_MS;
        assert_eq!(wire.poll(Some(&inputs), started + QUIESCENT_MS - 1).quiescence, None);
        assert_eq!(wire.poll(Some(&inputs), started + QUIESCENT_MS).quiescence, quiescence(2, None));
        let restarted = started + QUIESCENT_MS + PAIR_GAP_MS;
        let reported = send(&mut wire, Device103Command::StartQuiescentMode, restarted).quiescence;
        assert_eq!(reported, quiescence(3, Some(QUIESCENT_MS)));
    }

    #[test]
    fn reports_reach_the_channel_evidence_first() {
        let evidence = BusUnitEvidence { adopted: FACTORY_NVM, adopted_revision: 1, observed: FACTORY_NVM, wire_sequence: 1 };
        let test_frame = TestFrame { data: 0x5A, dtr: [1, 2, 3] };
        let notice = PowerNotice { short_address: Some(OPERATOR_SHORT), device_groups: 0 };
        let identification = BusUnitIdentification { sequence: 1, remaining_ms: Some(IDENTIFY_MS) };
        let reports = UnitReports {
            nvm: Some(evidence),
            quiescence: quiescence(1, None),
            identification: Some(identification),
            test_frame: Some(test_frame),
            power_notification: Some(notice),
        };
        let items: Vec<_> = reports.items().collect();
        assert_eq!(items, [
            ObservedItem::BusUnit(evidence),
            ObservedItem::BusUnitQuiescence(quiescence(1, None).unwrap()),
            ObservedItem::BusUnitIdentification(identification),
            ObservedItem::BusUnitTestFrame { data: test_frame.data, dtr: test_frame.dtr },
            ObservedItem::BusUnitPowerNotification(notice),
        ]);
        assert_eq!(UnitReports::default().items().count(), 0);
    }

    #[test]
    fn a_unit_the_registry_never_described_publishes_no_table_and_reports_nothing() {
        let inputs = AnswerInputs::new();
        let mut wire = hydrated(&inputs);
        assert_eq!(readdress(&mut wire), None);
        assert_eq!(wire.poll(Some(&inputs), reported_at() + BUS_UNIT_RESEND_MS).nvm, None);
        assert_eq!(wire.answer_table(), None);
    }

    #[test]
    fn a_set_short_address_pair_reports_what_it_moved_from_and_to() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let evidence = readdress(&mut wire).expect("the pair moved the address");
        assert_eq!(evidence.adopted, operator_nvm());
        assert_eq!(evidence.adopted_revision, ADOPTED_REVISION);
        assert_eq!(evidence.observed, BusUnitNvm { short_address: Some(WIRE_SHORT), ..operator_nvm() });
        assert_eq!(evidence.wire_sequence, 1);
        assert_eq!(short_address_of(&wire), Some(WIRE_SHORT));
    }

    #[test]
    fn a_copy_published_between_polls_is_adopted_after_the_frames_captured_before_the_poll() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let later = BusUnitNvm { short_address: Some(9), ..operator_nvm() };
        inputs.publish_bus_unit(BusUnitSnapshot {
            nvm: later,
            revision: ADOPTED_REVISION + 1,
            acknowledged_wire_sequence: 0,
            acknowledged_quiescence: 0, acknowledged_identification: 0,
            boot_listen_ms: 0,
        });
        let evidence = readdress(&mut wire).expect("the pair moved the address");
        assert_eq!((evidence.adopted, evidence.adopted_revision), (operator_nvm(), ADOPTED_REVISION));
    }

    // IEC 62386-103 §9.12.2
    #[test]
    fn the_poll_that_adopts_the_first_copy_starts_the_power_notification_delay() {
        let notifying = BusUnitNvm { power_cycle_notification: true, ..operator_nvm() };
        let inputs = inputs_at(notifying, ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let completed = START_MS - 1;
        let early = wire.poll(Some(&inputs), completed + POWER_NOTIFICATION_EARLIEST_MS - 1);
        assert_eq!(early.items().count(), 0, "nothing before the window opens");
        let due = wire.poll(Some(&inputs), completed + POWER_NOTIFICATION_LATEST_MS);
        let named = PowerNotice { short_address: Some(OPERATOR_SHORT), device_groups: 0 };
        assert_eq!(due.items().collect::<Vec<_>>(), [ObservedItem::BusUnitPowerNotification(named)]);
    }

    #[test]
    fn an_unacknowledged_report_is_resent_once_a_second() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let evidence = readdress(&mut wire);
        assert_eq!(wire.poll(Some(&inputs), reported_at() + BUS_UNIT_RESEND_MS - 1).nvm, None);
        assert_eq!(wire.poll(Some(&inputs), reported_at() + BUS_UNIT_RESEND_MS).nvm, evidence);
        assert_eq!(wire.poll(Some(&inputs), reported_at() + 2 * BUS_UNIT_RESEND_MS - 1).nvm, None);
        assert_eq!(wire.poll(Some(&inputs), reported_at() + 2 * BUS_UNIT_RESEND_MS).nvm, evidence);
    }

    #[test]
    fn a_poll_stamped_before_the_report_it_follows_resends_nothing() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        assert!(readdress(&mut wire).is_some());
        assert_eq!(wire.poll(Some(&inputs), reported_at() - 1).nvm, None);
    }

    #[test]
    fn the_host_pump_lets_its_state_go_once_its_wire_is_dropped() {
        let mut wire = InjectedWire::default();
        wire.set_identity(&IDENTITY);
        let state = std::sync::Arc::downgrade(&wire.state);
        drop(wire);
        dali2rust_test_support::wait_until(|| state.upgrade().is_none(), PUMP_STOP_DEADLINE);
    }

    #[test]
    fn the_registry_acknowledging_a_report_stops_its_resend_and_becomes_the_next_base() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let evidence = readdress(&mut wire).expect("the pair moved the address");
        let next = ADOPTED_REVISION + 1;
        inputs.publish_bus_unit(BusUnitSnapshot {
            nvm: evidence.observed,
            revision: next,
            acknowledged_wire_sequence: evidence.wire_sequence,
            acknowledged_quiescence: 0, acknowledged_identification: 0,
            boot_listen_ms: 0,
        });
        assert_eq!(wire.poll(Some(&inputs), reported_at() + BUS_UNIT_RESEND_MS).nvm, None);
        let at_ms = reported_at() + 2 * BUS_UNIT_RESEND_MS;
        assert_eq!(wire.observe(dtr0(OPERATOR_SHORT), at_ms).nvm, None);
        assert_eq!(wire.observe(set_short_address(), at_ms + PAIR_GAP_MS).nvm, None);
        let again = wire.observe(set_short_address(), at_ms + 2 * PAIR_GAP_MS).nvm;
        let again = again.expect("the second pair moved the address back");
        assert_eq!((again.adopted, again.adopted_revision), (evidence.observed, next));
    }

    #[test]
    fn a_lost_capture_breaks_the_pair_it_fell_inside() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        let disable = broadcast(Device103Command::DisableApplicationController);
        assert_eq!(wire.observe(disable, START_MS).nvm, None);
        wire.lost_capture();
        assert_eq!(wire.observe(disable, START_MS + PAIR_GAP_MS).nvm, None, "no DTR operand: only the pair split stops it");
    }

    #[test]
    fn a_lost_capture_forgets_the_operand_an_intact_pair_would_use() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut wire = hydrated(&inputs);
        assert_eq!(wire.observe(dtr0(WIRE_SHORT), START_MS).nvm, None);
        wire.lost_capture();
        assert_eq!(wire.observe(set_short_address(), START_MS + PAIR_GAP_MS).nvm, None);
        assert_eq!(wire.observe(set_short_address(), START_MS + 2 * PAIR_GAP_MS).nvm, None);
        assert_eq!(short_address_of(&wire), Some(OPERATOR_SHORT));
    }

    #[test]
    fn a_frame_of_ours_between_the_halves_splits_a_foreign_pair() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        let disable = broadcast(Device103Command::DisableApplicationController);
        assert_eq!(tap.forward(disable), None);
        tap.ours();
        assert_eq!(tap.forward(disable), None, "every other unit saw X, ours, X");
        assert!(tap.forward(disable).is_some(), "the next two halves are a pair again");
    }

    #[test]
    fn a_backward_capture_after_a_frame_of_ours_splits_the_pair_too() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        let disable = broadcast(Device103Command::DisableApplicationController);
        assert_eq!(tap.forward(disable), None);
        tap.ours();
        assert_eq!(tap.capture(None, false, false), None);
        assert_eq!(tap.forward(disable), None);
    }

    #[test]
    fn a_gap_before_a_frame_is_handled_before_that_frame_is_fed() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        assert_eq!(tap.capture(Some(dtr0(WIRE_SHORT)), true, true), None);
        assert_eq!(tap.forward(set_short_address()), None);
        assert!(tap.forward(set_short_address()).is_some(), "the DTR0 after the gap is kept");
        assert_eq!(tap.short_address(&inputs, true), Some(WIRE_SHORT));
    }

    #[test]
    fn a_gap_reported_on_a_capture_too_short_to_decode_still_splits_the_pair() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        let disable = broadcast(Device103Command::DisableApplicationController);
        assert_eq!(tap.forward(disable), None);
        assert_eq!(tap.capture(None, true, false), None);
        assert_eq!(tap.forward(disable), None);
    }

    #[test]
    fn a_newer_copy_waits_for_a_poll_no_capture_is_waiting_for() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        inputs.publish_bus_unit(BusUnitSnapshot {
            nvm: BusUnitNvm { short_address: Some(WIRE_SHORT), ..operator_nvm() },
            revision: ADOPTED_REVISION + 1,
            acknowledged_wire_sequence: 0,
            acknowledged_quiescence: 0, acknowledged_identification: 0,
            boot_listen_ms: 0,
        });
        assert_eq!(tap.short_address(&inputs, false), Some(OPERATOR_SHORT));
        assert_eq!(tap.short_address(&inputs, true), Some(WIRE_SHORT));
    }

    #[test]
    fn a_poll_behind_the_captures_still_resends_and_times_the_unit() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        assert_eq!(tap.forward(dtr0(WIRE_SHORT)), None);
        assert_eq!(tap.forward(set_short_address()), None);
        let evidence = tap.forward(set_short_address());
        assert!(evidence.is_some());
        let due = tap.at_ms + BUS_UNIT_RESEND_MS;
        assert_eq!(tap.tap.on_poll(Some(&inputs), due, false).0.nvm, evidence);
    }

    #[test]
    fn a_second_attach_keeps_the_unit_the_first_one_built() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = Tap::hydrated(&inputs);
        assert_eq!(tap.forward(dtr0(WIRE_SHORT)), None);
        assert_eq!(tap.forward(set_short_address()), None);
        tap.tap.attach(Some(&IDENTITY), entropy);
        let evidence = tap.forward(set_short_address());
        assert_eq!(evidence.map(|evidence| evidence.observed.short_address), Some(Some(WIRE_SHORT)));
    }

    #[test]
    fn a_tap_before_its_identity_or_without_answer_inputs_reports_nothing() {
        let inputs = inputs_at(operator_nvm(), ADOPTED_REVISION, 0);
        let mut tap = UnitTap::default();
        let capture = Capture { after_gap: false, epoch: 1, forward_length: true, frame: Some(dtr0(WIRE_SHORT)), at_ms: 0 };
        assert_eq!(tap.on_capture(capture, Some(&inputs)).nvm, None);
        assert_eq!(tap.on_poll(Some(&inputs), 0, true), (UnitReports::default(), None));
        tap.attach(Some(&IDENTITY), entropy);
        assert_eq!(tap.on_poll(None, 0, true), (UnitReports::default(), None));
    }

    #[test]
    fn a_reading_of_a_sensor_starts_no_silence_and_ends_none() {
        const PRESS: [u8; 3] = [0x0A, 0x80, 0x02];
        const TYPED_PRESS: [u8; 3] = [0x0A, 0x04, 0x02];
        const TYPED_READINGS: [[u8; 3]; 2] = [[0x0A, 0x0C, 0x02], [0x0A, 0x10, 0x02]];
        let who_leads = Device103Command::QueryApplicationControlEnabled.frame(Device103Address::Broadcast).as_bytes();
        let answers = |role: bool, heard: &[[u8; 3]]| {
            let inputs = inputs_at(BusUnitNvm { application_active: false, ..operator_nvm() }, ADOPTED_REVISION, 0);
            inputs.note_sensors(5, 1 << 1);
            let mut tap = UnitTap::default();
            tap.attach(Some(&IDENTITY), entropy);
            tap.on_poll(Some(&inputs), START_MS, true);
            let hear = |tap: &mut UnitTap, bytes| {
                let capture = Capture { after_gap: false, epoch: 0, forward_length: true, frame: Some(UnitFrame::Forward24(bytes)), at_ms: START_MS };
                tap.on_capture(capture, Some(&inputs));
            };
            let (passive, leading) = heard.split_at(usize::from(role));
            passive.iter().for_each(|bytes| hear(&mut tap, *bytes));
            let active = inputs_at(BusUnitNvm { application_active: true, ..operator_nvm() }, ADOPTED_REVISION + 1, 0);
            tap.on_poll(Some(&active), START_MS, true);
            leading.iter().for_each(|bytes| hear(&mut tap, *bytes));
            let table = tap.on_poll(Some(&active), START_MS, true).1.expect("a hydrated unit");
            let cell = AnswerTableCell::new();
            cell.publish(&table, 0, 0);
            cell.set_lease_for_ms(0, 1);
            cell.answer(who_leads, 0, 0).is_some()
        };
        let known_sensor = [0x0A, 0x84, 0x02];
        let [occupancy, light] = TYPED_READINGS;
        for reading in [known_sensor, occupancy, light] {
            assert!(answers(true, &[reading]), "{reading:02X?} is no press to leave");
            assert!(!answers(true, &[PRESS, reading]), "{reading:02X?} is no press to do");
        }
        for press in [PRESS, TYPED_PRESS] {
            assert!(!answers(true, &[press]) && answers(true, &[PRESS, press]), "{press:02X?}");
        }
    }

    #[test]
    fn the_tick_clock_counts_whole_milliseconds_and_never_runs_back() {
        let mut clock = TickClock::default();
        let start = u32::MAX - 4;
        assert_eq!(clock.at(start), 0);
        assert_eq!(clock.at(start.wrapping_add(10)), 1);
        assert_eq!(clock.at(start.wrapping_add(20)), 2);
        assert_eq!(clock.at(start.wrapping_add(15)), 2);
        assert_eq!(clock.at(start.wrapping_add(30)), 3);
        assert_eq!(clock.at(start.wrapping_add(30 + 1_000 * 10)), 1_043);
    }

    #[test]
    fn the_tick_clock_carries_the_microseconds_a_short_step_leaves() {
        let mut clock = TickClock::default();
        assert_eq!(clock.at(0), 0);
        assert_eq!(clock.at(5), 0);
        assert_eq!(clock.at(10), 1, "two 520 µs steps make a millisecond");
    }

    #[test]
    fn only_a_24_bit_forward_frame_reaches_the_unit_as_itself() {
        let bytes = [0xC1, 0x30, 0x05];
        let observed = [bytes[0], bytes[1], bytes[2], 0];
        assert_eq!(unit_frame(ObservedRawFrameKind::Forward24, observed), UnitFrame::Forward24(bytes));
        assert_eq!(unit_frame(ObservedRawFrameKind::Forward16, observed), UnitFrame::Other);
        assert_eq!(unit_frame(ObservedRawFrameKind::Forward32, observed), UnitFrame::Other);
        assert_eq!(unit_frame(ObservedRawFrameKind::Backward8, observed), UnitFrame::Other);
        assert_eq!(sniffed_unit_frame(SniffedFrame::Forward24(bytes)), UnitFrame::Forward24(bytes));
        for other in [
            SniffedFrame::Forward16(0xFF00),
            SniffedFrame::Forward32([0xC1, 0x30, 0x05, 0x00]),
            SniffedFrame::Backward8(0xFF),
            SniffedFrame::UnsupportedLength(20),
            SniffedFrame::DecodeFailed,
        ] {
            assert_eq!(sniffed_unit_frame(other), UnitFrame::Other, "{other:?}");
        }
    }

    #[test]
    fn the_controller_identity_carries_the_release_and_the_hardware_address() {
        let mac = [0x30, 0xED, 0xA0, 0x12, 0x34, 0x56];
        let identity = controller_identity("1.4.1234+abcdef0", Some(mac));
        assert_eq!(identity.firmware_version, [1, 4]);
        assert_eq!(identity.hardware_version, HARDWARE_VERSION);
        assert_eq!(identity.identification_number, [0, 0, 0x30, 0xED, 0xA0, 0x12, 0x34, 0x56]);
        let unknown = controller_identity("dev", None);
        assert_eq!(unknown.firmware_version, [0, 0]);
        assert_eq!(unknown.identification_number, [0; 8]);
    }

    fn injected() -> (InjectedWire, std::sync::mpsc::Receiver<ObservedItem>) {
        let (tx, rx) = sync_channel(8);
        let mut wire = InjectedWire::default();
        wire.set_sender(tx);
        wire.set_answer_inputs(Arc::new(inputs_at(operator_nvm(), ADOPTED_REVISION, 0)));
        wire.set_identity(&IDENTITY);
        (wire, rx)
    }

    fn inject(wire: &mut InjectedWire, frame: UnitFrame) {
        let UnitFrame::Forward24(bytes) = frame else { unreachable!() };
        assert!(wire.inject(bytes, ObservedRawFrameKind::Forward24));
    }

    #[test]
    fn an_injected_frame_reaches_the_channel_before_the_report_it_caused() {
        let (mut wire, rx) = injected();
        let frames = [dtr0(WIRE_SHORT), set_short_address(), set_short_address()];
        for frame in frames {
            inject(&mut wire, frame);
        }
        let items: Vec<_> = rx.try_iter().collect();
        assert_eq!(items.len(), frames.len() + 1, "{items:?}");
        assert!(items[..frames.len()].iter().all(|item| matches!(item, ObservedItem::Frame(_))));
        assert!(matches!(items[frames.len()], ObservedItem::BusUnit(_)), "{items:?}");
    }

    #[test]
    fn a_frame_carries_the_role_it_was_heard_in_and_not_the_one_that_followed() {
        const PRESS: [u8; 3] = [0x0A, 0x80, 0x02];
        let passive = BusUnitNvm { application_active: false, ..operator_nvm() };
        let inputs = Arc::new(inputs_at(passive, ADOPTED_REVISION, 0));
        let (tx, rx) = sync_channel(8);
        let mut wire = InjectedWire::default();
        wire.set_sender(tx);
        wire.set_answer_inputs(Arc::clone(&inputs));
        wire.set_identity(&IDENTITY);
        assert!(wire.inject(PRESS, ObservedRawFrameKind::Forward24));
        let taken = BusUnitNvm { application_active: true, ..passive };
        let revision = ADOPTED_REVISION + 1;
        inputs.publish_bus_unit(BusUnitSnapshot { nvm: taken, revision, acknowledged_wire_sequence: 0, acknowledged_quiescence: 0, acknowledged_identification: 0, boot_listen_ms: 0 });
        assert!(wire.inject(PRESS, ObservedRawFrameKind::Forward24));
        let heard: Vec<_> = rx.try_iter().filter_map(|item| match item {
            ObservedItem::Frame(frame) => Some(frame.heard_passive),
            _ => None,
        }).collect();
        assert_eq!(heard, [true, false]);
    }

    #[test]
    fn the_host_wire_tells_what_its_unit_would_answer() {
        let joined = BusUnitNvm { device_groups: 1 << 31, ..operator_nvm() };
        let inputs = Arc::new(inputs_at(joined, ADOPTED_REVISION, 0));
        let mut wire = InjectedWire::default();
        assert_eq!(wire.answer([0xBF, 0xFE, 0x3D]), None, "no unit yet");
        wire.set_answer_inputs(Arc::clone(&inputs));
        wire.set_identity(&IDENTITY);
        assert_eq!(wire.answer([0xBF, 0xFE, 0x3D]), None, "nobody renewed the lease");
        inputs.extend_lease(dali2rust_platform::liveness::monotonic_ms(), 60_000);
        assert_eq!(wire.answer([0xBF, 0xFE, 0x3D]), Some(0xFF));
        assert_eq!(wire.answer([0xBD, 0xFE, 0x3D]), None, "not in that group");
    }

    #[test]
    fn the_host_wire_resends_an_unacknowledged_report_with_no_frame_to_wake_it() {
        let (mut wire, rx) = injected();
        for frame in [dtr0(WIRE_SHORT), set_short_address(), set_short_address()] {
            inject(&mut wire, frame);
        }
        let reported = rx.try_iter().filter(|item| matches!(item, ObservedItem::BusUnit(_))).count();
        assert_eq!(reported, 1);
        let wait = Duration::from_millis(u64::from(BUS_UNIT_RESEND_MS) * RESEND_WAIT_FACTOR);
        let resent = rx.recv_timeout(wait).expect("the wire polls its unit on its own");
        assert!(matches!(resent, ObservedItem::BusUnit(_)), "{resent:?}");
    }

    #[test]
    fn an_injected_start_reaches_the_channel_as_the_quiescence_it_began() {
        let (mut wire, rx) = injected();
        let start = broadcast(Device103Command::StartQuiescentMode);
        inject(&mut wire, start);
        inject(&mut wire, start);
        let items: Vec<_> = rx.try_iter().collect();
        assert_eq!(items.len(), 3, "{items:?}");
        let ObservedItem::BusUnitQuiescence(quiescence) = items[2] else {
            panic!("{items:?}");
        };
        assert_eq!(quiescence, BusUnitQuiescence { sequence: 1, remaining_ms: Some(QUIESCENT_MS) });
    }

    #[test]
    fn a_frame_the_host_transport_sent_splits_an_injected_pair() {
        let (mut wire, rx) = injected();
        let disable = broadcast(Device103Command::DisableApplicationController);
        inject(&mut wire, disable);
        wire.note_own_forward();
        inject(&mut wire, disable);
        assert!(rx.try_iter().all(|item| matches!(item, ObservedItem::Frame(_))));
    }

    type Send<T> = fn(&mut T);

    fn pair_reported<T: DaliTransport>(
        mut transport: T,
        inject: fn(&mut T, [u8; 3]) -> bool,
        between: Option<Send<T>>,
    ) -> bool {
        let (tx, rx) = sync_channel(8);
        transport.set_observed_frame_sender(tx);
        transport.set_answer_inputs(Arc::new(inputs_at(operator_nvm(), ADOPTED_REVISION, 0)));
        transport.set_bus_unit_identity(IDENTITY);
        let UnitFrame::Forward24(disable) = broadcast(Device103Command::DisableApplicationController) else {
            unreachable!()
        };
        assert!(inject(&mut transport, disable));
        if let Some(send) = between {
            send(&mut transport);
        }
        assert!(inject(&mut transport, disable));
        rx.try_iter().any(|item| matches!(item, ObservedItem::BusUnit(_)))
    }

    fn sends<T: DaliTransport>() -> [Send<T>; 3] {
        [
            |transport| drop(transport.exchange_frame_with_settle(0xFF00, false, UNPACED_SETTLE_US)),
            |transport| drop(transport.exchange_frame24_with_settle([0xFF, 0xFE, 0x00], false, UNPACED_SETTLE_US)),
            |transport| drop(transport.exchange_frame32_with_settle([0xBF, 0xFB, 0x07, 0x00], false, UNPACED_SETTLE_US)),
        ]
    }

    #[test]
    fn a_frame_a_host_transport_sends_between_two_halves_splits_the_pair() {
        let mock: fn(&mut MockDaliTransport, [u8; 3]) -> bool =
            |mock, bytes| mock.inject_observed_frame(bytes, ObservedRawFrameKind::Forward24);
        let sim: fn(&mut SimDaliTransport, [u8; 3]) -> bool =
            |sim, bytes| sim.inject_observed_frame(bytes, ObservedRawFrameKind::Forward24);
        assert!(pair_reported(MockDaliTransport::new(), mock, None));
        assert!(pair_reported(SimDaliTransport::demo_bus(), sim, None));
        for send in sends() {
            assert!(!pair_reported(MockDaliTransport::new(), mock, Some(send)));
        }
        for send in sends() {
            assert!(!pair_reported(SimDaliTransport::demo_bus(), sim, Some(send)));
        }
    }
}
