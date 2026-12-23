use dali2rust_contracts::msg::{BusEventPayload, Dali103KeySaveCommand, KeyActionCommitCommand, KeyActionStageCommand, KeyAddress};
use dali2rust_domain::dali::dev103::{button_filter, ButtonEvent, ForwardFrame24};
use dali2rust_domain::key_actions::standin::{standin_of, with_standin};
use dali2rust_domain::key_actions::{action_bytes, action_chunks, KeyAction, KeyActionsReadPort, KeyEffect, KeyTarget};
use dali2rust_domain::dali::db4b::record::Target;

use crate::*;

const LAMPS: u8 = 3;
const SAVES_AT_ONCE: u64 = 4;
const QUERY_DOUBLE_TIMER: u8 = 0x0C;
const DEFAULT_DOUBLE_TIME: TransferOutcome = TransferOutcome::Answer(20);

fn toggle() -> KeyAction {
    let targets = vec![KeyTarget::Group { adapter_id: ADAPTER, id: LAMPS }];
    KeyAction { targets, effect: KeyEffect::Toggle { level: None } }
}

fn key(short_address: u8, event: ButtonEvent) -> KeyAddress {
    let gesture = u8::try_from(event.code()).expect("a button event");
    KeyAddress { registry_adapter_id: ADAPTER, short_address, instance_number: 1, gesture }
}

impl Stack {
    pub(super) fn keep_an_action(&self, corr: u64, short_address: u8, awaits_the_button: bool) {
        self.commit(corr, key(short_address, ButtonEvent::ShortPress), awaits_the_button);
    }

    fn hold(&self, corr: u64, key: KeyAddress) {
        self.commit(corr, key, true);
    }

    fn commit(&self, corr: u64, key: KeyAddress, awaits_the_button: bool) {
        let action = action_bytes(&toggle());
        for (chunk_index, bytes) in action_chunks(&action) {
            self.publish(corr, KeyActionStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
        }
        let total_len = u16::try_from(action.len()).expect("fits");
        self.publish(corr, KeyActionCommitCommand { key, total_len, awaits_the_button });
    }

    fn save(&self, corr: u64, key: KeyAddress, record: Option<(&Settings, u16)>, opens: u8) -> Result<(), String> {
        self.hold(corr, key);
        for (chunk_index, bytes) in record.into_iter().flat_map(|(settings, _)| settings_chunks(settings)) {
            self.publish(corr, Dali103ButtonSettingsStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
        }
        let base_generation = record.map(|(_, base)| base);
        self.publish(corr, Dali103KeySaveCommand { key, base_generation, opens });
        self.outcome(corr)
    }

    fn next_ended(&self) -> u64 {
        loop {
            let BusFrame::Event(event) = self.signals.recv_timeout(WAIT).expect("an operation ends") else { continue };
            if let BusEventPayload::OperationWorkerSignalEvent(signal) = &event.payload {
                return signal.workflow_correlation_id;
            }
        }
    }

    fn scanned_with(device: u8, filter: u8) -> Self {
        let stack = Self::scanned();
        let mut line = stack.transport.lock().expect("wire lock");
        line.sim.input_fleet_mut().commission_instance(usize::from(device), 1, FACTORY_SCHEME, filter);
        drop(line);
        stack
    }

    fn double_time_on_the_wire(&self, short_address: u8) -> TransferOutcome {
        let (address, instance) = (Device103Address::Short(short_address), InstanceAddress::Number(1));
        let query = ForwardFrame24::command(address, instance, QUERY_DOUBLE_TIMER);
        self.transport.lock().expect("wire lock").sim.input_fleet_mut().exchange24(query.as_bytes(), true)
    }

    fn filter_on_the_wire(&self, short_address: u8) -> TransferOutcome {
        let (address, instance) = (Device103Address::Short(short_address), InstanceAddress::Number(1));
        let query = Instance103Command::QueryEventFilter0To7.frame(address, instance);
        self.transport.lock().expect("wire lock").sim.input_fleet_mut().exchange24(query.as_bytes(), true)
    }
}

fn with_the_toggle(held: &Settings, event: ButtonEvent) -> Settings {
    let wire = |target| match target {
        KeyTarget::Group { id, .. } => Some(Target::Group(id)),
        _ => None,
    };
    let standin = standin_of(&toggle(), &wire);
    with_standin(held, Some(31), (1, event), standin.as_ref()).expect("fits")
}

const FACTORY_AND_DOUBLE: u8 = button_filter::FACTORY_DEFAULT | button_filter::DOUBLE_PRESS;

#[test]
fn a_saved_key_is_in_the_button_in_the_registry_and_its_event_is_open() {
    let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
    let base = stack.copy().expect("a copy");
    let double = key(BUTTON, ButtonEvent::DoublePress);
    let wanted = with_the_toggle(&base.settings, ButtonEvent::DoublePress);
    let saved = stack.save(WRITE, double, Some((&wanted, base.generation)), button_filter::DOUBLE_PRESS);
    assert_eq!(saved, Ok(()));
    wait_until(|| stack.store.key_action(&double) == Some(toggle()), WAIT);
    assert_eq!(stack.copy().map(|copy| copy.settings), Some(wanted));
    assert_eq!(stack.scheme_on_the_wire(BUTTON, 1), TransferOutcome::Answer(2));
    assert_eq!(stack.filter_on_the_wire(BUTTON), TransferOutcome::Answer(FACTORY_AND_DOUBLE));
    assert_eq!(stack.double_time_on_the_wire(BUTTON), DEFAULT_DOUBLE_TIME);
    let known = || {
        let device = stack.store.input_device_detail(ADAPTER, BUTTON).expect("listed");
        let instance = &device.instances[1];
        (instance.event_filter.value.map(|filter| filter[0]), instance.timers[1].value)
    };
    wait_until(|| known() == (Some(FACTORY_AND_DOUBLE), Some(20)), WAIT);
}

#[test]
fn a_save_the_button_refused_changes_neither_side_and_frees_its_place() {
    let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
    let base = stack.copy().expect("a copy");
    let pressed = key(BUTTON, ButtonEvent::ShortPress);
    let wanted = with_the_toggle(&base.settings, ButtonEvent::ShortPress);
    for corr in WRITE..=WRITE + SAVES_AT_ONCE {
        let refused = stack.save(corr, pressed, Some((&wanted, base.generation + 9)), button_filter::SHORT_PRESS);
        assert_eq!(refused, Err("settings_changed".to_string()));
    }
    assert_eq!(stack.scheme_on_the_wire(BUTTON, 1), TransferOutcome::Answer(FACTORY_SCHEME), "no event was opened");
    assert_eq!((stack.store.key_action(&pressed), stack.copy().map(|copy| copy.generation)), (None, Some(base.generation)));
    let saved = stack.save(READ, pressed, Some((&wanted, base.generation)), button_filter::SHORT_PRESS);
    assert_eq!(saved, Ok(()));
    wait_until(|| stack.store.key_action(&pressed) == Some(toggle()), WAIT);
}

#[test]
fn a_save_the_registry_no_longer_holds_ends_in_a_failure() {
    let stack = Stack::scanned();
    let pressed = key(BUTTON, ButtonEvent::ShortPress);
    stack.publish(WRITE, Dali103KeySaveCommand { key: pressed, base_generation: None, opens: 0 });
    assert_eq!(stack.outcome(WRITE), Err("key_save_dropped".to_string()));
}

#[test]
fn a_save_over_settings_changed_on_the_button_brings_them_to_the_controller() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    let serial = stack.store.input_device_button(ADAPTER, BUTTON).expect("the button").identity.serial;
    stack.answers_as(serial);
    let pressed = key(BUTTON, ButtonEvent::ShortPress);
    let wanted = with_the_toggle(&base.settings, ButtonEvent::ShortPress);
    let refused = stack.save(WRITE, pressed, Some((&wanted, base.generation)), button_filter::SHORT_PRESS);
    assert_eq!(refused, Err("settings_changed".to_string()));
    wait_until(|| stack.copy().is_some_and(|copy| copy.generation == OTHER_GENERATION), WAIT);
    assert_eq!(stack.store.key_action(&pressed), None);
}

#[test]
fn a_standard_button_gets_its_event_opened_and_keeps_what_was_open() {
    let stack = Stack::scanned_with(PANEL, button_filter::PRESS);
    let pressed = key(PANEL, ButtonEvent::ShortPress);
    assert_eq!(stack.save(WRITE, pressed, None, button_filter::SHORT_PRESS), Ok(()));
    wait_until(|| stack.store.key_action(&pressed) == Some(toggle()), WAIT);
    assert_eq!(stack.scheme_on_the_wire(PANEL, 1), TransferOutcome::Answer(2));
    let opened = button_filter::PRESS | button_filter::SHORT_PRESS;
    assert_eq!(stack.filter_on_the_wire(PANEL), TransferOutcome::Answer(opened));
    assert_eq!(stack.double_time_on_the_wire(PANEL), TransferOutcome::Answer(0), "no double press was asked for");
}

#[test]
fn an_action_stays_when_its_event_could_not_be_opened() {
    let stack = Stack::scanned();
    let pressed = key(PANEL, ButtonEvent::ShortPress);
    stack.strike_at(Fault::ButtonGoes, 0);
    let failed = stack.save(WRITE, pressed, None, button_filter::SHORT_PRESS);
    assert_eq!(failed, Err("button_events_not_set_up".to_string()));
    wait_until(|| stack.store.key_action(&pressed) == Some(toggle()), WAIT);
    stack.publish(READ, Dali103KeySaveCommand { key: pressed, base_generation: None, opens: 0 });
    assert_eq!(stack.next_ended(), READ, "the failed save ends once");
}
