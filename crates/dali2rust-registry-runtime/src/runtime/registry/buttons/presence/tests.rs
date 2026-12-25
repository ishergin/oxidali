use dali2rust_contracts::msg::{BusUnitNvmObservedEvent, BusUnitNvmRow};
use dali2rust_domain::registry::{BusUnitSetter, DaliSettingsReadPort};
use dali2rust_platform::slice_store::SliceKey;

use super::super::tests::{booted, button, held_by_a_standby, scanned, store_with, NEW, OLD};
use super::*;
use crate::test_support::{button_watch_patch, input_event, ProbeStore};

const NOW_MS: u64 = 900;
const READ_AFTER_MS: u64 = 20_000;
const ARMED: u8 = 0x08;
const DISARMED: u8 = 0x00;
const GROUP: u8 = 31;
const GROUP_BIT: u32 = 1 << 31;

fn heard(key: DeviceKey, answer: ButtonAnswer) -> Dali103ButtonStatusReadEvent {
    Dali103ButtonStatusReadEvent { registry_adapter_id: key.0, short_address: key.1, answer, controllers_group: None }
}

fn found(key: DeviceKey, group: u8) -> Dali103ButtonStatusReadEvent {
    Dali103ButtonStatusReadEvent { controllers_group: Some(group), ..heard(key, ButtonAnswer::Status(ARMED)) }
}

fn with_buttons() -> RegistryStore {
    let store = store_with(&[OLD, NEW]);
    store.apply_button_read(OLD, Some(button(8)));
    store.apply_button_read(NEW, Some(button(9)));
    store
}

fn in_group() -> RegistryStore {
    let store = with_buttons();
    store.apply_button_status(&found(OLD, GROUP), NOW_MS);
    store
}

fn presence(store: &RegistryStore, key: DeviceKey) -> ButtonPresence {
    store.button_presence(key.0, key.1).expect("a known button")
}

fn link(store: &RegistryStore, key: DeviceKey) -> ButtonLink {
    presence(store, key).link.expect("the watch is on")
}

fn device_groups(store: &RegistryStore) -> u32 {
    store.dali_settings_view().device_groups
}

#[test]
fn a_button_is_gone_at_its_third_silence_in_a_row_and_not_before() {
    let store = with_buttons();
    let hear = |answer| {
        store.apply_button_status(&heard(OLD, answer), NOW_MS);
        link(&store, OLD)
    };
    assert_eq!([hear(ButtonAnswer::Silence), hear(ButtonAnswer::Silence)], [ButtonLink::Unknown; 2]);
    assert_eq!(hear(ButtonAnswer::Silence), ButtonLink::NotAnswering);
    assert_eq!(hear(ButtonAnswer::Status(ARMED)), ButtonLink::Present);
    assert_eq!([hear(ButtonAnswer::Silence), hear(ButtonAnswer::Silence)], [ButtonLink::Present; 2]);
    assert_eq!(hear(ButtonAnswer::Garbled), ButtonLink::Present, "somebody answers there");
    assert_eq!([hear(ButtonAnswer::Silence), hear(ButtonAnswer::Silence)], [ButtonLink::Present; 2]);
    assert_eq!(hear(ButtonAnswer::Silence), ButtonLink::NotAnswering);
    assert_eq!(link(&store, NEW), ButtonLink::Unknown, "another button's silences are its own");
}

#[test]
fn an_answer_says_whether_the_button_may_act_and_moves_the_device_once() {
    let store = with_buttons();
    assert_eq!(presence(&store, OLD).fallback_armed, None);
    assert!(store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS));
    assert_eq!(presence(&store, OLD).fallback_armed, Some(true));
    let revision = store.input_devices_revision();
    assert!(!store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS));
    assert!(!store.apply_button_status(&heard(OLD, ButtonAnswer::Garbled), NOW_MS));
    assert!(!store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS));
    assert_eq!(presence(&store, OLD).fallback_armed, Some(true), "a byte nobody read does not replace one");
    assert_eq!(store.input_devices_revision(), revision);
    assert!(store.apply_button_status(&heard(OLD, ButtonAnswer::Status(DISARMED)), NOW_MS));
    assert_eq!(presence(&store, OLD).fallback_armed, Some(false));
}

#[test]
fn an_answer_is_the_last_time_the_device_was_seen_and_a_silence_is_not() {
    let store = with_buttons();
    let seen = || store.input_device_detail(OLD.0, OLD.1).expect("listed").summary.last_seen_ms;
    let scanned_at = seen();
    store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS);
    assert_eq!(seen(), scanned_at);
    store.apply_button_status(&heard(OLD, ButtonAnswer::Garbled), NOW_MS);
    assert_eq!(seen(), Some(NOW_MS));
}

#[test]
fn the_device_record_agrees_with_what_the_button_answered() {
    let store = with_buttons();
    store.clear_input_presence(OLD.0);
    let present = || store.input_device_detail(OLD.0, OLD.1).expect("listed").summary.present;
    assert!(store.apply_button_status(&heard(OLD, ButtonAnswer::Garbled), NOW_MS), "nobody scanned since the start");
    assert!(present());
    let silences = [(); 4].map(|()| (store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS), present()));
    assert_eq!(silences, [(false, true), (false, true), (true, false), (false, false)]);
    assert!(store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS));
    assert!(present());
}

#[test]
fn a_pause_covers_every_button_of_its_adapter_and_ends_where_it_began() {
    let store = with_buttons();
    store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS);
    store.apply_button_watch(1, Some(ButtonPause::BusJob));
    assert_eq!(link(&store, OLD), ButtonLink::Present, "another adapter's pause");
    store.apply_button_watch(0, Some(ButtonPause::QuiescentMode));
    for key in [OLD, NEW] {
        assert_eq!(link(&store, key), ButtonLink::Paused);
        assert_eq!(presence(&store, key).paused_by, Some(ButtonPause::QuiescentMode));
    }
    store.apply_button_watch(0, None);
    assert_eq!((link(&store, OLD), link(&store, NEW)), (ButtonLink::Present, ButtonLink::Unknown));
    assert_eq!(presence(&store, OLD).paused_by, None);
}

#[test]
fn an_event_is_as_good_as_an_answer_and_ends_the_silence() {
    let store = given_up();
    assert!(store.apply_input_event(&input_event(NEW.0, NEW.1)));
    assert_eq!((link(&store, OLD), link(&store, NEW)), (ButtonLink::NotAnswering, ButtonLink::Present));
    assert_eq!(store.announcements_queued(), 2);
    assert!(store.apply_input_event(&input_event(OLD.0, OLD.1)));
    assert_eq!(link(&store, OLD), ButtonLink::Present);
    store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS);
    assert_eq!(link(&store, OLD), ButtonLink::Present, "the silences are counted from the event");
}

fn given_up() -> RegistryStore {
    let store = with_buttons();
    (0..SILENCES_UNTIL_GONE).for_each(|_| {
        store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS);
    });
    assert_eq!(link(&store, OLD), ButtonLink::NotAnswering);
    store
}

#[test]
fn a_button_that_says_it_got_its_power_back_is_there() {
    let store = given_up();
    assert!(store.note_input_device_power_cycle(OLD.0, OLD.1, NOW_MS));
    assert_eq!(link(&store, OLD), ButtonLink::Present);
}

#[test]
fn a_manual_change_speaks_for_the_button_that_holds_the_address_only() {
    let store = given_up();
    assert!(store.note_input_device_manual_config(OLD.0, OLD.1, NOW_MS, false));
    assert_eq!(link(&store, OLD), ButtonLink::NotAnswering, "it left this address");
    assert!(store.note_input_device_manual_config(OLD.0, OLD.1, NOW_MS, true));
    assert_eq!(link(&store, OLD), ButtonLink::Present);
}

#[test]
fn the_poller_is_told_of_the_switch_and_of_each_button_given_up() {
    let store = given_up();
    let bit = |key: DeviceKey| 1u64 << key.1;
    assert_eq!((store.button_watch(0).watched, store.button_watch(0).given_up), (true, bit(OLD)));
    store.apply_input_event(&input_event(OLD.0, OLD.1));
    store.apply_poller_settings_from_command(&button_watch_patch(false));
    assert_eq!((store.button_watch(0).watched, store.button_watch(0).given_up), (false, 0));
}

#[test]
fn an_event_under_a_pause_counts_after_it() {
    let store = with_buttons();
    store.apply_button_watch(0, Some(ButtonPause::QuiescentMode));
    assert!(store.apply_input_event(&input_event(OLD.0, OLD.1)));
    assert_eq!(link(&store, OLD), ButtonLink::Paused);
    store.apply_button_watch(0, None);
    assert_eq!((link(&store, OLD), link(&store, NEW)), (ButtonLink::Present, ButtonLink::Unknown));
}

#[test]
fn an_event_that_moves_no_presence_announces_nothing() {
    let store = with_buttons();
    store.write_inner().poller_settings.button_watch = false;
    assert!(store.apply_input_event(&input_event(OLD.0, OLD.1)));
    assert_eq!(store.announcements_queued(), 0);
}

#[test]
fn with_the_watch_off_a_button_has_neither_a_link_nor_a_pause_and_keeps_the_rest() {
    let store = in_group();
    store.apply_button_watch(0, Some(ButtonPause::BusJob));
    let shown = presence(&store, OLD);
    store.apply_poller_settings_from_command(&button_watch_patch(false));
    assert_eq!(presence(&store, OLD), ButtonPresence { link: None, paused_by: None, ..shown });
    store.apply_poller_settings_from_command(&button_watch_patch(true));
    assert_eq!(presence(&store, OLD), shown, "what was heard is kept meanwhile");
}

#[test]
fn only_a_moved_switch_is_told_and_then_for_every_button() {
    let store = with_buttons();
    store.apply_poller_settings_from_command(&button_watch_patch(true));
    assert_eq!(store.announcements_queued(), 0);
    store.apply_poller_settings_from_command(&button_watch_patch(false));
    assert_eq!(store.announcements_queued(), 2);
}

#[test]
fn a_standby_takes_the_switch_and_tells_what_it_did_to_its_buttons() {
    let active = with_buttons();
    active.apply_poller_settings_from_command(&button_watch_patch(false));
    let standby = held_by_a_standby(&active, with_buttons());
    assert_eq!(presence(&standby, OLD).link, None);
    let replaced = standby.replaced_entities(standby.watch_reload(&[SliceKey::PollerSettings], 1));
    standby.queue_announcements(replaced);
    assert_eq!(standby.announcements_queued(), 3, "the settings and both buttons");
}

#[test]
fn only_a_moved_presence_is_announced() {
    let store = with_buttons();
    store.apply_button_status(&heard(OLD, ButtonAnswer::Silence), NOW_MS);
    assert_eq!(store.announcements_queued(), 0, "the first silence changes nothing on a screen");
    store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS);
    assert_eq!(store.announcements_queued(), 1);
    store.apply_button_status(&heard(NEW, ButtonAnswer::Garbled), NOW_MS);
    assert_eq!(store.announcements_queued(), 2);
    store.apply_button_watch(1, Some(ButtonPause::Standby));
    assert_eq!(store.announcements_queued(), 2);
}

#[test]
fn a_status_written_by_an_operator_moves_the_presence_too() {
    let store = with_buttons();
    assert!(store.apply_device_status_readback(OLD, Some(DISARMED), true, NOW_MS));
    assert_eq!(presence(&store, OLD).fallback_armed, Some(false));
    assert_eq!(store.announcements_queued(), 1);
}

#[test]
fn a_status_that_was_only_read_neither_opens_nor_extends_the_time_a_write_takes_to_settle() {
    let store = with_buttons();
    let settles = || store.input_device_detail(OLD.0, OLD.1).and_then(|device| device.nvm_settling_until_ms);
    assert!(store.apply_device_status_readback(OLD, Some(ARMED), false, NOW_MS));
    assert_eq!(settles(), None);
    assert!(store.apply_device_status_readback(OLD, Some(DISARMED), true, NOW_MS));
    let until = settles();
    assert!(until.is_some_and(|until| until > NOW_MS + READ_AFTER_MS));
    assert!(store.apply_device_status_readback(OLD, Some(ARMED), false, NOW_MS + READ_AFTER_MS));
    assert_eq!(settles(), until);
    assert_eq!(presence(&store, OLD).fallback_armed, Some(true));
}

#[test]
fn a_repeated_scan_keeps_what_was_heard_and_another_serial_number_starts_anew() {
    let store = with_buttons();
    store.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS);
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(link(&store, OLD), ButtonLink::Present);
    store.apply_button_read(OLD, Some(button(7)));
    assert_eq!(link(&store, OLD), ButtonLink::Unknown);
}

#[test]
fn a_device_that_is_no_button_has_no_presence_and_brings_no_group() {
    let store = store_with(&[OLD]);
    assert!(!store.apply_button_status(&found(OLD, GROUP), NOW_MS));
    assert_eq!(store.button_presence(OLD.0, OLD.1), None);
    assert_eq!(store.button_watch(OLD.0).controllers_group, None);
    assert_eq!(device_groups(&store), 0);
}

#[test]
fn the_first_group_found_is_kept_and_the_controller_joins_it() {
    let store = with_buttons();
    store.dirty.take_buttons_dirty();
    store.apply_button_status(&found(OLD, GROUP), NOW_MS);
    assert_eq!(device_groups(&store), GROUP_BIT);
    assert_eq!(store.dali_settings_view().set_by.device_groups, BusUnitSetter::Controller);
    assert!(store.dirty.take_buttons_dirty() && store.dirty.take_dali_settings_dirty());
    for key in [OLD, NEW] {
        assert_eq!(presence(&store, key).controllers_group, Some(GROUP), "one group for the segment");
    }
    store.apply_button_status(&found(NEW, GROUP - 1), NOW_MS);
    assert_eq!(store.button_watch(0).controllers_group, Some(GROUP), "a late answer moves nothing");
    assert_eq!(device_groups(&store), GROUP_BIT);
    assert!(!store.dirty.take_buttons_dirty() && !store.dirty.take_dali_settings_dirty());
}

fn moved_by_the_wire(store: &RegistryStore, device_groups: u32, wire_sequence: u32) -> bool {
    let row = store.dali_settings_row();
    let adopted = row.bus_unit_nvm();
    let observed = BusUnitNvmRow { device_groups, ..adopted };
    let evidence =
        BusUnitNvmObservedEvent { adopted, adopted_revision: row.bus_unit_revision, observed, wire_sequence };
    store.apply_bus_unit_evidence(&evidence).expect("newer").nvm_changed
}

// IEC 62386-103 §11.5.14
#[test]
fn a_controller_taken_out_of_the_group_by_the_wire_joins_again() {
    let store = in_group();
    store.dirty.take_dali_settings_dirty();
    let revision = store.dali_settings_row().bus_unit_revision;
    assert!(!moved_by_the_wire(&store, 0, 1), "it ends where it was");
    assert_eq!(device_groups(&store), GROUP_BIT);
    assert_ne!(store.dali_settings_row().bus_unit_revision, revision, "the unit on the wire has to adopt it");
    assert!(!store.dirty.take_dali_settings_dirty(), "a master that insists wears no flash");
}

#[test]
fn a_group_the_wire_gives_is_kept_beside_the_controllers_group() {
    let store = in_group();
    assert!(moved_by_the_wire(&store, 1 << 5, 1));
    assert_eq!(device_groups(&store), GROUP_BIT | 1 << 5);
}

#[test]
fn without_a_group_of_its_buttons_a_controller_leaves_the_wire_its_groups() {
    let store = with_buttons();
    assert!(moved_by_the_wire(&store, GROUP_BIT, 1));
    assert!(moved_by_the_wire(&store, 0, 2));
    assert_eq!(device_groups(&store), 0);
}

#[test]
fn a_restart_keeps_the_group_even_when_the_unit_s_own_record_is_lost() {
    let slices = ProbeStore::default();
    in_group().flush_dirty_slices(&slices);
    let restarted = booted(&slices);
    assert_eq!(restarted.button_watch(0).controllers_group, Some(GROUP));
    assert_eq!((device_groups(&restarted), link(&restarted, OLD)), (GROUP_BIT, ButtonLink::Unknown));
    assert!(!restarted.dirty.take_dali_settings_dirty(), "a read slice is not written back");
    slices.fail_reads_of(Some(SliceKey::DaliSettings));
    assert_eq!(device_groups(&booted(&slices)), GROUP_BIT);
}

fn without_its_buttons_slice(store: &RegistryStore) -> RegistryStore {
    let slices = ProbeStore::default();
    store.flush_dirty_slices(&slices);
    slices.fail_reads_of(Some(SliceKey::Buttons));
    let restarted = booted(&slices);
    assert_eq!(restarted.button_watch(0).controllers_group, None);
    restarted
}

#[test]
fn a_controller_that_lost_the_number_takes_the_one_group_it_joined_by_itself() {
    let restarted = without_its_buttons_slice(&in_group());
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(restarted.button_watch(0).controllers_group, Some(GROUP), "its pair still answers there");
    assert_eq!(device_groups(&restarted), GROUP_BIT);
}

#[test]
fn a_controller_that_lost_the_number_and_is_in_two_groups_searches_again() {
    let store = with_buttons();
    assert!(moved_by_the_wire(&store, 1 << 5, 1));
    store.apply_button_status(&found(OLD, GROUP), NOW_MS);
    let restarted = without_its_buttons_slice(&store);
    restarted.apply_button_read(OLD, Some(button(8)));
    assert_eq!(restarted.button_watch(0).controllers_group, None);
}

#[test]
fn the_group_of_one_adapter_is_not_taken_for_another_s() {
    let store = in_group();
    let elsewhere = (1, OLD.1);
    scanned(&store, elsewhere);
    store.apply_button_read(elsewhere, Some(button(7)));
    assert_eq!(store.button_watch(1).listed().count(), 1);
    assert_eq!(store.button_watch(1).controllers_group, None, "nobody proved it empty there");
}

#[test]
fn a_group_another_master_gave_is_never_taken_for_the_buttons_group() {
    let store = store_with(&[OLD]);
    assert!(moved_by_the_wire(&store, GROUP_BIT, 1));
    store.apply_button_read(OLD, Some(button(8)));
    assert_eq!(store.button_watch(0).controllers_group, None);
}

#[test]
fn a_standby_joins_the_group_it_was_given_and_leaves_the_one_it_had() {
    let standby = with_buttons();
    standby.apply_button_status(&found(OLD, 7), NOW_MS);
    standby.apply_button_status(&heard(OLD, ButtonAnswer::Status(ARMED)), NOW_MS);
    standby.apply_button_watch(0, Some(ButtonPause::Standby));
    standby.dirty.take_dali_settings_dirty();
    assert_eq!(device_groups(&standby), 1 << 7);
    let standby = held_by_a_standby(&in_group(), standby);
    assert_eq!(standby.button_watch(0).controllers_group, Some(GROUP));
    assert_eq!(device_groups(&standby), GROUP_BIT);
    assert!(standby.dirty.take_dali_settings_dirty());
    assert_eq!(link(&standby, OLD), ButtonLink::Paused);
    standby.apply_button_watch(0, None);
    assert_eq!(link(&standby, OLD), ButtonLink::Present, "an import does not forget what this controller heard");
}

#[test]
fn the_watch_lists_the_buttons_of_its_adapter_that_the_registry_lists() {
    let store = with_buttons();
    let view = store.button_watch(0);
    assert_eq!(view.listed().collect::<Vec<_>>(), [OLD.1, NEW.1]);
    assert!(view.adapter_enabled);
    assert_eq!(store.button_watch(1), ButtonWatchView { watched: true, ..ButtonWatchView::default() });
    store.apply_button_watch(0, Some(ButtonPause::BusJob));
    assert_eq!(store.button_watch(0).paused_by, Some(ButtonPause::BusJob), "the poller sees what the registry took");
    store.forget_input_device(OLD.0, OLD.1);
    scanned(&store, OLD);
    assert_eq!(store.button_watch(0).listed().collect::<Vec<_>>(), [NEW.1]);
}
