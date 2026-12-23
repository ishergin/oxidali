use dali2rust_contracts::msg::ButtonPortMode;
use dali2rust_domain::dali::db4b::record::{Condition, Gesture, NewAction, PortMode, SettingsWriter, Source, Step, Target};
use dali2rust_domain::dali::db4b::settings_chunks;

use super::super::super::input_devices::MAX_INPUT_DEVICES;
use super::super::super::persistence_slices::{
    encode_persistence_blob, PersistableButtonReplacement, PersistableButtonsWithoutSettings, PersistenceEnvelope, BUTTONS_SLICE_VERSION,
};
use super::super::tests::{booted, button, held_by_a_standby, scanned, store_with, store_with_a_button, NEW, OLD};
use super::super::{decode_buttons, persistable_snapshot, MAX_STORED_BUTTONS};
use super::*;
use crate::test_support::ProbeStore;

const READING: u64 = 41;
const NOW_MS: u64 = 1_000;

fn record(steps: usize) -> Settings {
    let mut writer = SettingsWriter::new(PortMode::FourKeys).indicators(true);
    let steps = vec![Step::Off(Target::Group(3)); steps];
    let action = NewAction {
        instance: 0,
        source: Source::Key(Gesture::Short),
        repeats: false,
        condition: Condition::Always,
        lit: &steps,
        dark: &[],
    };
    writer.action(&action).expect("room");
    writer.finish().expect("a valid record")
}

fn ending(key: DeviceKey, settings: &Settings, generation: u16) -> Dali103ButtonSettingsReadEvent {
    Dali103ButtonSettingsReadEvent {
        registry_adapter_id: key.0,
        short_address: key.1,
        generation,
        checksum: crc16(settings.bytes()),
        chunk_count: SETTINGS_CHUNKS,
        written_here: false,
    }
}

pub(crate) fn read(store: &RegistryStore, key: DeviceKey, settings: &Settings, generation: u16, now_ms: u64) -> bool {
    settings_chunks(settings).for_each(|(index, chunk)| store.stage_button_settings(READING, key, index, &chunk));
    store.apply_button_settings(READING, &ending(key, settings, generation), now_ms)
}

pub(crate) fn copy_at(store: &RegistryStore, key: DeviceKey) -> Option<ButtonSettingsCopy> {
    store.input_device_button_settings(key.0, key.1)
}

#[test]
fn a_read_record_is_held_with_its_generation_and_corrects_the_readout() {
    let store = store_with_a_button(OLD);
    let revision = store.input_devices_revision();
    store.dirty.take_buttons_dirty();
    assert_eq!(copy_at(&store, OLD), None);
    let settings = record(2);
    assert!(read(&store, OLD, &settings, 9, NOW_MS));
    assert_eq!(copy_at(&store, OLD), Some(ButtonSettingsCopy { generation: 9, read_at_ms: NOW_MS, settings }));
    let readout = store.input_device_button(OLD.0, OLD.1).expect("a button");
    assert_eq!((readout.generation, readout.port_mode), (9, Some(ButtonPortMode::FourKeys)));
    assert!(store.dirty.take_buttons_dirty());
    assert!(store.input_devices_revision() > revision);
}

#[test]
fn an_unchanged_record_only_moves_the_time_it_was_read() {
    let store = store_with_a_button(OLD);
    let settings = record(2);
    read(&store, OLD, &settings, 9, NOW_MS);
    store.dirty.take_buttons_dirty();
    let same = Dali103ButtonSettingsReadEvent { chunk_count: 0, ..ending(OLD, &settings, 9) };
    assert!(!store.apply_button_settings(READING, &same, 2 * NOW_MS));
    assert!(!read(&store, OLD, &settings, 9, 3 * NOW_MS));
    assert_eq!(copy_at(&store, OLD).map(|copy| copy.read_at_ms), Some(3 * NOW_MS));
    assert!(!store.dirty.take_buttons_dirty(), "a repeated reading writes no flash");
}

#[test]
fn a_record_another_tool_wrote_is_marked_until_this_controller_writes_over_it() {
    let store = store_with_a_button(OLD);
    let marked = || store.button_changed_elsewhere(OLD.0, OLD.1);
    let writes = |settings: &Settings, generation| {
        settings_chunks(settings).for_each(|(index, chunk)| store.stage_button_settings(READING, OLD, index, &chunk));
        let ours = Dali103ButtonSettingsReadEvent { written_here: true, ..ending(OLD, settings, generation) };
        assert!(store.apply_button_settings(READING, &ours, NOW_MS));
    };
    read(&store, OLD, &record(1), 9, NOW_MS);
    assert!(!marked(), "the first reading has nothing to differ from");
    read(&store, OLD, &record(1), 9, NOW_MS);
    assert!(!marked(), "read again and the same");
    writes(&record(2), 10);
    assert!(!marked(), "written here");
    read(&store, OLD, &record(3), 11, NOW_MS);
    assert!(marked());
    read(&store, OLD, &record(3), 11, NOW_MS);
    store.apply_button_read(OLD, Some(button(8)));
    assert!(marked(), "neither another reading nor a scan forgets it");
    writes(&record(2), 12);
    assert!(!marked());
}

#[test]
fn a_reading_without_every_chunk_or_from_another_one_changes_nothing() {
    let store = store_with_a_button(OLD);
    let known = record(1);
    read(&store, OLD, &known, 9, NOW_MS);
    let (held, next) = (copy_at(&store, OLD), record(3));
    let chunks: Vec<_> = settings_chunks(&next).collect();
    for (corr, key) in [(READING, OLD), (READING + 1, OLD), (READING, NEW)] {
        let taken = if (corr, key) == (READING, OLD) { chunks.len() - 1 } else { chunks.len() };
        chunks[..taken].iter().for_each(|(index, chunk)| store.stage_button_settings(corr, key, *index, chunk));
        assert!(!store.apply_button_settings(READING, &ending(OLD, &next, 10), NOW_MS));
        assert_eq!(copy_at(&store, OLD), held);
    }
    let unknown = Dali103ButtonSettingsReadEvent { chunk_count: 0, ..ending(OLD, &next, 10) };
    assert!(!store.apply_button_settings(READING, &unknown, NOW_MS), "as known, but not as we know it");
    assert_eq!(copy_at(&store, OLD), held);
}

#[test]
fn a_whole_record_whose_checksum_does_not_fit_changes_nothing() {
    let store = store_with_a_button(OLD);
    let settings = record(2);
    settings_chunks(&settings).for_each(|(index, chunk)| store.stage_button_settings(READING, OLD, index, &chunk));
    let other = ending(OLD, &record(3), 9);
    assert!(!store.apply_button_settings(READING, &other, NOW_MS));
    assert_eq!(copy_at(&store, OLD), None);
}

#[test]
fn a_device_that_is_no_button_keeps_no_settings() {
    let store = store_with(&[OLD]);
    assert!(!read(&store, OLD, &record(1), 9, NOW_MS));
    assert_eq!(copy_at(&store, OLD), None);
}

#[test]
fn the_settings_follow_the_serial_number_and_not_the_address() {
    let store = store_with_a_button(OLD);
    scanned(&store, NEW);
    let settings = record(2);
    read(&store, OLD, &settings, 7, NOW_MS);
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(copy_at(&store, OLD).map(|copy| copy.settings), Some(settings), "the same button scanned again");
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!((copy_at(&store, OLD), copy_at(&store, NEW).map(|copy| copy.settings)), (None, Some(settings)));
    store.apply_button_read(NEW, Some(button(9)));
    assert_eq!(copy_at(&store, NEW), None, "another button, another record");
}

#[test]
fn two_buttons_that_swapped_addresses_keep_their_settings() {
    let store = store_with_a_button(OLD);
    scanned(&store, NEW);
    store.apply_button_read(NEW, Some(button(9)));
    let (first, second) = (record(1), record(2));
    read(&store, OLD, &first, 7, NOW_MS);
    read(&store, NEW, &second, 7, NOW_MS);
    let settings = |key| copy_at(&store, key).map(|copy| copy.settings);
    store.apply_button_read(OLD, Some(button(9)));
    assert_eq!((settings(OLD), settings(NEW)), (Some(second), None));
    store.apply_button_read(NEW, Some(button(8)));
    assert_eq!((settings(OLD), settings(NEW)), (Some(second), Some(first)));
}

#[test]
fn a_restart_and_a_standby_keep_the_settings() {
    let slices = ProbeStore::default();
    let store = store_with_a_button(OLD);
    read(&store, OLD, &record(2), 9, NOW_MS);
    let held = copy_at(&store, OLD);
    assert!(held.is_some());
    store.flush_dirty_slices(&slices);
    assert_eq!(copy_at(&booted(&slices), OLD), held);
    let store = store_with_a_button(OLD);
    read(&store, OLD, &record(2), 9, NOW_MS);
    let standby = held_by_a_standby(&store, RegistryStore::with_adapter_count(1));
    assert_eq!(copy_at(&standby, OLD), held);
}

#[test]
fn a_slice_written_before_the_settings_were_kept_still_gives_its_buttons() {
    let store = store_with_a_button(OLD);
    let now = persistable_snapshot(&store.read_inner());
    let data = PersistableButtonsWithoutSettings { buttons: now.buttons, controllers_groups: now.controllers_groups };
    let bytes = encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data }).expect("encode");
    let slice = decode_buttons(&bytes).expect("an older slice is read");
    assert_eq!((slice.buttons.len(), slice.settings.len()), (1, 0));
}

#[test]
fn a_stored_record_no_button_would_take_is_read_anew() {
    let store = store_with_a_button(OLD);
    let broken = |record| PersistableButtonSettings { adapter_id: OLD.0, short_address: OLD.1, record, ..Default::default() };
    for record in [vec![u8::MAX; 4], vec![0; SETTINGS_BYTES + 1]] {
        store.write_inner().buttons.take_stored_settings(&[broken(record)]);
        assert_eq!(copy_at(&store, OLD), None);
    }
}

#[test]
fn every_device_with_the_longest_record_fits_the_slot() {
    let store = store_with_a_button(OLD);
    let mut slice = persistable_snapshot(&store.read_inner());
    let row = slice.buttons[0].clone();
    let shorts = || 0..u8::try_from(MAX_INPUT_DEVICES).expect("fits");
    let on_two = (0..2u8).flat_map(|adapter| shorts().map(move |short| (adapter, short)));
    slice.buttons = on_two.map(|(adapter_id, short_address)| super::super::PersistableButton { adapter_id, short_address, ..row.clone() }).collect();
    slice.settings = shorts()
        .map(|short_address| PersistableButtonSettings {
            adapter_id: 0,
            short_address,
            generation: u16::MAX,
            read_at_ms: u64::MAX,
            record: vec![u8::MAX; SETTINGS_BYTES],
        })
        .collect();
    slice.replacements = (0..u8::try_from(MAX_STORED_BUTTONS).expect("fits"))
        .map(|last| PersistableButtonReplacement { serial: [last; 8], short_address: 63, left_short_address: 62, ..Default::default() })
        .collect();
    assert_eq!((slice.buttons.len(), slice.settings.len()), (MAX_STORED_BUTTONS, MAX_INPUT_DEVICES));
    let encode = |data| encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data }).expect("encode");
    let bytes = encode(slice.clone());
    assert!(bytes.len() <= dali2rust_bsp::slice_layout::BUTTONS_SLOT_PAYLOAD_BYTES as usize, "{} B", bytes.len());
    assert!(decode_buttons(&bytes).is_ok());
    slice.settings.push(slice.settings[0].clone());
    assert!(decode_buttons(&encode(slice)).is_err(), "more than the slot is sized for");
}
