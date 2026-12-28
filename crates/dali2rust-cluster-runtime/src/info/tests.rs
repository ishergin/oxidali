use dali2rust_contracts::msg::ClusterRecordKind::{self, Channel, Scene};
use dali2rust_contracts::msg::{fixed_text_64, ClusterBirthMark, ClusterChannelKind, ClusterRecordRef, FixedText64};
use dali2rust_domain::cluster_relay::{RelayExpect, RelayLamps};
use dali2rust_domain::registry::{
    ClusterCopyReadPort, ClusterGroupMapReadPort, ClusterPartKeys, ClusterPartLamps, ClusterPartReadPort,
    ClusterPartView, ClusterRecordNumbers, ClusterRecordReadPort, ClusterRecordView, GroupOccupancy,
    MAX_CLUSTER_COPIES_PER_KIND,
};
use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;

use super::*;
use crate::frame::{
    decode, BirthMark, ChannelPart, DatagramBuffer, Frame, GroupMap, Header, InfoElement, InfoPageWriter,
    LocalName, PageCursor, PartFlags, Record, RecordRef, ScenePart,
};

const NODE: u8 = 2;
const RECEIVER: u8 = 5;
const RECEIVER_NUMBER: u8 = 83;
const MAC: [u8; 6] = [2, 0, 0, 0, 0, 2];
const EPOCH: u32 = 0x00e0_0001;
const NOW_MS: u32 = 5_000;
const OWN_NUMBER: u8 = 34;
const FOREIGN_NUMBER: u8 = 3;
const MARK: BirthMark = BirthMark { generation: 1, nonce: 0xfeed };
const WIDEST_LAMPS: u64 = u64::MAX;
const WIDEST_HOMES: u8 = u8::MAX;
const BURIED: BirthMark = BirthMark { generation: u32::MAX, nonce: u32::MAX };
const WIDEST_GROUP_NAME: &str = "A group name that fills all of the sixty-four bytes it may hold!";

fn record(number: u8, name: &str, revision: u32) -> InfoElement<'_> {
    InfoElement::ChannelRecord(Record { id: RecordRef { number, mark: MARK }, name, revision })
}

fn channel_part(group: u8, number: u8) -> ChannelPart {
    ChannelPart {
        adapter: 0,
        channel: RecordRef { number, mark: MARK },
        group,
        taken: false,
        flags: PartFlags { send: true, accept: false },
        revision: 4,
        desired_lamps: 0,
        written_lamps: 0,
    }
}

fn page_bytes(set: u32, page: u8, last: bool, elements: &[InfoElement<'_>]) -> Vec<u8> {
    let mut buffer: DatagramBuffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
    let header = Header { cluster_tag: 1, sender_mac: MAC, boot_epoch: EPOCH, node_no: NODE, seq: 0 };
    let mut writer = InfoPageWriter::start(&mut buffer, &header, set, page).expect("start");
    for element in elements {
        writer.push(element).expect("fits");
    }
    let len = writer.finish(last);
    buffer[..len].to_vec()
}

fn feed(cache: &mut InfoCache, bytes: &[u8], epoch: u32) -> PageTally {
    let Frame::ChannelSceneInfo(page) = decode(bytes).expect("decode").frame else { panic!("not a page") };
    cache.take_page(Arrival { node: NODE, own_node: RECEIVER, mac: MAC, epoch, now_ms: NOW_MS }, &page)
}

fn names(cache: &InfoCache) -> Vec<String> {
    let Some(set) = cache.shown(NODE) else { return Vec::new() };
    set.record_numbers(Channel).iter().filter_map(|n| set.record_view(Channel, n)).map(|view| view.name).collect()
}

#[test]
fn a_whole_set_in_one_page_is_shown_with_its_records_and_parts() {
    let mut cache = placed_cache();
    let tally = feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 2)]), EPOCH);
    assert!(tally.taken && tally.changed && !tally.stale && !tally.abandoned);
    assert_eq!(names(&cache), ["Hall"]);
    let view = cache.shown(NODE).and_then(|set| set.record_view(Channel, OWN_NUMBER)).expect("held");
    assert_eq!((view.home_node, view.mark, view.revision), (NODE, MARK, 2));
}

#[test]
fn a_set_is_shown_only_once_its_last_page_arrived() {
    let mut cache = placed_cache();
    assert!(!feed(&mut cache, &page_bytes(1, 0, false, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH).taken);
    assert!(cache.shown(NODE).is_none());
    assert!(feed(&mut cache, &page_bytes(1, 1, true, &[record(OWN_NUMBER + 1, "Porch", 1)]), EPOCH).taken);
    assert_eq!(names(&cache), ["Hall", "Porch"]);
}

#[test]
fn a_lost_page_abandons_the_set_and_keeps_the_previous_whole_one() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    feed(&mut cache, &page_bytes(2, 0, false, &[record(OWN_NUMBER, "Renamed", 2)]), EPOCH);
    let tally = feed(&mut cache, &page_bytes(2, 2, true, &[]), EPOCH);
    assert!(tally.stale && tally.abandoned && !tally.taken);
    assert_eq!(names(&cache), ["Hall"]);
    assert!(feed(&mut cache, &page_bytes(2, 1, true, &[]), EPOCH).stale);
    assert_eq!(names(&cache), ["Hall"]);
}

#[test]
fn a_newer_set_replaces_the_older_and_an_older_one_is_stale() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(5, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(feed(&mut cache, &page_bytes(6, 0, true, &[record(OWN_NUMBER, "Lobby", 2)]), EPOCH).changed);
    assert_eq!(names(&cache), ["Lobby"]);
    assert!(feed(&mut cache, &page_bytes(4, 0, true, &[record(OWN_NUMBER, "Old", 1)]), EPOCH).stale);
    assert!(feed(&mut cache, &page_bytes(6, 0, true, &[record(OWN_NUMBER, "Same", 1)]), EPOCH).stale);
    assert_eq!(names(&cache), ["Lobby"]);
}

#[test]
fn a_newer_set_abandons_a_set_still_arriving() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, false, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    let tally = feed(&mut cache, &page_bytes(2, 0, true, &[record(OWN_NUMBER, "Lobby", 2)]), EPOCH);
    assert!(tally.abandoned && tally.taken);
    assert_eq!(names(&cache), ["Lobby"]);
}

#[test]
fn a_restarted_board_starts_its_sets_again_and_still_replaces_the_held_one() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(90, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(feed(&mut cache, &page_bytes(0, 0, true, &[record(OWN_NUMBER, "Fresh", 1)]), EPOCH + 1).taken);
    assert_eq!(names(&cache), ["Fresh"]);
}

#[test]
fn an_empty_set_clears_the_node_s_info_but_keeps_it_held() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(feed(&mut cache, &page_bytes(2, 0, true, &[]), EPOCH).changed);
    assert_eq!(names(&cache), Vec::<String>::new());
    assert_eq!(cache.counts(NODE, Channel), Some((0, 0)));
}

#[test]
fn the_same_content_again_is_taken_but_is_not_a_change() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    let before = cache.changes();
    let tally = feed(&mut cache, &page_bytes(2, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(tally.taken && !tally.changed);
    assert_eq!(cache.changes(), before);
}

fn copy(number: u8, generation: u32, revision: u32) -> InfoElement<'static> {
    let mark = BirthMark { generation, nonce: 0x0c0c };
    InfoElement::ChannelRecord(Record { id: RecordRef { number, mark }, name: "Copy", revision })
}

#[test]
fn a_copy_of_a_record_of_the_receiver_s_block_is_kept_apart_for_taking_back() {
    let mut cache = placed_cache();
    let elements = [copy(RECEIVER_NUMBER, 2, 9), copy(RECEIVER_NUMBER, 3, 1), copy(RECEIVER_NUMBER, 3, 4), copy(RECEIVER_NUMBER, 3, 2)];
    let tally = feed(&mut cache, &page_bytes(1, 0, true, &elements), EPOCH);
    assert_eq!((tally.taken, tally.skipped), (true, 0));
    let set = cache.shown(NODE).expect("held");
    let kept = set.takeback(Channel)[3].as_ref().map(|held| (held.mark.generation, held.revision));
    assert_eq!(kept, Some((3, 4)), "the newest generation, then the highest revision");
    assert!(set.takeback(Scene).iter().all(Option::is_none));
    assert!(set.record_view(Channel, RECEIVER_NUMBER).is_none(), "a copy is never a record of its sender");
    assert!(!set.record_numbers(Channel).any());
}

#[test]
fn a_record_outside_the_sender_s_block_is_skipped_and_proves_nothing() {
    let mut cache = placed_cache();
    let tally = feed(&mut cache, &page_bytes(1, 0, true, &[record(FOREIGN_NUMBER, "Copy", 9)]), EPOCH);
    assert!(tally.taken);
    assert_eq!(tally.skipped, 1);
    let set = cache.shown(NODE).expect("held");
    assert!(set.record_view(Channel, FOREIGN_NUMBER).is_none());
    assert!(!set.record_numbers(Channel).any());
}

fn relayed_lamps(number: u8, lamps: u64) -> RelayExpect {
    let record = ClusterRecordRef { number, mark: ClusterBirthMark { generation: MARK.generation, nonce: MARK.nonce } };
    RelayExpect::Lamps { channels: [Some(RelayLamps { record, lamps }), None] }
}

#[test]
fn a_relayed_lamp_list_is_held_by_its_part_taken_or_linked_and_an_empty_one_only_by_no_part() {
    let mut cache = placed_cache();
    let mut linked = channel_part(5, OWN_NUMBER);
    linked.desired_lamps = 0b10;
    let mut taken = channel_part(6, OWN_NUMBER + 1);
    (taken.taken, taken.desired_lamps) = (true, 0b100);
    let empty = channel_part(7, OWN_NUMBER + 2);
    let elements = [InfoElement::ChannelPart(linked), InfoElement::ChannelPart(taken), InfoElement::ChannelPart(empty)];
    feed(&mut cache, &page_bytes(1, 0, true, &elements), EPOCH);
    let set = cache.shown(NODE).expect("held");
    let held = |number, lamps| crate::relay::verdict::holds(set, &relayed_lamps(number, lamps));
    assert!(held(OWN_NUMBER, 0b10) && held(OWN_NUMBER + 1, 0b100), "a part linked or taken holds its lamps");
    assert!(!held(OWN_NUMBER, 0b110), "other lamps are not held");
    assert!(!held(OWN_NUMBER + 2, 0), "an empty list for a part is refused, never applied");
    assert!(held(OWN_NUMBER + 3, 0), "an empty list holds once the part is gone");
}

#[test]
fn group_maps_group_names_and_lamp_maps_are_kept_and_scene_names_skipped() {
    let mut cache = placed_cache();
    let name = LocalName { adapter: 0, number: 1, name: "Kitchen" };
    let mut mapped = channel_part(5, OWN_NUMBER);
    (mapped.taken, mapped.desired_lamps, mapped.written_lamps) = (true, 0b101, 0b001);
    let elements = [
        InfoElement::GroupMap(GroupMap { adapter: 0, occupied: 0x0022 }),
        InfoElement::GroupName(name),
        InfoElement::SceneName(name),
        InfoElement::ChannelPart(mapped),
        record(OWN_NUMBER, "Hall", 1),
    ];
    let tally = feed(&mut cache, &page_bytes(1, 0, true, &elements), EPOCH);
    assert!(tally.taken);
    assert_eq!(tally.skipped, 1, "only the scene name belongs to a later slice");
    let set = cache.shown(NODE).expect("held");
    let part = set.part_view(Channel, 0, 5).expect("the part is kept");
    assert_eq!((part.record.number, part.send, part.accept, part.revision), (OWN_NUMBER, true, false, 4));
    assert_eq!(part.lamps, ClusterPartLamps { taken: true, desired: 0b101, written: 0b001 });
    assert_eq!(set.group_map(0), Some(0x0022));
    assert_eq!(set.group_map(1), None);
    assert_eq!(set.group_name(0, 1).map(|name| name.as_str()), Some("Kitchen"));
    assert_eq!(set.group_name(0, 2), None);
}

#[test]
fn a_scene_part_and_a_scene_record_land_under_the_scene_kind() {
    let mut cache = placed_cache();
    let scene = ScenePart {
        adapter: 1,
        scene: RecordRef { number: 40, mark: MARK },
        node_scene: 7,
        flags: PartFlags { send: false, accept: true },
        revision: 2,
    };
    let scene_record = InfoElement::SceneRecord(Record { id: RecordRef { number: 33, mark: MARK }, name: "Eve", revision: 1 });
    feed(&mut cache, &page_bytes(1, 0, true, &[scene_record, InfoElement::ScenePart(scene)]), EPOCH);
    let set = cache.shown(NODE).expect("held");
    assert_eq!(set.record_view(Scene, 33).map(|view| view.name), Some("Eve".to_owned()));
    assert!(set.record_view(Channel, 33).is_none());
    assert_eq!(set.part_view(Scene, 1, 7).map(|view| (view.record.number, view.accept)), Some((40, true)));
    assert_eq!(set.part_key_set(Scene).iter().collect::<Vec<_>>(), [(1, 7)]);
    assert!(!set.part_key_set(Channel).iter().any(|_| true));
}

#[test]
fn forget_drops_one_node_and_clear_drops_all() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    let before = cache.changes();
    cache.forget(NODE);
    assert!(cache.shown(NODE).is_none());
    assert_ne!(cache.changes(), before);
    feed(&mut cache, &page_bytes(2, 0, true, &[]), EPOCH);
    cache.clear();
    assert!(cache.held(NODE, NOW_MS).is_none());
}

#[test]
fn a_node_is_behind_from_any_page_of_a_newer_set_until_a_newer_set_arrives_whole() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(!cache.behind(NODE));
    feed(&mut cache, &page_bytes(1, 1, true, &[]), EPOCH);
    assert!(!cache.behind(NODE), "a stray page of the shown set");
    feed(&mut cache, &page_bytes(2, 1, true, &[]), EPOCH);
    assert!(cache.behind(NODE), "page 1 of a newer set whose page 0 was lost");
    feed(&mut cache, &page_bytes(3, 0, false, &[]), EPOCH);
    assert!(cache.behind(NODE), "a newer set still arriving");
    feed(&mut cache, &page_bytes(3, 1, true, &[]), EPOCH);
    assert!(!cache.behind(NODE));
}

#[test]
fn a_node_is_behind_from_the_first_page_of_a_newer_set_until_its_last_page() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    feed(&mut cache, &page_bytes(2, 0, false, &[]), EPOCH);
    assert!(cache.behind(NODE), "a newer set opened and not yet whole");
    feed(&mut cache, &page_bytes(2, 1, true, &[]), EPOCH);
    assert!(!cache.behind(NODE));
}

#[test]
fn a_set_proves_a_hand_over_only_once_opened_after_the_mark_and_while_no_newer_set_lost_a_page() {
    let mut cache = placed_cache();
    let homes = [InfoElement::SceneSelectHomes(0b1010)];
    feed(&mut cache, &page_bytes(1, 0, true, &homes), EPOCH);
    let mark = cache.opened();
    assert_eq!(cache.homes_opened_after(NODE, mark), None, "a set shown before the mark");
    feed(&mut cache, &page_bytes(2, 0, true, &homes), EPOCH);
    assert_eq!(cache.homes_opened_after(NODE, mark), Some(0b1010));
    feed(&mut cache, &page_bytes(3, 1, true, &[]), EPOCH);
    assert_eq!(cache.homes_opened_after(NODE, mark), None, "a newer set whose first page was lost");
}

#[test]
fn a_page_of_a_set_never_opened_is_stale() {
    let mut cache = placed_cache();
    let tally = feed(&mut cache, &page_bytes(1, 1, true, &[]), EPOCH);
    assert!(tally.stale && !tally.abandoned && !tally.taken);
}

#[test]
fn the_age_of_a_held_set_grows_from_the_moment_it_was_taken() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(7, 0, true, &[]), EPOCH);
    let held = cache.held(NODE, NOW_MS + 1_500).expect("held");
    assert_eq!((held.set, held.age_ms), (7, 1_500));
}

struct OwnPorts;

impl ClusterRecordReadPort for OwnPorts {
    fn cluster_record(&self, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView> {
        let name = match (kind, number) {
            (ClusterRecordKind::Channel, OWN_NUMBER) => "Hall",
            (ClusterRecordKind::Scene, 33) => "Eve",
            _ => return None,
        };
        Some(ClusterRecordView { kind, number, home_node: NODE, mark: MARK, name: name.to_owned(), revision: 3, holds: ClusterChannelKind::Lamps })
    }

    fn cluster_record_numbers(&self, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        let live = match kind {
            ClusterRecordKind::Channel => 1 << 2,
            ClusterRecordKind::Scene => 1 << 1,
        };
        ClusterRecordNumbers { first: 32, live }
    }

    fn cluster_generation(&self, kind: ClusterRecordKind, number: u8) -> u32 {
        self.cluster_record(kind, number).map_or(0, |record| record.mark.generation)
    }

    fn cluster_tombstone(&self, kind: ClusterRecordKind, _number: u8) -> Option<BirthMark> {
        (kind == Channel).then_some(BURIED)
    }
}

impl ClusterPartReadPort for OwnPorts {
    fn cluster_part(&self, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartView> {
        let record = RecordRef { number: FOREIGN_NUMBER, mark: MARK };
        let lamps = ClusterPartLamps { taken: kind == ClusterRecordKind::Channel, desired: WIDEST_LAMPS, written: WIDEST_LAMPS >> 1 };
        let lamps = if kind == ClusterRecordKind::Channel { lamps } else { ClusterPartLamps::default() };
        Some(ClusterPartView { kind, adapter, local, record, send: true, accept: true, revision: 1, lamps })
    }

    fn cluster_part_keys(&self, _kind: ClusterRecordKind) -> ClusterPartKeys {
        let mut keys = ClusterPartKeys::default();
        keys.insert(0, 3);
        keys.insert(7, 15);
        keys
    }
}

impl ClusterGroupMapReadPort for OwnPorts {
    fn group_occupancy(&self, _adapter: u8) -> Option<GroupOccupancy> {
        Some(GroupOccupancy { gear: u16::MAX, ..GroupOccupancy::default() })
    }

    fn group_name(&self, _adapter: u8, _group: u8) -> Option<FixedText64> {
        Some(fixed_text_64(WIDEST_GROUP_NAME))
    }

    fn unapplied_groups(&self, _adapter: u8) -> u16 {
        0
    }

    fn bound_lamps(&self, _adapter: u8) -> u64 {
        WIDEST_LAMPS
    }
}

#[test]
fn a_node_s_own_info_goes_out_in_pages_and_comes_back_whole() {
    let mut own = placed_set();
    own.fill(NODE, &set::OwnPorts { records: &OwnPorts, parts: &OwnPorts, groups: &OwnPorts, scene_select_homes: WIDEST_HOMES });
    let mut cache = placed_cache();
    let mut cursor = PageCursor::new(1);
    let mut buffer: DatagramBuffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
    let header = Header { cluster_tag: 1, sender_mac: MAC, boot_epoch: EPOCH, node_no: NODE, seq: 0 };
    while let Some(len) = cursor.write_next(&mut buffer, &header, own.elements()).expect("page") {
        feed(&mut cache, &buffer[..len], EPOCH);
    }
    own.own = RECEIVER;
    let shown = cache.shown(NODE).expect("held");
    assert_eq!(*shown, *own);
    assert_eq!(cache.counts(NODE, Channel), Some((1, 2)));
    assert_eq!(cache.counts(NODE, Scene), Some((1, 2)));
    assert_eq!(shown.group_map(7), Some(u16::MAX));
    assert_eq!(shown.group_name(7, 15).map(|name| name.as_str()), Some(WIDEST_GROUP_NAME));
    assert_eq!(shown.part_view(Channel, 7, 15).map(|part| part.lamps.desired), Some(WIDEST_LAMPS));
    assert_eq!((shown.tombstone(32), shown.tombstone(47), shown.tombstone(48)), (Some(BURIED), Some(BURIED), None));
    assert_eq!(shown.scene_select_homes(), WIDEST_HOMES);
}

#[test]
fn a_tombstone_outside_the_sender_s_block_is_skipped() {
    let mut cache = placed_cache();
    let tombstone = |number| InfoElement::ChannelTombstone(RecordRef { number, mark: MARK });
    let tally = feed(&mut cache, &page_bytes(1, 0, true, &[tombstone(OWN_NUMBER), tombstone(FOREIGN_NUMBER)]), EPOCH);
    assert_eq!(tally.skipped, 1);
    let shown = cache.shown(NODE).expect("held");
    assert_eq!((shown.tombstone(OWN_NUMBER), shown.tombstone(FOREIGN_NUMBER)), (Some(MARK), None));
}

#[test]
fn a_page_admitted_before_the_cache_was_cleared_never_lands_after_the_clear() {
    let info = ClusterInfo::new();
    let bytes = page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]);
    let Frame::ChannelSceneInfo(page) = decode(&bytes).expect("decode").frame else { panic!("not a page") };
    let at = Arrival { node: NODE, own_node: RECEIVER, mac: MAC, epoch: EPOCH, now_ms: NOW_MS };
    let admitted = info.era();
    info.clear();
    assert!(!info.take_page(at, &page, admitted).taken);
    assert!(info.info_held(NODE).is_none());
    assert!(info.take_page(at, &page, info.era()).taken);
    assert!(info.info_held(NODE).is_some());
}

const COPY_NAME: &str = "A copied channel whose name fills all sixty-four bytes it may.!!";

struct EveryCopy;

impl ClusterCopyReadPort for EveryCopy {
    fn cluster_copy(&self, _kind: ClusterRecordKind, _record: RecordRef) -> Option<ClusterRecordView> {
        None
    }

    fn cluster_copy_at(&self, kind: ClusterRecordKind, index: usize) -> Option<ClusterRecordView> {
        let index = u8::try_from(index).ok().filter(|index| usize::from(*index) < MAX_CLUSTER_COPIES_PER_KIND)?;
        let number = RECEIVER_NUMBER - 3 + index % 16;
        let generation = u32::from(index) + 1;
        let mark = BirthMark { generation, nonce: 0x0c0c };
        Some(ClusterRecordView { kind, number, home_node: RECEIVER, mark, name: COPY_NAME.to_owned(), revision: 2, holds: ClusterChannelKind::Lamps })
    }
}

#[test]
fn the_widest_set_with_every_copy_goes_out_whole_and_its_copies_reach_their_home_as_take_back_offers() {
    assert_eq!(COPY_NAME.len(), 64);
    let mut own = placed_set();
    own.fill(NODE, &set::OwnPorts { records: &OwnPorts, parts: &OwnPorts, groups: &OwnPorts, scene_select_homes: WIDEST_HOMES });
    let mut copies = placed_copy_set();
    copies.fill(&EveryCopy);
    let mut cache = placed_cache();
    let mut cursor = PageCursor::new(1);
    let mut buffer: DatagramBuffer = [0; MAX_CLUSTER_DATAGRAM_BYTES];
    let header = Header { cluster_tag: 1, sender_mac: MAC, boot_epoch: EPOCH, node_no: NODE, seq: 0 };
    let mut pages = 0;
    while let Some(len) = cursor.write_next(&mut buffer, &header, own.elements().chain(copies.elements())).expect("page") {
        assert!(!feed(&mut cache, &buffer[..len], EPOCH).stale);
        pages += 1;
    }
    let shown = cache.shown(NODE).expect("a whole set");
    assert_eq!(shown.skipped, 0, "every copy is of the receiver's block");
    let first = usize::from(RECEIVER_NUMBER - 3);
    for kind in [Channel, Scene] {
        let newest = shown.takeback(kind).iter().map(|held| held.as_ref().map(|held| held.mark.generation)).collect::<Vec<_>>();
        let expected = (0..16).map(|slot| Some(u32::try_from(slot + 112 + 1).expect("small"))).collect::<Vec<_>>();
        assert_eq!(newest, expected, "the newest generation of each number, {kind:?}, from {first}");
        assert_eq!(cache.counts(NODE, kind).map(|(records, _)| records), Some(1), "a copy is never a record of its sender");
    }
    assert!(pages > 1);
}

fn named(number: u8) -> ClusterRecordRef {
    ClusterRecordRef { number, mark: ClusterBirthMark { generation: 1, nonce: 0xbeef } }
}

fn proven(cache: &mut InfoCache, record: ClusterRecordRef) -> bool {
    cache.absence_proven(NODE, (Channel, record), Naming::Held)
}

#[test]
fn a_set_proves_a_record_absent_only_once_it_was_opened_after_the_record_was_first_named() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "the set held may predate the record");
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "asking again moves nothing");
    feed(&mut cache, &page_bytes(2, 0, true, &[]), EPOCH);
    assert!(proven(&mut cache, named(OWN_NUMBER)), "a set opened after the naming holds no such record");
}

#[test]
fn a_set_already_arriving_when_the_record_was_named_proves_nothing() {
    let mut cache = placed_cache();
    feed(&mut cache, &page_bytes(1, 0, false, &[]), EPOCH);
    assert!(!proven(&mut cache, named(OWN_NUMBER)));
    feed(&mut cache, &page_bytes(1, 1, true, &[]), EPOCH);
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "opened before the naming, closed after it");
    feed(&mut cache, &page_bytes(2, 0, true, &[]), EPOCH);
    assert!(proven(&mut cache, named(OWN_NUMBER)));
}

#[test]
fn a_set_holding_any_record_at_the_number_proves_no_absence() {
    let mut cache = placed_cache();
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "no set held at all");
    feed(&mut cache, &page_bytes(1, 0, true, &[record(OWN_NUMBER, "Hall", 1)]), EPOCH);
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "the number is taken in a set opened after the naming");
}

#[test]
fn an_evicted_naming_is_named_again_later_and_only_delays_the_proof() {
    let mut cache = placed_cache();
    assert!(!proven(&mut cache, named(OWN_NUMBER)));
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    for nonce in 0..naming::NAMED_SLOTS {
        let mark = ClusterBirthMark { generation: 2, nonce: u32::try_from(nonce).expect("small") };
        cache.absence_proven(NODE, (Scene, ClusterRecordRef { number: FOREIGN_NUMBER, mark }), Naming::Held);
    }
    assert!(!proven(&mut cache, named(OWN_NUMBER)), "evicted, so named anew after set 1");
    feed(&mut cache, &page_bytes(2, 0, true, &[]), EPOCH);
    assert!(proven(&mut cache, named(OWN_NUMBER)));
}

#[test]
fn records_only_seen_in_a_neighbour_s_parts_never_push_out_a_record_this_node_s_parts_name() {
    let mut cache = placed_cache();
    assert!(!proven(&mut cache, named(OWN_NUMBER)));
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    for nonce in 0..2 * naming::NAMED_SLOTS {
        let mark = ClusterBirthMark { generation: 2, nonce: u32::try_from(nonce).expect("small") };
        cache.absence_proven(NODE, (Scene, ClusterRecordRef { number: FOREIGN_NUMBER, mark }), Naming::Seen);
    }
    assert!(proven(&mut cache, named(OWN_NUMBER)), "still named before set 1, so set 1 proves it gone");
}

#[test]
fn a_record_this_node_s_parts_keep_naming_outlives_namings_that_stopped() {
    let mut cache = placed_cache();
    assert!(!proven(&mut cache, named(OWN_NUMBER)));
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    for nonce in 0..2 * naming::NAMED_SLOTS {
        let mark = ClusterBirthMark { generation: 2, nonce: u32::try_from(nonce).expect("small") };
        cache.absence_proven(NODE, (Scene, ClusterRecordRef { number: FOREIGN_NUMBER, mark }), Naming::Held);
        if nonce % 64 == 0 {
            assert!(proven(&mut cache, named(OWN_NUMBER)), "named again on every pass, at {nonce}");
        }
    }
}

#[test]
fn a_record_only_seen_is_still_proven_once_records_this_node_s_parts_named_fill_their_slots() {
    let mut cache = placed_cache();
    assert!(!proven(&mut cache, named(OWN_NUMBER)));
    for nonce in 1..naming::NAMED_SLOTS {
        let mark = ClusterBirthMark { generation: 2, nonce: u32::try_from(nonce).expect("small") };
        cache.absence_proven(NODE, (Scene, ClusterRecordRef { number: FOREIGN_NUMBER, mark }), Naming::Held);
    }
    let seen = ClusterRecordRef { number: FOREIGN_NUMBER, mark: ClusterBirthMark { generation: 3, nonce: 0 } };
    assert!(!cache.absence_proven(NODE, (Scene, seen), Naming::Seen), "named before set 1");
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    assert!(cache.absence_proven(NODE, (Scene, seen), Naming::Seen), "a neighbour's part keeps a slot of its own");
    assert!(proven(&mut cache, named(OWN_NUMBER)), "the oldest naming of this node's part stays");
}

#[test]
fn a_record_seen_first_and_then_named_by_this_node_s_part_keeps_the_moment_it_was_first_named() {
    let mut cache = placed_cache();
    let record = named(OWN_NUMBER);
    assert!(!cache.absence_proven(NODE, (Channel, record), Naming::Seen));
    feed(&mut cache, &page_bytes(1, 0, true, &[]), EPOCH);
    assert!(proven(&mut cache, record), "set 1 opened after the first naming, whoever named it");
    for nonce in 0..naming::NAMED_SLOTS {
        let mark = ClusterBirthMark { generation: 2, nonce: u32::try_from(nonce).expect("small") };
        cache.absence_proven(NODE, (Scene, ClusterRecordRef { number: FOREIGN_NUMBER, mark }), Naming::Seen);
    }
    assert!(proven(&mut cache, record), "promoted to this node's slots, so the neighbours' namings cannot push it out");
}

#[test]
fn the_own_announced_homes_count_only_for_the_node_number_they_were_sent_under() {
    let info = ClusterInfo::new();
    assert_eq!(info.own_scene_select_homes(RECEIVER), 0);
    info.note_own_scene_select_homes(RECEIVER, 0b1010);
    assert_eq!(info.own_scene_select_homes(RECEIVER), 0b1010);
    assert_eq!(info.own_scene_select_homes(RECEIVER + 1), 0, "a set sent under the old number");
    info.clear();
    assert_eq!(info.own_scene_select_homes(RECEIVER), 0);
}

#[test]
fn the_homes_the_announcer_holds_outlive_a_cleared_cache_and_a_new_node_number() {
    let info = ClusterInfo::new();
    info.note_own_scene_select_homes(RECEIVER, 0b1010);
    info.note_held_scene_select_homes(0b1010);
    info.clear();
    assert_eq!((info.own_scene_select_homes(RECEIVER + 1), info.held_scene_select_homes()), (0, 0b1010));
}
