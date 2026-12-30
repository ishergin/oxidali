use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusEventPayload, DaliSetTargetStateCommand, DaliTargetScope, DaliTargetStateAppliedEvent, DeliveryStatus, LightSetpoint,
    Origin, PowerState, RuntimeSource,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::{
    spawn_dali_worker_with_sources, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock, WorkerSources,
    DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::dev105::NoFirmwareBlocks;
use dali2rust_domain::rooms::{RoomLamp, TableLight, TableLightReadPort};
use dali2rust_platform::dali::WireActivity;
use dali2rust_test_support::{publish_queued, recv_confirmation_for, recv_event_matching};
use support::ReadPortDouble;

mod support;

const DEADLINE: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(200);
const INBOX: usize = 64;
const GROUP: u8 = 3;
const TOLD: u64 = 40;
const ON: LightSetpoint = LightSetpoint { power: PowerState::On, level: None, color: None };

struct Table {
    light: TableLight,
    asked: Mutex<Vec<DaliSetTargetStateCommand>>,
}

impl TableLightReadPort for Table {
    fn light_of(&self, command: &DaliSetTargetStateCommand) -> TableLight {
        self.asked.lock().expect("asked lock").push(command.clone());
        self.light.clone()
    }
}

struct Bench {
    _host: BusHost,
    publisher: BusPublisher,
    events: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    wire: Arc<Mutex<MockDaliTransport>>,
    table: Arc<Table>,
}

fn each(levels: &[(u8, u8)]) -> TableLight {
    TableLight::Each(levels.iter().map(|(id, level)| (RoomLamp { adapter_id: 0, id: *id }, *level)).collect())
}

fn to_the_group(setpoint: LightSetpoint) -> DaliSetTargetStateCommand {
    DaliSetTargetStateCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Group,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        setpoint,
        hold_hcl: true,
    }
}

impl Bench {
    fn with(light: TableLight) -> Self {
        let (host, publisher, (rx, events, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            let worker = reg.subscribe_commands(INBOX, DALI_WORKER_HANDLED_COMMANDS);
            (worker, reg.subscribe_events(INBOX, &["DaliTargetStateAppliedEvent"]), reg.subscribe_confirmations(INBOX))
        });
        let wire = Arc::new(Mutex::new(MockDaliTransport::new()));
        let table = Arc::new(Table { light, asked: Mutex::default() });
        let registry = ReadPortDouble { bound: vec![(1, 10), (2, 11)], ..ReadPortDouble::default() };
        let _worker = spawn_dali_worker_with_sources(
            rx,
            DaliController::new(Arc::clone(&wire), Box::new(StdClock::new())),
            DaliRuntimeConfig::default(),
            Arc::new(registry),
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            Arc::new(WireActivity::new()),
            Arc::new(CorrelationIdAllocator::new()),
            WorkerSources { firmware: Arc::new(NoFirmwareBlocks), table: Arc::clone(&table) as _ },
        );
        Self { _host: host, publisher, events, confirmations, wire, table }
    }

    fn told(&self, command: DaliSetTargetStateCommand) {
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, TOLD, BusId::default().0, Some(Origin::Mqtt), command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
        let answer = recv_confirmation_for(&self.confirmations, TOLD, DEADLINE);
        assert_eq!(answer.status, DeliveryStatus::Ok, "{answer:?}");
    }

    fn sent(&self) -> Vec<u16> {
        self.wire.lock().expect("mock lock").sent_frames()
    }

    fn applied(&self) -> DaliTargetStateAppliedEvent {
        match recv_event_matching(&self.events, DEADLINE, |_| true).payload.clone() {
            BusEventPayload::DaliTargetStateAppliedEvent(applied) => applied,
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_group_of_one_brightness_is_told_it_in_the_same_command() {
    let bench = Bench::with(TableLight::Whole(100));
    bench.told(to_the_group(ON));
    assert_eq!(bench.sent(), [0x8664]);
    let applied = bench.applied();
    assert_eq!((applied.scope, applied.setpoint.level, applied.source), (DaliTargetScope::Group, Some(100), RuntimeSource::Mqtt));
}

#[test]
fn a_group_of_several_is_lit_lamp_by_lamp_before_the_rest_goes_to_its_last_level() {
    let bench = Bench::with(each(&[(1, 100), (2, 80)]));
    bench.told(to_the_group(ON));
    assert_eq!(bench.sent(), [0x1464, 0x1650, 0x870A]);
    for level in [100, 80] {
        let applied = bench.applied();
        let told = (applied.scope, applied.setpoint.level, applied.source, applied.hold_hcl);
        assert_eq!(told, (DaliTargetScope::VirtualLamp, Some(level), RuntimeSource::Mqtt, true));
    }
    let later = std::iter::from_fn(|| bench.confirmations.recv_timeout(QUIET).ok());
    let answers = later.filter(|frame| matches!(frame, BusFrame::Confirmation(one) if one.meta.correlation_id == TOLD));
    assert_eq!(answers.count(), 0, "one command has one answer");
}

#[test]
fn a_command_that_names_its_level_or_switches_off_never_asks_the_table() {
    let bench = Bench::with(TableLight::Whole(100));
    bench.told(to_the_group(LightSetpoint { level: Some(30), ..ON }));
    bench.told(to_the_group(LightSetpoint { power: PowerState::Off, ..ON }));
    bench.told(to_the_group(LightSetpoint { power: PowerState::Unknown, level: Some(31), ..ON }));
    assert_eq!(bench.sent(), [0x861E, 0x8600, 0x861F]);
    assert_eq!(*bench.table.asked.lock().expect("asked lock"), []);
}

#[test]
fn a_light_the_table_says_nothing_of_goes_to_its_last_level() {
    let bench = Bench::with(TableLight::AsTold);
    bench.told(to_the_group(ON));
    assert_eq!(bench.sent(), [0x870A]);
    assert_eq!(*bench.table.asked.lock().expect("asked lock"), [to_the_group(ON)]);
}
