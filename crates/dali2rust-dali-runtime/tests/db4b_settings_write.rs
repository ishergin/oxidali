mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bus::{
    BusChannel, BusConfig, BusFrame, BusHost, BusId, BusPublisher, BusSubscriberRx, CorrelationIdAllocator,
};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ButtonPortMode, Dali103ButtonSettingsReadCommand,
    Dali103ButtonSettingsStageCommand, Dali103ButtonSettingsWriteCommand, Dali103EventSetupCommand, Dali103ScanCommand,
    Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::{
    spawn_dali_worker, DaliController, DaliRuntimeConfig, DaliWorkerCounters, StdClock, DALI_WORKER_HANDLED_COMMANDS,
};
use dali2rust_domain::dali::db4b::record::{PortMode, SettingsWriter};
use dali2rust_domain::dali::db4b::{settings_chunks, Settings};
use dali2rust_domain::dali::dev103::instance_type::{ABSOLUTE_INPUT, PUSH_BUTTON};
use dali2rust_domain::dali::dev103::{Device103Address, EventScheme, Instance103Command, InstanceAddress};
use dali2rust_domain::registry::ButtonSettingsCopy;
use dali2rust_platform::dali::{TransferOutcome, WireActivity};
use dali2rust_platform::liveness::LivenessBeat;
use dali2rust_registry_runtime::{
    spawn_registry_worker, RegistryStore, RegistryWorkerCounters, REGISTRY_EVENTS_HANDLED_EVENTS,
    REGISTRY_WORKER_HANDLED_COMMANDS,
};
use dali2rust_test_support::{publish_queued, wait_until};
use support::next_signal_within;

const ADAPTER: u8 = 0;
const BUTTON: u8 = 2;
const PANEL: u8 = 0;
const ABSENT: u8 = 40;
const DEVICES: usize = 3;
const INBOX: usize = 256;
const WAIT: Duration = Duration::from_secs(60);
const LIVENESS_BUDGET_MS: u32 = 60_000;
const BY_DEVICE_AND_INSTANCE: Option<u8> = Some(2);
const FACTORY_SCHEME: u8 = 0;
const SCAN: u64 = 10;
const READ: u64 = 11;
const WRITE: u64 = 12;
const SETUP: u64 = 13;

struct Stack {
    store: Arc<RegistryStore>,
    publisher: BusPublisher,
    transport: Arc<Mutex<SimDaliTransport>>,
    signals: BusSubscriberRx,
    port_modes: BusSubscriberRx,
    _host: BusHost,
}

impl Stack {
    fn scanned() -> Self {
        let (host, publisher, (dali_rx, registry_rx, signals, port_modes)) = BusHost::spawn(BusConfig::default(), |reg| {
            (
                reg.subscribe_commands(INBOX, DALI_WORKER_HANDLED_COMMANDS),
                reg.subscribe_commands_and_events(INBOX, REGISTRY_WORKER_HANDLED_COMMANDS, REGISTRY_EVENTS_HANDLED_EVENTS),
                reg.subscribe_events(INBOX, &["OperationWorkerSignalEvent"]),
                reg.subscribe_events(INBOX, &["ButtonPortModeChangedEvent"]),
            )
        });
        let store = Arc::new(RegistryStore::with_adapter_count(1));
        spawn_registry_worker(
            registry_rx,
            publisher.clone(),
            BusId::default(),
            1,
            Arc::clone(&store),
            Arc::new(RegistryWorkerCounters::default()),
            None,
            Arc::new(LivenessBeat::new("test", LIVENESS_BUDGET_MS)),
        );
        let transport = Arc::new(Mutex::new(SimDaliTransport::new(Vec::new()).with_demo_input_devices()));
        spawn_dali_worker(
            dali_rx,
            DaliController::new(Arc::clone(&transport), Box::new(StdClock::new())),
            DaliRuntimeConfig::default(),
            Arc::clone(&store) as _,
            publisher.clone(),
            BusId::default(),
            Arc::new(DaliWorkerCounters::default()),
            Arc::new(WireActivity::new()),
            Arc::new(CorrelationIdAllocator::new()),
        );
        let stack = Self { store, publisher, transport, signals, port_modes, _host: host };
        stack.publish(SCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
        wait_until(|| stack.store.input_device_summaries(ADAPTER).len() == DEVICES, WAIT);
        stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
        assert_eq!(stack.outcome(READ), Ok(()));
        wait_until(|| stack.copy().is_some(), WAIT);
        stack
    }

    fn publish(&self, correlation_id: u64, payload: impl Into<BusCommandPayload>) {
        let bus_id = BusId::default().0;
        let command: BusCommandPayload = payload.into();
        let envelope =
            dali2rust_contracts::bus::command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, bus_id, Some(Origin::Api), command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn write(&self, settings: &Settings, base_generation: u16, chunks: usize) -> Result<(), String> {
        for (chunk_index, bytes) in settings_chunks(settings).take(chunks) {
            self.publish(WRITE, Dali103ButtonSettingsStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
        }
        let write =
            Dali103ButtonSettingsWriteCommand { registry_adapter_id: ADAPTER, short_address: BUTTON, base_generation };
        self.publish(WRITE, write);
        self.outcome(WRITE)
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

    fn scheme_on_the_wire(&self, short_address: u8, instance: u8) -> TransferOutcome {
        let address = Device103Address::Short(short_address);
        let query = Instance103Command::QueryEventScheme.frame(address, InstanceAddress::Number(instance));
        self.transport.lock().expect("wire lock").input_fleet_mut().exchange24(query.as_bytes(), true)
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
    let keys = stack.keys(BUTTON);
    assert_eq!(stack.write(&wanted, base.generation, WHOLE), Ok(()));
    let copy = |stack: &Stack| stack.copy().map(|copy| (copy.generation, copy.settings));
    wait_until(|| copy(&stack) == Some((base.generation + 1, wanted)), WAIT);
    assert_eq!(stack.keys(BUTTON), keys, "the keys keep what was set on them");
    assert_eq!(stack.port_mode_moves(), 0);
    let stale = stack.write(&settings(PortMode::FourKeys, false), base.generation, WHOLE);
    assert_eq!(stale, Err("settings_changed".to_string()));
    assert_eq!(copy(&stack), Some((base.generation + 1, wanted)));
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
    assert_eq!(stack.port_mode_moves(), 1);
    let button = stack.store.input_device_button(ADAPTER, BUTTON).expect("the button");
    assert_eq!(button.port_mode, Some(ButtonPortMode::EncoderAndTwoKeys));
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
            transport.input_fleet_mut().commission_instance(device, instance, FACTORY_SCHEME, u8::MAX);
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
