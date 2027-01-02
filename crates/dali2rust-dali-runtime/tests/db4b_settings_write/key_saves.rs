use dali2rust_contracts::msg::{BusEventPayload, ButtonReadout, Dali103KeySaveCommand, KeyActionCommitCommand, KeyActionStageCommand, KeyAddress};
use dali2rust_domain::dali::dev103::{button_filter, ButtonEvent, ForwardFrame24};
use dali2rust_domain::key_actions::standin::{standin_of, with_standin, Standin};
use dali2rust_domain::key_actions::{action_bytes, action_chunks, KeyAction, KeyActionsReadPort, KeyEffect, KeyTarget};
use dali2rust_domain::dali::db4b::record::Condition::Always;
use dali2rust_domain::dali::db4b::record::{Step, Target};
use dali2rust_domain::registry::RegistryReadPort;
use dali2rust_dali_runtime::runtime::executor::dev103_button_settings::{write_button_settings, SettingsWrite};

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
        self.publish(corr, KeyActionCommitCommand { key, total_len, awaits_the_button, own_standin: false, room: None });
    }

    fn save(&self, corr: u64, key: KeyAddress, record: Option<(&Settings, u16)>, opens: u8) -> Result<(), String> {
        self.hold(corr, key);
        for (chunk_index, bytes) in record.into_iter().flat_map(|(settings, _)| settings_chunks(settings)) {
            self.publish(corr, Dali103ButtonSettingsStageCommand { registry_adapter_id: ADAPTER, chunk_index, bytes });
        }
        let base_generation = record.map(|(_, base)| base);
        let writes_the_record = record.is_some();
        self.publish(corr, Dali103KeySaveCommand { key, base_generation, application_controller: None, writes_the_record, opens });
        self.outcome(corr)
    }

    fn save_only_the_action(&self, corr: u64, key: KeyAddress, generation: u16, acts: bool) -> Result<(), String> {
        self.hold(corr, key);
        let (base_generation, application_controller) = (Some(generation), Some(acts));
        self.publish(corr, Dali103KeySaveCommand { key, base_generation, application_controller, writes_the_record: false, opens: 0 });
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

    fn phone_writes(&self, wanted: &Settings, base_generation: u16) {
        let mut phone = DaliController::new(Arc::clone(&self.transport), Box::new(StdClock::new()));
        let write = SettingsWrite { base_generation, wanted, known: None };
        write_button_settings(&mut phone, BUTTON, &write).expect("the phone writes the record");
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
    with_standin(held, Some(31), (1, event.into()), standin.as_ref()).expect("fits")
}

fn alone_with_a_double_press_and_a_hold(held: &Settings) -> (Settings, Settings) {
    let hold = Standin { repeats: true, condition: Always, lit: vec![Step::StepUp(Target::Group(LAMPS))], dark: Vec::new(), back: None };
    let both = with_standin(&with_the_toggle(held, ButtonEvent::DoublePress), Some(31), (1, ButtonEvent::LongPressStart.into()), Some(&hold));
    let joined = both.expect("fits");
    let alone = with_standin(&joined, None, (3, ButtonEvent::ShortPress.into()), None).expect("fits");
    (alone, joined)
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
    stack.publish(WRITE, Dali103KeySaveCommand { key: pressed, base_generation: None, application_controller: None, writes_the_record: false, opens: 0 });
    assert_eq!(stack.outcome(WRITE), Err("key_save_dropped".to_string()));
}

#[test]
fn a_save_the_registry_no_longer_holds_is_not_called_saved_when_its_event_failed_too() {
    let stack = Stack::scanned();
    stack.strike_at(Fault::ButtonGoes, 0);
    let pressed = key(BUTTON, ButtonEvent::ShortPress);
    stack.publish(WRITE, Dali103KeySaveCommand { key: pressed, base_generation: None, application_controller: None, writes_the_record: false, opens: button_filter::SHORT_PRESS });
    assert_eq!(stack.outcome(WRITE), Err("key_save_dropped".to_string()));
    assert!(stack.heal());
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
fn a_replacement_does_not_inherit_a_controller_action_being_edited() {
    let stack = Stack::scanned();
    let base = stack.copy().expect("a copy");
    stack.answer_with(OTHER_SERIAL, base.settings.port_mode(), base.generation);
    let pressed = key(BUTTON, ButtonEvent::ShortPress);
    let saved = stack.save_only_the_action(WRITE, pressed, base.generation, true);
    assert_eq!(saved, Err("button_replaced".to_string()));
    assert_eq!(stack.store.key_action(&pressed), None);
}

#[test]
fn a_save_that_writes_nothing_into_the_button_still_finds_what_a_phone_changed() {
    let stack = Stack::scanned();
    let armed = |active| {
        let mut line = stack.transport.lock().expect("wire lock");
        line.sim.input_fleet_mut().set_application_active(usize::from(BUTTON), active);
    };
    armed(true);
    stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(READ), Ok(()));
    wait_until(|| stack.store.application_controller_on(ADAPTER, BUTTON) == Some(true), WAIT);
    let base = stack.copy().expect("a copy");
    let (pressed, next) = (key(BUTTON, ButtonEvent::ShortPress), base.generation.wrapping_add(1));
    assert_eq!(stack.save_only_the_action(WRITE, pressed, base.generation, true), Ok(()));
    wait_until(|| stack.store.key_action(&pressed) == Some(toggle()), WAIT);

    let double = key(BUTTON, ButtonEvent::DoublePress);
    let (alone, _) = alone_with_a_double_press_and_a_hold(&base.settings);
    stack.phone_writes(&alone, base.generation);
    let refused = stack.save_only_the_action(WRITE + 1, double, base.generation, true);
    assert_eq!(refused, Err("settings_changed".to_string()));
    wait_until(|| stack.copy().is_some_and(|copy| copy.settings == alone), WAIT);

    armed(false);
    let refused = stack.save_only_the_action(WRITE + 2, double, next, true);
    assert_eq!(refused, Err("settings_changed".to_string()));
    wait_until(|| stack.store.application_controller_on(ADAPTER, BUTTON) == Some(false), WAIT);
    assert_eq!(stack.store.key_action(&double), None, "neither refused save stored anything");
    assert_eq!(stack.save_only_the_action(WRITE + 3, double, next, false), Ok(()));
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
    stack.publish(READ, Dali103KeySaveCommand { key: pressed, base_generation: None, application_controller: None, writes_the_record: false, opens: 0 });
    assert_eq!(stack.next_ended(), READ, "the failed save ends once");
}

#[test]
fn an_open_double_press_always_has_its_time_wherever_the_save_was_cut() {
    let double = key(BUTTON, ButtonEvent::DoublePress);
    let mut cut = 0;
    for at in 0.. {
        let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
        stack.strike_at(Fault::ButtonGoes, at);
        let saved = stack.save(WRITE, double, None, button_filter::DOUBLE_PRESS);
        let struck = stack.heal();
        let open = stack.filter_on_the_wire(BUTTON) == TransferOutcome::Answer(FACTORY_AND_DOUBLE);
        assert!(!open || stack.double_time_on_the_wire(BUTTON) == DEFAULT_DOUBLE_TIME, "cut at exchange {at}: {saved:?}");
        if !struck {
            assert!(open && saved.is_ok(), "{saved:?}");
            break;
        }
        cut += 1;
    }
    assert!(cut > 0);
}

const FACTORY_DOUBLE_AND_HOLD: u8 = FACTORY_AND_DOUBLE | button_filter::LONG_PRESS_START | button_filter::LONG_PRESS_REPEAT;

#[test]
fn the_write_that_brings_a_button_to_the_controllers_opens_the_events_of_what_it_did_alone() {
    let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
    let base = stack.copy().expect("a copy");
    let (alone, joined) = alone_with_a_double_press_and_a_hold(&base.settings);
    stack.phone_writes(&alone, base.generation);
    stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(READ), Ok(()));
    wait_until(|| stack.copy().is_some_and(|copy| copy.settings == alone), WAIT);
    assert_eq!(stack.store.key_actions(), [], "a read adopts nothing");
    assert_eq!(stack.write(&joined, base.generation.wrapping_add(1), WHOLE), Ok(()));
    wait_until(|| stack.store.key_actions().len() == 2, WAIT);
    assert_eq!(stack.filter_on_the_wire(BUTTON), TransferOutcome::Answer(FACTORY_DOUBLE_AND_HOLD));
    assert_eq!(stack.double_time_on_the_wire(BUTTON), DEFAULT_DOUBLE_TIME);
}

#[test]
fn setting_events_up_opens_the_gestures_the_controller_holds_actions_for() {
    let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
    let double = key(BUTTON, ButtonEvent::DoublePress);
    stack.commit(WRITE, double, false);
    wait_until(|| stack.store.key_action(&double) == Some(toggle()), WAIT);
    stack.publish(SETUP, Dali103EventSetupCommand { registry_adapter_id: ADAPTER, short_address: BUTTON });
    assert_eq!(stack.outcome(SETUP), Ok(()));
    assert_eq!(stack.filter_on_the_wire(BUTTON), TransferOutcome::Answer(FACTORY_AND_DOUBLE));
    assert_eq!(stack.double_time_on_the_wire(BUTTON), DEFAULT_DOUBLE_TIME);
    wait_until(|| stack.store.listening_keys(ADAPTER, BUTTON)[1].events.carry(button_filter::DOUBLE_PRESS), WAIT);
}

#[test]
fn a_key_whose_button_part_goes_away_still_gets_the_event_of_its_action_opened() {
    let stack = Stack::scanned_with(BUTTON, button_filter::FACTORY_DEFAULT);
    let base = stack.copy().expect("a copy");
    let double = key(BUTTON, ButtonEvent::DoublePress);
    let alone = with_the_toggle(&base.settings, ButtonEvent::DoublePress);
    stack.phone_writes(&alone, base.generation);
    let nothing = with_standin(&alone, Some(31), (1, ButtonEvent::DoublePress.into()), None).expect("fits");
    let saved = stack.save(WRITE, double, Some((&nothing, base.generation + 1)), button_filter::DOUBLE_PRESS);
    assert_eq!(saved, Ok(()));
    assert_eq!(stack.filter_on_the_wire(BUTTON), TransferOutcome::Answer(FACTORY_AND_DOUBLE));
}

const SCAN_AGAIN: u64 = 30;
const LAST_BANK_AT: (u8, u8) = (0, 0x02);
const LAST_SERIAL_BYTE: (u8, u8) = (0, 0x12);
const PORT_MODE_AT: (u8, u8) = (SETTINGS_BANK, 0x10);

impl Stack {
    fn scan_hearing_wrong_at(&self, at: usize) -> bool {
        self.strike_at(Fault::AnswerWrong, at);
        self.scan_again();
        self.heal()
    }

    fn scan_again(&self) {
        self.publish(SCAN_AGAIN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
        assert_eq!(self.outcome(SCAN_AGAIN), Ok(()));
    }

    fn reads_of(&self, place: (u8, u8)) -> Vec<usize> {
        let line = self.transport.lock().expect("wire lock");
        let read = Device103Command::ReadMemoryLocation.frame(Device103Address::Short(BUTTON)).as_bytes();
        let [bank, location] = [Special103Command::Dtr1, Special103Command::Dtr0].map(|register| register.frame(0).as_bytes());
        let mut staged = (0, 0);
        let mut found = Vec::new();
        for (at, frame) in line.sent[line.sent.len() - line.exchanges..].iter().enumerate() {
            if frame[..2] == bank[..2] {
                staged.0 = frame[2];
            } else if frame[..2] == location[..2] {
                staged.1 = frame[2];
            } else if *frame == read {
                found.extend((staged == place).then_some(at));
                staged.1 += 1;
            }
        }
        found
    }

    fn holds_all_it_held(&self, before: &(ButtonReadout, Option<ButtonSettingsCopy>), kept: &KeyAddress) -> bool {
        let now = (self.store.input_device_button(ADAPTER, BUTTON), self.copy());
        now == (Some(before.0), before.1) && self.store.key_action(kept).is_some() && self.in_flash().key_action(kept).is_some()
    }
}

#[test]
fn a_byte_a_scan_read_wrong_once_takes_nothing_off_a_known_button() {
    for place in [LAST_SERIAL_BYTE, PORT_MODE_AT, LAST_BANK_AT] {
        let stack = Stack::scanned();
        let before = (stack.store.input_device_button(ADAPTER, BUTTON).expect("the button"), stack.copy());
        let [kept, later] = [ButtonEvent::ShortPress, ButtonEvent::DoublePress].map(|event| key(BUTTON, event));
        stack.keep_an_action(31, BUTTON, false);
        wait_until(|| stack.store.key_action(&kept).is_some(), WAIT);
        assert!(!stack.scan_hearing_wrong_at(usize::MAX));
        let [at] = stack.reads_of(place)[..] else { panic!("{place:?} of a known button is read once") };
        assert!(stack.scan_hearing_wrong_at(at), "the scan never read {place:?}");
        stack.commit(32, later, false);
        wait_until(|| stack.in_flash().key_action(&later).is_some(), WAIT);
        assert!(stack.holds_all_it_held(&before, &kept), "{place:?} took something off the button");
    }
}

#[test]
fn a_port_mode_a_first_scan_read_wrong_once_does_not_cost_the_actions_given_before_the_next_scan() {
    let stack = Stack::on_the_wire();
    stack.strike_at(Fault::AnswerWrong, usize::MAX);
    stack.scan_again();
    let first = stack.reads_of(PORT_MODE_AT)[0];
    let stack = Stack::on_the_wire();
    assert!(stack.scan_hearing_wrong_at(first), "the scan never read the port mode");
    wait_until(|| stack.store.input_device_button(ADAPTER, BUTTON).is_some(), WAIT);
    let kept = key(BUTTON, ButtonEvent::ShortPress);
    stack.keep_an_action(31, BUTTON, false);
    wait_until(|| stack.store.key_action(&kept).is_some(), WAIT);
    stack.scan_again();
    stack.commit(32, key(BUTTON, ButtonEvent::DoublePress), false);
    wait_until(|| stack.store.key_action(&key(BUTTON, ButtonEvent::DoublePress)).is_some(), WAIT);
    assert!(stack.store.key_action(&kept).is_some());
}
