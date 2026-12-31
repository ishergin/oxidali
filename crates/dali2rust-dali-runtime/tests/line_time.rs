mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_adapters::dali::transport::mock::MockDaliTransport;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusEventPayload, ColorMode, ColorValue, DaliSetTargetStateCommand, DaliTargetScope, LightSetpoint, Origin, PowerState,
};
use dali2rust_dali_runtime::{DaliWorkerCounters, DALI_WORKER_HANDLED_COMMANDS};
use dali2rust_domain::dali::frame::forward_frame_us;
use dali2rust_domain::dali::ses::line_time::{unit_us, COLOUR_FRAMES, LEVEL_FRAMES, TEMPERATURE_FRAMES};
use dali2rust_domain::dali::ses::DaliPriority;
use dali2rust_platform::dali::{DaliTransport, TransferOutcome};
use dali2rust_test_support::recv_event_matching;

const GROUP: u8 = 3;
const DATA_BITS: u8 = 16;
const INBOX: usize = 16;
const SETTLE_VARIES_BY_US: u32 = DaliPriority::Transaction.max_settle_us() - DaliPriority::Transaction.min_settle_us();
const ANSWERED_WITHIN: Duration = Duration::from_secs(5);

struct Recorder {
    mock: MockDaliTransport,
    sent: Vec<(u16, u32)>,
}

impl DaliTransport for Recorder {
    type Error = <MockDaliTransport as DaliTransport>::Error;

    fn exchange_frame_with_settle(&mut self, frame: u16, expects: bool, settle_us: u32) -> Result<TransferOutcome, Self::Error> {
        self.sent.push((frame, settle_us));
        self.mock.exchange_frame_with_settle(frame, expects, settle_us)
    }

    fn honours_settle(&self) -> bool {
        true
    }
}

fn colour(mode: ColorMode, color_temperature_kelvin: u16, [r, g, b]: [u8; 3]) -> LightSetpoint {
    let color = ColorValue { mode, color_temperature_kelvin, r, g, b, x: 0, y: 0, w: 0, a: 0, f: 0 };
    LightSetpoint { color: Some(color), ..LightSetpoint::default() }
}

fn recorded(setpoint: LightSetpoint) -> Vec<(u16, u32)> {
    let (_host, publisher, (commands, events)) = BusHost::spawn(BusConfig::default(), |reg| {
        (reg.subscribe_commands(INBOX, DALI_WORKER_HANDLED_COMMANDS), reg.subscribe_events(INBOX, &["DaliTargetStateAppliedEvent"]))
    });
    let recorder = Arc::new(Mutex::new(Recorder { mock: MockDaliTransport::new(), sent: Vec::new() }));
    let _worker = support::spawn_worker_on(commands, &publisher, &recorder, &Arc::new(DaliWorkerCounters::default()));
    let command = DaliSetTargetStateCommand {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Group,
        virtual_lamp_id: 0,
        short_address: 0,
        group_id: GROUP,
        setpoint,
        hold_hcl: true,
        over_level: None,
    };
    let frame = BusFrame::command(command_envelope(0, 1, BusId::default().0, Some(Origin::Rules), command));
    assert_eq!(publisher.try_publish(BusChannel::Commands, frame), PublishResult::Queued);
    recv_event_matching(&events, ANSWERED_WITHIN, |payload| matches!(payload, BusEventPayload::DaliTargetStateAppliedEvent(_)));
    let recorder = recorder.lock().expect("the recorder");
    recorder.sent.clone()
}

#[test]
fn a_command_of_a_knob_takes_as_much_of_the_line_as_the_knob_is_charged_for_it() {
    let level = LightSetpoint { power: PowerState::On, level: Some(108), color: None };
    let commands = [
        (level, LEVEL_FRAMES),
        (colour(ColorMode::Cct, 4_132, [0; 3]), TEMPERATURE_FRAMES),
        (colour(ColorMode::Rgb, 0, [254, 62, 0]), COLOUR_FRAMES),
    ];
    for (setpoint, frames) in commands {
        let sent = recorded(setpoint);
        let line_us: u32 = sent.iter().map(|(_, settle_us)| settle_us + forward_frame_us(DATA_BITS)).sum();
        assert_eq!(sent.len(), frames as usize, "{sent:04x?}");
        assert!((unit_us(frames) - SETTLE_VARIES_BY_US * frames..=unit_us(frames)).contains(&line_us), "{line_us}: {sent:04x?}");
    }
}
