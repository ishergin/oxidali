use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{
    Dali103ButtonReplaceAbandonedEvent,
    fixed_text_64, ButtonReplacementIntentCommand, InputDeviceMetadataUpdateCommand, KeyAddress,
    Dali103ApplicationControllerSetCommand, Dali103ButtonReplaceCommand, Dali103ButtonResetCommand,
    Dali103CommissionCommand,
    Dali103InstanceConfigureCommand, InstancePatchField,
};
use dali2rust_domain::dali::dev103::{button_filter, Button301Command, ForwardFrame24};
use dali2rust_domain::key_actions::{KeyAction, KeyActionsReadPort};
use dali2rust_domain::registry::RegistryReadPort;

use crate::*;

const HOME: u8 = BUTTON;
const NEW_GENERATION: u16 = 700;
const NEWCOMER: u8 = 9;
const KEY: u8 = 1;
const OLD_SERIAL: [u8; 8] = [0xDB, 0x4B, 1, 1, 1, 1, 1, 1];
const CONFIGURE: u64 = 20;
const SWITCH: u64 = 21;
const REPLACE: u64 = 22;
const RESET: u64 = 23;
const INTENT: u64 = 24;
const CUSTOMISE: u64 = 25;
const RESCAN: u64 = 26;
const REREAD: u64 = 27;
const HOME_NAME: &str = "Hall";
const GROUP: u8 = 9;
const REPEAT_TIME: u8 = 12;
const DOUBLE_TIME: u8 = 30;
const FILTER: u8 = button_filter::FACTORY_DEFAULT | button_filter::DOUBLE_PRESS;
const OLD_ONE: usize = 0;

fn a_button((short_address, generation): (u8, u16), serial: [u8; 8], port_mode: PortMode) -> InputDeviceSpec {
    let identity = identity_bytes(&ButtonIdentity { serial, gtin: None, firmware: None, hardware: None });
    InputDeviceSpec {
        short_address: Some(short_address),
        random_address: u32::from(short_address),
        application_controller: true,
        manual_config: None,
        button: Some(ButtonSpec { identity, port_mode, generation }),
        instances: instances_of(port_mode),
    }
}

fn confirms(frame: &BusFrame, corr: u64) -> bool {
    matches!(frame, BusFrame::Confirmation(confirmation) if confirmation.meta.correlation_id == corr)
}

const fn a_replacement() -> Dali103ButtonReplaceCommand {
    Dali103ButtonReplaceCommand { registry_adapter_id: ADAPTER, short_address: HOME, new_short_address: NEWCOMER }
}

fn wanted() -> Settings {
    settings(PortMode::FourKeys, true)
}

impl Stack {
    fn with_two_buttons(newcomer_mode: PortMode) -> Self {
        let stack = Self::on_the_wire();
        let buttons = vec![a_button((HOME, OTHER_GENERATION), OLD_SERIAL, PortMode::FourKeys), a_button((NEWCOMER, NEW_GENERATION), OTHER_SERIAL, newcomer_mode)];
        *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(buttons);
        stack.publish(SCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
        wait_until(|| [HOME, NEWCOMER].iter().all(|at| stack.serial_at(*at).is_some()), WAIT);
        stack
    }

    fn with_a_configured_button_and_a_new_one() -> Self {
        let stack = Self::with_two_buttons(PortMode::EncoderAndTwoKeys);
        stack.publish(READ, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: HOME });
        assert_eq!(stack.outcome(READ), Ok(()));
        wait_until(|| stack.copy().is_some(), WAIT);
        assert_eq!(stack.write(&wanted(), OTHER_GENERATION, WHOLE), Ok(()));
        stack.publish(CONFIGURE, configured_key());
        assert_eq!(stack.outcome(CONFIGURE), Ok(()));
        let off = Dali103ApplicationControllerSetCommand { registry_adapter_id: ADAPTER, short_address: HOME, enabled: false };
        stack.publish(SWITCH, off);
        assert_eq!(stack.outcome(SWITCH), Ok(()));
        wait_until(|| stack.store.application_controller_on(ADAPTER, HOME) == Some(false), WAIT);
        stack
    }

    fn burn_the_old_one(&self) {
        self.transport.lock().expect("wire lock").sim.input_fleet_mut().set_on_the_line(OLD_ONE, false);
    }

    fn give_the_old_one_a_name_and_an_action(&self) {
        self.publish(CUSTOMISE, InputDeviceMetadataUpdateCommand {
            registry_adapter_id: ADAPTER,
            short_address: HOME,
            patch_mask: InputDeviceMetadataUpdateCommand::PATCH_NAME,
            name: fixed_text_64(HOME_NAME),
            ha_expose: false,
        });
        self.keep_an_action(CUSTOMISE, HOME, false);
        wait_until(|| has_the_name_and_the_action(&self.in_flash()), WAIT);
        wait_until(|| self.in_flash().input_device_button_settings(ADAPTER, HOME) == self.copy(), WAIT);
    }

    fn at_home_on_the_wire(&self) -> bool {
        self.asked(Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(HOME))) != TransferOutcome::NoAnswer
    }

    fn intend(&self) {
        let intent = ButtonReplacementIntentCommand { registry_adapter_id: ADAPTER, short_address: HOME, new_short_address: NEWCOMER };
        self.publish(INTENT, intent);
        wait_until(|| self.confirmations.try_recv().is_ok_and(|frame| confirms(&frame, INTENT)), WAIT);
    }

    fn replace(&self) -> Result<(), String> {
        self.intend();
        self.publish(REPLACE, a_replacement());
        self.outcome(REPLACE)
    }

    fn serial_at(&self, short_address: u8) -> Option<[u8; 8]> {
        self.store.input_device_button(ADAPTER, short_address).map(|button| button.identity.serial)
    }

    fn asked(&self, frame: ForwardFrame24) -> TransferOutcome {
        self.transport.lock().expect("wire lock").sim.input_fleet_mut().exchange24(frame.as_bytes(), true)
    }

    fn asked_of_the_key(&self, query: Instance103Command) -> TransferOutcome {
        self.asked(query.frame(Device103Address::Short(HOME), InstanceAddress::Number(KEY)))
    }

    fn timer_of_the_key(&self, query: Button301Command) -> TransferOutcome {
        let (address, instance) = (Device103Address::Short(HOME), InstanceAddress::Number(KEY));
        self.asked(ForwardFrame24::command(address, instance, query.metadata().opcode))
    }

    fn assert_the_new_one_is_at_home(&self, place: &str) {
        wait_until(|| (self.serial_at(HOME), self.serial_at(NEWCOMER)) == (Some(OTHER_SERIAL), None), WAIT);
        assert_eq!(self.copy().map(|copy| copy.settings), Some(wanted()), "{place}");
        let header = SettingsHeader::parse(&self.header_on_the_wire()).expect("a header");
        assert_eq!((header.checksum, header.lock), (crc16(wanted().bytes()), LOCKED), "{place}");
        for (query, answer) in [
            (Instance103Command::QueryEventScheme, 2),
            (Instance103Command::QueryEventFilter0To7, FILTER),
            (Instance103Command::QueryEventPriority, 4),
            (Instance103Command::QueryPrimaryInstanceGroup, GROUP),
        ] {
            assert_eq!(self.asked_of_the_key(query), TransferOutcome::Answer(answer), "{query:?}, {place}");
        }
        assert_eq!(self.timer_of_the_key(Button301Command::QueryRepeatTimer), TransferOutcome::Answer(REPEAT_TIME));
        let of_device = |query: Device103Command, at| self.asked(query.frame(Device103Address::Short(at)));
        assert_eq!(of_device(Device103Command::QueryApplicationControlEnabled, HOME), TransferOutcome::NoAnswer);
        assert_eq!(of_device(Device103Command::QueryNumberOfInstances, NEWCOMER), TransferOutcome::NoAnswer, "{place}");
    }
}

fn configured_key() -> Dali103InstanceConfigureCommand {
    let mut configure = Dali103InstanceConfigureCommand {
        registry_adapter_id: ADAPTER,
        short_address: HOME,
        instance_number: KEY,
        patch_mask: 0,
        event_scheme: 2,
        event_filter: [FILTER, 0, 0],
        event_priority: 4,
        instance_groups: [Some(GROUP), None, None],
        timer_multipliers: [None, Some(DOUBLE_TIME), Some(REPEAT_TIME), None],
        instance_enabled: true,
    };
    for field in [
        InstancePatchField::EventScheme,
        InstancePatchField::EventFilter,
        InstancePatchField::EventPriority,
        InstancePatchField::InstanceGroup0,
        InstancePatchField::TimerDouble,
        InstancePatchField::TimerRepeat,
    ] {
        configure.patch(field);
    }
    configure
}

fn has_the_name_and_the_action(store: &RegistryStore) -> bool {
    let name = store.input_device_detail(ADAPTER, HOME).and_then(|device| device.summary.name);
    let at_home = |(key, _): &(KeyAddress, KeyAction)| key.short_address == HOME;
    name.as_deref() == Some(HOME_NAME) && store.key_actions().iter().filter(|row| at_home(row)).count() == 1
}

#[test]
fn a_new_button_gets_everything_the_burnt_one_had_and_its_address_last() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.burn_the_old_one();
    assert_eq!(stack.replace(), Ok(()));
    stack.assert_the_new_one_is_at_home("in one go");
    assert_eq!(stack.timer_of_the_key(Button301Command::QueryDoubleTimer), TransferOutcome::Answer(DOUBLE_TIME));
}

#[test]
fn a_button_that_still_answers_is_not_replaced_and_the_new_one_stays_as_it_was() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    assert_eq!(stack.replace(), Err("button_still_answers".to_string()));
    assert_eq!((stack.serial_at(HOME), stack.serial_at(NEWCOMER)), (Some(OLD_SERIAL), Some(OTHER_SERIAL)));
    let mode = stack.store.input_device_button(ADAPTER, NEWCOMER).and_then(|button| button.port_mode);
    assert_eq!(mode, Some(ButtonPortMode::EncoderAndTwoKeys));
    let alone = Stack::with_two_buttons(PortMode::FourKeys);
    alone.burn_the_old_one();
    assert_eq!(alone.replace(), Err("settings_not_read".to_string()), "nothing was ever read from the burnt one");
}

#[test]
fn a_double_press_whose_time_nobody_remembers_still_works_on_the_new_button() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    let filter_only = Dali103InstanceConfigureCommand {
        instance_number: KEY + 1,
        patch_mask: InstancePatchField::EventFilter.bit(),
        ..configured_key()
    };
    stack.publish(CONFIGURE + 100, filter_only);
    assert_eq!(stack.outcome(CONFIGURE + 100), Ok(()));
    stack.burn_the_old_one();
    assert_eq!(stack.replace(), Ok(()));
    let query = Button301Command::QueryDoubleTimer.metadata().opcode;
    let frame = ForwardFrame24::command(Device103Address::Short(HOME), InstanceAddress::Number(KEY + 1), query);
    assert_eq!(stack.asked(frame), TransferOutcome::Answer(20));
}

fn replaced_with(fault: Fault, at: usize) -> bool {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.burn_the_old_one();
    stack.strike_at(fault, at);
    let first = stack.replace();
    let struck = stack.heal();
    let place = format!("{fault:?} at exchange {at}, which ended the first try with {first:?}");
    if first.is_err() {
        assert_eq!(stack.replace(), Ok(()), "{place}");
    }
    stack.assert_the_new_one_is_at_home(&place);
    struck
}

const STRIDE: usize = 7;

#[test]
fn a_replacement_cut_at_any_exchange_is_finished_by_the_same_request() {
    std::thread::scope(|scope| {
        for (index, fault) in FAULTS.into_iter().enumerate() {
            scope.spawn(move || (index..).step_by(STRIDE).take_while(|at| replaced_with(fault, *at)).count());
        }
    });
}

const THE_LAST_EXCHANGES: usize = 48;

fn exchanges_of_a_replacement() -> usize {
    let clean = Stack::with_a_configured_button_and_a_new_one();
    clean.burn_the_old_one();
    clean.strike_at(Fault::FrameLost, usize::MAX);
    assert_eq!(clean.replace(), Ok(()));
    let line = clean.transport.lock().expect("wire lock");
    line.exchanges
}

#[derive(Clone, Copy, Debug)]
enum FoundBy {
    Scan,
    Reading,
    Restart,
}

fn found_after_a_cut(at: usize, found_by: FoundBy) -> bool {
    let mut stack = Stack::with_a_configured_button_and_a_new_one();
    stack.give_the_old_one_a_name_and_an_action();
    stack.burn_the_old_one();
    stack.strike_at(Fault::ButtonGoes, at);
    let first = stack.replace();
    if matches!(found_by, FoundBy::Restart) {
        stack = stack.rebooted();
    }
    let struck = stack.heal();
    let moved = stack.at_home_on_the_wire();
    let place = format!("{found_by:?}, cut at exchange {at} with {first:?}, moved: {moved}");
    match found_by {
        FoundBy::Reading => {
            stack.publish(REREAD, Dali103ButtonSettingsReadCommand { registry_adapter_id: ADAPTER, short_address: HOME });
            let _ = stack.outcome(REREAD);
        }
        FoundBy::Scan | FoundBy::Restart => {
            stack.publish(RESCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
            assert_eq!(stack.outcome(RESCAN), Ok(()), "{place}");
        }
    }
    if moved {
        wait_until(|| (stack.serial_at(HOME), stack.serial_at(NEWCOMER)) == (Some(OTHER_SERIAL), None), WAIT);
    }
    assert!(has_the_name_and_the_action(&stack.store), "{place}");
    assert_eq!(stack.copy().map(|copy| copy.settings), Some(wanted()), "{place}");
    if first.is_err() {
        assert_eq!(stack.replace(), Ok(()), "{place}");
    }
    if moved || !matches!(found_by, FoundBy::Restart) {
        stack.assert_the_new_one_is_at_home(&place);
    }
    wait_until(|| (stack.serial_at(HOME), stack.serial_at(NEWCOMER)) == (Some(OTHER_SERIAL), None), WAIT);
    assert!(has_the_name_and_the_action(&stack.store), "{place}, asked again");
    struck
}

#[test]
fn a_replacement_cut_after_the_address_moved_is_finished_by_whoever_finds_the_button() {
    let all = exchanges_of_a_replacement();
    std::thread::scope(|scope| {
        for found_by in [FoundBy::Scan, FoundBy::Reading, FoundBy::Restart] {
            scope.spawn(move || {
                let earlier = (0..all - THE_LAST_EXCHANGES).step_by(STRIDE * STRIDE);
                earlier.chain(all - THE_LAST_EXCHANGES..all).for_each(|at| assert!(found_after_a_cut(at, found_by)));
            });
        }
    });
}

impl Stack {
    fn awaits_the_new_one(&self) -> bool {
        self.store.button_replacing(ADAPTER, HOME, NEWCOMER).is_some()
    }

    fn call_off_at(&self, at: usize) {
        let (publisher, store) = (self.publisher.clone(), Arc::clone(&self.store));
        let called_off =
            Dali103ButtonReplaceAbandonedEvent { registry_adapter_id: ADAPTER, short_address: HOME, new_short_address: NEWCOMER };
        let happen = move || {
            let event = event_envelope(SOURCE_ID_UNSPECIFIED, SWITCH, BusId::default().0, Some(Origin::Api), called_off);
            publish_queued(&publisher, BusChannel::Events, BusFrame::event(event));
            wait_until(|| store.button_replacing(ADAPTER, HOME, NEWCOMER).is_none(), WAIT);
        };
        self.transport.lock().expect("wire lock").interruption = Some((at, Box::new(happen)));
    }
}

#[test]
fn a_try_that_ended_before_the_move_leaves_no_intent_behind() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    assert_eq!(stack.replace(), Err("button_still_answers".to_string()));
    wait_until(|| !stack.awaits_the_new_one(), WAIT);
    stack.publish(REPLACE, a_replacement());
    assert_eq!(stack.outcome(REPLACE), Err("replacement_not_recorded".to_string()));
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.burn_the_old_one();
    stack.strike_at(Fault::ButtonGoes, exchanges_of_a_replacement() - THE_LAST_EXCHANGES);
    assert!(stack.replace().is_err());
    assert!(stack.heal() && !stack.at_home_on_the_wire());
    wait_until(|| !stack.awaits_the_new_one(), WAIT);
}

fn asked_again_while_the_moved_button_is_silent(at: usize, scanned: bool) -> bool {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.give_the_old_one_a_name_and_an_action();
    stack.burn_the_old_one();
    stack.strike_at(Fault::ButtonGoes, at);
    let first = stack.replace();
    let place = format!("cut at exchange {at} with {first:?}, scanned while silent: {scanned}");
    if scanned {
        stack.publish(RESCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
        let _ = stack.outcome(RESCAN);
    }
    let again = stack.replace();
    stack.heal();
    if first.is_ok() || !stack.at_home_on_the_wire() {
        return false;
    }
    assert!(again.is_err(), "{place}: nobody answered, and the second try ended with {again:?}");
    stack.publish(REREAD, Dali103ScanCommand { registry_adapter_id: ADAPTER });
    assert_eq!(stack.outcome(REREAD), Ok(()), "{place}");
    wait_until(|| (stack.serial_at(HOME), stack.serial_at(NEWCOMER)) == (Some(OTHER_SERIAL), None), WAIT);
    assert!(has_the_name_and_the_action(&stack.store), "{place}");
    true
}

#[test]
fn a_request_repeated_while_the_moved_button_is_silent_does_not_give_the_replacement_up() {
    let all = exchanges_of_a_replacement();
    std::thread::scope(|scope| {
        for scanned in [false, true] {
            scope.spawn(move || {
                let cuts = all - THE_LAST_EXCHANGES..all;
                let moved = cuts.filter(|at| asked_again_while_the_moved_button_is_silent(*at, scanned));
                assert!(moved.count() > 1, "scanned: {scanned}: some of the cuts follow the move");
            });
        }
    });
}

const SECOND_NEWCOMER: [u8; 8] = [0xDB, 0x4B, 9, 9, 9, 9, 9, 10];

#[test]
fn a_second_new_button_at_the_same_address_replaces_the_burnt_one_and_not_the_first() {
    assert!(OTHER_SERIAL < SECOND_NEWCOMER, "the first one sorts lower");
    let stack = Stack::with_a_configured_button_and_a_new_one();
    let second = a_button((NEWCOMER, NEW_GENERATION), SECOND_NEWCOMER, PortMode::FourKeys);
    *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(vec![second]);
    assert_eq!(stack.replace(), Err("button_replaced".to_string()));
    wait_until(|| stack.serial_at(NEWCOMER) == Some(SECOND_NEWCOMER) && !stack.awaits_the_new_one(), WAIT);
    assert_eq!(stack.replace(), Ok(()));
    wait_until(|| (stack.serial_at(HOME), stack.serial_at(NEWCOMER)) == (Some(SECOND_NEWCOMER), None), WAIT);
}

#[test]
fn a_button_a_scan_found_after_the_intent_is_not_moved_in_place_of_the_recorded_one() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.intend();
    let second = a_button((NEWCOMER, NEW_GENERATION), SECOND_NEWCOMER, PortMode::FourKeys);
    *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(vec![second]);
    stack.publish(RESCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
    assert_eq!(stack.outcome(RESCAN), Ok(()));
    wait_until(|| stack.serial_at(NEWCOMER) == Some(SECOND_NEWCOMER), WAIT);
    assert!(stack.awaits_the_new_one());
    stack.publish(REPLACE, a_replacement());
    assert_eq!(stack.outcome(REPLACE), Err("button_replaced".to_string()));
    assert!(!stack.at_home_on_the_wire());
    wait_until(|| !stack.awaits_the_new_one(), WAIT);
}

#[test]
fn a_replacement_called_off_while_the_copy_was_made_moves_nothing() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    stack.burn_the_old_one();
    stack.strike_at(Fault::FrameLost, usize::MAX);
    stack.call_off_at(exchanges_of_a_replacement() - THE_LAST_EXCHANGES);
    assert_eq!(stack.replace(), Err("replacement_not_recorded".to_string()));
    assert!(!stack.at_home_on_the_wire());
}

#[test]
fn a_button_that_did_not_hear_its_new_address_is_not_reported_as_moved() {
    let all = exchanges_of_a_replacement();
    for fault in [Fault::FrameLost, Fault::FirstReturns] {
        let unmoved = (all - THE_LAST_EXCHANGES..all).filter(|at| {
            let stack = Stack::with_a_configured_button_and_a_new_one();
            stack.burn_the_old_one();
            stack.strike_at(fault, *at);
            let ended = stack.replace();
            let query = Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(NEWCOMER));
            let moved = stack.asked(query) == TransferOutcome::NoAnswer;
            assert!(moved || ended.is_err(), "{fault:?} at exchange {at}: {ended:?}");
            !moved
        });
        assert!(unmoved.count() > 0, "{fault:?}: the change of the address is among the last exchanges");
    }
}

#[test]
fn factory_settings_clear_the_record_and_the_keys_and_keep_the_address() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    let reset = Dali103ButtonResetCommand { registry_adapter_id: ADAPTER, short_address: HOME };
    stack.publish(RESET, reset);
    assert_eq!(stack.outcome(RESET), Ok(()));
    wait_until(|| stack.keys(HOME).iter().all(|(_, _, scheme)| scheme.is_none()), WAIT);
    assert_eq!(stack.copy().map(|copy| copy.settings), Some(Settings::DEFAULT));
    assert_eq!(stack.serial_at(HOME), Some(OLD_SERIAL));
    assert_eq!(stack.asked_of_the_key(Instance103Command::QueryEventScheme), TransferOutcome::Answer(FACTORY_SCHEME));
    let is_reset = Device103Command::QueryResetState.frame(Device103Address::Short(HOME));
    assert_eq!(stack.asked(is_reset), TransferOutcome::Answer(0xFF));
    assert_eq!(stack.keys(NEWCOMER).len(), 3, "the other button keeps its own");
}

#[test]
fn a_reset_cut_at_any_exchange_is_finished_by_the_same_request() {
    let stack = Stack::with_a_configured_button_and_a_new_one();
    let reset = |corr| {
        stack.publish(corr, Dali103ButtonResetCommand { registry_adapter_id: ADAPTER, short_address: HOME });
        stack.outcome(corr)
    };
    for (corr, at) in (RESET..).step_by(3).zip((0..).step_by(STRIDE)) {
        stack.publish(corr + 1, configured_key());
        assert_eq!(stack.outcome(corr + 1), Ok(()));
        stack.strike_at(Fault::ButtonGoes, at);
        let first = reset(corr);
        let struck = stack.heal();
        assert_eq!(first.is_err(), struck, "exchange {at}: {first:?}");
        assert_eq!(reset(corr + 2), Ok(()), "exchange {at}, after {first:?}");
        assert_eq!(stack.asked_of_the_key(Instance103Command::QueryEventScheme), TransferOutcome::Answer(FACTORY_SCHEME));
        if !struck {
            break;
        }
    }
}

#[test]
fn new_devices_get_neither_the_address_of_a_burnt_button_nor_one_that_answers() {
    let stack = Stack::on_the_wire();
    let without_address = |serial| InputDeviceSpec { short_address: None, ..a_button((0, 0), serial, PortMode::FourKeys) };
    let known = vec![a_button((0, 0), OLD_SERIAL, PortMode::FourKeys), a_button((2, 0), OTHER_SERIAL, PortMode::FourKeys)];
    let mut all = known;
    all.extend([without_address([0xDB, 0x4B, 2, 2, 2, 2, 2, 2]), without_address([0xDB, 0x4B, 3, 3, 3, 3, 3, 3])]);
    for (index, device) in all.iter_mut().enumerate() {
        device.random_address = index as u32 + 1;
    }
    *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(all);
    stack.publish(SCAN, Dali103ScanCommand { registry_adapter_id: ADAPTER });
    wait_until(|| [0, 2].iter().all(|at| stack.serial_at(*at).is_some()), WAIT);
    stack.burn_the_old_one();
    stack.publish(CONFIGURE, Dali103CommissionCommand { registry_adapter_id: ADAPTER, include_addressed: false });
    assert_eq!(stack.outcome(CONFIGURE), Ok(()));
    let count = |at| stack.asked(Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(at)));
    let answers: Vec<u8> = (0..8).filter(|at| count(*at) != TransferOutcome::NoAnswer).collect();
    assert_eq!(answers, [1, 2, 3]);
}

#[test]
fn commissioning_with_no_address_left_for_a_device_says_so_after_it_used_the_last_one() {
    const LAST_FREE: u8 = 63;
    let stack = Stack::on_the_wire();
    let mut waiting: Vec<InputDeviceSpec> = (0..LAST_FREE).map(|at| a_button((at, 0), [at; 8], PortMode::FourKeys)).collect();
    waiting.extend([1, 2].map(|last| InputDeviceSpec { short_address: None, ..a_button((0, 0), [0xF0 + last; 8], PortMode::FourKeys) }));
    for (index, device) in waiting.iter_mut().enumerate() {
        device.random_address = index as u32 + 1;
    }
    *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(waiting);
    stack.publish(CONFIGURE, Dali103CommissionCommand { registry_adapter_id: ADAPTER, include_addressed: false });
    assert_eq!(stack.outcome(CONFIGURE), Err("no_free_short_address".to_string()));
    let last = Device103Command::QueryNumberOfInstances.frame(Device103Address::Short(LAST_FREE));
    assert_ne!(stack.asked(last), TransferOutcome::NoAnswer, "the first of the two has the last address");
}

// IEC 62386-103 §11.6.6
#[test]
fn a_search_that_reaches_nobody_while_a_device_has_no_address_does_not_end_as_done() {
    let run = |lost_at: Option<usize>| {
        let stack = Stack::on_the_wire();
        let waiting = InputDeviceSpec { short_address: None, ..a_button((0, 0), OLD_SERIAL, PortMode::FourKeys) };
        *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(vec![waiting]);
        if let Some(at) = lost_at {
            stack.strike_at(Fault::AnswerLost, at);
        }
        stack.publish(CONFIGURE, Dali103CommissionCommand { registry_adapter_id: ADAPTER, include_addressed: false });
        let outcome = stack.outcome(CONFIGURE);
        let sent = std::mem::take(&mut stack.transport.lock().expect("wire lock").sent);
        (outcome, sent)
    };
    let (addressed, frames) = run(None);
    assert_eq!(addressed, Ok(()), "control: a device that is heard gets its address");
    let compare = Special103Command::Compare.frame(0x00).as_bytes();
    let first_compare = frames.iter().position(|frame| *frame == compare).expect("a search compares");
    let (missed, _) = run(Some(first_compare));
    assert_eq!(missed, Err("unaddressed_device_not_reached".to_string()));
}

// IEC 62386-101 §8.2.5
#[test]
fn noise_in_the_last_window_of_a_search_does_not_fail_a_run_that_addressed_everyone() {
    let missing = Device103Command::QueryMissingShortAddress.frame(Device103Address::Broadcast).as_bytes();
    let run = |garbled_at: Option<usize>| {
        let stack = Stack::on_the_wire();
        let waiting = InputDeviceSpec { short_address: None, ..a_button((0, 0), OLD_SERIAL, PortMode::FourKeys) };
        *stack.transport.lock().expect("wire lock").sim.input_fleet_mut() = DeviceFleet::new(vec![waiting]);
        if let Some(at) = garbled_at {
            stack.strike_at(Fault::AnswerGarbled, at);
        }
        stack.publish(CONFIGURE, Dali103CommissionCommand { registry_adapter_id: ADAPTER, include_addressed: false });
        let outcome = stack.outcome(CONFIGURE);
        let sent = std::mem::take(&mut stack.transport.lock().expect("wire lock").sent);
        let asked: Vec<usize> = (0..sent.len()).filter(|at| sent[*at] == missing).collect();
        (outcome, asked)
    };
    let (addressed, asked) = run(None);
    assert_eq!((addressed, asked.len()), (Ok(()), 1), "control: a quiet window is asked once");
    let (noisy, asked) = run(asked.first().copied());
    assert_eq!((noisy, asked.len()), (Ok(()), 2), "the second question settles what the noise hid");
}
