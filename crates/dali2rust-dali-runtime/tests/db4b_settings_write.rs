mod support;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ButtonIdentity, ButtonPortMode, Dali103ButtonSettingsReadCommand,
    Dali103ButtonSettingsStageCommand, Dali103ButtonSettingsWriteCommand, Dali103EventSetupCommand, Dali103KnobRecentreCommand,
    Dali103ScanCommand, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock, DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::db4b::record::bank::{LOCKED, SETTINGS_BANK};
use dali2rust_domain::dali::db4b::record::{PortMode, SettingsWriter};
use dali2rust_domain::dali::db4b::{crc16, identity_bytes, settings_chunks, RecordState, Settings, SettingsHeader, HEADER_LEN};
use dali2rust_domain::dali::dev103::instance_type::{ABSOLUTE_INPUT, PUSH_BUTTON};
use dali2rust_domain::dali::dev103::{
    Device103Address, Device103Command, EventScheme, Instance103Command, InstanceAddress, Special103Command,
};
use dali2rust_domain::registry::ButtonSettingsCopy;
use dali2rust_gear_model::device_memory::ButtonSpec;
use dali2rust_gear_model::input_device::{instances_of, DeviceFleet, InputDeviceSpec};
use dali2rust_platform::dali::{DaliTransport, Frame24Error, TransferOutcome, WireActivity, WirePriority};
use dali2rust_platform::liveness::LivenessBeat;
use dali2rust_registry_runtime::{
    spawn_registry_worker, RegistryStore, RegistryWorkerCounters, SlicePersistence, REGISTRY_EVENTS_HANDLED_EVENTS,
    REGISTRY_WORKER_HANDLED_COMMANDS,
};
use dali2rust_test_support::{publish_queued, recv_confirmation_for, wait_until};
use support::next_signal_within;

const ADAPTER: u8 = 0;
const BUTTON: u8 = 2;
const PANEL: u8 = 0;
const ABSENT: u8 = 40;
const DEVICES: usize = 4;
const INBOX: usize = 256;
const WAIT: Duration = Duration::from_secs(60);
const LIVENESS_BUDGET_MS: u32 = 60_000;
const BY_DEVICE_AND_INSTANCE: Option<u8> = Some(2);
const FACTORY_SCHEME: u8 = 0;
const OTHER_SERIAL: [u8; 8] = [0xDB, 0x4B, 9, 9, 9, 9, 9, 9];
const OTHER_GENERATION: u16 = 40;
const ONE_WRONG_BIT: u8 = 0b10;
const SCAN: u64 = 10;
const READ: u64 = 11;
const WRITE: u64 = 12;
const SETUP: u64 = 13;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    ButtonGoes,
    FrameLost,
    AnswerLost,
    AnswerGarbled,
    AnswerWrong,
    ForeignFrame,
    OperatorArrives,
    FirstReturns,
}

struct Line {
    sim: SimDaliTransport,
    gate: Arc<WireActivity>,
    fault: Option<(Fault, usize)>,
    exchanges: usize,
    sent: Vec<[u8; 3]>,
    later_banks: MockDaliTransport,
    interruption: Option<(usize, Box<dyn FnOnce() + Send>)>,
}

impl Line {
    fn interrupt(&mut self) {
        if let Some((_, happen)) = self.interruption.take_if(|(at, _)| *at == self.exchanges) {
            happen();
        }
    }

    fn hears(&mut self, frame: [u8; 3], answered: bool, settle: u32) -> Result<TransferOutcome, Frame24Error<()>> {
        let later = self.later_banks.exchange_frame24_with_settle(frame, answered, settle)?;
        let own = self.sim.exchange_frame24_with_settle(frame, answered, settle).map_err(|_| Frame24Error::Unsupported)?;
        Ok(if matches!(later, TransferOutcome::Answer(_)) { later } else { own })
    }

    fn strike(&self) -> Option<Fault> {
        let (fault, at) = self.fault?;
        let struck = self.exchanges == at || fault == Fault::ButtonGoes && self.exchanges > at;
        struck.then_some(fault)
    }
}

fn wrong(heard: TransferOutcome) -> TransferOutcome {
    match heard {
        TransferOutcome::Answer(byte) => TransferOutcome::Answer(byte ^ ONE_WRONG_BIT),
        other => other,
    }
}

impl DaliTransport for Line {
    type Error = ();

    fn exchange_frame_with_settle(&mut self, frame: u16, answered: bool, settle: u32) -> Result<TransferOutcome, ()> {
        self.sim.exchange_frame_with_settle(frame, answered, settle).map_err(|never| match never {})
    }

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        answered: bool,
        settle: u32,
    ) -> Result<TransferOutcome, Frame24Error<()>> {
        self.interrupt();
        let struck = self.strike();
        self.exchanges += 1;
        self.sent.push(frame);
        if struck == Some(Fault::OperatorArrives) {
            self.gate.note_arrival(WirePriority::Interactive);
        }
        if struck == Some(Fault::FirstReturns) {
            self.sim.input_fleet_mut().set_on_the_line(0, true);
        }
        match struck {
            Some(Fault::ButtonGoes | Fault::FrameLost | Fault::FirstReturns) => return Ok(TransferOutcome::NoAnswer),
            Some(Fault::ForeignFrame) => return Ok(TransferOutcome::ForeignInWindow),
            _ => {}
        }
        let heard = self.hears(frame, answered, settle)?;
        Ok(match struck {
            Some(Fault::AnswerLost) => TransferOutcome::NoAnswer,
            Some(Fault::AnswerGarbled) => TransferOutcome::CorruptedInWindow,
            Some(Fault::AnswerWrong) => wrong(heard),
            _ => heard,
        })
    }

    fn supports_frame24(&self) -> bool {
        true
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

struct Stack {
    store: Arc<RegistryStore>,
    publisher: BusPublisher,
    transport: Arc<Mutex<Line>>,
    signals: BusSubscriberRx,
    port_modes: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    flash: Arc<InMemorySliceStore>,
    _host: BusHost,
}

impl Stack {
    fn on_the_wire() -> Self {
        let gate = Arc::new(WireActivity::new());
        let sim = SimDaliTransport::new(Vec::new()).with_demo_input_devices();
        let transport = Arc::new(Mutex::new(Line { sim, gate, fault: None, exchanges: 0, sent: Vec::new(), later_banks: MockDaliTransport::new(), interruption: None }));
        Self::started(transport, Arc::new(InMemorySliceStore::new()))
    }

    fn rebooted(self) -> Self {
        let flash = Arc::new(self.flash.cloned());
        Self::started(Arc::clone(&self.transport), flash)
    }

    fn in_flash(&self) -> RegistryStore {
        let store = RegistryStore::with_adapter_count(1);
        store.hydrate_from_store(self.flash.as_ref(), 1);
        store
    }

    fn started(transport: Arc<Mutex<Line>>, flash: Arc<InMemorySliceStore>) -> Self {
        let (host, publisher, (dali_rx, registry_rx, signals, port_modes, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(INBOX, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_commands_and_events(INBOX, REGISTRY_WORKER_HANDLED_COMMANDS, REGISTRY_EVENTS_HANDLED_EVENTS),
                reg.subscribe_events(INBOX, &["OperationWorkerSignalEvent"]),
                reg.subscribe_events(INBOX, &["ButtonPortModeChangedEvent"]),
                reg.subscribe_confirmations(INBOX),
            )
        });
        let store = Arc::new(RegistryStore::with_adapter_count(1));
        store.hydrate_from_store(flash.as_ref(), 1);
        spawn_registry_worker(
            registry_rx,
            publisher.clone(),
            BusId::default(),
            1,
            Arc::clone(&store),
            Arc::new(RegistryWorkerCounters::default()),
            Some(SlicePersistence::registry_owned_only(Arc::clone(&flash) as _)),
            Arc::new(LivenessBeat::new("test", LIVENESS_BUDGET_MS)),
        );
        let gate = Arc::clone(&transport.lock().expect("wire lock").gate);
        spawn_dali_worker(
            dali_rx,
            DaliController::new(Arc::clone(&transport), Box::new(StdClock::new())),
            DaliRuntimeConfig::default(),
            Arc::clone(&store) as _,
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            gate,
            Arc::new(CorrelationIdAllocator::new()),
        );
        Self { store, publisher, transport, signals, port_modes, confirmations, flash, _host: host }
    }

    fn scanned() -> Self {
        let stack = Self::on_the_wire();
        stack.publish(SCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
        wait_until(|| stack.store.input_device_summaries(ADAPTER).len() == DEVICES, WAIT);
        stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
        assert_eq!(stack.outcome(READ), Ok(()));
        wait_until(|| stack.copy().is_some(), WAIT);
        stack
    }

    fn publish(&self, correlation_id: u64, payload: impl Into<BusCommandPayload>) {
        self.publish_from(Origin::Api, correlation_id, payload);
    }

    fn publish_from(&self, origin: Origin, correlation_id: u64, payload: impl Into<BusCommandPayload>) {
        let bus_id = BusId::default().0;
        let command: BusCommandPayload = payload.into();
        let envelope =
            dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, bus_id, Some(origin), command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn answers_as(&self, serial: [u8; 8]) {
        self.answer_with(serial, PortMode::EncoderAndTwoKeys, OTHER_GENERATION);
    }

    fn answer_with(&self, serial: [u8; 8], mode: PortMode, generation: u16) {
        let identity = identity_bytes(&ButtonIdentity { serial, gtin: None, firmware: None, hardware: None });
        let button = InputDeviceSpec {
            short_address: Some(BUTTON),
            random_address: 0,
            application_controller: true,
            manual_config: None,
            button: Some(ButtonSpec { identity, port_mode: mode, generation }),
            instances: instances_of(mode),
        };
        *self.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(vec![button]);
    }

    fn write(&self, settings: &Settings, base_generation: u16, chunks: usize) -> Result<(), String> {
        self.write_in_mode(settings, base_generation, chunks, None)
    }

    fn write_in_mode(
        &self,
        settings: &Settings,
        base_generation: u16,
        chunks: usize,
        application_controller: Option<bool>,
    ) -> Result<(), String> {
        for (chunk_index, bytes) in settings_chunks(settings).take(chunks) {
            self.publish(WRITE, Dali103ButtonSettingsStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
        }
        let (registry_adapter_id, short_address) = (ADAPTER, BUTTON);
        let write = Dali103ButtonSettingsWriteCommand { registry_adapter_id, short_address, base_generation, application_controller };
        self.publish(WRITE, write);
        self.outcome(WRITE)
    }

    fn locations_read(&self) -> usize {
        let read = Device103Command::ReadMemoryLocation.frame(Device103Address::Short(BUTTON)).as_bytes();
        self.transport.lock().expect("wire lock").sent.iter().filter(|frame| **frame == read).count()
    }

    fn outcome(&self, correlation_id: u64) -> Result<(), String> {
        let signal = next_signal_within(&self.signals, correlation_id, WAIT).expect("the operation ends");
        signal.error.map_or(Ok(()), |error| Err(error.message.as_str().to_string()))
    }

    fn copy(&self) -> Option<ButtonSettingsCopy> {
        self.store.input_device_button_settings(ADAPTER, BUTTON)
    }

    fn keys(&self, short_address: u8) -> Vec<(u8, Option<u8>, Option<u8>)> {
        let device = self.store.input_device_detail(ADAPTER, short_address).expect("a listed device");
        device.instances.iter().map(|i| (i.instance_number, i.instance_type, i.event_scheme.value)).collect()
    }

    fn keys_with_a_led(&self) -> Vec<u8> {
        let device = self.store.input_device_detail(ADAPTER, BUTTON).expect("the button");
        device.instances.iter().filter(|key| key.feedback_map().is_some()).map(|key| key.instance_number).collect()
    }

    fn scheme_on_the_wire(&self, short_address: u8, instance: u8) -> TransferOutcome {
        let address = Device103Address::Short(short_address);
        let query = Instance103Command::QueryEventScheme.frame(address, InstanceAddress::Number(instance));
        self.transport.lock().expect("wire lock").sim.input_fleet_mut().exchange24(query.as_bytes(), true)
    }

    fn header_on_the_wire(&self) -> [u8; HEADER_LEN] {
        let mut line = self.transport.lock().expect("wire lock");
        let fleet = line.sim.input_fleet_mut();
        fleet.exchange24(Special103Command::Dtr1.frame(SETTINGS_BANK).as_bytes(), false);
        fleet.exchange24(Special103Command::Dtr0.frame(0).as_bytes(), false);
        let read = Device103Command::ReadMemoryLocation.frame(Device103Address::Short(BUTTON)).as_bytes();
        std::array::from_fn(|_| match fleet.exchange24(read, true) {
            TransferOutcome::Answer(byte) => byte,
            silence => panic!("the header is {silence:?}"),
        })
    }

    fn strike_at(&self, fault: Fault, at: usize) {
        let mut line = self.transport.lock().expect("wire lock");
        (line.fault, line.exchanges) = (Some((fault, at)), 0);
    }

    fn heal(&self) -> bool {
        let mut line = self.transport.lock().expect("wire lock");
        line.fault.take().is_some_and(|(_, at)| line.exchanges > at)
    }

    fn port_mode_moves(&self) -> usize {
        std::iter::from_fn(|| self.port_modes.try_recv().ok())
            .filter(|frame| {
                matches!(frame, BusFrame::Event(ev)
                    if matches!(&ev.payload, BusEventPayload::ButtonPortModeChangedEvent(moved) if moved.short_address == BUTTON))
            })
            .count()
    }
}

fn settings(mode: PortMode, indicators: bool) -> Settings {
    SettingsWriter::new(mode).indicators(indicators).finish().expect("a valid record")
}

const WHOLE: usize = usize::MAX;

#[test]
fn a_written_record_is_in_force_and_in_the_registry_when_the_operation_ends() {
    let stack = Stack::scanned();
    let (base, wanted) = (stack.copy().expect("a copy"), settings(PortMode::FourKeys, true));
    assert!(stack.keys(BUTTON).iter().all(|(_, _, scheme)| scheme.is_none()), "a scan reads no scheme");
    assert_eq!(stack.write(&wanted, base.generation, WHOLE), Ok(()));
    let copy = |stack: &Stack| stack.copy().map(|copy| (copy.generation, copy.settings));
    wait_until(|| copy(&stack) == Some((base.generation + 1, wanted)), WAIT);
    wait_until(|| stack.keys(BUTTON).iter().all(|(_, _, scheme)| *scheme == BY_DEVICE_AND_INSTANCE), WAIT);
    assert_eq!(stack.port_mode_moves(), 0);
    let stale = stack.write(&settings(PortMode::FourKeys, false), base.generation, WHOLE);
    assert_eq!(stale, Err("settings_changed".to_string()));
    assert_eq!(copy(&stack), Some((base.generation + 1, wanted)));
}

#[test]
fn indicators_fitted_or_taken_off_after_the_scan_are_read_with_the_settings() {
    let stack = Stack::scanned();
    let mut generation = stack.copy().expect("a copy").generation;
    assert_eq!(stack.keys_with_a_led(), Vec::<u8>::new());
    for (indicators, lit) in [(true, vec![0, 1, 2, 3]), (false, Vec::new())] {
        assert_eq!(stack.write(&settings(PortMode::FourKeys, indicators), generation, WHOLE), Ok(()));
        wait_until(|| stack.keys_with_a_led() == lit, WAIT);
        generation += 1;
    }
}

#[test]
fn a_mode_chosen_with_the_settings_switches_the_buttons_own_controller_and_nothing_else_does() {
    let stack = Stack::scanned();
    let acts = |stack: &Stack| stack.store.button_presence(ADAPTER, BUTTON).expect("a button").fallback_armed;
    let mut generation = stack.copy().expect("a copy").generation;
    for (indicators, chosen, expected) in [(true, Some(false), false), (false, None, false), (true, Some(true), true)] {
        let written = stack.write_in_mode(&settings(PortMode::FourKeys, indicators), generation, WHOLE, chosen);
        assert_eq!(written, Ok(()));
        wait_until(|| acts(&stack) == Some(expected), WAIT);
        generation += 1;
    }
}

#[test]
fn a_save_leaves_the_keys_alone_once_their_events_are_set_up() {
    let stack = Stack::scanned();
    stack.publish(SETUP, Dali103EventSetupCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(SETUP), Ok(()));
    wait_until(|| stack.keys(BUTTON).iter().all(|(_, _, scheme)| *scheme == BY_DEVICE_AND_INSTANCE), WAIT);
    let device = usize::from(BUTTON);
    let mut line = stack.transport.lock().expect("wire lock");
    line.sim.input_fleet_mut().commission_instance(device, 3, FACTORY_SCHEME, u8::MAX);
    drop(line);
    let base = stack.copy().expect("a copy").generation;
    assert_eq!(stack.write(&settings(PortMode::FourKeys, true), base, WHOLE), Ok(()));
    assert_eq!(stack.scheme_on_the_wire(BUTTON, 3), TransferOutcome::Answer(FACTORY_SCHEME), "a save asked no key");
}

#[test]
fn another_port_mode_lists_the_keys_anew_and_sets_their_events_up() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy").generation;
    assert_eq!(stack.write(&settings(PortMode::EncoderAndTwoKeys, false), base, WHOLE), Ok(()));
    let listed = [
        (0, Some(ABSOLUTE_INPUT), BY_DEVICE_AND_INSTANCE),
        (1, Some(PUSH_BUTTON), BY_DEVICE_AND_INSTANCE),
        (2, Some(PUSH_BUTTON), BY_DEVICE_AND_INSTANCE),
    ];
    wait_until(|| stack.keys(BUTTON) == listed, WAIT);
    let mut moves = 0;
    wait_until(|| {
        moves += stack.port_mode_moves();
        moves == 1
    }, WAIT);
    let button = stack.store.input_device_button(ADAPTER, BUTTON).expect("the button");
    assert_eq!(button.port_mode, Some(ButtonPortMode::EncoderAndTwoKeys));
}

fn in_force_at(generation: u16, wanted: &Settings) -> SettingsHeader {
    SettingsHeader { state: RecordState::Applied, lock: LOCKED, generation, checksum: crc16(wanted.bytes()) }
}

fn assert_every_key_set_up(stack: &Stack, wanted: &Settings, place: &str) {
    let keys = wanted.port_mode().instances();
    let set_up = |(_, _, scheme): &(u8, Option<u8>, Option<u8>)| *scheme == BY_DEVICE_AND_INSTANCE;
    wait_until(|| stack.keys(BUTTON).len() == keys && stack.keys(BUTTON).iter().all(set_up), WAIT);
    assert_schemes_on_the_wire(stack, wanted, place);
}

fn assert_schemes_on_the_wire(stack: &Stack, wanted: &Settings, place: &str) {
    for key in 0..wanted.port_mode().instances() as u8 {
        assert_eq!(stack.scheme_on_the_wire(BUTTON, key), TransferOutcome::Answer(2), "key {key}, {place}");
    }
}

fn sweep(fault: Fault, records: [Settings; 2]) -> BTreeSet<String> {
    let stack = Stack::scanned();
    stack.publish(SETUP, Dali103EventSetupCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(SETUP), Ok(()));
    let mut base = stack.copy().expect("a copy").generation;
    let mut told_after_the_commit = BTreeSet::new();
    for (at, wanted) in (0..).zip(records.iter().cycle()) {
        stack.strike_at(fault, at);
        let first = stack.write(wanted, base, WHOLE);
        let struck = stack.heal();
        let place = format!("{fault:?} at exchange {at}, which ended the first write with {first:?}");
        assert_ne!(first, Err("settings_changed".to_string()), "{place}");
        if first.is_ok() {
            assert_schemes_on_the_wire(&stack, wanted, &place);
        }
        let cut = SettingsHeader::parse(&stack.header_on_the_wire()).expect("a header");
        if cut.generation != base {
            told_after_the_commit.extend(first.err());
        }
        if fault != Fault::ButtonGoes {
            assert!(cut.is_settled(), "{place}");
        }
        assert_eq!(stack.write(wanted, base, WHOLE), Ok(()), "{place}");
        base = base.wrapping_add(1);
        assert_eq!(SettingsHeader::parse(&stack.header_on_the_wire()), Some(in_force_at(base, wanted)), "{place}");
        wait_until(|| stack.copy().is_some_and(|copy| (copy.generation, &copy.settings) == (base, wanted)), WAIT);
        assert_every_key_set_up(&stack, wanted, &place);
        let with_a_led = if wanted.indicators_fitted() { wanted.port_mode().instances() } else { 0 };
        wait_until(|| stack.keys_with_a_led().len() == with_a_led, WAIT);
        if !struck {
            break;
        }
    }
    told_after_the_commit
}

const FAULTS: [Fault; 5] =
    [Fault::ButtonGoes, Fault::FrameLost, Fault::AnswerLost, Fault::ForeignFrame, Fault::OperatorArrives];

fn told_after_the_commit(records: [Settings; 2]) -> BTreeSet<String> {
    std::thread::scope(|scope| {
        let sweeps = FAULTS.map(|fault| scope.spawn(move || sweep(fault, records)));
        sweeps.into_iter().flat_map(|sweep| sweep.join().expect("the sweep of a fault")).collect()
    })
}

#[test]
fn a_write_cut_at_any_exchange_is_finished_by_the_same_request() {
    let told = told_after_the_commit([true, false].map(|indicators| settings(PortMode::FourKeys, indicators)));
    let causes = ["button_events_not_set_up", "button_lock_not_restored", "button_settings_result_unknown", "preempted"];
    assert_eq!(told, causes.map(String::from).into());
}

#[test]
fn a_change_of_the_port_mode_cut_at_any_exchange_is_finished_by_the_same_request() {
    let told = told_after_the_commit([PortMode::EncoderAndTwoKeys, PortMode::FourKeys].map(|mode| settings(mode, false)));
    let causes = ["button_events_not_set_up", "button_settings_result_unknown", "preempted"];
    assert_eq!(told, causes.map(String::from).into());
}

#[test]
fn an_unchanged_header_is_not_proof_of_identity_for_a_write() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    let before = stack.header_on_the_wire();
    stack.answer_with(OTHER_SERIAL, base.settings.port_mode(), base.generation);
    assert_eq!(stack.header_on_the_wire(), before);
    stack.transport.lock().expect("wire lock").sent.clear();
    let poll = Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON };
    stack.publish_from(Origin::Poller, READ, poll);
    wait_until(|| stack.locations_read() == HEADER_LEN, WAIT);
    assert_eq!(stack.write(&base.settings, base.generation, WHOLE), Err("button_replaced".to_string()));
    assert_eq!(stack.header_on_the_wire(), before);
    wait_until(|| stack.copy().is_none(), WAIT);
}

#[test]
fn a_person_who_reads_a_replaced_button_with_the_same_settings_is_told_of_it() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    let before = stack.header_on_the_wire();
    stack.answer_with(OTHER_SERIAL, base.settings.port_mode(), base.generation);
    assert_eq!(stack.header_on_the_wire(), before);
    stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(READ), Err("button_replaced".to_string()));
    wait_until(|| stack.store.input_device_button(ADAPTER, BUTTON).is_some_and(|it| it.identity.serial == OTHER_SERIAL), WAIT);
    assert_eq!(stack.copy(), None);
}

#[test]
fn a_replacement_with_the_same_generation_never_gets_the_old_buttons_write() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    stack.answer_with(OTHER_SERIAL, base.settings.port_mode(), base.generation);
    let before = stack.header_on_the_wire();
    let wanted = settings(PortMode::FourKeys, true);
    assert_eq!(stack.write(&wanted, base.generation, WHOLE), Err("button_replaced".to_string()));
    assert_eq!(stack.header_on_the_wire(), before);
    wait_until(|| stack.store.input_device_button(ADAPTER, BUTTON).is_some_and(|it| it.identity.serial == OTHER_SERIAL), WAIT);
    assert_eq!(stack.copy(), None);
}

#[test]
fn a_button_replaced_since_the_scan_is_identified_again_and_its_record_is_not_taken_for_the_old_one() {
    let stack = Stack::scanned();
    let read = || Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON };
    stack.answers_as(OTHER_SERIAL);
    stack.publish(READ, read());
    assert_eq!(stack.outcome(READ), Err("button_replaced".to_string()));
    let serial = || stack.store.input_device_button(ADAPTER, BUTTON).map(|button| button.identity.serial);
    wait_until(|| serial() == Some(OTHER_SERIAL), WAIT);
    assert_eq!(stack.copy(), None, "the old button's copy went with it");
    stack.publish(READ, read());
    assert_eq!(stack.outcome(READ), Ok(()));
    wait_until(|| stack.copy().is_some_and(|copy| copy.generation == OTHER_GENERATION), WAIT);
}

#[test]
fn a_write_whose_verdict_was_lost_is_known_as_ours_by_the_next_reading() {
    let stack = Stack::scanned();
    let mut settled = 0;
    for at in 0.. {
        let ButtonSettingsCopy { generation: base, settings: known, .. } = stack.copy().expect("a copy");
        let lit = settings(PortMode::FourKeys, true);
        let wanted = if known == lit { settings(PortMode::FourKeys, false) } else { lit };
        stack.strike_at(Fault::ButtonGoes, at);
        let ended = stack.write(&wanted, base, WHOLE);
        let struck = stack.heal();
        if !struck {
            break;
        }
        let held = SettingsHeader::parse(&stack.header_on_the_wire()).expect("a header").generation;
        if held == base || ended != Err("button_settings_result_unknown".to_string()) {
            continue;
        }
        stack.strike_at(Fault::ButtonGoes, 0);
        assert!(stack.write(&wanted, base, WHOLE).is_err(), "the button is away");
        stack.heal();
        stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
        assert_eq!(stack.outcome(READ), Ok(()));
        wait_until(|| stack.copy().is_some_and(|copy| copy.generation == held), WAIT);
        assert!(!stack.store.button_changed_elsewhere(ADAPTER, BUTTON), "exchange {at}: {ended:?}");
        settled += 1;
    }
    assert!(settled > 0, "inconclusive: no write lost its verdict");
}

#[test]
fn a_recentre_writes_only_into_the_button_the_registry_knows_at_that_address() {
    let stack = Stack::scanned();
    let recentred = |corr| {
        stack.transport.lock().expect("wire lock").sent.clear();
        stack.publish(corr, Dali103KnobRecentreCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
        let answer = recv_confirmation_for(&stack.confirmations, corr, WAIT);
        let writes = &Special103Command::WriteMemoryLocation.frame(0).as_bytes()[..2];
        let sent = std::mem::take(&mut stack.transport.lock().expect("wire lock").sent);
        let written = sent.iter().any(|frame| frame.starts_with(writes));
        (answer.confirmation.error.as_ref().map(|error| error.message.as_str().to_string()), written)
    };
    assert_eq!(recentred(31), (None, true));
    stack.answers_as(OTHER_SERIAL);
    assert_eq!(recentred(32), (Some("button_replaced".to_string()), false));
    wait_until(|| stack.store.input_device_button(ADAPTER, BUTTON).is_some_and(|it| it.identity.serial == OTHER_SERIAL), WAIT);
    stack.publish(33, Dali103KnobRecentreCommand { registry_adapter_id: ADAPTER, short_address: PANEL });
    let refused = recv_confirmation_for(&stack.confirmations, 33, WAIT).confirmation.error.as_ref().map(|error| error.message.as_str().to_string());
    assert_eq!(refused, Some("not_a_button".to_string()));
}

#[test]
fn a_record_that_lost_a_chunk_never_reaches_the_button() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    let refused = stack.write(&settings(PortMode::FourKeys, true), base.generation, 3);
    assert_eq!(refused, Err("button_settings_incomplete".to_string()));
    for (chunk_index, bytes) in settings_chunks(&settings(PortMode::FourKeys, true)) {
        stack.publish(SETUP, Dali103ButtonSettingsStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
    }
    let of_another_request = stack.write(&settings(PortMode::FourKeys, true), base.generation, 0);
    assert_eq!(of_another_request, Err("button_settings_incomplete".to_string()));
    assert_eq!(stack.copy().map(|copy| copy.generation), Some(base.generation));
}

#[test]
fn setting_events_up_touches_the_scheme_of_the_named_device_only() {
    let stack = Stack::scanned();
    {
        let mut transport = stack.transport.lock().expect("wire lock");
        for (device, instance) in [(0, 0), (2, 0), (2, 3)] {
            transport.sim.input_fleet_mut().commission_instance(device, instance, FACTORY_SCHEME, u8::MAX);
        }
    }
    let setup = |short_address| Dali103EventSetupCommand { registry_adapter_id: ADAPTER, short_address };
    stack.publish(SETUP, setup(BUTTON));
    assert_eq!(stack.outcome(SETUP), Ok(()));
    wait_until(|| stack.keys(BUTTON).iter().all(|(_, _, scheme)| *scheme == BY_DEVICE_AND_INSTANCE), WAIT);
    assert_eq!(stack.scheme_on_the_wire(BUTTON, 3), TransferOutcome::Answer(EventScheme::DeviceInstance.code()));
    assert_eq!(stack.scheme_on_the_wire(PANEL, 0), TransferOutcome::Answer(FACTORY_SCHEME), "nobody asked for it");
    stack.publish(SETUP, setup(ABSENT));
    assert_eq!(stack.outcome(SETUP), Err("device_absent".to_string()));
}

mod db4b_settings_write {
    mod key_saves;
    mod replacements;
    mod statistics;
}
