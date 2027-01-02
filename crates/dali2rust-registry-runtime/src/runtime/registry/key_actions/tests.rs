use dali2rust_contracts::msg::{ButtonPortMode, ButtonReadout, Dali103ButtonSettingsReadEvent, KeyIndicatorShows};
use dali2rust_domain::dali::db4b::record::{Condition, PortMode, SettingsWriter, Step};
use dali2rust_domain::dali::db4b::{crc16, settings_chunks, SETTINGS_CHUNKS};
use dali2rust_domain::dali::dev103::{button_filter, instance_type, magnitude_filter, ButtonEvent};
use dali2rust_domain::key_actions::standin::{standin_of, with_standin};
use dali2rust_domain::key_actions::{action_bytes, action_chunks, KeyCommands, KeyEffect, KeyStep, KeyVerb, MAX_KEY_STEPS, MAX_KEY_TARGETS};
use dali2rust_domain::registry::HaPublishReadPort;
use dali2rust_domain::rooms::masters::FIRST_MASTER_ID;
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_test_support::write_slice;

use super::super::buttons::Relisted;
use super::super::buttons::tests::{booted, button, scanned, store_with, store_with_a_button, NEW, OLD};
use super::super::import_stage::StagedSlice;
use super::super::input_devices::InstanceReadback;
use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
use super::super::transfer::RegistryOwnedOnly;
use super::*;
use crate::test_support::ProbeStore;

const PRESS: u8 = ButtonEvent::ShortPress.code() as u8;
const HOLD: u8 = ButtonEvent::LongPressStart.code() as u8;
const SHORT: KeyGesture = KeyGesture::Button(ButtonEvent::ShortPress);
const SAVE: u64 = 71;
const IN_THE_HALL: KeyRoom = KeyRoom { room_id: 7, verb: RoomVerb::Toggle };
const IN_THE_BATH: KeyRoom = KeyRoom { room_id: 8, verb: RoomVerb::Toggle };

fn at((registry_adapter_id, short_address): DeviceKey, instance_number: u8, gesture: u8) -> KeyAddress {
    KeyAddress { registry_adapter_id, short_address, instance_number, gesture }
}

fn toggle(group: u8) -> KeyAction {
    KeyAction {
        targets: vec![KeyTarget::Group { adapter_id: 0, id: group }],
        effect: KeyEffect::Toggle { level: None },
    }
}

fn hold(store: &RegistryStore, corr: u64, key: KeyAddress, action: Option<&KeyAction>) -> Result<(), Refusal> {
    hold_for(store, corr, key, action, None)
}

fn hold_for(store: &RegistryStore, corr: u64, key: KeyAddress, action: Option<&KeyAction>, room: Option<KeyRoom>) -> Result<(), Refusal> {
    let bytes = action.map(action_bytes).unwrap_or_default();
    for (index, chunk) in action_chunks(&bytes) {
        store.stage_key_action(corr, index, &chunk);
    }
    let total_len = u16::try_from(bytes.len()).expect("fits");
    store.hold_key_action(corr, &KeyActionCommitCommand { key, total_len, awaits_the_button: true, own_standin: false, room })
}

fn save_for(store: &RegistryStore, key: KeyAddress, room: KeyRoom) {
    hold_for(store, SAVE, key, Some(&toggle(2)), Some(room)).expect("held");
    store.settle_key_action(SAVE).expect("the save is there");
}

const fn stored_room(key: KeyAddress, room: KeyRoom) -> PersistableKeyRoom {
    PersistableKeyRoom { key, room_id: room.room_id, verb: room.verb.code() }
}

fn save(store: &RegistryStore, key: KeyAddress, action: Option<&KeyAction>) -> Option<DeviceKey> {
    hold(store, SAVE, key, action).expect("held");
    store.settle_key_action(SAVE).expect("the save is there")
}

pub(crate) fn with_an_action(store: &RegistryStore, device: DeviceKey) {
    with_an_action_of(store, device, 1);
}

pub(crate) fn with_an_action_of(store: &RegistryStore, device: DeviceKey, instance: u8) {
    assert_eq!(save(store, at(device, instance, PRESS), Some(&toggle(2))), Some(device));
}

fn widest() -> KeyAction {
    let target = KeyTarget::Lamp { adapter_id: 7, id: 63 };
    let steps = vec![KeyStep::Light { target, verb: KeyVerb::Colour([u8::MAX; 3]) }; MAX_KEY_STEPS];
    let commands = KeyCommands { depends_on: Some(target), lit: steps.clone(), dark: steps, repeats: true };
    KeyAction { targets: Vec::new(), effect: KeyEffect::Commands(commands) }
}

fn other_button() -> ButtonReadout {
    button(200)
}

#[test]
fn a_save_is_in_force_only_once_the_button_took_its_part() {
    let store = store_with(&[OLD]);
    let (key, revision) = (at(OLD, 1, PRESS), store.key_actions_revision());
    assert_eq!(hold(&store, SAVE, key, Some(&widest())), Err((ErrorCode::InvalidValue, KEY_ACTION_REFUSED)), "repeats");
    assert_eq!(hold(&store, SAVE, key, Some(&toggle(2))), Ok(()));
    assert_eq!((store.key_action(&key), store.key_actions_revision()), (None, revision));
    store.drop_key_save(SAVE);
    assert_eq!(store.settle_key_action(SAVE), Err(Dropped), "a refused save is gone");
    assert_eq!((store.key_action(&key), store.dirty.take_key_actions_dirty()), (None, false));

    assert_eq!(save(&store, key, Some(&toggle(2))), Some(OLD));
    assert_eq!((store.key_action(&key), store.dirty.take_key_actions_dirty()), (Some(toggle(2)), true));
    assert_ne!(store.key_actions_revision(), revision);
    assert_eq!(save(&store, key, Some(&toggle(2))), None, "the same action again moves nothing");
    assert_eq!(save(&store, key, None), Some(OLD));
    assert_eq!(store.key_actions(), []);
}

#[test]
fn a_save_that_came_incomplete_or_for_an_unknown_device_is_refused() {
    let store = store_with(&[OLD]);
    let hold_key = at(OLD, 0, HOLD);
    let bytes = action_bytes(&widest());
    let chunks: Vec<_> = action_chunks(&bytes).map(|(_, chunk)| chunk).collect();
    assert_eq!(chunks.len(), MAX_KEY_ACTION_CHUNKS);
    store.stage_key_action(SAVE, 0, &chunks[0]);
    store.stage_key_action(SAVE, 2, &chunks[2]);
    store.stage_key_action(SAVE, 1, &chunks[1]);
    let total_len = u16::try_from(bytes.len()).expect("fits");
    let commit = KeyActionCommitCommand { key: hold_key, total_len, awaits_the_button: true, own_standin: false, room: None };
    assert_eq!(store.hold_key_action(SAVE, &commit), Err((ErrorCode::Conflict, SAVE_INCOMPLETE)));
    assert_eq!(hold(&store, SAVE, hold_key, Some(&widest())), Ok(()));
    assert_eq!(hold(&store, SAVE + 1, at(NEW, 0, PRESS), Some(&toggle(1))).map_err(|refusal| refusal.0), Err(ErrorCode::NotFound));
}

#[test]
fn saves_beyond_the_few_at_once_are_refused_and_an_abandoned_one_goes_away() {
    let store = store_with(&[OLD]);
    for (corr, instance) in (0u64..).zip(0..MAX_SAVES_AT_ONCE as u8) {
        assert_eq!(hold(&store, corr, at(OLD, instance, PRESS), Some(&toggle(1))), Ok(()));
    }
    assert_eq!(hold(&store, SAVE, at(OLD, 0, HOLD), Some(&toggle(1))), Err((ErrorCode::Conflict, SAVES_BUSY)));
    assert_eq!(hold(&store, SAVE, at(OLD, 0, HOLD), None), Err((ErrorCode::Conflict, SAVES_BUSY)));
    store.evict_stale_key_saves(Instant::now() + HELD_MAX_AGE / 2);
    assert_eq!(store.read_inner().key_actions.saves.len(), MAX_SAVES_AT_ONCE);
    store.evict_stale_key_saves(Instant::now() + HELD_MAX_AGE);
    assert_eq!(hold(&store, SAVE, at(OLD, 0, HOLD), Some(&toggle(1))), Ok(()));
}

#[test]
fn a_stage_nobody_committed_goes_away_long_before_a_held_save() {
    let store = store_with(&[OLD]);
    assert_eq!(hold(&store, SAVE, at(OLD, 0, PRESS), Some(&toggle(1))), Ok(()));
    store.stage_key_action(SAVE + 1, 0, &action_chunks(&action_bytes(&toggle(1))).next().expect("a chunk").1);
    store.evict_stale_key_saves(Instant::now() + STAGED_MAX_AGE);
    let left: Vec<u64> = store.read_inner().key_actions.saves.keys().copied().collect();
    assert_eq!(left, [SAVE]);
}

#[test]
fn a_key_with_a_save_under_way_takes_no_other_until_it_ends() {
    let store = store_with(&[OLD]);
    let key = at(OLD, 0, PRESS);
    assert_eq!(hold(&store, SAVE, key, Some(&toggle(1))), Ok(()));
    assert_eq!(hold(&store, SAVE + 1, key, None), Err((ErrorCode::Conflict, SAVE_IN_PROGRESS)));
    assert_eq!(hold(&store, SAVE + 2, at(OLD, 0, HOLD), Some(&toggle(3))), Ok(()));
    assert_eq!(store.settle_key_action(SAVE), Ok(Some(OLD)));
    assert_eq!(hold(&store, SAVE + 1, key, None), Ok(()));
    assert_eq!(store.settle_key_action(SAVE + 1), Ok(Some(OLD)));
    assert_eq!(store.key_action(&key), None);
}

#[test]
fn a_save_does_not_outlive_the_button_or_the_keys_it_was_for() {
    type Loss = fn(&RegistryStore);
    let losses: [Loss; 4] = [
        |store| assert!(store.forget_input_device(OLD.0, OLD.1)),
        |store| assert!(store.forget_input_device(OLD.0, OLD.1) && { scanned(store, OLD); true }),
        |store| {
            store.write_inner().input_devices.clear();
        },
        |store| {
            let before = store.input_device_button(OLD.0, OLD.1).expect("a button");
            store.apply_button_read(OLD, Some(ButtonReadout { port_mode: Some(ButtonPortMode::EncoderAndTwoKeys), ..button(8) }));
            assert!(store.relist_button(OLD, &before, Relisted::BySettings));
        },
    ];
    for (case, lose) in losses.iter().enumerate() {
        let store = store_with_a_button(OLD);
        store.apply_button_read(OLD, Some(ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), ..button(8) }));
        assert_eq!(hold(&store, SAVE, at(OLD, 1, PRESS), Some(&toggle(2))), Ok(()));
        lose(&store);
        assert_eq!(store.settle_key_action(SAVE), Err(Dropped), "case {case}");
        assert_eq!(store.key_actions(), [], "case {case}");
    }
}

#[test]
fn a_full_slice_takes_a_changed_key_and_refuses_one_more() {
    let devices: Vec<DeviceKey> = (0..=16).map(|short| (0, short)).collect();
    let store = store_with(&devices);
    let every = devices.iter().flat_map(|device| (0..8).map(move |instance| at(*device, instance, PRESS)));
    let keys: Vec<KeyAddress> = every.take(MAX_KEY_ACTIONS + 1).collect();
    keys[..MAX_KEY_ACTIONS - 1].iter().for_each(|key| assert!(save(&store, *key, Some(&toggle(1))).is_some()));
    assert_eq!(hold(&store, 1, keys[MAX_KEY_ACTIONS - 1], Some(&toggle(1))), Ok(()));
    let more = hold(&store, SAVE, keys[MAX_KEY_ACTIONS], Some(&toggle(1)));
    assert_eq!(more, Err((ErrorCode::Conflict, KEY_ACTIONS_FULL)), "the last place is promised to a save under way");
    assert!(store.settle_key_action(1).is_ok_and(|changed| changed.is_some()));
    assert_eq!(hold(&store, SAVE, keys[MAX_KEY_ACTIONS], Some(&toggle(1))), Err((ErrorCode::Conflict, KEY_ACTIONS_FULL)));
    assert!(save(&store, keys[0], Some(&toggle(9))).is_some());
}

#[test]
fn the_actions_move_with_the_button_and_come_back_with_it() {
    let store = store_with_a_button(OLD);
    scanned(&store, NEW);
    save(&store, at(OLD, 1, PRESS), Some(&toggle(2)));
    store.dirty.take_key_actions_dirty();
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(store.key_actions(), [(at(NEW, 1, PRESS), toggle(2))]);
    assert!(store.dirty.take_key_actions_dirty());

    store.apply_button_read(NEW, Some(other_button()));
    assert_eq!(store.key_actions(), [], "another button does not take over what this one did");
    save(&store, at(NEW, 1, PRESS), Some(&toggle(3)));
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(store.key_actions(), [(at(OLD, 1, PRESS), toggle(2)), (at(NEW, 1, PRESS), toggle(3))]);
}

fn filled_up_but_for(store: &RegistryStore, left: usize) -> Vec<KeyAddress> {
    let devices = (20..=36).map(|short| (0, short));
    let every = devices.flat_map(|device| {
        scanned(store, device);
        (0..8).map(move |instance| at(device, instance, PRESS))
    });
    let keys: Vec<KeyAddress> = every.take(MAX_KEY_ACTIONS - store.key_actions().len() - left).collect();
    keys.iter().for_each(|key| assert!(save(store, *key, Some(&toggle(1))).is_some()));
    keys
}

#[test]
fn a_button_that_came_back_never_fills_the_table_past_what_can_be_stored() {
    for (left, saves_under_way, comes_back) in [(1, 0, true), (0, 0, false), (1, 1, false), (2, 1, true)] {
        let store = store_with_a_button(OLD);
        scanned(&store, NEW);
        save(&store, at(OLD, 1, PRESS), Some(&toggle(2)));
        store.apply_button_read(OLD, Some(other_button()));
        assert_eq!(store.key_actions(), [], "another button stands at its address");
        filled_up_but_for(&store, left);
        for (corr, instance) in (0u64..).zip(2..2 + saves_under_way) {
            assert_eq!(hold(&store, corr, at(OLD, instance, PRESS), Some(&toggle(4))), Ok(()));
        }
        let held = store.key_actions().len();
        store.apply_button_read(NEW, Some(button(8)));
        let case = format!("{left} left, {saves_under_way} under way");
        assert_eq!(store.key_action(&at(NEW, 1, PRESS)).is_some(), comes_back, "{case}");
        assert_eq!(store.key_actions().len(), held + usize::from(comes_back), "{case}");
        (0..u64::from(saves_under_way)).for_each(|corr| assert!(store.settle_key_action(corr).is_ok()));
        assert!(store.key_actions().len() <= MAX_KEY_ACTIONS, "{case}");
    }
}

#[test]
fn a_button_that_came_back_to_a_full_table_takes_the_places_of_what_stood_at_its_address() {
    for own in [1, 3] {
        let store = store_with_a_button(OLD);
        scanned(&store, NEW);
        (1..=own).for_each(|instance| assert!(save(&store, at(OLD, instance, PRESS), Some(&toggle(2))).is_some()));
        store.apply_button_read(OLD, Some(other_button()));
        [4, 5].iter().for_each(|instance| assert!(save(&store, at(NEW, *instance, PRESS), Some(&toggle(3))).is_some()));
        filled_up_but_for(&store, 0);
        store.apply_button_read(NEW, Some(button(8)));
        let at_home: Vec<KeyAction> = store.key_actions().into_iter().filter(|(key, _)| key.device() == NEW).map(|(_, action)| action).collect();
        let expected = if own <= 2 { vec![toggle(2); usize::from(own)] } else { Vec::new() };
        assert_eq!(at_home, expected, "{own} of its own over two of another device");
    }
}

#[test]
fn a_button_that_came_back_never_brings_more_indicators_than_can_be_stored() {
    for (left, comes_back) in [(1, true), (0, false)] {
        let store = store_with_a_button(OLD);
        scanned(&store, NEW);
        indicate(&store, at(OLD, 1, PRESS), Some(KeyIndicatorShows::Light)).expect("held");
        store.apply_button_read(OLD, Some(other_button()));
        let devices = (20..36).map(|short| (0, short)).inspect(|device| scanned(&store, *device));
        let every = devices.flat_map(|device| (0..8).map(move |instance| at(device, instance, PRESS)));
        let keys: Vec<KeyAddress> = every.take(MAX_KEY_INDICATORS - left).collect();
        keys.iter().for_each(|key| assert!(indicate(&store, *key, Some(KeyIndicatorShows::Light)).is_ok()));
        store.apply_button_read(NEW, Some(button(8)));
        let held = store.read_inner().key_actions.held.indicators.len();
        assert_eq!(held, MAX_KEY_INDICATORS - left + usize::from(comes_back), "{left} left");
    }
}

#[test]
fn two_buttons_that_exchanged_addresses_keep_their_own_actions() {
    let store = store_with_a_button(OLD);
    scanned(&store, NEW);
    store.apply_button_read(NEW, Some(other_button()));
    save(&store, at(OLD, 0, PRESS), Some(&toggle(1)));
    save(&store, at(NEW, 0, PRESS), Some(&toggle(2)));
    store.apply_button_read(OLD, Some(other_button()));
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(store.key_actions(), [(at(OLD, 0, PRESS), toggle(2)), (at(NEW, 0, PRESS), toggle(1))]);
}

#[test]
fn a_button_read_again_at_its_own_address_changes_no_action() {
    let store = store_with_a_button(OLD);
    save(&store, at(OLD, 0, PRESS), Some(&toggle(1)));
    let revision = store.key_actions_revision();
    store.apply_button_read(OLD, Some(ButtonReadout { generation: 40, ..button(8) }));
    assert_eq!((store.key_actions().len(), store.key_actions_revision()), (1, revision));
}

#[test]
fn a_forgotten_device_takes_its_actions_with_it() {
    let store = store_with(&[OLD, NEW]);
    save(&store, at(OLD, 0, PRESS), Some(&toggle(1)));
    save(&store, at(NEW, 0, PRESS), Some(&toggle(2)));
    store.dirty.take_key_actions_dirty();
    assert!(store.forget_input_device(OLD.0, OLD.1));
    assert_eq!(store.key_actions(), [(at(NEW, 0, PRESS), toggle(2))]);
    assert!(store.dirty.take_key_actions_dirty());
}

#[test]
fn a_new_port_mode_drops_every_action_of_that_button_and_of_no_other() {
    let store = store_with_a_button(OLD);
    let mode = |port_mode| Some(ButtonReadout { port_mode: Some(port_mode), ..button(8) });
    store.apply_button_read(OLD, mode(ButtonPortMode::FourKeys));
    (0..4).for_each(|instance| assert!(save(&store, at(OLD, instance, PRESS), Some(&toggle(1))).is_some()));
    scanned(&store, NEW);
    assert!(save(&store, at(NEW, 1, PRESS), Some(&toggle(2))).is_some());
    let before = store.input_device_button(OLD.0, OLD.1).expect("a button");
    store.dirty.take_key_actions_dirty();
    store.apply_button_read(OLD, mode(ButtonPortMode::EncoderAndTwoKeys));
    assert!(store.relist_button(OLD, &before, Relisted::BySettings));
    assert_eq!(store.key_actions(), [(at(NEW, 1, PRESS), toggle(2))], "instance 1 was K2 and is K3 now");
    assert!(store.dirty.take_key_actions_dirty());
}

fn wire(target: KeyTarget) -> Option<Target> {
    match target {
        KeyTarget::Group { id, .. } => Some(Target::Group(id)),
        _ => None,
    }
}

fn read(store: &RegistryStore, settings: &Settings, generation: u16) {
    for (index, bytes) in settings_chunks(settings) {
        store.stage_button_settings(u64::from(generation), OLD, index, &bytes);
    }
    let event = Dali103ButtonSettingsReadEvent {
        registry_adapter_id: OLD.0,
        short_address: OLD.1,
        generation,
        checksum: crc16(settings.bytes()),
        chunk_count: SETTINGS_CHUNKS,
        written_here: false,
    };
    store.apply_button_settings(u64::from(generation), &event, 1);
}

fn alone_with(keys: &[(u8, u8)], group: Option<u8>) -> Settings {
    let empty = Settings::DEFAULT;
    assert_eq!(empty.port_mode(), PortMode::FourKeys);
    keys.iter().fold(empty, |settings, (instance, lamps)| {
        let standin = standin_of(&toggle(*lamps), &wire);
        with_standin(&settings, group, (*instance, SHORT), standin.as_ref()).expect("fits")
    })
}

#[test]
fn a_button_that_worked_alone_brings_its_actions_when_it_joins_the_controllers() {
    let store = store_with_a_button(OLD);
    read(&store, &alone_with(&[(0, 1), (1, 2)], None), 1);
    read(&store, &alone_with(&[(0, 1), (1, 3)], None), 2);
    read(&store, &alone_with(&[(0, 1), (1, 2)], None), 3);
    assert_eq!(store.key_actions(), [], "it still acts by itself");
    save(&store, at(OLD, 1, PRESS), Some(&toggle(9)));
    read(&store, &alone_with(&[(0, 1), (1, 2)], Some(4)), 4);
    let expected = [(at(OLD, 0, PRESS), toggle(1)), (at(OLD, 1, PRESS), toggle(9))];
    assert_eq!(store.key_actions(), expected, "an action the controller holds is not overwritten");
    save(&store, at(OLD, 0, PRESS), None);
    read(&store, &alone_with(&[(0, 5)], Some(4)), 5);
    assert_eq!(store.key_actions(), expected[1..], "a button already with the controllers brings nothing");
}

#[test]
fn a_button_first_read_when_already_in_the_group_brings_nothing() {
    let store = store_with_a_button(OLD);
    read(&store, &alone_with(&[(0, 1)], Some(4)), 1);
    assert_eq!(store.key_actions(), []);
}

fn bound(store: &RegistryStore, lamp: u8, short: Option<u8>) {
    store.write_inner().lamps.entry((0, lamp)).or_default().binding_short = short;
}

fn on_the_lamp(lamp: u8) -> KeyAction {
    KeyAction { targets: vec![KeyTarget::Lamp { adapter_id: 0, id: lamp }], ..toggle(0) }
}

fn holding(standins: &[(u8, Option<Standin>)]) -> Settings {
    standins.iter().fold(Settings::DEFAULT, |settings, (instance, standin)| {
        with_standin(&settings, Some(4), (*instance, SHORT), standin.as_ref()).expect("fits")
    })
}

fn is_own(store: &RegistryStore, instance: u8) -> bool {
    store.key_row(&at(OLD, instance, PRESS)).expect("the row").own_standin
}

#[test]
fn a_stand_in_changed_on_the_button_is_its_own_and_a_rebound_lamp_changes_nobody() {
    let store = store_with_a_button(OLD);
    bound(&store, 7, Some(17));
    let follower = |store: &RegistryStore| standin_of(&on_the_lamp(7), &|target| store.wire_target(0, target));
    save(&store, at(OLD, 1, PRESS), Some(&on_the_lamp(7)));
    save(&store, at(OLD, 0, PRESS), Some(&toggle(2)));
    let of_the_group = standin_of(&toggle(2), &wire);
    let first = [(1, follower(&store)), (0, of_the_group.clone())];
    read(&store, &holding(&first), 1);
    assert!(!is_own(&store, 1));

    bound(&store, 7, Some(18));
    read(&store, &holding(&first), 2);
    assert!(!is_own(&store, 1), "the button holds an older version, nobody chose it");
    let revision = store.key_actions_revision();
    store.dirty.take_key_actions_dirty();
    read(&store, &holding(&[(1, standin_of(&toggle(9), &wire)), (0, of_the_group.clone())]), 3);
    assert_eq!((is_own(&store, 1), is_own(&store, 0)), (true, false));
    assert!(store.dirty.take_key_actions_dirty());
    assert_ne!(store.key_actions_revision(), revision);
    read(&store, &holding(&[(1, follower(&store)), (0, of_the_group)]), 4);
    assert!(!is_own(&store, 1), "put back by hand it is the follower again");
}

#[test]
fn a_part_written_by_a_save_under_way_is_judged_by_the_action_of_that_save() {
    let standin = |lamps| standin_of(&toggle(lamps), &wire);
    for (saved, written, own) in [(Some(3), standin(3), false), (None, None, false), (Some(3), standin(9), true)] {
        let store = store_with_a_button(OLD);
        read(&store, &holding(&[(1, standin(2))]), 1);
        with_an_action(&store, OLD);
        let action = saved.map(toggle);
        assert_eq!(hold(&store, SAVE, at(OLD, 1, PRESS), action.as_ref()), Ok(()));
        read(&store, &holding(&[(1, written)]), 2);
        assert_eq!(store.key_action(&at(OLD, 1, PRESS)), Some(toggle(2)), "not settled yet");
        assert_eq!(is_own(&store, 1), own, "{saved:?}");
    }
}

#[test]
fn an_adopted_action_follows_only_when_its_button_does_exactly_that() {
    let store = store_with_a_button(OLD);
    bound(&store, 7, Some(17));
    let toggles = standin_of(&toggle(1), &wire).expect("a stand-in");
    let remembers = Standin { condition: Condition::Remembered, ..toggles.clone() };
    let joined = holding(&[(0, Some(toggles)), (1, Some(remembers))]);
    let alone = with_standin(&joined, None, (3, SHORT), None).expect("fits");
    read(&store, &alone, 1);
    read(&store, &joined, 2);
    assert_eq!(store.key_actions().len(), 2);
    assert_eq!((is_own(&store, 0), is_own(&store, 1)), (false, true));
}

#[test]
fn a_button_lists_what_every_key_of_it_waits_for() {
    let store = store_with_a_button(OLD);
    for number in 0..2 {
        let readback = InstanceReadback {
            instance_type: Some(instance_type::PUSH_BUTTON),
            event_scheme: Some(2),
            event_filter: Some([button_filter::SHORT_PRESS, 0, 0]),
            ..InstanceReadback::default()
        };
        assert!(store.apply_instance_readback(OLD.0, OLD.1, number, &readback, 1));
    }
    save(&store, at(OLD, 1, PRESS), Some(&toggle(2)));
    save(&store, at(OLD, 1, HOLD), Some(&widest()));
    let events = KeyEvents { scheme: Some(2), filter: Some(button_filter::SHORT_PRESS), double_timer: None };
    let asked = button_filter::SHORT_PRESS | button_filter::LONG_PRESS_START | button_filter::LONG_PRESS_REPEAT;
    let expected = [(0, 0), (1, asked)].map(|(instance_number, asked)| ListeningKey { instance_number, asked, events });
    assert_eq!(store.keys_that_listen(OLD), expected);
    assert_eq!(store.keys_that_listen(NEW), []);
}

fn with_a_knob(settings: &Settings, group: Option<u8>, gesture: KeyGesture, action: Option<&Standin>) -> Settings {
    with_standin(settings, group, (0, gesture), action).expect("fits")
}

fn turned(effect: KeyEffect) -> KeyAction {
    KeyAction { effect, ..toggle(2) }
}

fn follower_of(action: &KeyAction) -> Standin {
    standin_of(action, &wire).expect("a stand-in")
}

#[test]
fn a_knob_that_worked_alone_brings_both_its_turns_when_it_joins_the_controllers() {
    let (turn, push) = (KeyGesture::Turn, KeyGesture::PushAndTurn);
    let (brightness, hue) = (turned(KeyEffect::TurnBrightness), turned(KeyEffect::TurnColour));
    let store = store_with_a_button(OLD);
    let empty = SettingsWriter::new(PortMode::EncoderWithPushAndKey).finish().expect("a record");
    let half = Standin { back: None, ..follower_of(&brightness) };
    let in_steps = |step: fn(Target) -> Step| Standin::always(vec![step(Target::Group(2))]);
    let stepped = Standin { back: Some(Box::new(in_steps(Step::StepDown))), ..in_steps(Step::StepUp) };
    let alone = with_a_knob(&with_a_knob(&empty, None, turn, Some(&stepped)), None, push, Some(&follower_of(&hue)));
    read(&store, &alone, 1);
    assert_eq!(store.key_actions(), []);
    read(&store, &with_a_knob(&alone, Some(4), KeyGesture::Turn, Some(&stepped)), 2);
    assert_eq!(store.key_actions(), [(at(OLD, 0, turn.code()), brightness), (at(OLD, 0, push.code()), hue)]);
    let own = |gesture: KeyGesture| store.key_row(&at(OLD, 0, gesture.code())).expect("the row").own_standin;
    assert_eq!((own(turn), own(push)), (true, false), "steps of another kind stay the button's own");

    let one_way = store_with_a_button(OLD);
    let alone = with_a_knob(&empty, None, turn, Some(&half));
    read(&one_way, &alone, 1);
    read(&one_way, &with_a_knob(&alone, Some(4), turn, Some(&half)), 2);
    assert_eq!(one_way.key_actions(), [], "one way of a turn is not an action");
}

#[test]
fn a_knob_waits_for_its_own_event_and_for_those_of_its_push() {
    let store = store_with_a_button(OLD);
    let empty = SettingsWriter::new(PortMode::EncoderWithPushAndKey).controllers_group(Some(4)).finish().expect("a record");
    read(&store, &empty, 1);
    for (number, kind) in [(0, instance_type::ABSOLUTE_INPUT), (1, instance_type::PUSH_BUTTON), (2, instance_type::LIGHT_SENSOR)] {
        let readback = InstanceReadback { instance_type: Some(kind), ..InstanceReadback::default() };
        assert!(store.apply_instance_readback(OLD.0, OLD.1, number, &readback, 1));
    }
    let asked = |store: &RegistryStore| store.keys_that_listen(OLD).iter().map(|key| (key.instance_number, key.asked)).collect::<Vec<_>>();
    assert_eq!(asked(&store), [(0, 0), (1, 0)]);
    let brightness = turned(KeyEffect::TurnBrightness);
    save(&store, at(OLD, 0, KeyGesture::Turn.code()), Some(&brightness));
    save(&store, at(OLD, 1, PRESS), Some(&toggle(2)));
    let push = button_filter::PRESS | button_filter::RELEASE | button_filter::SHORT_PRESS;
    assert_eq!(asked(&store), [(0, magnitude_filter::POSITION), (1, push)]);
    let refused = hold(&store, SAVE, at(OLD, 0, PRESS), Some(&brightness));
    assert_eq!(refused, Err((ErrorCode::InvalidValue, KEY_ACTION_REFUSED)));
}

fn encoded(version: u32, keys: Vec<PersistableKeyAction>) -> Vec<u8> {
    encoded_with(version, keys, Vec::new())
}

fn encoded_with(version: u32, keys: Vec<PersistableKeyAction>, indicators: Vec<PersistableKeyIndicator>) -> Vec<u8> {
    encoded_whole(version, PersistableKeyActionsSlice { keys, indicators, rooms: Vec::new() })
}

fn encoded_whole(version: u32, data: PersistableKeyActionsSlice) -> Vec<u8> {
    encode_persistence_blob(&PersistenceEnvelope { version, data }).expect("encode")
}

fn row(key: KeyAddress, action: KeyAction) -> PersistableKeyAction {
    PersistableKeyAction { key, action, own_standin: true }
}

#[test]
fn the_fullest_slice_fits_its_slot_and_every_save_fits_its_stage() {
    let bytes = action_bytes(&widest()).len();
    assert!(bytes <= MAX_KEY_ACTION_BYTES, "{bytes} B");
    let named = KeyAction { targets: vec![KeyTarget::Lamp { adapter_id: 7, id: 63 }; MAX_KEY_TARGETS], ..toggle(0) };
    assert!(action_bytes(&named).len() < bytes);
    let full = vec![row(KeyAddress::WORST, widest()); MAX_KEY_ACTIONS];
    let shows = KeyIndicatorShows::Own { channel: Some(u8::MAX) };
    let indicators = vec![PersistableKeyIndicator { key: KeyAddress::WORST, shows }; MAX_KEY_INDICATORS];
    let rooms = vec![PersistableKeyRoom { key: KeyAddress::WORST, room_id: u8::MAX, verb: u8::MAX }; MAX_KEY_ACTIONS];
    let bytes = encoded_whole(KEY_ACTIONS_SLICE_VERSION, PersistableKeyActionsSlice { keys: full, indicators, rooms }).len();
    assert!(bytes <= dali2rust_bsp::slice_layout::KEY_ACTIONS_SLOT_PAYLOAD_BYTES as usize, "{bytes} B");
}

#[test]
fn the_stored_shape_is_pinned_to_its_version() {
    let night = KeyEffect::Night { level: None, night_level: 9, from_min: 1_380, to_min: 420 };
    let rows = vec![
        row(at(OLD, 0, PRESS), toggle(2)),
        row(at(OLD, 1, PRESS), KeyAction { targets: vec![KeyTarget::Channel(3)], effect: night }),
    ];
    let shared = PersistableKeyIndicator { key: at(OLD, 1, PRESS), shows: KeyIndicatorShows::Own { channel: Some(4) } };
    let rooms = vec![stored_room(at(OLD, 1, PRESS), IN_THE_HALL)];
    let bytes = encoded_whole(KEY_ACTIONS_SLICE_VERSION, PersistableKeyActionsSlice { keys: rows, indicators: vec![shared], rooms });
    let expected = [
        1, 2, 0, 5, 0, 2, 1, 1, 0, 2, 0, 0, 1, 0, 5, 1, 2, 1, 3, 3, 8, 0, 9, 0xE4, 10, 0xA4, 3, 1, 1, 0, 5, 1, 2, 1, 1, 4, 1, 0, 5,
        1, 2, 7, 0,
    ];
    assert_eq!((KEY_ACTIONS_SLICE_VERSION, bytes.as_slice()), (1, &expected[..]), "a new shape needs a new version");
}

#[test]
fn a_slice_with_an_impossible_or_doubled_row_or_of_a_later_version_is_refused() {
    let good = row(at(OLD, 0, PRESS), toggle(2));
    let far = row(KeyAddress { short_address: 64, ..good.key }, toggle(2));
    let bad = row(good.key, KeyAction { targets: Vec::new(), ..toggle(2) });
    for broken in [vec![far], vec![bad], vec![good.clone(), good.clone()]] {
        assert!(decode_key_actions(&encoded(KEY_ACTIONS_SLICE_VERSION, broken.clone())).is_err(), "{broken:?}");
    }
    assert!(decode_key_actions(&encoded(KEY_ACTIONS_SLICE_VERSION + 1, vec![good.clone()])).is_err());
    assert!(decode_key_actions(&encoded(KEY_ACTIONS_SLICE_VERSION, vec![good])).is_ok());
}

#[test]
fn a_table_with_a_kind_of_action_this_node_does_not_know_is_refused_whole() {
    let mut newer = encoded(KEY_ACTIONS_SLICE_VERSION, vec![row(at(OLD, 0, PRESS), toggle(1)), row(at(OLD, 1, PRESS), toggle(2))]);
    let kind = newer.len() - 4;
    newer[kind] = u8::MAX >> 1;
    let store = store_with_a_button(OLD);
    let (kept, refused) = store.keep_decodable(vec![StagedSlice { key: SliceKey::KeyActions, bytes: newer }], &RegistryOwnedOnly);
    assert_eq!((kept.len(), refused), (0, 1));
    let known = encoded(KEY_ACTIONS_SLICE_VERSION, vec![row(at(OLD, 1, PRESS), toggle(2))]);
    assert_eq!(store.keep_decodable(vec![StagedSlice { key: SliceKey::KeyActions, bytes: known }], &RegistryOwnedOnly).1, 0);
}

#[test]
fn a_restart_brings_the_actions_back_and_a_slice_that_could_not_be_read_is_kept() {
    let slices = ProbeStore::default();
    let store = store_with_a_button(OLD);
    save(&store, at(OLD, 1, HOLD), Some(&widest()));
    store.flush_dirty_slices(&slices);
    assert_eq!(booted(&slices).key_actions(), store.key_actions());

    slices.fail_reads_of(Some(SliceKey::KeyActions));
    let unread = booted(&slices);
    save(&unread, at(OLD, 1, PRESS), Some(&toggle(1)));
    unread.flush_dirty_slices(&slices);
    slices.fail_reads_of(None);
    assert_eq!(booted(&slices).key_actions(), store.key_actions(), "nothing is written over what was not read");
}

const PRESSED: KeyIndicator = KeyIndicator { gesture: SHORT, shows: KeyIndicatorShows::Own { channel: Some(4) } };

fn indicate(store: &RegistryStore, key: KeyAddress, shows: Option<KeyIndicatorShows>) -> Result<Option<DeviceKey>, Refusal> {
    store.hold_key_indicator(SAVE, &KeyIndicatorCommitCommand { key, shows, awaits_the_button: true })?;
    Ok(store.settle_key_action(SAVE).expect("the save is there"))
}

fn indicators(store: &RegistryStore) -> Vec<(u8, u8, KeyIndicator)> {
    store.key_indicators().into_iter().map(|(place, held)| (place.short_address, place.instance_number, held)).collect()
}

#[test]
fn a_key_has_one_indicator_whatever_gesture_it_goes_by() {
    let store = store_with(&[OLD]);
    let revision = store.key_actions_revision();
    assert_eq!(indicate(&store, at(OLD, 1, HOLD), Some(KeyIndicatorShows::Light)), Ok(Some(OLD)));
    assert_ne!(store.key_actions_revision(), revision);
    assert_eq!(indicate(&store, at(OLD, 1, PRESS), Some(PRESSED.shows)), Ok(Some(OLD)));
    assert_eq!(indicators(&store), [(OLD.1, 1, PRESSED)]);
    assert_eq!(indicate(&store, at(OLD, 1, PRESS), Some(PRESSED.shows)), Ok(None), "the same indicator again moves nothing");
    assert_eq!(indicate(&store, at(OLD, 1, HOLD), None), Ok(Some(OLD)), "off takes it away by whatever gesture it went");
    assert_eq!(indicators(&store), []);
}

#[test]
fn an_indicator_that_cannot_be_is_refused_and_so_is_one_more_than_fit() {
    let store = store_with(&[OLD]);
    let release = ButtonEvent::Release.code() as u8;
    let refused = Err((ErrorCode::InvalidValue, KEY_INDICATOR_REFUSED));
    assert_eq!(indicate(&store, at(OLD, 1, release), Some(KeyIndicatorShows::Light)), refused);
    assert_eq!(indicate(&store, at(OLD, u8::MAX, PRESS), Some(KeyIndicatorShows::Light)), refused);
    assert_eq!(indicate(&store, at(NEW, 1, PRESS), Some(KeyIndicatorShows::Light)).map_err(|refusal| refusal.0), Err(ErrorCode::NotFound));
    let taken = (0..MAX_KEY_INDICATORS).map(|slot| {
        let (short_address, instance_number) = ((slot / 32) as u8 + 10, (slot % 32) as u8);
        (KeyPlace { registry_adapter_id: 0, short_address, instance_number }, PRESSED)
    });
    store.write_inner().key_actions.held.indicators.extend(taken);
    assert_eq!(indicate(&store, at(OLD, 1, PRESS), Some(PRESSED.shows)), Err((ErrorCode::Conflict, KEY_INDICATORS_FULL)));
    assert_eq!(indicate(&store, at(OLD, 1, PRESS), None), Ok(None), "nothing to take away is no refusal");
}

#[test]
fn an_indicator_moves_with_the_button_and_comes_back_with_it() {
    let store = store_with_a_button(OLD);
    indicate(&store, at(OLD, 1, PRESS), Some(PRESSED.shows)).expect("held");
    scanned(&store, NEW);
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(indicators(&store), [(NEW.1, 1, PRESSED)]);
    store.apply_button_read(NEW, Some(other_button()));
    assert_eq!(indicators(&store), [], "another button at its address has none");
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(indicators(&store), [(OLD.1, 1, PRESSED)]);
}

#[test]
fn a_key_that_counts_presses_listens_for_its_gesture_and_one_that_follows_the_light_adds_nothing() {
    let store = store_with(&[OLD]);
    let asked = |store: &RegistryStore| store.read_inner().events_asked_of(OLD);
    indicate(&store, at(OLD, 0, PRESS), Some(KeyIndicatorShows::Light)).expect("held");
    assert_eq!(asked(&store), []);
    indicate(&store, at(OLD, 0, HOLD), Some(KeyIndicatorShows::Own { channel: None })).expect("held");
    assert_eq!(asked(&store), [(0, button_filter::LONG_PRESS_START)]);
}

#[test]
fn an_indicator_of_a_button_that_acts_itself_waits_for_the_button_to_come_back() {
    let store = store_with_a_button(OLD);
    let key = InstanceReadback { instance_type: Some(instance_type::PUSH_BUTTON), ..InstanceReadback::default() };
    assert!(store.apply_instance_readback(OLD.0, OLD.1, 0, &key, 1));
    indicate(&store, at(OLD, 0, PRESS), Some(KeyIndicatorShows::Own { channel: None })).expect("held");
    for (generation, (group, is_ours)) in (1..).zip([(Some(4), true), (None, false), (Some(4), true)]) {
        read(&store, &alone_with(&[(0, 1)], group), generation);
        let input = store.rules_input_rows(1).into_iter().find(|row| row.instance_number == 0).expect("the key");
        let view = store.ha_input_view(OLD.0, OLD.1).expect("the button");
        assert_eq!((input.acts_itself, view.instances[0].own_switch), (!is_ours, is_ours), "{group:?}");
        assert_eq!(indicators(&store).len(), 1, "{group:?}");
    }
}

#[test]
fn a_restart_brings_the_indicators_back_and_a_slice_written_before_them_has_none() {
    let slices = ProbeStore::default();
    let store = store_with_a_button(OLD);
    indicate(&store, at(OLD, 1, PRESS), Some(PRESSED.shows)).expect("held");
    store.flush_dirty_slices(&slices);
    assert_eq!(indicators(&booted(&slices)), [(OLD.1, 1, PRESSED)]);

    let mut before = encoded(KEY_ACTIONS_SLICE_VERSION, vec![row(at(OLD, 0, PRESS), toggle(2))]);
    assert_eq!(before.pop(), Some(0), "the empty list of indicators at the tail");
    let read = decode_key_actions(&before).expect("an older slice is read");
    assert_eq!((read.keys.len(), read.indicators.len()), (1, 0));
}

#[test]
fn a_slice_with_an_impossible_or_doubled_indicator_is_refused() {
    let good = PersistableKeyIndicator { key: at(OLD, 0, PRESS), shows: PRESSED.shows };
    let by_a_turn = PersistableKeyIndicator { key: at(OLD, 0, KeyGesture::Turn.code()), ..good };
    let other_gesture = PersistableKeyIndicator { key: at(OLD, 0, HOLD), ..good };
    let read = |indicators| decode_key_actions(&encoded_with(KEY_ACTIONS_SLICE_VERSION, Vec::new(), indicators)).is_ok();
    assert!(read(vec![good]));
    assert!(!read(vec![by_a_turn]));
    assert!(!read(vec![good, other_gesture]), "one key, one indicator");
}

#[test]
fn a_key_leads_its_room_until_it_is_saved_without_one() {
    let store = store_with_a_button(OLD);
    let key = at(OLD, 1, PRESS);
    save_for(&store, key, IN_THE_HALL);
    assert_eq!(store.key_rooms(), [(key, IN_THE_HALL)]);
    assert_eq!(store.key_action(&key), Some(toggle(2)), "the button and an older build act by it");
    save_for(&store, key, IN_THE_BATH);
    assert_eq!(store.key_rooms(), [(key, IN_THE_BATH)]);
    save(&store, key, Some(&toggle(2)));
    assert_eq!((store.key_rooms(), store.key_action(&key)), (Vec::new(), Some(toggle(2))));
    let dims = KeyRoom { verb: RoomVerb::DimAlternate, ..IN_THE_HALL };
    let refused = Err((ErrorCode::InvalidValue, KEY_ACTION_REFUSED));
    assert_eq!(hold_for(&store, SAVE, key, Some(&toggle(2)), Some(dims)), refused);
}

#[test]
fn a_button_that_moved_brings_its_rooms_with_it() {
    let store = store_with_a_button(OLD);
    save_for(&store, at(OLD, 1, PRESS), IN_THE_HALL);
    scanned(&store, NEW);
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!(store.key_rooms(), [(at(NEW, 1, PRESS), IN_THE_HALL)]);
    store.apply_button_read(NEW, Some(other_button()));
    assert_eq!(store.key_rooms(), [], "another button at its address leads no room");
}

#[test]
fn a_room_that_goes_takes_its_keys_and_the_saves_on_their_way() {
    let store = store_with_a_button(OLD);
    save_for(&store, at(OLD, 1, PRESS), IN_THE_HALL);
    save_for(&store, at(OLD, 2, PRESS), IN_THE_BATH);
    save(&store, at(OLD, 3, PRESS), Some(&toggle(3)));
    hold_for(&store, SAVE, at(OLD, 4, PRESS), Some(&toggle(2)), Some(IN_THE_HALL)).expect("held");
    store.dirty.take_key_actions_dirty();
    assert_eq!(Vec::from_iter(store.forget_room_keys(IN_THE_HALL.room_id)), [OLD]);
    assert!(store.dirty.take_key_actions_dirty(), "a restart would bring the keys back");
    let left: Vec<u8> = store.key_actions().iter().map(|(key, _)| key.instance_number).collect();
    assert_eq!((left, store.key_rooms()), (vec![2, 3], vec![(at(OLD, 2, PRESS), IN_THE_BATH)]));
    assert_eq!(store.settle_key_action(SAVE), Err(Dropped));
    let revision = store.key_actions_revision();
    assert!(store.forget_room_keys(IN_THE_HALL.room_id).is_empty());
    assert_eq!(store.key_actions_revision(), revision, "nothing is left to forget");
}

#[test]
fn a_button_that_was_away_when_its_room_went_comes_back_without_that_key() {
    let store = store_with_a_button(OLD);
    save_for(&store, at(OLD, 1, PRESS), IN_THE_HALL);
    save_for(&store, at(OLD, 2, PRESS), IN_THE_BATH);
    store.apply_button_read(OLD, Some(other_button()));
    assert_eq!(store.key_rooms(), []);
    assert!(store.forget_room_keys(IN_THE_HALL.room_id).is_empty(), "no key of a button on the line has moved");
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(store.key_rooms(), [(at(OLD, 2, PRESS), IN_THE_BATH)]);
    assert_eq!(store.key_action(&at(OLD, 1, PRESS)), None);
}

#[test]
fn a_slice_written_before_the_rooms_is_read_and_a_strange_room_is_refused() {
    let keys = vec![row(at(OLD, 1, PRESS), toggle(2)), row(at(OLD, 2, PRESS), toggle(3))];
    let shared = PersistableKeyIndicator { key: at(OLD, 1, PRESS), shows: KeyIndicatorShows::Light };
    let whole = |rooms| encoded_whole(
        KEY_ACTIONS_SLICE_VERSION,
        PersistableKeyActionsSlice { keys: keys.clone(), indicators: vec![shared], rooms },
    );
    let mut before = whole(Vec::new());
    assert_eq!(before.pop(), Some(0), "an empty list of rooms");
    let read = decode_key_actions(&before).expect("the older slice");
    assert_eq!((read.keys.len(), read.indicators.len(), read.rooms.len()), (2, 1, 0));
    let of = |instance, room| stored_room(at(OLD, instance, PRESS), room);
    assert_eq!(decode_key_actions(&whole(vec![of(1, IN_THE_HALL), of(2, IN_THE_HALL)])).expect("read").rooms.len(), 2);
    let nowhere = KeyRoom { room_id: 0, ..IN_THE_HALL };
    for strange in [vec![of(3, IN_THE_HALL)], vec![of(1, nowhere)], vec![of(1, IN_THE_HALL), of(1, IN_THE_BATH)]] {
        assert!(decode_key_actions(&whole(strange.clone())).is_err(), "{strange:?}");
    }
}

#[test]
fn a_verb_of_a_newer_build_leaves_its_key_the_ordinary_action_and_the_others_their_rooms() {
    assert_eq!(RoomVerb::ALL.map(RoomVerb::code), [0, 1, 2, 3, 4, 5, 6, 7, 8], "the verbs of the stored keys");
    let keys = vec![row(at(OLD, 1, PRESS), toggle(2)), row(at(OLD, 2, PRESS), toggle(3))];
    let later = PersistableKeyRoom { verb: u8::MAX, ..stored_room(at(OLD, 1, PRESS), IN_THE_HALL) };
    let rooms = vec![later, stored_room(at(OLD, 2, PRESS), IN_THE_BATH)];
    let slices = ProbeStore::default();
    let bytes = encoded_whole(KEY_ACTIONS_SLICE_VERSION, PersistableKeyActionsSlice { keys, indicators: Vec::new(), rooms });
    write_slice(&slices, SliceKey::KeyActions, &bytes);
    let store = booted(&slices);
    assert_eq!(store.key_rooms(), [(at(OLD, 2, PRESS), IN_THE_BATH)]);
    assert_eq!(store.key_action(&at(OLD, 1, PRESS)), Some(toggle(2)));
}

#[test]
fn a_key_of_a_master_switch_is_kept_with_a_verb_an_older_firmware_does_not_know() {
    let of_the_floor = KeyRoom { room_id: FIRST_MASTER_ID, verb: RoomVerb::Off };
    let slices = ProbeStore::default();
    let store = store_with_a_button(OLD);
    save_for(&store, at(OLD, 1, PRESS), of_the_floor);
    store.flush_dirty_slices(&slices);
    let kept = decode_key_actions(&slices.load(SliceKey::KeyActions).expect("written")).expect("read");
    assert_eq!(kept.rooms.iter().map(|room| (room.room_id, RoomVerb::from_code(room.verb))).collect::<Vec<_>>(), [(FIRST_MASTER_ID, None)]);
    assert_eq!(booted(&slices).key_rooms(), [(at(OLD, 1, PRESS), of_the_floor)]);
}

#[test]
fn an_older_firmware_reads_the_keys_of_a_room_as_ordinary_ones() {
    let slices = ProbeStore::default();
    let store = store_with_a_button(OLD);
    save_for(&store, at(OLD, 1, PRESS), IN_THE_HALL);
    store.flush_dirty_slices(&slices);
    let bytes = slices.load(SliceKey::KeyActions).expect("written");
    let older: KeyActionsBeforeRoomsSlice = decode_versioned_slice(&bytes, KEY_ACTIONS_SLICE_VERSION).expect("read by an older build");
    let actions: Vec<_> = older.keys.into_iter().map(|row| (row.key, row.action)).collect();
    assert_eq!(actions, [(at(OLD, 1, PRESS), toggle(2))]);
}
