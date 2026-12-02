use dali2rust_domain::registry::ClusterGroupLitView;

use super::*;
use crate::http::cluster_parts_state::ClusterPartRecordDto;
use crate::http::cluster_records_state::ClusterBirthMarkDto;

const OWN: u8 = 0;
const HEARD: u8 = 1;
const SILENT: u8 = 2;
const FORGOTTEN: u8 = 3;
const RECORD: u8 = 3;
const GROUP: u8 = 2;
const MEMBERS: u8 = 2;
const MARK: ClusterBirthMarkDto = ClusterBirthMarkDto { generation: 1, nonce: 1 };
const DARK: ClusterGroupLitView = ClusterGroupLitView { commanded: false, lit: 0, known: MEMBERS, members: MEMBERS };
const LIT: ClusterGroupLitView = ClusterGroupLitView { commanded: true, lit: 1, known: MEMBERS, members: MEMBERS };

struct Nodes {
    lit: [ClusterGroupLitView; 4],
    forgotten_known: bool,
    orphan: bool,
    heard_behind_silent: bool,
}

impl Nodes {
    const fn dark() -> Self {
        Self { lit: [DARK; 4], forgotten_known: false, orphan: false, heard_behind_silent: false }
    }

    fn source_of(&self, node: u8) -> Option<ClusterInfoSource> {
        match node {
            OWN => Some(ClusterInfoSource::Own),
            HEARD => Some(ClusterInfoSource::Cached),
            SILENT => Some(ClusterInfoSource::Stale),
            FORGOTTEN if self.forgotten_known => Some(ClusterInfoSource::Stale),
            _ => None,
        }
    }
}

impl ClusterInfoHttpState for Nodes {
    fn info_behind(&self, _node: u8) -> bool {
        false
    }

    fn node_info(&self, node: u8) -> Option<ClusterInfoNodeDto> {
        let source = self.source_of(node)?;
        let (set, age_ms, skipped) = (Some(1), Some(0), 0);
        Some(ClusterInfoNodeDto { node, source, set, age_ms, channels: 1, scenes: 0, channel_parts: 1, scene_parts: 0, skipped })
    }

    fn record(&self, node: u8, _kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordDto> {
        let source = ClusterInfoSource::Own;
        (node == OWN).then(|| ClusterRecordDto { number, home_node: OWN, birth_mark: MARK, name: String::new(), revision: 1, source })
    }

    fn record_numbers(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers::default()
    }

    fn part(&self, _node: u8, _kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartDto> {
        let record = ClusterPartRecordDto { number: RECORD, birth_mark: MARK };
        let lamps = Default::default();
        (local == GROUP).then_some(ClusterPartDto { adapter, group: Some(local), scene: None, record, send: true, accept: true, revision: 1, taken: false, lamps })
    }

    fn part_keys(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterPartKeys {
        let mut keys = ClusterPartKeys::default();
        keys.insert(0, GROUP);
        keys
    }

    fn link(&self, _kind: ClusterRecordKind, _record: ClusterRecordRef, _held_here: bool) -> ClusterPartLink {
        if self.orphan { ClusterPartLink::Orphan } else { ClusterPartLink::Live }
    }

    fn own_number(&self) -> u8 {
        OWN
    }

    fn wire(&self, node: u8) -> Option<u8> {
        (self.heard_behind_silent && node == HEARD).then_some(SILENT)
    }

    fn relay_home(&self) -> Option<u8> {
        None
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        Ok(OWN)
    }

    fn part_lit(&self, node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        let fresh = matches!(self.source_of(node), Some(ClusterInfoSource::Own | ClusterInfoSource::Cached));
        ChannelPartLit { lit: Some(self.lit[usize::from(node)]), fresh }
    }
}

fn on(nodes: &Nodes) -> (Option<bool>, Option<bool>) {
    let view = ClusterView::read(nodes);
    let record = view.record(ClusterRecordKind::Channel, RECORD).expect("the record");
    (view.channel_state(&record).on, view.channel_view(&record, true).on)
}

#[test]
fn a_silent_node_s_part_keeps_the_channel_unknown_and_leaves_its_reachable_reading() {
    assert_eq!(on(&Nodes::dark()), (None, Some(false)), "every heard part dark, the silent one unknown");
}

#[test]
fn a_heard_lit_part_lights_both_readings_and_a_silent_one_lights_neither() {
    let heard_lit = Nodes { lit: [DARK, LIT, DARK, DARK], ..Nodes::dark() };
    assert_eq!(on(&heard_lit), (Some(true), Some(true)));
    let silent_lit = Nodes { lit: [DARK, DARK, LIT, DARK], ..Nodes::dark() };
    assert_eq!(on(&silent_lit), (None, Some(false)), "a silent node's last lit count is not believed");
}

#[test]
fn a_heard_node_behind_a_silent_wire_owner_counts_in_the_reachable_reading() {
    let nodes = Nodes { lit: [DARK, LIT, DARK, DARK], heard_behind_silent: true, ..Nodes::dark() };
    assert_eq!(on(&nodes), (None, Some(true)), "the silent owner stands for the wire in cluster, the heard node in reachable");
}

#[test]
fn a_heard_part_of_unknown_state_is_unknown_in_the_reachable_reading_too() {
    let unknown = ClusterGroupLitView { known: MEMBERS - 1, ..DARK };
    assert_eq!(on(&Nodes { lit: [DARK, unknown, DARK, DARK], ..Nodes::dark() }), (None, None));
}

#[test]
fn a_forgotten_node_s_part_leaves_the_channel() {
    let remembered = Nodes { forgotten_known: true, lit: [DARK; 4], ..Nodes::dark() };
    let view = ClusterView::read(&remembered);
    let record = view.record(ClusterRecordKind::Channel, RECORD).expect("the record");
    assert_eq!(view.channel_state(&record).parts_unknown, 2, "the silent and the remembered node");
    let forgotten = Nodes::dark();
    let view = ClusterView::read(&forgotten);
    assert_eq!(view.channel_state(&record).parts_unknown, 1, "only the silent node; the forgotten one is gone");
}

#[test]
fn the_own_group_names_its_channel_unless_its_part_is_an_orphan() {
    let nodes = Nodes::dark();
    let view = ClusterView::read(&nodes);
    assert_eq!(view.own_group_channel(0, GROUP), Some(RECORD));
    assert_eq!(view.own_group_channel(0, GROUP + 1), None, "a group without a part");
    assert_eq!(view.own_group_channels().collect::<Vec<_>>(), [(0, GROUP, RECORD)]);
    let orphan = Nodes { orphan: true, ..Nodes::dark() };
    assert_eq!(ClusterView::read(&orphan).own_group_channel(0, GROUP), None, "a part whose channel is gone");
    assert_eq!(ClusterView::read(&orphan).own_group_channels().count(), 0);
}

#[test]
fn a_lamp_lit_without_a_group_command_lights_the_rules_reading_and_not_the_display() {
    let self_lit = ClusterGroupLitView { commanded: false, ..LIT };
    let nodes = Nodes { lit: [self_lit, DARK, DARK, DARK], ..Nodes::dark() };
    let view = ClusterView::read(&nodes);
    let record = view.record(ClusterRecordKind::Channel, RECORD).expect("the record");
    assert_eq!(view.channel_state(&record).on, None, "the display needs a command");
    assert_eq!((view.lamps_on(&record, false), view.lamps_on(&record, true)), (Some(true), Some(true)));
    let silent_lit = Nodes { lit: [DARK, DARK, self_lit, DARK], ..Nodes::dark() };
    let view = ClusterView::read(&silent_lit);
    assert_eq!((view.lamps_on(&record, false), view.lamps_on(&record, true)), (None, Some(false)), "a silent node's lamps are not believed");
}
