use dali2rust_contracts::msg::{ButtonPortMode, Dali103ScanProgressEvent};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};

use super::super::persistence_slices::{encode_persistence_blob, PersistenceEnvelope};
use super::super::import_stage::StagedSlice;
use super::super::transfer::{transferable_slices, RegistryOwnedOnly};
use super::*;
use crate::test_support::ProbeStore;

const OLD: DeviceKey = (0, 5);
const NEW: DeviceKey = (0, 9);
const SCANNED_AT_MS: u64 = 500;

fn button(serial: Option<u8>) -> ButtonReadout {
    ButtonReadout {
        identity: ButtonIdentity {
            gtin: Some([4, 0x65, 0x2A, 0x10, 0x20, 0x30]),
            firmware: Some([1, 2]),
            serial: serial.map(|last| [1, 2, 3, 4, 5, 6, 7, last]),
            hardware: None,
        },
        port_mode: Some(ButtonPortMode::EncoderWithPushAndKey),
        generation: 7,
    }
}

fn scanned(store: &RegistryStore, (registry_adapter_id, short_address): DeviceKey) {
    let progress = Dali103ScanProgressEvent {
        registry_adapter_id,
        short_address,
        presence_unproven: false,
        instance_count: 4,
        device_capabilities: None,
        device_status: None,
        version_number: None,
    };
    store.apply_input_scan_progress(&progress, SCANNED_AT_MS);
}

fn store_with(devices: &[DeviceKey]) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(1);
    devices.iter().for_each(|key| scanned(&store, *key));
    store
}

fn held(store: &RegistryStore, key: DeviceKey) -> Option<ButtonReadout> {
    store.input_device_button(key.0, key.1)
}

fn is_button(store: &RegistryStore, key: DeviceKey) -> bool {
    store.input_device_detail(key.0, key.1).expect("a scanned device").summary.is_button
}

fn booted(slices: &ProbeStore) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(1);
    store.hydrate_from_store(slices, 1);
    store
}

#[test]
fn a_recognised_button_is_named_in_the_list_and_a_repeat_changes_nothing() {
    let store = store_with(&[OLD, NEW]);
    let before = store.input_devices_revision();
    assert_eq!(store.apply_button_read(OLD, Some(button(Some(8)))), [OLD]);
    assert_eq!(held(&store, OLD), Some(button(Some(8))));
    assert!(store.input_devices_revision() > before);
    assert_eq!((is_button(&store, OLD), is_button(&store, NEW)), (true, false));
    assert!(store.dirty.take_buttons_dirty());
    assert_eq!(store.apply_button_read(OLD, Some(button(Some(8)))), []);
    assert!(!store.dirty.take_buttons_dirty(), "a repeated scan writes no flash");
}

#[test]
fn a_device_the_registry_does_not_list_gets_no_button() {
    let store = store_with(&[]);
    assert_eq!(store.apply_button_read(OLD, Some(button(Some(8)))), []);
    assert_eq!(store.read_inner().buttons, Buttons::default());
}

#[test]
fn a_known_serial_number_at_another_address_is_the_same_button_moved() {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    assert_eq!(store.apply_button_read(NEW, Some(button(Some(8)))), [OLD, NEW]);
    assert_eq!((held(&store, OLD), held(&store, NEW)), (None, Some(button(Some(8)))));
}

#[test]
fn an_unknown_serial_number_proves_no_move() {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(None)));
    assert_eq!(store.apply_button_read(NEW, Some(button(None))), [NEW]);
    assert!(is_button(&store, OLD));
}

#[test]
fn another_serial_number_at_the_same_address_replaces_the_button() {
    let store = store_with(&[OLD]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    assert_eq!(store.apply_button_read(OLD, Some(button(Some(9)))), [OLD]);
    assert_eq!(held(&store, OLD), Some(button(Some(9))));
}

#[test]
fn a_device_proved_no_button_loses_the_product_once() {
    let store = store_with(&[OLD]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    assert_eq!(store.apply_button_read(OLD, None), [OLD]);
    assert!(!is_button(&store, OLD));
    store.dirty.take_buttons_dirty();
    assert_eq!(store.apply_button_read(OLD, None), []);
    assert!(!store.dirty.take_buttons_dirty(), "an ordinary panel writes no flash");
}

#[test]
fn forgetting_the_device_forgets_the_button() {
    let store = store_with(&[OLD]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    store.dirty.take_buttons_dirty();
    assert!(store.forget_input_device(OLD.0, OLD.1));
    assert!(store.dirty.take_buttons_dirty());
    scanned(&store, OLD);
    assert_eq!(held(&store, OLD), None);
}

#[test]
fn a_restart_keeps_the_button_without_a_scan() {
    let slices = ProbeStore::default();
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    store.apply_button_read(NEW, Some(button(None)));
    store.flush_dirty_slices(&slices);
    let rebooted = booted(&slices);
    assert_eq!(held(&rebooted, OLD), Some(button(Some(8))));
    assert_eq!(held(&rebooted, NEW), Some(button(None)));
    assert!(is_button(&rebooted, OLD));
    assert!(!rebooted.dirty.take_buttons_dirty(), "a read slice is not written back");
}

#[test]
fn a_standby_takes_the_buttons_with_the_input_devices() {
    let (of_active, of_standby) = (ProbeStore::default(), ProbeStore::default());
    let active = store_with(&[OLD]);
    active.apply_button_read(OLD, Some(button(Some(8))));
    active.flush_dirty_slices(&of_active);
    let staged: Vec<StagedSlice> = transferable_slices(1)
        .into_iter()
        .filter_map(|key| active.export_slice(&of_active, key).map(|bytes| StagedSlice { key, bytes }))
        .collect();
    let keys: Vec<SliceKey> = staged.iter().map(|slice| slice.key).collect();
    let standby = RegistryStore::with_adapter_count(1);
    let (decodable, refused) = standby.keep_decodable(staged, &RegistryOwnedOnly);
    assert_eq!(refused, 0);
    standby.write_staged(&of_standby, &decodable).expect("written");
    let (reading, snapshot) = standby.reload_snapshot(&of_standby, &keys, 1);
    standby.hydrate_counts_of(&snapshot, 1, reading);
    assert_eq!(held(&standby, OLD), Some(button(Some(8))));
    assert!(is_button(&standby, OLD));
}

#[test]
fn a_transfer_brings_the_devices_before_their_buttons() {
    let keys = transferable_slices(1);
    let place = |key| keys.iter().position(|candidate| *candidate == key).expect("transferred");
    let last_bank = SliceKey::InputDevices { bank: SliceKey::INPUT_DEVICE_BANKS - 1 };
    assert!(place(last_bank) < place(SliceKey::Buttons));
}

#[test]
fn a_reload_announces_the_devices_whose_product_it_may_have_changed() {
    let store = store_with(&[OLD]);
    let watch = store.watch_reload(&[SliceKey::Buttons], 1);
    let replaced = store.replaced_entities(watch);
    assert_eq!(replaced, store.replaced_entities(store.watch_reload(&[SliceKey::InputDevices { bank: 0 }], 1)));
    assert_ne!(replaced, Default::default());
}

fn encoded(buttons: Vec<PersistableButton>) -> Vec<u8> {
    let data = PersistableButtonsSlice { buttons };
    encode_persistence_blob(&PersistenceEnvelope { version: BUTTONS_SLICE_VERSION, data }).expect("encode")
}

fn row((adapter_id, short_address): DeviceKey) -> PersistableButton {
    PersistableButton {
        adapter_id,
        short_address,
        gtin: Some([u8::MAX; 6]),
        firmware: Some([u8::MAX; 2]),
        serial: Some([u8::MAX; 8]),
        hardware: Some([u8::MAX; 2]),
        port_mode: Some(u8::MAX),
        generation: u16::MAX,
    }
}

#[test]
fn a_slice_with_an_impossible_or_doubled_address_is_refused() {
    let beyond = u8::try_from(MAX_DIRTY_ADAPTERS).expect("fits");
    for broken in [vec![row((0, 64))], vec![row((beyond, 0))], vec![row(OLD), row(OLD)]] {
        assert!(decode_buttons(&encoded(broken.clone())).is_err(), "{broken:?}");
    }
    assert!(decode_buttons(&encoded(vec![row(OLD), row(NEW)])).is_ok());
}

#[test]
fn a_port_mode_of_a_newer_button_reads_as_unknown() {
    let slice = PersistableButtonsSlice { buttons: vec![row(OLD)] };
    let mut inner = Inner::default();
    hydrate_buttons_inner(&mut inner, &slice);
    assert_eq!(inner.buttons.at(OLD).expect("restored").port_mode, None);
}

#[test]
fn the_fullest_slice_fits_its_slot() {
    let full: Vec<PersistableButton> = (0..MAX_STORED_BUTTONS)
        .map(|index| u8::try_from(index).expect("fits"))
        .map(|index| row((index / (LAST_SHORT_ADDRESS + 1), index % (LAST_SHORT_ADDRESS + 1))))
        .collect();
    let bytes = encoded(full);
    assert!(decode_buttons(&bytes).is_ok());
    assert!(bytes.len() <= dali2rust_bsp::slice_layout::BUTTONS_SLOT_PAYLOAD_BYTES as usize, "{} B", bytes.len());
}

#[test]
fn a_record_whose_device_is_gone_is_dropped_with_the_next_change() {
    let store = store_with(&[OLD]);
    let slice = PersistableButtonsSlice { buttons: vec![row(NEW)] };
    hydrate_buttons_inner(&mut store.write_inner(), &slice);
    assert_eq!(held(&store, NEW), None, "no device, no button");
    store.apply_button_read(OLD, Some(button(Some(8))));
    assert_eq!(store.read_inner().buttons.at(NEW), None);
}

#[test]
fn a_record_whose_device_is_only_unread_is_kept() {
    let slices = ProbeStore::default();
    slices.fail_reads_of(Some(SliceKey::InputDevices { bank: 1 }));
    let store = booted(&slices);
    scanned(&store, OLD);
    let slice = PersistableButtonsSlice { buttons: vec![row(NEW)] };
    hydrate_buttons_inner(&mut store.write_inner(), &slice);
    store.apply_button_read(OLD, Some(button(Some(8))));
    assert!(store.read_inner().buttons.at(NEW).is_some());
}

#[test]
fn a_refused_write_is_tried_again() {
    let slices = ProbeStore::default();
    let store = store_with(&[OLD]);
    store.apply_button_read(OLD, Some(button(Some(8))));
    slices.refuse_writes_to(Some(SliceKey::Buttons));
    store.flush_dirty_slices(&slices);
    assert!(slices.load(SliceKey::Buttons).is_err());
    slices.refuse_writes_to(None);
    store.flush_dirty_slices(&slices);
    assert!(slices.load(SliceKey::Buttons).is_ok());
}
