use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_api::confirmation_bridge::{spawn_confirmation_bridge, PendingConfirmationSlots};
use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::input_device_keys::{InputDeviceKeysHandler, InputDeviceKeysRoute};
use dali2rust_api::http::handlers::input_devices::{InputDeviceAction, InputDeviceActionHandler, InputDeviceBus};
use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_contracts::msg::{BusCommandPayload, ButtonIdentity, ButtonPresence, ButtonReadout, KeyAddress, KeyRoom, RoomVerb, COMMAND_VARIANT_NAMES};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::dali::db4b::SettingsAssembly;
use dali2rust_domain::dali::db4b::record::{Condition, PortMode, SettingsWriter, Step, Target};
use dali2rust_domain::dali::db4b::Settings;
use dali2rust_domain::key_actions::save::{ButtonNow, KeyNow};
use dali2rust_domain::key_actions::standin::{with_standin, Standin};
use dali2rust_domain::key_actions::{KeyAction, KeyEffect, KeyGesture, KeyTarget};
use dali2rust_domain::registry::ButtonSettingsCopy;
use dali2rust_platform::clock::UnixTimeMs;
use dali2rust_test_support::button_watch::RunningOperation;
use dali2rust_views::bus_codec::confirmation_to_json_body;
use dali2rust_views::http::button_settings::ButtonSettingsDto;
use dali2rust_views::http::input_device_state::{
    DeviceManualConfigDto, FeedbackDto, InputButtonDto, InputDeviceDto, InputDeviceHttpState, InputDeviceSummaryDto,
    InstanceDto, InstanceManualConfigDto, InstanceRuntimeDto, ReadValueDto,
};
use dali2rust_views::http::key_actions::{KeyActionsHttpState, KeyDetailDto, KeyDto, NoRoomAction};
use dali2rust_views::http::key_indicators::KeyIndicatorDto;

const SLOTS: usize = 2;
const PUSH_BUTTON: u8 = 1;
const NOBODY_CONFIRMS_MS: u64 = 20;
const WAIT: Duration = Duration::from_secs(5);
const HALL: KeyRoom = KeyRoom { room_id: 1, verb: RoomVerb::Toggle };
const LED_BY_THE_HALL: &str = r#"{"room":{"room_id":1,"verb":"toggle"}}"#;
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
    fallback_armed: Option<bool>,
    no_room_action: Option<NoRoomAction>,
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
        let presence = ButtonPresence { link: None, paused_by: None, fallback_armed: self.fallback_armed, controllers_group };
        self.held.map(|_| InputButtonDto::new(&readout, presence))
    }

    fn button_settings(&self, _adapter_id: u8, _short_address: u8) -> Option<ButtonSettingsDto> {
        Some(ButtonSettingsDto::new(self.held, Some(true)))
    }

    fn button_statistics(&self, _: u8, _: u8) -> Option<dali2rust_views::http::button_statistics::ButtonStatisticsDto> {
        None
    }

    fn button_record(&self, _adapter_id: u8, _short_address: u8) -> Option<Settings> {
        self.held.map(|copy| copy.settings)
    }

    fn revision(&self) -> u32 {
        0
    }
}

impl KeyActionsHttpState for Button {
    fn each_key(&self, _adapter_id: u8, _short_address: u8, _tell: &mut dyn FnMut(KeyDto)) {}

    fn key(&self, _key: &KeyAddress, _event: KeyGesture) -> Option<KeyDetailDto> {
        None
    }

    fn now(&self, _key: &KeyAddress, _event: KeyGesture) -> KeyNow {
        self.now.clone()
    }

    fn standin_of(&self, _adapter_id: u8, _action: &KeyAction) -> Option<Standin> {
        self.alone.clone()
    }

    fn room_action(&self, _room: &KeyRoom) -> Result<KeyAction, NoRoomAction> {
        self.no_room_action.map_or_else(|| Ok(toggle(3)), Err)
    }

    fn own_node(&self) -> u8 {
        1
    }

    fn indicators(&self, _adapter_id: u8, _short_address: u8) -> Vec<KeyIndicatorDto> {
        Vec::new()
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

fn toggle(group: u8) -> KeyAction {
    KeyAction { targets: vec![KeyTarget::Group { adapter_id: 0, id: group }], effect: KeyEffect::Toggle { level: None } }
}

fn a_save_nobody_confirms(taken_slots: u64) -> Refused {
    a_save_to(Button::default(), TOGGLE, taken_slots)
}

fn a_save_to(button: Button, body: &str, taken_slots: u64) -> Refused {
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
    let answer = handler.handle_request("PUT", "", body.as_bytes(), &path);
    let mut seen = Vec::new();
    let refused_before_the_bus = matches!(answer.status, 409 | 422) || answer.status == 503 && taken_slots == 0;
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

fn off() -> Standin {
    Standin { repeats: false, condition: Condition::Always, lit: vec![Step::Off(Target::Group(3))], dark: Vec::new(), back: None }
}

fn button_with(settings: Settings) -> ButtonNow {
    ButtonNow {
        generation: 1,
        settings,
        controllers_group: None,
        application_controller: Some(true),
        standin: None,
        follower: None,
        loses_targets: false,
        names_an_unknown_lamp: false,
    }
}

fn refused_on(settings: Settings) -> Refused {
    let alone = button_with(settings);
    let button = Button { now: KeyNow { button: Some(alone), ..KeyNow::default() }, alone: Some(off()), ..Button::default() };
    a_save_to(button, TOGGLE, 0)
}

#[test]
fn an_action_the_button_would_run_beside_the_controller_is_refused_and_names_the_cause() {
    let factory = refused_on(Settings::DEFAULT);
    let autonomous = refused_on(off_on(&[1], None));
    for (refused, cause) in [(factory, "no_controllers_group"), (autonomous, "button_acts_itself")] {
        assert_eq!((refused.status, refused.commands.len()), (409, 0));
        assert!(refused.body.contains(cause), "{}", refused.body);
    }
}

#[test]
fn a_button_that_acts_itself_keeps_the_action_of_its_room_and_takes_no_other_one() {
    let led_by = |room: KeyRoom, no_room_action| {
        let now = KeyNow { action: Some(toggle(4)), room: Some(room), button: Some(button_with(off_on(&[1], None))), ..KeyNow::default() };
        a_save_to(Button { now, no_room_action, ..Button::default() }, LED_BY_THE_HALL, 0).status
    };
    assert_eq!(led_by(HALL, None), 504, "the table moved on since, and the button was not asked to follow it");
    assert_eq!(led_by(HALL, Some(NoRoomAction::NothingToDo)), 504, "nor to follow a table that lights nothing now");
    assert_eq!(led_by(KeyRoom { verb: RoomVerb::Off, ..HALL }, None), 409, "another verb is another action");
}

#[test]
fn a_room_that_lights_nothing_any_more_takes_back_the_action_of_the_keys_it_leads_and_gets_no_new_one() {
    let led_by = |room: Option<KeyRoom>| {
        let now = KeyNow { action: Some(toggle(4)), room, ..KeyNow::default() };
        a_save_to(Button { now, no_room_action: Some(NoRoomAction::NothingToDo), ..Button::default() }, LED_BY_THE_HALL, 0).status
    };
    assert_eq!(led_by(Some(HALL)), 504, "the save is taken, and nobody here confirms it");
    assert_eq!(led_by(Some(KeyRoom { verb: RoomVerb::On, ..HALL })), 422, "another verb is a new key of the room");
    assert_eq!(led_by(Some(KeyRoom { room_id: 2, ..HALL })), 422);
}

#[test]
fn a_room_that_gives_a_key_no_action_is_named_by_its_cause() {
    let causes = [(NoRoomAction::Unknown, 422, "room.room_id"), (NoRoomAction::NothingToDo, 422, "room_has_no_light"), (NoRoomAction::Unreadable, 503, "store_failed")];
    for (cause, status, named) in causes {
        let refused = a_save_to(Button { no_room_action: Some(cause), ..Button::default() }, LED_BY_THE_HALL, 0);
        assert_eq!((refused.status, refused.commands.len()), (status, 0), "{cause:?}");
        assert!(refused.body.contains(named), "{}", refused.body);
    }
}

fn off_on(keys: &[u8], group: Option<u8>) -> Settings {
    let empty = SettingsWriter::new(PortMode::FourKeys).controllers_group(group).finish().expect("a record");
    keys.iter().fold(empty, |settings, key| {
        with_standin(&settings, group, (*key, ButtonEvent::ShortPress.into()), Some(&off())).expect("room")
    })
}

const GROUP: Option<u8> = Some(31);

fn settings_written(controllers_group: Option<u8>, held: Settings, keys: &[u8], mode: &str) -> Result<(Option<u8>, Option<bool>), String> {
    settings_written_to(Button { held: copy(held), controllers_group, fallback_armed: Some(true), ..Button::default() }, keys, mode)
}

fn copy(settings: Settings) -> Option<ButtonSettingsCopy> {
    Some(ButtonSettingsCopy { generation: 1, read_at_ms: 0, settings })
}

fn settings_written_to(button: Button, keys: &[u8], mode: &str) -> Result<(Option<u8>, Option<bool>), String> {
    let record = ButtonSettingsDto::new(copy(off_on(keys, None)), None).settings;
    let mut body = serde_json::json!({ "base_generation": 1, "settings": record });
    if !mode.is_empty() {
        body["mode"] = mode.into();
    }
    let (_host, publisher, commands) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(32, COMMAND_VARIANT_NAMES));
    let bus = bus_of(publisher, Arc::new(PendingConfirmationSlots::with_capacity(SLOTS)));
    let operations = Arc::new(RunningOperation::default());
    let handler = InputDeviceActionHandler::new(bus, Arc::new(button), operations, InputDeviceAction::WriteButtonSettings);
    let path = [("adapter_id", "0"), ("short_address", "5")].map(|(name, value)| (name.to_owned(), value.to_owned()));
    let answer = handler.handle_request("PUT", "", body.to_string().as_bytes(), &path.into_iter().collect());
    if answer.status != 202 {
        return Err(String::from_utf8(answer.body.into_bytes()).expect("text"));
    }
    let mut record = SettingsAssembly::default();
    loop {
        let BusFrame::Command(command) = commands.recv_timeout(WAIT).expect("the write") else { continue };
        match &command.payload {
            BusCommandPayload::Dali103ButtonSettingsStageCommand(stage) => record.put(stage.chunk_index, &stage.bytes),
            BusCommandPayload::Dali103ButtonSettingsWriteCommand(write) => {
                let record = Settings::parse(record.whole().expect("every chunk")).expect("a record");
                return Ok((record.controllers_group(), write.application_controller));
            }
            _ => {}
        }
    }
}

#[test]
fn a_settings_write_keeps_the_mode_it_finds_and_only_a_choice_moves_it() {
    let (alone, spare, factory) = (off_on(&[0], None), off_on(&[0], GROUP), off_on(&[], None));
    for (held, mode, written) in [
        (alone, "", (None, None)),
        (spare, "", (GROUP, None)),
        (factory, "", (GROUP, None)),
        (alone, "spare", (GROUP, Some(true))),
        (spare, "autonomous", (None, Some(true))),
        (alone, "events_only", (None, Some(false))),
        (spare, "events_only", (GROUP, Some(false))),
    ] {
        assert_eq!(settings_written(GROUP, held, &[0, 1], mode), Ok(written), "{mode}");
    }
}

#[test]
fn a_mode_the_button_cannot_hold_is_refused_and_names_the_cause() {
    let (alone, factory) = (off_on(&[0], None), off_on(&[], None));
    for (group, held, keys, mode, cause) in [
        (None, alone, &[0][..], "spare", "no_controllers_group"),
        (None, factory, &[0], "", "no_controllers_group"),
        (GROUP, alone, &[], "autonomous", "no_own_action"),
        (GROUP, alone, &[], "", "no_own_action"),
        (GROUP, alone, &[0], "sometimes", "mode"),
    ] {
        let refused = settings_written(group, held, keys, mode).expect_err("refused");
        assert!(refused.contains(cause), "{mode}: {refused}");
    }
    assert_eq!(settings_written(None, alone, &[1], ""), Ok((None, None)), "it acted itself before");
}

#[test]
fn a_record_without_own_actions_is_taken_with_another_mode_or_from_a_button_that_only_sends_events() {
    let alone = off_on(&[0], None);
    assert_eq!(settings_written(GROUP, alone, &[], "spare"), Ok((GROUP, Some(true))));
    assert_eq!(settings_written(GROUP, alone, &[], "events_only"), Ok((None, Some(false))));
    let events_only = Button { held: copy(alone), controllers_group: GROUP, fallback_armed: Some(false), ..Button::default() };
    assert_eq!(settings_written_to(events_only, &[], ""), Ok((None, None)));
}
