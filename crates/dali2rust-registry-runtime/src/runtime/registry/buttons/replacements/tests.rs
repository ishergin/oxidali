use dali2rust_contracts::msg::{ButtonPortMode, ButtonReadout};
use dali2rust_domain::dali::db4b::record::{PortMode, SettingsWriter};
use dali2rust_domain::dali::db4b::Settings;
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::registry::{ButtonSettingsCopy, RegistryReadPort};

use super::super::super::key_actions::tests::{with_an_action, with_an_action_of};
use super::super::super::persistence_slices::{
    encode_persistence_blob, PersistableButtonsWithoutReplacements, PersistenceEnvelope, BUTTONS_SLICE_VERSION,
};
use super::super::settings::tests::{copy_at, read};
use super::super::tests::{booted, button, scanned, store_with, NEW, OLD};
use super::super::{decode_buttons, persistable_snapshot, PersistableButtonsSlice};
use super::*;
use crate::test_support::ProbeStore;

const THIRD: DeviceKey = (0, 11);
const BURNT: u8 = 8;
const NEWCOMER: u8 = 9;
const STRANGER: u8 = 10;
const OLD_GENERATION: u16 = 30;
const NEW_GENERATION: u16 = 2;
const NOW_MS: u64 = 1_000;

fn four_keys(serial: u8, generation: u16) -> ButtonReadout {
    ButtonReadout { port_mode: Some(ButtonPortMode::FourKeys), generation, ..button(serial) }
}

fn configured() -> Settings {
    SettingsWriter::new(PortMode::FourKeys).indicators(true).finish().expect("a valid record")
}

fn a_burnt_and_a_new_button() -> RegistryStore {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(four_keys(BURNT, OLD_GENERATION)));
    store.apply_button_read(NEW, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    assert!(store.patch_input_device_metadata(OLD.0, OLD.1, Some(Some("Hall".to_string())), None, None));
    read(&store, OLD, &configured(), OLD_GENERATION, NOW_MS);
    with_an_action(&store, OLD);
    store
}

pub(crate) fn intent(home: DeviceKey, left: DeviceKey) -> ButtonReplacementIntentCommand {
    ButtonReplacementIntentCommand { registry_adapter_id: home.0, short_address: home.1, new_short_address: left.1 }
}

fn intend(store: &RegistryStore) {
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), Ok(()));
}

fn serial(last: u8) -> ButtonSerial {
    button(last).identity.serial
}

fn replacing(store: &RegistryStore) -> Option<ButtonSerial> {
    store.button_replacing(OLD.0, OLD.1, NEW.1)
}

fn actions_at(store: &RegistryStore, key: DeviceKey) -> Vec<u8> {
    let actions = store.key_actions().into_iter().filter(|(at, _)| at.device() == key);
    actions.map(|(at, _)| at.instance_number).collect()
}

fn assert_the_newcomer_is_home(store: &RegistryStore) {
    let found = store.input_device_button(OLD.0, OLD.1).expect("a button");
    assert_eq!((found.identity.serial, found.generation), (serial(NEWCOMER), NEW_GENERATION));
    assert_eq!(store.input_device_detail(OLD.0, OLD.1).expect("listed").summary.name.as_deref(), Some("Hall"));
    assert_eq!(actions_at(store, OLD), [1]);
    let copy = copy_at(store, OLD).expect("the copy went along");
    assert_eq!((copy.settings, copy.generation), (configured(), NEW_GENERATION));
    assert!(store.input_device_detail(NEW.0, NEW.1).is_none());
}

#[test]
fn a_scan_that_meets_the_awaited_button_at_home_finishes_the_replacement() {
    let store = a_burnt_and_a_new_button();
    intend(&store);
    assert_eq!(store.apply_button_read(OLD, Some(four_keys(NEWCOMER, NEW_GENERATION))), [OLD, NEW]);
    assert_the_newcomer_is_home(&store);
    assert_eq!(store.replace_button(OLD, NEW, serial(NEWCOMER)), [], "the report of it comes second");
    assert_the_newcomer_is_home(&store);
}

#[test]
fn without_an_intent_a_button_found_elsewhere_brings_its_own_actions() {
    let store = a_burnt_and_a_new_button();
    store.apply_button_read(OLD, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    assert_eq!((actions_at(&store, OLD), copy_at(&store, OLD)), (vec![], None));
}

#[test]
fn a_restart_between_the_move_and_its_report_keeps_the_intent() {
    let slices = ProbeStore::default();
    let store = a_burnt_and_a_new_button();
    store.flush_dirty_slices(&slices);
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), Some(&slices)), Ok(()));
    let rebooted = booted(&slices);
    assert_eq!(replacing(&rebooted), Some(serial(NEWCOMER)));
    rebooted.apply_button_read(OLD, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    assert_the_newcomer_is_home(&rebooted);
    rebooted.flush_dirty_slices(&slices);
    let again = booted(&slices);
    assert_the_newcomer_is_home(&again);
    assert_eq!(again.intend_replacement(&intent(OLD, NEW), Some(&slices)), Ok(()), "the repeated request");
    assert_eq!((replacing(&again), again.replace_button(OLD, NEW, serial(NEWCOMER))), (Some(serial(NEWCOMER)), vec![]));
}

#[test]
fn an_intent_the_flash_did_not_take_is_refused_and_forgotten() {
    let slices = ProbeStore::default();
    let store = a_burnt_and_a_new_button();
    slices.refuse_writes_to(Some(SliceKey::Buttons));
    let refused = store.intend_replacement(&intent(OLD, NEW), Some(&slices));
    assert_eq!((refused, replacing(&store)), (Err((ErrorCode::Conflict, NOT_STORED)), None));
    slices.refuse_writes_to(None);
    let unread = ProbeStore::default();
    unread.fail_reads_of(Some(SliceKey::Buttons));
    let withheld = booted(&unread);
    for (at, last) in [(OLD, BURNT), (NEW, NEWCOMER)] {
        scanned(&withheld, at);
        withheld.apply_button_read(at, Some(button(last)));
    }
    let refused = withheld.intend_replacement(&intent(OLD, NEW), Some(&unread));
    assert_eq!((refused, replacing(&withheld)), (Err((ErrorCode::Conflict, NOT_STORED)), None));
}

#[test]
fn only_a_known_button_is_awaited_in_place_of_a_known_button() {
    let store = store_with(&[OLD, NEW]);
    let refusal = Err((ErrorCode::Conflict, NOT_A_KNOWN_BUTTON));
    store.apply_button_read(OLD, Some(button(BURNT)));
    assert_eq!(store.intend_replacement(&intent(OLD, NEW), None), refusal, "a panel");
    assert_eq!(store.intend_replacement(&intent(OLD, THIRD), None), refusal, "nobody");
    assert_eq!(store.intend_replacement(&intent(NEW, OLD), None), refusal, "in place of a panel");
    assert_eq!(store.intend_replacement(&intent(OLD, OLD), None), refusal);
}

#[test]
fn the_intent_ends_with_a_failure_before_the_move_with_a_deletion_and_with_another_button_at_home() {
    type End = fn(&RegistryStore);
    let ends: [(&str, End); 5] = [
        ("given up", |store| store.abandon_replacement(OLD, NEW)),
        ("the burnt one deleted", |store| assert!(store.forget_input_device(OLD.0, OLD.1))),
        ("the new one deleted", |store| assert!(store.forget_input_device(NEW.0, NEW.1))),
        ("a stranger at home", |store| assert_eq!(store.apply_button_read(OLD, Some(button(STRANGER))), [OLD])),
        ("the new one elsewhere", |store| {
            scanned(store, THIRD);
            store.apply_button_read(THIRD, Some(button(NEWCOMER)));
        }),
    ];
    for (how, end) in ends {
        let slices = ProbeStore::default();
        let store = a_burnt_and_a_new_button();
        assert_eq!(store.intend_replacement(&intent(OLD, NEW), Some(&slices)), Ok(()));
        end(&store);
        assert_eq!(replacing(&store), None, "{how}");
        store.flush_dirty_slices(&slices);
        assert_eq!(replacing(&booted(&slices)), None, "{how}, after a restart");
    }
}

#[test]
fn the_intent_outlives_whatever_says_nothing_about_home() {
    let store = a_burnt_and_a_new_button();
    intend(&store);
    scanned(&store, THIRD);
    store.apply_button_read(THIRD, Some(button(STRANGER)));
    store.apply_button_read(NEW, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    store.abandon_replacement(OLD, THIRD);
    assert!(store.forget_input_device(THIRD.0, THIRD.1));
    assert_eq!(replacing(&store), Some(serial(NEWCOMER)));
}

#[test]
fn a_stranger_that_took_the_freed_address_stays_where_it_is() {
    let store = a_burnt_and_a_new_button();
    intend(&store);
    with_an_action_of(&store, NEW, 2);
    store.apply_button_read(NEW, Some(four_keys(STRANGER, OLD_GENERATION)));
    assert_eq!(store.apply_button_read(OLD, Some(four_keys(NEWCOMER, NEW_GENERATION))), [OLD]);
    let left = store.input_device_button(NEW.0, NEW.1).expect("the stranger");
    assert_eq!(left.identity.serial, serial(STRANGER));
    assert!(store.forget_input_device(NEW.0, NEW.1));
    assert_the_newcomer_is_home(&store);
    scanned(&store, THIRD);
    store.apply_button_read(THIRD, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    assert_eq!(actions_at(&store, THIRD), [1], "only what it took over at home, not what it had before");
}

#[test]
fn a_finished_replacement_gives_way_to_the_next_one() {
    let store = a_burnt_and_a_new_button();
    intend(&store);
    assert_eq!(store.replace_button(OLD, NEW, serial(NEWCOMER)), [OLD, NEW]);
    scanned(&store, NEW);
    store.apply_button_read(NEW, Some(four_keys(STRANGER, OLD_GENERATION)));
    intend(&store);
    assert_eq!(replacing(&store), Some(serial(STRANGER)));
    store.abandon_replacement(OLD, NEW);
    assert_eq!(replacing(&store), None);
}

#[test]
fn the_button_met_at_the_new_address_takes_the_intent_of_the_one_that_was_there() {
    let store = a_burnt_and_a_new_button();
    intend(&store);
    store.apply_button_read(NEW, Some(four_keys(STRANGER, OLD_GENERATION)));
    intend(&store);
    assert_eq!(store.read_inner().buttons.replacements.stored().map(|row| row.serial).collect::<Vec<_>>(), [serial(STRANGER)]);
    assert_eq!(store.replace_button(OLD, NEW, serial(NEWCOMER)), [], "it was sent away before it moved");
    assert_eq!(store.replace_button(OLD, NEW, serial(STRANGER)), [OLD, NEW]);
    assert_eq!(store.input_device_button(OLD.0, OLD.1).map(|button| button.identity.serial), Some(serial(STRANGER)));
}

#[test]
fn an_older_copy_of_the_record_gives_way_to_the_one_the_move_was_made_with() {
    let store = a_burnt_and_a_new_button();
    read(&store, NEW, &Settings::DEFAULT, 1, NOW_MS);
    intend(&store);
    store.apply_button_read(OLD, Some(four_keys(NEWCOMER, NEW_GENERATION)));
    assert_eq!(copy_at(&store, OLD).map(|ButtonSettingsCopy { settings, .. }| settings), Some(configured()));
}

#[test]
fn a_slice_written_before_the_replacements_were_kept_still_gives_its_settings() {
    let store = a_burnt_and_a_new_button();
    let PersistableButtonsSlice { buttons, controllers_groups, settings, .. } = persistable_snapshot(&store.read_inner());
    let data = PersistableButtonsWithoutReplacements { buttons, controllers_groups, settings };
    let bytes = encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data }).expect("encode");
    let slice = decode_buttons(&bytes).expect("an older slice is read");
    assert_eq!((slice.buttons.len(), slice.settings.len(), slice.replacements.len()), (2, 1, 0));
}

#[test]
fn a_slice_with_an_impossible_or_doubled_replacement_is_refused() {
    let row = PersistableButtonReplacement { short_address: OLD.1, left_short_address: NEW.1, ..Default::default() };
    let beyond = u8::try_from(MAX_DIRTY_ADAPTERS).expect("fits");
    let accepted = |replacements| {
        let data = PersistableButtonsSlice { replacements, ..Default::default() };
        let bytes = encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data }).expect("encode");
        decode_buttons(&bytes).is_ok()
    };
    assert!(accepted(vec![row]));
    for broken in [
        vec![row, row],
        vec![PersistableButtonReplacement { adapter_id: beyond, ..row }],
        vec![PersistableButtonReplacement { short_address: 64, ..row }],
        vec![PersistableButtonReplacement { left_short_address: 64, ..row }],
    ] {
        assert!(!accepted(broken.clone()), "{broken:?}");
    }
}

#[test]
fn a_replacement_stored_before_the_stages_reads_as_awaited_or_finished() {
    let stored = |finished: bool| encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data: finished });
    let now = |stage: ReplacementStage| encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data: stage });
    for (finished, stage) in [(false, ReplacementStage::Awaited), (true, ReplacementStage::Finished)] {
        assert_eq!(stored(finished).expect("encode"), now(stage).expect("encode"));
    }
}
