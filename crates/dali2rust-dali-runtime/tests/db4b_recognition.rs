use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_contracts::msg::{ButtonIdentity, ButtonPortMode, ButtonReadout};
use dali2rust_dali_runtime::runtime::controller::DaliController;
use dali2rust_dali_runtime::runtime::executor::dev103_button::{recognise_buttons, ButtonVerdict};
use dali2rust_dali_runtime::runtime::executor::helpers::{
    SemanticDaliError, BUS_CONTENDED_MESSAGE, PREEMPTED_MESSAGE,
};
use dali2rust_domain::dali::controller::DaliApplicationController;
use dali2rust_domain::dali::db4b::record::bank::LOCKED;
use dali2rust_domain::dali::db4b::{
    identity_bytes, port_mode_code, BankSpan, KnownButton, RecordState, SettingsHeader, HEADER, IDENTITY, LAST_BANK, SETTINGS_BANK,
};
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, Special103Command};
use dali2rust_platform::dali::{
    DaliTransport, Frame24Error, TransferOutcome, WireActivity, WireLease, WirePriority, YieldGranularity,
};
use dali2rust_test_support::StoppedClock;

const BUTTON: u8 = 5;
const PANEL: u8 = 9;
const IDENTITY_BANK: u8 = 0;
const LAST_BANK_AT: usize = 0x02;
const STATE_AT: u16 = 0x01;
const GENERATION: u16 = 7;
const FOREIGN_OFFSET: u8 = 0x40;
const PORT_MODE_AT: usize = 0x10;
const UNCHECKED: u16 = 0xBEEF;
const SERIAL: [u8; 8] = [0xDB, 0x4B, 3, 4, 5, 6, 7, 8];
const KNOWN: KnownButton = KnownButton { serial: SERIAL, port_mode: Some(ButtonPortMode::EncoderAndTwoKeys) };
const MARK_IN_IDENTITY: u16 = 8;
const READS_BEFORE_THE_DISTURBANCE: usize = 10;
const READS_UP_TO_THE_PORT_MODE: usize = 1 + (IDENTITY.length + HEADER.length) as usize;
const WRONG_BYTE: u8 = 0x5A;

type Disturbance = Box<dyn FnMut(&mut MockDaliTransport, [u8; 3], usize) -> Option<TransferOutcome> + Send>;

struct Wire {
    mock: MockDaliTransport,
    reads: usize,
    disturb: Disturbance,
}

impl DaliTransport for Wire {
    type Error = ();

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        self.reads += usize::from(is_read(frame));
        let answered = self.mock.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)?;
        Ok((self.disturb)(&mut self.mock, frame, self.reads).unwrap_or(answered))
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn exchange_frame_with_settle(
        &mut self,
        frame: u16,
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Self::Error> {
        self.mock.exchange_frame_with_settle(frame, expects_backward, min_idle_us)
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

fn is_read(frame: [u8; 3]) -> bool {
    [BUTTON, PANEL].into_iter().any(|short| frame == device_frame(short, Device103Command::ReadMemoryLocation))
}

fn device_frame(short: u8, command: Device103Command) -> [u8; 3] {
    command.frame(Device103Address::Short(short)).as_bytes()
}

fn button() -> ButtonReadout {
    ButtonReadout {
        identity: ButtonIdentity {
            gtin: Some([0x04, 0x65, 0x2A, 0x10, 0x20, 0x30]),
            firmware: Some([1, 2]),
            serial: SERIAL,
            hardware: Some([4, 1]),
        },
        port_mode: Some(ButtonPortMode::EncoderAndTwoKeys),
        generation: GENERATION,
    }
}

fn identity_bank(last_bank: u8) -> Vec<Option<u8>> {
    identity_bank_of(last_bank, SERIAL)
}

fn identity_bank_of(last_bank: u8, serial: [u8; 8]) -> Vec<Option<u8>> {
    let mut bank = vec![Some(0x1A), None, None];
    bank[LAST_BANK_AT] = Some(last_bank);
    bank.extend(identity_bytes(&ButtonIdentity { serial, ..button().identity }).map(Some));
    assert_eq!(bank.len(), usize::from(IDENTITY.start + IDENTITY.length));
    bank
}

fn header(state: RecordState) -> SettingsHeader {
    SettingsHeader { state, lock: LOCKED, generation: GENERATION, checksum: UNCHECKED }
}

fn applied() -> SettingsHeader {
    header(RecordState::Applied)
}

fn settings_bank(header: SettingsHeader) -> Vec<Option<u8>> {
    let mut bank: Vec<Option<u8>> = header.to_bytes().map(Some).to_vec();
    bank.resize(PORT_MODE_AT, None);
    bank.push(Some(port_mode_code(ButtonPortMode::EncoderAndTwoKeys)));
    bank
}

fn hold_button(mock: &MockDaliTransport, header: SettingsHeader) {
    mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, identity_bank(SETTINGS_BANK));
    mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, settings_bank(header));
}

fn undisturbed() -> Disturbance {
    Box::new(|_, _, _| None)
}

fn hold_the_button(mock: &MockDaliTransport) {
    hold_button(mock, applied());
}

type Judged = (Result<(), SemanticDaliError>, Vec<(u8, ButtonVerdict)>, Vec<[u8; 3]>);

fn judge(hold: impl FnOnce(&MockDaliTransport), shorts: &[u8], disturb: Disturbance) -> Judged {
    judge_knowing(Some(KNOWN), hold, shorts, disturb)
}

fn judge_knowing(
    known: Option<KnownButton>,
    hold: impl FnOnce(&MockDaliTransport),
    shorts: &[u8],
    disturb: Disturbance,
) -> Judged {
    let mock = MockDaliTransport::new();
    hold(&mock);
    let wire = Arc::new(Mutex::new(Wire { mock, reads: 0, disturb }));
    let mut controller = DaliController::new(Arc::clone(&wire), Box::new(StoppedClock::at(0)));
    let mut verdicts = Vec::new();
    let outcome = recognise_buttons(&mut controller, shorts, &|_| known, &mut |short, verdict| verdicts.push((short, verdict)));
    let frames = wire.lock().expect("wire lock").mock.sent_frames24();
    (outcome, verdicts, frames)
}

fn verdict_on_the_button(header: SettingsHeader, disturb: Disturbance) -> ButtonVerdict {
    let (outcome, verdicts, _) = judge(|mock| hold_button(mock, header), &[BUTTON], disturb);
    assert_eq!(outcome, Ok(()));
    let [(BUTTON, verdict)] = verdicts.as_slice() else { panic!("one device, one verdict: {verdicts:?}") };
    *verdict
}

#[test]
fn a_marked_serial_number_over_a_settings_header_makes_a_button() {
    assert_eq!(verdict_on_the_button(applied(), undisturbed()), ButtonVerdict::Button(button()));
}

#[test]
fn a_button_costs_70_exchanges() {
    let (_, _, frames) = judge(|mock| hold_button(mock, applied()), &[BUTTON], undisturbed());
    assert_eq!(frames.iter().filter(|frame| is_read(**frame)).count(), READS_UP_TO_THE_PORT_MODE + 1);
    let [last_bank, identity, header, port_mode] = [9, 34, 18, 9];
    assert_eq!(frames.len(), last_bank + identity + header + port_mode);
}

#[test]
fn what_the_registry_does_not_hold_of_a_button_is_read_twice() {
    let [last_bank, identity, header, port_mode] = [9, 34, 18, 9];
    let another = KnownButton { serial: [0xDB, 0x4B, 9, 9, 9, 9, 9, 9], ..KNOWN };
    let moved = KnownButton { port_mode: Some(ButtonPortMode::FourKeys), ..KNOWN };
    for (known, identities) in [(None, 2), (Some(another), 2), (Some(moved), 1)] {
        let (_, verdicts, frames) = judge_knowing(known, hold_the_button, &[BUTTON], undisturbed());
        assert_eq!(verdicts, vec![(BUTTON, ButtonVerdict::Button(button()))]);
        assert_eq!(frames.len(), last_bank + identities * identity + header + 2 * port_mode, "{known:?}");
    }
}

#[test]
fn a_port_mode_no_two_readings_agree_on_settles_nothing() {
    let mut codes = [0, 2, 0].into_iter();
    let restless: Disturbance = Box::new(move |_, frame, reads| {
        let due = is_read(frame) && reads > READS_UP_TO_THE_PORT_MODE;
        due.then(|| codes.next().map_or(TransferOutcome::NoAnswer, TransferOutcome::Answer))
    });
    let verdict = verdict_on_the_button(applied(), restless);
    assert!(matches!(verdict, ButtonVerdict::Unsettled(_)), "{verdict:?}");
}

#[test]
fn a_known_button_is_given_up_over_its_last_bank_only_when_it_reads_so_twice() {
    let wrong = location_answers_once(LAST_BANK, 0, TransferOutcome::Answer(1));
    assert_eq!(verdict_on_the_button(applied(), wrong), ButtonVerdict::Button(button()));
    let hold = |mock: &MockDaliTransport| mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, identity_bank(1));
    let (_, verdicts, frames) = judge(hold, &[BUTTON], undisturbed());
    assert_eq!((verdicts, frames.len()), (vec![(BUTTON, ButtonVerdict::NotAButton)], 2 * 9));
}

#[test]
fn a_panel_without_the_mark_is_left_before_its_second_bank() {
    for foreign in [[0xDB, 0x4C, 3, 4, 5, 6, 7, 8], [0, 0, 0, 0, 0, 0, 0xDB, 0x4B], [0xFF; 8]] {
        let hold = |mock: &MockDaliTransport| {
            mock.hold_memory_bank24(PANEL, IDENTITY_BANK, identity_bank_of(SETTINGS_BANK, foreign));
            mock.hold_memory_bank24(PANEL, SETTINGS_BANK, settings_bank(applied()));
        };
        let (outcome, verdicts, frames) = judge(hold, &[PANEL], undisturbed());
        assert_eq!((outcome, verdicts), (Ok(()), vec![(PANEL, ButtonVerdict::NotAButton)]), "{foreign:02X?}");
        let second_bank = Special103Command::Dtr1.frame(SETTINGS_BANK).as_bytes();
        assert!(!frames.contains(&second_bank), "{foreign:02X?}");
        let [last_bank, identity, mark] = [9, 34, 10];
        assert_eq!(frames.len(), last_bank + identity + mark, "the identity once, its mark twice");
    }
}

// IEC 62386-103 §9.10.3, §9.10.4
#[test]
fn a_panel_with_no_second_bank_costs_one_proved_read() {
    let hold = |mock: &MockDaliTransport| mock.hold_memory_bank24(PANEL, IDENTITY_BANK, identity_bank(1));
    let (outcome, verdicts, frames) = judge_knowing(None, hold, &[PANEL], undisturbed());
    assert_eq!((outcome, verdicts), (Ok(()), vec![(PANEL, ButtonVerdict::NotAButton)]));
    let bank = device_frame(PANEL, Device103Command::QueryContentDtr1);
    let offset = device_frame(PANEL, Device103Command::QueryContentDtr0);
    let expected = [
        Special103Command::Dtr1.frame(IDENTITY_BANK).as_bytes(),
        Special103Command::Dtr0.frame(0x02).as_bytes(),
        bank, offset, bank, offset,
        device_frame(PANEL, Device103Command::ReadMemoryLocation),
        bank, offset,
    ];
    assert_eq!(frames, expected);
}

#[test]
fn a_second_bank_of_another_shape_is_left_after_its_header() {
    let mut other = applied().to_bytes().map(Some).to_vec();
    other[0] = Some(7);
    let hold = |mock: &MockDaliTransport| {
        mock.hold_memory_bank24(PANEL, IDENTITY_BANK, identity_bank(SETTINGS_BANK));
        mock.hold_memory_bank24(PANEL, SETTINGS_BANK, other);
    };
    let (outcome, verdicts, frames) = judge(hold, &[PANEL], undisturbed());
    assert_eq!((outcome, verdicts), (Ok(()), vec![(PANEL, ButtonVerdict::NotAButton)]));
    let reads = frames.iter().filter(|frame| is_read(**frame)).count();
    let twice = READS_UP_TO_THE_PORT_MODE + usize::from(HEADER.length);
    assert_eq!(reads, twice, "the header is read twice, the port mode never");
}

#[test]
fn a_marked_device_whose_second_bank_stays_silent_is_left_unsettled() {
    let hold = |mock: &MockDaliTransport| mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, identity_bank(SETTINGS_BANK));
    let (outcome, verdicts, _) = judge(hold, &[BUTTON], undisturbed());
    assert_eq!(outcome, Ok(()));
    assert!(matches!(verdicts.as_slice(), [(BUTTON, ButtonVerdict::Unsettled(_))]), "{verdicts:?}");
}

#[test]
fn a_bank_after_the_settings_does_not_cost_the_button() {
    let hold = |mock: &MockDaliTransport| {
        mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, identity_bank(SETTINGS_BANK + 1));
        mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, settings_bank(applied()));
    };
    let (_, verdicts, _) = judge(hold, &[BUTTON], undisturbed());
    assert_eq!(verdicts, vec![(BUTTON, ButtonVerdict::Button(button()))]);
}

#[test]
fn a_record_somebody_is_writing_settles_nothing() {
    for state in [RecordState::Staged, RecordState::Refused, RecordState::Unread] {
        let verdict = verdict_on_the_button(header(state), undisturbed());
        assert!(matches!(verdict, ButtonVerdict::Unsettled(_)), "{state:?}: {verdict:?}");
    }
}

#[test]
fn one_foreign_header_is_no_proof_against_a_record_in_change() {
    for read in [1, 2] {
        let wrong = location_answers_at(read, (HEADER, 0), TransferOutcome::Answer(WRONG_BYTE));
        let verdict = verdict_on_the_button(header(RecordState::Staged), wrong);
        assert!(matches!(verdict, ButtonVerdict::Unsettled(_)), "read {read}: {verdict:?}");
    }
}

#[test]
fn a_state_that_fell_silent_once_does_not_cost_the_button() {
    let silent = location_answers_once(HEADER, STATE_AT, TransferOutcome::NoAnswer);
    assert_eq!(verdict_on_the_button(applied(), silent), ButtonVerdict::Button(button()));
}

#[test]
fn settings_applied_while_the_button_is_read_leave_the_older_generation() {
    let disturb: Disturbance = Box::new(move |mock, _, reads| {
        if reads == READS_UP_TO_THE_PORT_MODE {
            let mut bank = settings_bank(SettingsHeader { generation: GENERATION + 1, ..applied() });
            bank[PORT_MODE_AT] = Some(port_mode_code(ButtonPortMode::FourKeys));
            mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, bank);
        }
        None
    });
    let seen = ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button() };
    assert_eq!(verdict_on_the_button(applied(), disturb), ButtonVerdict::Button(seen));
}

#[test]
fn a_port_mode_without_a_name_leaves_the_button_recognised() {
    let mut bank = settings_bank(applied());
    bank[PORT_MODE_AT] = Some(3);
    let hold = |mock: &MockDaliTransport| {
        mock.hold_memory_bank24(BUTTON, IDENTITY_BANK, identity_bank(SETTINGS_BANK));
        mock.hold_memory_bank24(BUTTON, SETTINGS_BANK, bank);
    };
    let (_, verdicts, _) = judge(hold, &[BUTTON], undisturbed());
    let unnamed = ButtonReadout { port_mode: None, ..button() };
    assert_eq!(verdicts, vec![(BUTTON, ButtonVerdict::Button(unnamed))]);
}

fn location_answers_once(span: BankSpan, offset: u16, outcome: TransferOutcome) -> Disturbance {
    location_answers_at(1, (span, offset), outcome)
}

fn location_answers_at(read: usize, (span, offset): (BankSpan, u16), outcome: TransferOutcome) -> Disturbance {
    let mut seen = 0;
    let mut staged = [0; 2];
    Box::new(move |_, frame, _| {
        let [selector, register, value] = frame;
        if [selector, register] == bank_register() {
            staged = [value, staged[1]];
        } else if [selector, register] == offset_register() {
            staged[1] = value;
        } else if is_read(frame) {
            let here = (u16::from(staged[1]), staged[0]) == (span.start + offset, span.bank);
            staged[1] = staged[1].saturating_add(1);
            seen += usize::from(here);
            if here && seen == read {
                return Some(outcome);
            }
        }
        None
    })
}

fn bank_register() -> [u8; 2] {
    register_of(Special103Command::Dtr1)
}

fn offset_register() -> [u8; 2] {
    register_of(Special103Command::Dtr0)
}

fn register_of(command: Special103Command) -> [u8; 2] {
    let [selector, register, _] = command.frame(0).as_bytes();
    [selector, register]
}

#[test]
fn one_wrong_byte_is_no_proof_against_the_button() {
    let marked = [(IDENTITY, MARK_IN_IDENTITY), (IDENTITY, MARK_IN_IDENTITY + 1)];
    let headed = [(HEADER, 0), (HEADER, STATE_AT), (HEADER, 3)];
    for (span, offset) in marked.into_iter().chain(headed) {
        let wrong = location_answers_once(span, offset, TransferOutcome::Answer(WRONG_BYTE));
        assert_eq!(verdict_on_the_button(applied(), wrong), ButtonVerdict::Button(button()), "{span:?} + {offset}");
    }
}

#[test]
fn a_location_that_stays_silent_settles_nothing() {
    let settings = [0x00, 0x04, PORT_MODE_AT].map(|location| (SETTINGS_BANK, location));
    let identity = [0x0A, 0x0C].map(|location| (IDENTITY_BANK, location));
    for (bank, location) in settings.into_iter().chain(identity) {
        let hold = |mock: &MockDaliTransport| {
            let cut = |held: u8, mut locations: Vec<Option<u8>>| {
                locations.truncate(if held == bank { location } else { locations.len() });
                mock.hold_memory_bank24(BUTTON, held, locations);
            };
            cut(IDENTITY_BANK, identity_bank(SETTINGS_BANK));
            cut(SETTINGS_BANK, settings_bank(applied()));
        };
        let (outcome, verdicts, _) = judge(hold, &[BUTTON], undisturbed());
        assert_eq!(outcome, Ok(()));
        assert!(matches!(verdicts.as_slice(), [(BUTTON, ButtonVerdict::Unsettled(_))]), "{bank}: {verdicts:?}");
    }
}

#[test]
fn one_garbled_answer_does_not_cost_the_button() {
    let garbled: Disturbance = Box::new(|_, frame, reads| {
        (is_read(frame) && reads == READS_BEFORE_THE_DISTURBANCE).then_some(TransferOutcome::CorruptedInWindow)
    });
    assert_eq!(verdict_on_the_button(applied(), garbled), ButtonVerdict::Button(button()));
}

#[test]
fn a_pointer_another_master_moved_is_read_again_from_the_start() {
    let mut moved = false;
    let foreign: Disturbance = Box::new(move |mock, frame, reads| {
        let due = !moved && !is_read(frame) && reads >= READS_BEFORE_THE_DISTURBANCE;
        if due {
            moved = true;
            stage_as_another_master(mock);
        }
        None
    });
    let hold = |mock: &MockDaliTransport| hold_button(mock, applied());
    let (_, verdicts, frames) = judge(hold, &[BUTTON], foreign);
    assert_eq!(verdicts, vec![(BUTTON, ButtonVerdict::Button(button()))]);
    let identity_start = Special103Command::Dtr0.frame(0x03).as_bytes();
    let starts = frames.iter().filter(|frame| **frame == identity_start).count();
    assert_eq!(starts, 2, "the pointer was moved, so the identity was read again");
}

#[test]
fn a_foreign_frame_in_the_answer_window_does_not_cost_the_button() {
    let mut due = true;
    let foreign: Disturbance = Box::new(move |_, frame, reads| {
        let hit = due && !is_read(frame) && reads == READS_BEFORE_THE_DISTURBANCE;
        due &= !hit;
        hit.then_some(TransferOutcome::ForeignInWindow)
    });
    assert_eq!(verdict_on_the_button(applied(), foreign), ButtonVerdict::Button(button()));
}

fn stage_as_another_master(mock: &mut MockDaliTransport) {
    let frame = Special103Command::Dtr0.frame(FOREIGN_OFFSET).as_bytes();
    mock.exchange_frame24_with_settle(frame, false, 0).expect("the mock stages it");
}

#[test]
fn a_bus_that_never_calms_leaves_the_device_unsettled_and_the_next_one_is_still_read() {
    let button_read = device_frame(BUTTON, Device103Command::ReadMemoryLocation);
    let noisy: Disturbance = Box::new(move |_, frame, _| {
        (frame == button_read).then_some(TransferOutcome::CorruptedInWindow)
    });
    let hold = |mock: &MockDaliTransport| {
        hold_button(mock, applied());
        mock.hold_memory_bank24(PANEL, IDENTITY_BANK, identity_bank(1));
    };
    let (outcome, verdicts, _) = judge(hold, &[BUTTON, PANEL], noisy);
    assert_eq!(outcome, Ok(()));
    let expected = vec![
        (BUTTON, ButtonVerdict::Unsettled(BUS_CONTENDED_MESSAGE)),
        (PANEL, ButtonVerdict::NotAButton),
    ];
    assert_eq!(verdicts, expected);
}

#[test]
fn a_device_that_shows_no_bank_at_all_is_left_unsettled() {
    let (outcome, verdicts, _) = judge(|_| {}, &[PANEL], undisturbed());
    assert_eq!(outcome, Ok(()));
    assert!(matches!(verdicts.as_slice(), [(PANEL, ButtonVerdict::Unsettled(_))]), "{verdicts:?}");
}

#[test]
fn an_operator_ends_the_read_and_nothing_is_said_of_the_device() {
    let gate = Arc::new(WireActivity::new());
    let arrival = Arc::clone(&gate);
    let disturb: Disturbance = Box::new(move |_, _, reads| {
        if reads == READS_BEFORE_THE_DISTURBANCE {
            arrival.note_arrival(WirePriority::Interactive);
        }
        None
    });
    let mock = MockDaliTransport::new();
    hold_button(&mock, applied());
    let wire = Arc::new(Mutex::new(Wire { mock, reads: 0, disturb }));
    let mut controller = DaliController::new(Arc::clone(&wire), Box::new(StoppedClock::at(0)));
    let lease = WireLease::new(gate, WirePriority::Attended, YieldGranularity::Frame);
    let mut verdicts = Vec::new();
    let outcome = controller.with_wire_lease(lease, |controller| {
        recognise_buttons(controller, &[BUTTON, PANEL], &|_| None, &mut |short, verdict| verdicts.push((short, verdict)))
    });
    assert_eq!(outcome, Err(SemanticDaliError::OperationFailed(PREEMPTED_MESSAGE)));
    assert_eq!(verdicts, Vec::new());
}
