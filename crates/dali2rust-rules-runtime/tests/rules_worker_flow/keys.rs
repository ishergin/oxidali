use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusFrame, PublishResult};
use dali2rust_contracts::bus::build_confirmation_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, CommandEnvelope, DeliveryStatus, KeyAddress, KeyIndicatorShows, KeyOwnStateSetCommand, PowerState,
    RuntimeSource,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::{instance_type, ButtonEvent};
use dali2rust_domain::key_actions::indicator::{KeyIndicator, KeyPlace};
use dali2rust_domain::key_actions::{KeyAction, KeyActionsReadPort, KeyEffect, KeyTarget};
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_test_support::fs::temp_slice_store;
use dali2rust_test_support::{recv_event_matching, try_recv_command_matching};

use crate::{
    bound_lamp, empty_world, harness_spawn, input_observed, member_flipped, publish, publish_bus_event, publish_document, recv_setpoint, recv_signal,
    EmptyWorld, Harness, COMMAND_WAIT, EFFECT_LAMP, EVENT_DEADLINE, LIT_GROUP_ID, PUSH_BUTTON,
};

const LEVEL: u8 = 77;
const LED_ON: u8 = 0;
const SENT_AGAIN_WITHIN: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct HeldKeys {
    revision: AtomicU32,
    rows: Mutex<Vec<(KeyAddress, KeyAction)>>,
    indicators: Mutex<Vec<(KeyPlace, KeyIndicator)>>,
}

impl HeldKeys {
    pub fn hold(&self, rows: Vec<(KeyAddress, KeyAction)>) {
        *self.rows.lock().expect("keys") = rows;
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn show(&self, indicators: Vec<(KeyPlace, KeyIndicator)>) {
        *self.indicators.lock().expect("indicators") = indicators;
        self.revision.fetch_add(1, Ordering::Release);
    }
}

impl KeyActionsReadPort for HeldKeys {
    fn key_actions_revision(&self) -> u32 {
        self.revision.load(Ordering::Acquire)
    }

    fn key_actions(&self) -> Vec<(KeyAddress, KeyAction)> {
        self.rows.lock().expect("keys").clone()
    }

    fn key_action(&self, key: &KeyAddress) -> Option<KeyAction> {
        self.key_actions().into_iter().find(|(held, _)| held == key).map(|(_, action)| action)
    }

    fn key_indicators(&self) -> Vec<(KeyPlace, KeyIndicator)> {
        self.indicators.lock().expect("indicators").clone()
    }
}

fn pressed(level: u8) -> Vec<(KeyAddress, KeyAction)> {
    let (short_address, instance_number) = PUSH_BUTTON;
    let gesture = u8::try_from(ButtonEvent::ShortPress.code()).expect("a byte");
    let key = KeyAddress { registry_adapter_id: 0, short_address, instance_number, gesture };
    let lamp = KeyTarget::Lamp { adapter_id: 0, id: u8::try_from(EFFECT_LAMP).expect("a lamp") };
    vec![(key, KeyAction { targets: vec![lamp], effect: KeyEffect::On { level } })]
}

fn press(h: &Harness) {
    let typed = dali2rust_contracts::msg::InputEventKind::Button;
    let event = input_observed(PUSH_BUTTON, typed, instance_type::PUSH_BUTTON, ButtonEvent::ShortPress.code());
    publish_bus_event(h, CORRELATION_NONE, event);
}

fn worker_with(label: &str) -> (Harness, Arc<HeldKeys>) {
    let world = EmptyWorld { lamps: vec![bound_lamp(EFFECT_LAMP)], ..empty_world() };
    let keys = Arc::clone(&world.keys);
    (harness_spawn(Arc::new(temp_slice_store(label)), world, Arc::new(StubResolver::permissive())), keys)
}

#[test]
fn a_saved_key_acts_at_the_next_press_and_a_broken_document_does_not_stop_it() {
    let (h, keys) = worker_with("rules-keys");
    keys.hold(pressed(LEVEL));
    press(&h);
    assert_eq!(recv_setpoint(&h), Some((PowerState::On, Some(LEVEL))), "without any document");
    publish_document(&h, 11, "rule \"broken\" {", 0);
    assert_eq!(recv_signal(&h, 11).error.map(|error| error.message.to_string()), Some("rule_compile_failed".into()));
    keys.hold(pressed(LEVEL + 1));
    press(&h);
    assert_eq!(recv_setpoint(&h), Some((PowerState::On, Some(LEVEL + 1))), "the action saved last");
}

#[test]
fn an_action_of_a_key_is_seen_running_and_takes_no_row_of_the_document() {
    let (h, keys) = worker_with("rules-keys-row");
    keys.hold(pressed(LEVEL));
    for _ in 0..2 {
        press(&h);
        recv_event_matching(&h.ev_rx, EVENT_DEADLINE, |payload| {
            matches!(payload, BusEventPayload::RulesActivationEvent(run) if run.rule_name.as_str() == "\"a0/s3/i1 short_press\"")
        });
    }
    assert!(h.store.rule_runtime().is_empty(), "the first press was accounted before the second ran");
}

fn shown_by(shows: KeyIndicatorShows) -> Vec<(KeyPlace, KeyIndicator)> {
    let (short_address, instance_number) = PUSH_BUTTON;
    let place = KeyPlace { registry_adapter_id: 0, short_address, instance_number };
    vec![(place, KeyIndicator::of(ButtonEvent::ShortPress.into(), shows).expect("an indicator"))]
}

fn led_driven(h: &Harness) -> Option<bool> {
    match led_command(h, COMMAND_WAIT)?.payload {
        BusCommandPayload::Dali103FeedbackDriveCommand(drive) => Some(drive.action == LED_ON),
        _ => None,
    }
}

fn told_lit(h: &Harness) -> Option<bool> {
    let known = |payload: &BusEventPayload| matches!(payload, BusEventPayload::KeyIndicatorChangedEvent(told) if told.lit.is_some());
    match &recv_event_matching(&h.ev_rx, EVENT_DEADLINE, known).payload {
        BusEventPayload::KeyIndicatorChangedEvent(told) => told.lit,
        _ => None,
    }
}

#[test]
fn a_key_with_its_own_state_flips_its_led_at_every_press_and_by_a_command() {
    let (h, keys) = worker_with("rules-own-indicator");
    keys.show(shown_by(KeyIndicatorShows::Own { channel: None }));
    assert_eq!((led_driven(&h), told_lit(&h)), (Some(false), Some(false)), "it begins dark");
    press(&h);
    assert_eq!((led_driven(&h), told_lit(&h)), (Some(true), Some(true)));
    let (device_short_address, instance_number) = PUSH_BUTTON;
    let set = |on| KeyOwnStateSetCommand { registry_adapter_id: 0, short_address: device_short_address, instance_number, on };
    publish(&h, 12, set(false));
    assert_eq!((led_driven(&h), told_lit(&h)), (Some(false), Some(false)));
    let key = dali2rust_rules_model::InputRef { adapter_id: 0, device_short_address, instance_number };
    assert_eq!(h.store.own_state_of(&key), Some(false));
}

fn led_command(h: &Harness, within: Duration) -> Option<CommandEnvelope> {
    let is_drive = |payload: &BusCommandPayload| matches!(payload, BusCommandPayload::Dali103FeedbackDriveCommand(_));
    try_recv_command_matching(&h.out_rx, within, is_drive)
}

fn conclude(h: &Harness, command: &CommandEnvelope, status: DeliveryStatus) {
    let answer = build_confirmation_envelope(command.meta.correlation_id, status, 0, SOURCE_ID_UNSPECIFIED);
    assert_eq!(h.publisher.try_publish(BusChannel::Confirmations, BusFrame::confirmation(answer)), PublishResult::Queued);
}

#[test]
fn a_led_command_the_wire_failed_is_sent_again_and_one_it_carried_is_not() {
    let (h, keys) = worker_with("rules-led-failed");
    keys.show(shown_by(KeyIndicatorShows::Own { channel: None }));
    let first = led_command(&h, COMMAND_WAIT).expect("the led begins dark");
    conclude(&h, &first, DeliveryStatus::ExecutionFailed);
    let second = led_command(&h, SENT_AGAIN_WITHIN).expect("the led may be lit still");
    assert_ne!(first.meta.correlation_id, second.meta.correlation_id);
    conclude(&h, &second, DeliveryStatus::Ok);
    assert!(led_command(&h, COMMAND_WAIT).is_none());
}

#[test]
fn a_key_that_shows_the_light_is_lit_while_its_group_is_whoever_lit_it() {
    let group = KeyTarget::Group { adapter_id: 0, id: u8::try_from(LIT_GROUP_ID).expect("a group") };
    let lit = Arc::new(AtomicBool::new(false));
    let world = EmptyWorld { lit_group: Arc::clone(&lit), ..empty_world() };
    let keys = Arc::clone(&world.keys);
    let h = harness_spawn(Arc::new(temp_slice_store("rules-light-indicator")), world, Arc::new(StubResolver::permissive()));
    let toggled = |(key, _)| (key, KeyAction { targets: vec![group], effect: KeyEffect::Toggle { level: None } });
    keys.hold(pressed(LEVEL).into_iter().map(toggled).collect());
    keys.show(shown_by(KeyIndicatorShows::Light));
    assert_eq!((led_driven(&h), told_lit(&h)), (Some(false), Some(false)));
    for on in [true, false] {
        lit.store(on, Ordering::Release);
        publish_bus_event(&h, CORRELATION_NONE, member_flipped(on, RuntimeSource::Sniffer));
        assert_eq!((led_driven(&h), told_lit(&h)), (Some(on), Some(on)));
    }
}
