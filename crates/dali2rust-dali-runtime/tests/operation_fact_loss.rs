mod support;

use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use dali2rust_adapters::dali::transport::sim::SimDaliTransport;
use dali2rust_bus::{BusChannel, BusFrame, BusId, PublishResult};
use dali2rust_contracts::msg::{
    BusCommandPayload, Dali103ApplicationControllerSetCommand, Dali103ButtonStatisticsReadCommand, Dali103InstanceConfigureCommand,
    Dali103ManualConfigSetCommand, Dali103ScanCommand,
    DaliAddressingCommand,
    InstancePatchField, OperationWorkerSignal, OperationWorkerSignalEvent, Origin,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_dali_runtime::DaliWorkerCounters;
use dali2rust_domain::dali::dev103::{Device103Address, Device103Command, EventScheme};
use dali2rust_platform::dali::{DaliTransport, Frame24Error, TransferOutcome};
use dali2rust_test_support::{hold_the_events_ingress_full, try_wait_until};
use support::{
    assert_a_lost_fact_fails_the_operation, closing_signal_unless_lost_as_well, first_conclusive_run,
    spawn_signal_bus, spawn_worker_on, DemoBusOperation, SIGNAL_DEADLINE,
};

const OPERATION_CORRELATION: u64 = 6_000;
const DEMO_GEAR_SHORT: u8 = 3;
const FREE_SHORT: u8 = 40;
const DEMO_PANEL_SHORT: u8 = 0;
const DEMO_SWITCH_SHORT: u8 = 1;
const DEMO_BUTTON_SHORT: u8 = 2;
const DEMO_INSTANCE: u8 = 0;

fn operation_frame(payload: impl Into<BusCommandPayload>) -> BusFrame {
    BusFrame::command(dali2rust_contracts::bus::command_envelope(
        SOURCE_ID_UNSPECIFIED,
        OPERATION_CORRELATION,
        BusId::default().0,
        Some(Origin::Api),
        payload.into(),
    ))
}

fn address_change() -> BusFrame {
    operation_frame(DaliAddressingCommand {
        registry_adapter_id: 0,
        short_address: DEMO_GEAR_SHORT,
        new_short_address: FREE_SHORT,
        verify_after_program: true,
        operation_key: Default::default(),
    })
}

fn event_scheme_patch() -> BusFrame {
    operation_frame(Dali103InstanceConfigureCommand {
        registry_adapter_id: 0,
        short_address: DEMO_PANEL_SHORT,
        instance_number: DEMO_INSTANCE,
        patch_mask: InstancePatchField::EventScheme.bit(),
        event_scheme: EventScheme::Device.code(),
        event_filter: [0; 3],
        event_priority: 0,
        instance_groups: [None; 3],
        timer_multipliers: [None; 4],
        instance_enabled: true,
    })
}

#[test]
fn a_lost_addressing_fact_fails_the_address_change() {
    assert_a_lost_fact_fails_the_operation(&DemoBusOperation {
        frame: address_change,
        correlation_id: OPERATION_CORRELATION,
        announces_start: true,
        lost: "addressing_completed_event_lost",
    });
}

#[test]
fn a_lost_configured_fact_fails_the_instance_configuration() {
    assert_a_lost_fact_fails_the_operation(&DemoBusOperation {
        frame: event_scheme_patch,
        correlation_id: OPERATION_CORRELATION,
        announces_start: false,
        lost: "instance_configured_event_lost",
    });
}

fn input_scan() -> BusFrame {
    operation_frame(Dali103ScanCommand { registry_adapter_id: 0 })
}

struct PausedAtTheBanks {
    bus: SimDaliTransport,
    reached: Option<Sender<()>>,
    resumed: Receiver<()>,
}

impl PausedAtTheBanks {
    fn pause_once(&mut self) {
        if let Some(reached) = self.reached.take() {
            reached.send(()).expect("the test waits for the banks");
            self.resumed.recv().expect("the test resumes the scan");
        }
    }
}

impl DaliTransport for PausedAtTheBanks {
    type Error = <SimDaliTransport as DaliTransport>::Error;

    fn exchange_frame24_with_settle(
        &mut self,
        frame: [u8; 3],
        expects_backward: bool,
        min_idle_us: u32,
    ) -> Result<TransferOutcome, Frame24Error<Self::Error>> {
        let panel = Device103Address::Short(DEMO_PANEL_SHORT);
        if frame == Device103Command::ReadMemoryLocation.frame(panel).as_bytes() {
            self.pause_once();
        }
        self.bus.exchange_frame24_with_settle(frame, expects_backward, min_idle_us)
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
        self.bus.exchange_frame_with_settle(frame, expects_backward, min_idle_us)
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

fn scan_that_loses_a_button_fact(lose: bool) -> Option<OperationWorkerSignalEvent> {
    let (_host, publisher, commands, signals) = spawn_signal_bus();
    let (reached, at_the_banks) = channel();
    let (resume, resumed) = channel();
    let bus = PausedAtTheBanks { bus: SimDaliTransport::demo_bus(), reached: Some(reached), resumed };
    let counters = Arc::new(DaliWorkerCounters::default());
    let _worker = spawn_worker_on(commands, &publisher, &Arc::new(Mutex::new(bus)), &counters);
    assert_eq!(publisher.try_publish(BusChannel::Commands, input_scan()), PublishResult::Queued);
    at_the_banks.recv_timeout(SIGNAL_DEADLINE).expect("the scan reached the memory banks");
    let failed = || counters.event_publish_failed.load(Ordering::Relaxed);
    assert_eq!(failed(), 0, "inconclusive: a fact was lost before the banks were read");
    let ingress = lose.then(|| hold_the_events_ingress_full(&publisher));
    resume.send(()).expect("the scan waits");
    if let Some(ingress) = ingress {
        assert!(try_wait_until(|| failed() > 0, SIGNAL_DEADLINE), "inconclusive: no required publish gave up");
        ingress.release();
    }
    closing_signal_unless_lost_as_well(&signals, OPERATION_CORRELATION, &counters)
}

#[test]
fn a_lost_button_fact_fails_the_input_scan() {
    let open = first_conclusive_run(|| scan_that_loses_a_button_fact(false));
    assert_eq!(open.signal, OperationWorkerSignal::WorkerSucceeded);
    let held = first_conclusive_run(|| scan_that_loses_a_button_fact(true));
    assert_eq!(held.signal, OperationWorkerSignal::WorkerFailed);
    assert_eq!(held.error.expect("a cause").message.as_str(), "button_read_event_lost");
}

fn application_controller_enable() -> BusFrame {
    operation_frame(Dali103ApplicationControllerSetCommand {
        registry_adapter_id: 0,
        short_address: DEMO_SWITCH_SHORT,
        enabled: true,
    })
}

#[test]
fn a_lost_device_fact_fails_the_application_controller_switch() {
    assert_a_lost_fact_fails_the_operation(&DemoBusOperation {
        frame: application_controller_enable,
        correlation_id: OPERATION_CORRELATION,
        announces_start: false,
        lost: "device_configured_event_lost",
    });
}

fn manual_config_hand_back() -> BusFrame {
    operation_frame(Dali103ManualConfigSetCommand {
        registry_adapter_id: 0,
        short_address: DEMO_SWITCH_SHORT,
        instance_number: Some(0),
        part_103: Some(0),
        part_3xx: None,
        feature: None,
    })
}

#[test]
fn a_lost_manual_configuration_fact_fails_the_write() {
    assert_a_lost_fact_fails_the_operation(&DemoBusOperation {
        frame: manual_config_hand_back,
        correlation_id: OPERATION_CORRELATION,
        announces_start: false,
        lost: "manual_config_event_lost",
    });
}

fn statistics_read() -> BusFrame {
    operation_frame(Dali103ButtonStatisticsReadCommand { registry_adapter_id: 0, short_address: DEMO_BUTTON_SHORT })
}

#[test]
fn a_lost_reading_of_the_counters_fails_the_operation_under_its_own_name() {
    assert_a_lost_fact_fails_the_operation(&DemoBusOperation {
        frame: statistics_read,
        correlation_id: OPERATION_CORRELATION,
        announces_start: false,
        lost: "button_statistics_event_lost",
    });
}
