use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{
    ClusterBirthMark, ClusterLampsAction, ClusterLampsEntry, ClusterLampsUpdateCommand, ClusterPartLink,
    ClusterPartUpdateCommand, ClusterRecordKind, ClusterRecordRef, GroupMatrixDesiredRow,
};
use dali2rust_domain::registry::{
    AttributeSource, ClusterGroupMapReadPort, ClusterPartReadPort, ClusterRecordConflict, GroupReadPort,
    HaPublishReadPort, LampMark, ObservedValue,
};

use super::LampsRefusal;
use super::super::cluster_settings::{ClusterPatch, ClusterRefusal};
use super::super::physical_devices::PhysicalDeviceRecord;
use super::super::store::RegistryStore;

const ADAPTER: u8 = 0;
const SERIES: u64 = 41;
const GROUP: u8 = 9;
const OTHER_GROUP: u8 = 3;
const CHANNEL: ClusterRecordKind = ClusterRecordKind::Channel;

fn record(number: u8) -> ClusterRecordRef {
    ClusterRecordRef { number, mark: ClusterBirthMark { generation: 1, nonce: 5 } }
}

fn observed(value: u16) -> ObservedValue<u16> {
    ObservedValue { value, source: AttributeSource::Readback, last_read_ms: Some(1), last_write_confirmed_ms: None }
}

fn bench(gear: &[(u8, u8, u16)]) -> RegistryStore {
    let store = RegistryStore::with_adapter_count(1);
    let mut g = store.write_inner();
    for &(lamp, short, membership) in gear {
        let mut device = PhysicalDeviceRecord::empty(short);
        device.attributes.groups.membership = Some(observed(membership));
        g.physical_devices.insert((ADAPTER, short), PsramBox::new(device));
        g.lamps.entry((ADAPTER, lamp)).or_default().binding_short = Some(short);
        g.group_matrix.entry((ADAPTER, lamp)).or_default().desired_groups_mask = membership;
    }
    drop(g);
    store
}

fn entry(group: u8, number: u8, lamps: u64, action: ClusterLampsAction) -> ClusterLampsEntry {
    ClusterLampsEntry { adapter: ADAPTER, group, record: record(number), lamps, action }
}

fn take(group: u8, number: u8, lamps: u64) -> ClusterLampsEntry {
    entry(group, number, lamps, ClusterLampsAction::Take { probed: true })
}

fn batch(store: &RegistryStore, entries: &[ClusterLampsEntry]) -> Result<(), LampsRefusal> {
    let frames = u8::try_from(entries.len()).expect("frames");
    for (index, entry) in entries.iter().enumerate() {
        let index = u8::try_from(index).expect("index");
        store.stage_cluster_lamps(&ClusterLampsUpdateCommand { series: SERIES, index, frames, entry: *entry })?;
    }
    store.commit_cluster_lamps(SERIES, frames).map(drop)
}

fn refused(conflict: ClusterRecordConflict, subject: Option<u8>) -> Result<(), LampsRefusal> {
    Err(LampsRefusal { refusal: ClusterRefusal::Record(conflict), subject })
}

fn desired_in(store: &RegistryStore, group: u8) -> u64 {
    let snapshot = store.channel_apply_snapshot(ADAPTER).expect("adapter");
    let member = |row: &&dali2rust_domain::registry::GroupApplyRowView| row.desired_groups_mask & (1 << group) != 0;
    snapshot.rows.iter().filter(member).fold(0, |lamps, row| lamps | 1 << row.virtual_lamp_id)
}

#[test]
fn a_take_writes_only_the_listed_lamps_into_the_group_and_marks_them_waiting() {
    let store = bench(&[(1, 10, 0), (2, 11, 0), (3, 12, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0110)]).expect("taken");
    assert_eq!(desired_in(&store, GROUP), 0b0110, "lamp 3 was not asked for");
    let part = store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part");
    assert!(part.lamps.taken);
    assert_eq!((part.lamps.mark(1), part.lamps.mark(2), part.lamps.mark(3)), (Some(LampMark::Waiting), Some(LampMark::Waiting), None));
    assert_eq!(store.group_occupancy(ADAPTER).expect("map").parts, 1 << GROUP);
}

#[test]
fn a_lamp_is_written_only_when_its_gear_holds_the_group() {
    let store = bench(&[(1, 10, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0010)]).expect("taken");
    assert!(store.apply_group_membership_readback(ADAPTER, 10, 1 << GROUP));
    let part = store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part");
    assert_eq!(part.lamps.mark(1), Some(LampMark::Written));
    assert!(store.apply_group_membership_readback(ADAPTER, 10, 0));
    let part = store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part");
    assert_eq!(part.lamps.mark(1), Some(LampMark::Waiting), "the gear dropped the group");
}

#[test]
fn a_group_any_gear_is_in_is_not_taken_and_a_reused_group_ignores_only_the_gear() {
    let store = bench(&[(1, 10, 0)]);
    let mut neighbours = PhysicalDeviceRecord::empty(11);
    neighbours.attributes.groups.membership = Some(observed(1 << GROUP));
    store.write_inner().physical_devices.insert((ADAPTER, 11), PsramBox::new(neighbours));
    assert_eq!(batch(&store, &[take(GROUP, 20, 0b0010)]), refused(ClusterRecordConflict::GroupOccupied, Some(GROUP)));
    let reuse = entry(GROUP, 20, 0b0010, ClusterLampsAction::Take { probed: false });
    batch(&store, &[reuse]).expect("a neighbour's group on the shared wire is reused without the gear's bit");
    let named = bench(&[(1, 10, 0)]);
    named.apply_group_metadata_patch(ADAPTER, GROUP, 1, Some("Kitchen"), true);
    let reuse = entry(GROUP, 20, 0b0010, ClusterLampsAction::Take { probed: false });
    assert_eq!(batch(&named, &[reuse]), refused(ClusterRecordConflict::GroupOccupied, Some(GROUP)));
}

#[test]
fn a_batch_is_accepted_whole_or_not_at_all() {
    let store = bench(&[(1, 10, 0)]);
    let unbound = take(OTHER_GROUP, 21, 1 << 7);
    assert_eq!(batch(&store, &[take(GROUP, 20, 0b0010), unbound]), refused(ClusterRecordConflict::LampUnbound, Some(7)));
    assert_eq!(store.cluster_part(CHANNEL, ADAPTER, GROUP), None);
    assert_eq!(desired_in(&store, GROUP), 0);
    let twice = [take(GROUP, 20, 0b0010), take(OTHER_GROUP, 20, 0b0010)];
    assert_eq!(batch(&store, &twice), refused(ClusterRecordConflict::RecordLinked, Some(OTHER_GROUP)));
    assert_eq!(store.cluster_part(CHANNEL, ADAPTER, GROUP), None);
}

#[test]
fn unapplied_ordinary_group_edits_refuse_the_batch_by_group() {
    let store = bench(&[(1, 10, 0)]);
    store.write_inner().group_matrix.entry((ADAPTER, 1)).or_default().desired_groups_mask = 1 << OTHER_GROUP;
    assert_eq!(batch(&store, &[take(GROUP, 20, 0b0010)]), refused(ClusterRecordConflict::EditsPending, Some(OTHER_GROUP)));
}

#[test]
fn a_release_is_not_held_back_by_unapplied_ordinary_group_edits() {
    let store = bench(&[(1, 10, 0), (2, 11, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0100)]).expect("taken");
    store.write_inner().group_matrix.entry((ADAPTER, 1)).or_default().desired_groups_mask = 1 << OTHER_GROUP;
    batch(&store, &[entry(GROUP, 20, 0, ClusterLampsAction::Release)]).expect("released despite the pending edit");
    assert_eq!(store.cluster_part(CHANNEL, ADAPTER, GROUP), None);
}

#[test]
fn a_release_clears_the_group_from_every_lamp_and_frees_it() {
    let store = bench(&[(1, 10, 0), (2, 11, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0110)]).expect("taken");
    batch(&store, &[entry(GROUP, 20, 0, ClusterLampsAction::Release)]).expect("released");
    assert_eq!(desired_in(&store, GROUP), 0);
    assert_eq!(store.cluster_part(CHANNEL, ADAPTER, GROUP), None);
    assert_eq!(store.group_occupancy(ADAPTER).expect("map").occupied() & 1 << GROUP, 0);
}

#[test]
fn a_taken_group_leaves_the_groups_matrix_and_home_assistant() {
    let store = bench(&[(1, 10, 0), (2, 11, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0010)]).expect("taken");
    assert!(store.ha_group_view(ADAPTER, GROUP).is_none(), "a taken group has no entity");
    let matrix = store.group_membership_matrix_view(ADAPTER).expect("matrix");
    assert!(!matrix.dirty, "the channel's waiting lamp is not an unapplied Groups edit");
    let snapshot = store.group_apply_snapshot(ADAPTER).expect("snapshot");
    assert!(snapshot.rows.iter().all(|row| row.desired_groups_mask & 1 << GROUP == row.applied_groups_mask & 1 << GROUP));
    let row = |lamp, mask| GroupMatrixDesiredRow { virtual_lamp_id: lamp, desired_groups_mask: mask };
    store.stage_group_matrix_chunk(SERIES, ADAPTER, &[row(2, 1 << GROUP)]).expect("staged");
    let linked = store.commit_config_write(SERIES, dali2rust_contracts::msg::ConfigWriteResource::GroupMatrix, ADAPTER, 0, 1);
    assert!(linked.is_err(), "the Groups matrix cannot move a channel's group");
    assert_eq!(desired_in(&store, GROUP), 0b0010);
    assert!(store.is_channel_group(ADAPTER, GROUP));
}

#[test]
fn a_seeding_read_keeps_the_channel_bits_of_the_row() {
    let store = bench(&[(1, 10, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0010)]).expect("taken");
    let mut g = store.write_inner();
    g.group_matrix.entry((ADAPTER, 1)).or_default().desired_seeded = false;
    drop(g);
    assert!(store.apply_group_membership_readback(ADAPTER, 10, 1 << OTHER_GROUP));
    assert_eq!(desired_in(&store, GROUP), 0b0010, "the seed did not drop the channel's lamp");
    assert_eq!(desired_in(&store, OTHER_GROUP), 0b0010, "the seed took the gear's own group");
}

#[test]
fn a_plain_part_write_cannot_move_or_drop_a_taken_part_but_may_change_its_flags() {
    let store = bench(&[(1, 10, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0010)]).expect("taken");
    let write = |link: Option<ClusterPartLink>| {
        let command = ClusterPartUpdateCommand { series: SERIES, kind: CHANNEL, adapter: ADAPTER, local: GROUP, link, replaces: Some(1) };
        store.stage_cluster_patch(SERIES, ClusterPatch::Part(command)).expect("staged");
        store.commit_cluster_settings(SERIES, 1).map(drop)
    };
    let composed = Err(ClusterRefusal::Record(ClusterRecordConflict::PartComposed));
    assert_eq!(write(None), composed);
    assert_eq!(write(Some(ClusterPartLink { record: record(21), send: true, accept: true })), composed);
    write(Some(ClusterPartLink { record: record(20), send: false, accept: true })).expect("flags");
    assert!(store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part").lamps.taken);
}

#[test]
fn a_taken_part_survives_its_slice() {
    let store = bench(&[(1, 10, 0)]);
    batch(&store, &[take(GROUP, 20, 0b0010)]).expect("taken");
    let slice = super::super::cluster_parts::persistable_channel_parts(&store.read_inner());
    let version = super::super::persistence_slices::CLUSTER_CHANNEL_PARTS_SLICE_VERSION;
    let envelope = super::super::persistence_slices::PersistenceEnvelope { version, data: slice.clone() };
    let bytes = super::super::persistence_slices::encode_persistence_blob(&envelope).expect("encode");
    let decoded = super::super::cluster_parts::decode_channel_parts(&bytes).expect("decoded");
    let mut restored = super::super::store::Inner::default();
    super::super::cluster_parts::hydrate_channel_parts_inner(&mut restored, &decoded);
    assert_eq!(restored.cluster_parts.channels, store.read_inner().cluster_parts.channels);
    assert!(restored.cluster_parts.channels.entries[0].taken);
}

fn link(store: &RegistryStore, group: u8, number: u8) {
    let link = Some(ClusterPartLink { record: record(number), send: true, accept: true });
    let command = ClusterPartUpdateCommand { series: SERIES, kind: CHANNEL, adapter: ADAPTER, local: group, link, replaces: None };
    store.stage_cluster_patch(SERIES, ClusterPatch::Part(command)).expect("staged");
    store.commit_cluster_settings(SERIES, 1).expect("linked");
}

#[test]
fn a_seeding_read_takes_a_linked_groups_bit_from_the_gear() {
    let store = bench(&[(1, 10, 1 << GROUP), (3, 12, 0)]);
    link(&store, GROUP, 20);
    assert!(store.apply_group_membership_readback(ADAPTER, 12, 1 << GROUP));
    assert_eq!(desired_in(&store, GROUP), 0b1010, "a linked group is kept as the gear has it");
    let part = store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part");
    assert_eq!((part.lamps.mark(1), part.lamps.mark(3)), (Some(LampMark::Written), Some(LampMark::Written)));
}

#[test]
fn a_lamp_bound_to_other_gear_leaves_a_linked_group_it_was_seeded_into() {
    let store = bench(&[(1, 10, 1 << GROUP), (2, 11, 0)]);
    store.write_inner().group_matrix.entry((ADAPTER, 1)).or_default().desired_seeded = true;
    link(&store, GROUP, 20);
    store.apply_virtual_lamp_unbind(ADAPTER, 2);
    assert!(store.apply_virtual_lamp_bind(ADAPTER, 1, 11));
    assert_eq!(desired_in(&store, GROUP), 0, "the new gear is not in the linked group");
    assert_eq!(store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part").lamps.mark(1), None);
}

#[test]
fn a_linked_part_is_composed_in_its_own_group_and_stays_linked() {
    let store = bench(&[(1, 10, 1 << GROUP), (2, 11, 0)]);
    link(&store, GROUP, 20);
    let empty = entry(GROUP, 20, 0, ClusterLampsAction::Compose);
    assert_eq!(batch(&store, &[empty]), refused(ClusterRecordConflict::PartEmpty, Some(GROUP)));
    assert_eq!(desired_in(&store, GROUP), 0b0010, "a refused batch writes nothing");
    let compose = entry(GROUP, 20, 0b0100, ClusterLampsAction::Compose);
    batch(&store, &[compose]).expect("composed");
    assert_eq!(desired_in(&store, GROUP), 0b0100);
    let part = store.cluster_part(CHANNEL, ADAPTER, GROUP).expect("part");
    assert!(!part.lamps.taken, "the part stays linked");
    assert_eq!(part.record, record(20));
    assert_eq!(store.group_occupancy(ADAPTER).expect("map").parts, 1 << GROUP);
}
