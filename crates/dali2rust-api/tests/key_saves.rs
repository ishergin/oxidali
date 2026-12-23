use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_api::confirmation_bridge::{spawn_confirmation_bridge, PendingConfirmationSlots};
use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::input_device_keys::{InputDeviceKeysHandler, InputDeviceKeysRoute};
use dali2rust_api::http::handlers::input_devices::{InputDeviceAction, InputDeviceActionHandler, InputDeviceBus};
use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_contracts::msg::{BusCommandPayload, ButtonIdentity, ButtonPresence, ButtonReadout, KeyAddress, COMMAND_VARIANT_NAMES};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::dali::db4b::record::{Condition, PortMode, SettingsWriter, Step, Target};
use dali2rust_domain::dali::db4b::Settings;
use dali2rust_domain::key_actions::save::{ButtonNow, KeyNow};
use dali2rust_domain::key_actions::standin::{with_standin, Standin};
use dali2rust_domain::key_actions::KeyAction;
use dali2rust_domain::registry::ButtonSettingsCopy;
use dali2rust_platform::clock::UnixTimeMs;
use dali2rust_test_support::button_watch::RunningOperation;
use dali2rust_views::bus_codec::confirmation_to_json_body;
use dali2rust_views::http::button_settings::ButtonSettingsDto;
use dali2rust_views::http::input_device_state::{
    DeviceManualConfigDto, FeedbackDto, InputButtonDto, InputDeviceDto, InputDeviceHttpState, InputDeviceSummaryDto,
    InstanceDto, InstanceManualConfigDto, InstanceRuntimeDto, ReadValueDto,
};
use dali2rust_views::http::key_actions::{KeyActionsHttpState, KeyDetailDto, KeyDto};

const SLOTS: usize = 2;
const PUSH_BUTTON: u8 = 1;
const NOBODY_CONFIRMS_MS: u64 = 20;
const WAIT: Duration = Duration::from_secs(5);
const TOGGLE: &str = r#"{"action":{"kind":"toggle","targets":[{"scope":"group","adapter_id":0,"id":3}],"level":null}}"#;

struct Clock;

impl UnixTimeMs for Clock {
    fn unix_millis(&self) -> u64 {
        0
    }
}

#[derive(Default)]
struct Button {
    now: KeyNow,
    alone: Option<Standin>,
    held: Option<ButtonSettingsCopy>,
    controllers_group: Option<u8>,
}

fn unread<T>() -> ReadValueDto<T> {
    ReadValueDto::new(None, None)
}

fn never_probed() -> FeedbackDto {
    FeedbackDto {
        probed: false,
        present: false,
        opcode_map: None,
        capability: None,
        colour_capability: None,
        timing: None,
        active_brightness: None,
        active_colour: None,
        inactive_brightness: None,
        inactive_colour: None,
    }
}

fn key_instance() -> InstanceDto {
    InstanceDto {
        instance_number: 0,
        instance_type: Some(PUSH_BUTTON),
        instance_type_name: None,
        instance_status: None,
        resolution: None,
        event_scheme: unread(),
        event_scheme_confirmed: false,
        event_filter: unread(),
        event_priority: unread(),
        instance_groups: Vec::new(),
        timers: Vec::new(),
        manual_config_active: None,
        manual_config: InstanceManualConfigDto { instance_103: None, instance_3xx: None, feature: None, read_at_ms: None },
        feedback: never_probed(),
        runtime: InstanceRuntimeDto::new(None, None, None, 0, None),
    }
}

impl InputDeviceHttpState for Button {
    fn adapter_count(&self) -> u8 {
        1
    }

    fn list(&self, _adapter_id: u8) -> Vec<InputDeviceSummaryDto> {
        Vec::new()
    }

    fn detail(&self, adapter_id: u8, short_address: u8) -> Option<InputDeviceDto> {
        let summary = InputDeviceSummaryDto {
            adapter_id,
            short_address,
            product: None,
            link: None,
            name: None,
            present: true,
            instance_count: 1,
            first_instance_type: Some(PUSH_BUTTON),
            ha_expose: true,
            ha_device: "controller",
            last_seen_ms: None,
            last_event_at_ms: None,
        };
        Some(InputDeviceDto {
            summary,
            notes: None,
            device_capabilities: None,
            device_status: None,
            version_number: None,
            now_ms: 0,
            nvm_settling_until_ms: None,
            manual_config_changed_at_ms: None,
            manual_config: DeviceManualConfigDto { device: None, feature: None, read_at_ms: None },
            redundancy_peer: false,
            instances: vec![key_instance()],
        })
    }

    fn button(&self, _adapter_id: u8, _short_address: u8) -> Option<InputButtonDto> {
        let identity = ButtonIdentity { serial: [0xDB, 0x4B, 0, 0, 0, 0, 0, 1], gtin: None, firmware: None, hardware: None };
        let readout = ButtonReadout { identity, port_mode: None, generation: 1 };
        let controllers_group = self.controllers_group;
        let presence = ButtonPresence { link: None, paused_by: None, fallback_armed: None, controllers_group };
        self.held.map(|_| InputButtonDto::new(&readout, presence))
    }

    fn button_settings(&self, _adapter_id: u8, _short_address: u8) -> Option<ButtonSettingsDto> {
        Some(self.held.into())
    }

    fn revision(&self) -> u32 {
        0
    }
}

impl KeyActionsHttpState for Button {
    fn each_key(&self, _adapter_id: u8, _short_address: u8, _tell: &mut dyn FnMut(KeyDto)) {}

    fn key(&self, _key: &KeyAddress, _event: ButtonEvent) -> Option<KeyDetailDto> {
        None
    }

    fn now(&self, _key: &KeyAddress, _event: ButtonEvent) -> KeyNow {
        self.now.clone()
    }

    fn standin_of(&self, _adapter_id: u8, _action: &KeyAction) -> Option<Standin> {
        self.alone.clone()
    }
}

struct Refused {
    status: u16,
    body: String,
    commands: Vec<(u64, &'static str)>,
}

fn next_command(commands: &Receiver<BusFrame>, wait: Duration) -> Option<(u64, &'static str)> {
    let frame = commands.recv_timeout(wait).ok()?;
    let BusFrame::Command(command) = &frame else { return None };
    let name = match &command.payload {
        BusCommandPayload::KeyActionStageCommand(_) => "stage",
        BusCommandPayload::KeyActionCommitCommand(_) => "commit",
        BusCommandPayload::KeyActionReleaseCommand(_) => "release",
        _ => "other",
    };
    Some((command.meta.correlation_id, name))
}

fn bus_of(publisher: BusPublisher, slots: Arc<PendingConfirmationSlots>) -> InputDeviceBus {
    InputDeviceBus {
        publisher,
        bus_id: BusId::default(),
        correlation: Arc::new(CorrelationIdAllocator::new()),
        slots,
        timeout_ms: NOBODY_CONFIRMS_MS,
        wall: Arc::new(Clock),
    }
}

fn a_save_nobody_confirms(taken_slots: u64) -> Refused {
    a_save_to(Button::default(), taken_slots)
}

fn a_save_to(button: Button, taken_slots: u64) -> Refused {
    let (_host, publisher, (commands, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
        (reg.subscribe_commands(16, COMMAND_VARIANT_NAMES), reg.subscribe_confirmations(4))
    });
    let slots = Arc::new(PendingConfirmationSlots::with_capacity(SLOTS));
    let _taken: Vec<_> = (0..taken_slots)
        .map(|other| slots.try_register(u64::MAX - other, confirmation_to_json_body).expect("a free slot"))
        .collect();
    let _bridge = spawn_confirmation_bridge(confirmations, Arc::clone(&slots));
    let bus = bus_of(publisher, slots);
    let button = Arc::new(button);
    let handler = InputDeviceKeysHandler::new(bus, Arc::clone(&button) as _, button, InputDeviceKeysRoute::Put);
    let path = [("adapter_id", "0"), ("short_address", "5"), ("instance_number", "0"), ("gesture", "short_press")];
    let path = path.into_iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
    let answer = handler.handle_request("PUT", "", TOGGLE.as_bytes(), &path);
    let mut seen = Vec::new();
    let refused_before_the_bus = answer.status == 409;
    while !refused_before_the_bus && seen.last().is_none_or(|(_, name)| *name != "release") {
        seen.push(next_command(&commands, WAIT).expect("the save is released"));
    }
    Refused { status: answer.status, body: String::from_utf8(answer.body.into_bytes()).expect("text"), commands: seen }
}

#[test]
fn a_save_whose_confirmation_did_not_come_is_released_after_its_commit() {
    let refused = a_save_nobody_confirms(0);
    let names: Vec<&str> = refused.commands.iter().map(|(_, name)| *name).collect();
    assert_eq!((refused.status, names), (504, vec!["stage", "commit", "release"]));
    assert!(refused.commands.windows(2).all(|pair| pair[0].0 == pair[1].0), "one save, one correlation");
}

#[test]
fn a_save_without_a_place_to_wait_sends_the_registry_nothing_to_hold() {
    let refused = a_save_nobody_confirms(SLOTS as u64);
    let names: Vec<&str> = refused.commands.iter().map(|(_, name)| *name).collect();
    assert_eq!((refused.status, names), (503, vec!["release"]));
}

#[test]
fn a_button_in_no_controllers_group_gets_no_action_it_would_run_beside_the_controller() {
    let off = Standin { repeats: false, condition: Condition::Always, lit: vec![Step::Off(Target::Group(3))], dark: Vec::new() };
    let alone = ButtonNow {
        generation: 1,
        settings: Settings::DEFAULT,
        controllers_group: None,
        standin: None,
        follower: None,
        loses_targets: false,
        names_an_unknown_lamp: false,
    };
    let button = Button { now: KeyNow { button: Some(alone), ..KeyNow::default() }, alone: Some(off), ..Button::default() };
    let refused = a_save_to(button, 0);
    assert_eq!((refused.status, refused.commands.len()), (409, 0));
    assert!(refused.body.contains("no_controllers_group"), "{}", refused.body);
}

fn off_on(keys: &[u8]) -> Settings {
    let off = Standin { repeats: false, condition: Condition::Always, lit: vec![Step::Off(Target::Group(3))], dark: Vec::new() };
    let empty = SettingsWriter::new(PortMode::FourKeys).finish().expect("a record");
    keys.iter().fold(empty, |settings, key| {
        with_standin(&settings, None, (*key, ButtonEvent::ShortPress), Some(&off)).expect("room")
    })
}

fn settings_written(controllers_group: Option<u8>, held: &[u8], wanted: &[u8]) -> (u16, String, bool) {
    let copy = |settings| ButtonSettingsCopy { generation: 1, read_at_ms: 0, settings };
    let button = Button { held: Some(copy(off_on(held))), controllers_group, ..Button::default() };
    let record = ButtonSettingsDto::from(Some(copy(off_on(wanted)))).settings;
    let body = serde_json::json!({ "base_generation": 1, "settings": record }).to_string();
    let (_host, publisher, commands) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(16, COMMAND_VARIANT_NAMES));
    let bus = bus_of(publisher, Arc::new(PendingConfirmationSlots::with_capacity(SLOTS)));
    let operations = Arc::new(RunningOperation::default());
    let handler = InputDeviceActionHandler::new(bus, Arc::new(button), operations, InputDeviceAction::WriteButtonSettings);
    let path = [("adapter_id", "0"), ("short_address", "5")].map(|(name, value)| (name.to_owned(), value.to_owned()));
    let answer = handler.handle_request("PUT", "", body.as_bytes(), &path.into_iter().collect());
    let sent = answer.status == 202 && next_command(&commands, WAIT).is_some();
    (answer.status, String::from_utf8(answer.body.into_bytes()).expect("text"), sent)
}

#[test]
fn a_settings_write_leaves_no_action_beside_the_controller_unless_it_only_gives_one_up() {
    for (held, wanted) in [(vec![], vec![0]), (vec![0], vec![0]), (vec![0], vec![0, 1]), (vec![0, 1], vec![2])] {
        let (status, body, _) = settings_written(None, &held, &wanted);
        assert!(status == 409 && body.contains("no_controllers_group"), "{held:?} to {wanted:?}: {status} {body}");
        let (status, _, sent) = settings_written(Some(31), &held, &wanted);
        assert_eq!((status, sent), (202, true), "{held:?} to {wanted:?} in a group");
    }
    for (held, wanted) in [(vec![0, 1], vec![1]), (vec![0], vec![]), (vec![], vec![])] {
        let (status, body, sent) = settings_written(None, &held, &wanted);
        assert_eq!((status, sent), (202, true), "{held:?} to {wanted:?}: {body}");
    }
}
