use core::mem::MaybeUninit;
use core::ptr;

use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};

use crate::frame::{InfoPage, NODE_COUNT};
use crate::pager::{changed_from_shown, Page, PageId, PageStep, PagedSet, Pager, Reach};
use crate::presence::{elapsed_ms, in_reach, HALF_CLOCK_MS};

use super::naming::{opened_after, NamedRecords, Naming};
use super::set::InfoSet;

const NODES: usize = NODE_COUNT as usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetId {
    pub mac: [u8; 6],
    pub epoch: u32,
    pub set: u32,
}

impl PageId for SetId {
    fn follows(self, held: Self) -> bool {
        let same_run = self.mac == held.mac && self.epoch == held.epoch;
        let ahead = self.set.wrapping_sub(held.set);
        !same_run || (ahead != 0 && ahead < HALF_CLOCK_MS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    pub node: u8,
    pub own_node: u8,
    pub mac: [u8; 6],
    pub epoch: u32,
    pub now_ms: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PageTally {
    pub stale: bool,
    pub abandoned: bool,
    pub taken: bool,
    pub changed: bool,
    pub opened: bool,
    pub skipped: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    opened_ms: u32,
    ordinal: u32,
}

impl Reach for Opened {
    fn hold_in_reach(&mut self, now_ms: u32) {
        self.opened_ms = in_reach(now_ms, self.opened_ms);
    }
}

pub struct NodeInfo {
    pages: Pager<InfoSet, SetId, Opened>,
    behind: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldNode {
    pub mac: [u8; 6],
    pub set: u32,
    pub age_ms: u32,
    pub opened_age_ms: u32,
    pub skipped: u16,
}

pub struct InfoCache {
    nodes: [NodeInfo; NODES],
    changes: u32,
    opened: u32,
    named: NamedRecords,
}

impl NodeInfo {
    fn shown_set(&self) -> Option<&InfoSet> {
        self.pages.shown()
    }

    fn take_page(&mut self, at: Arrival, page: &InfoPage<'_>, ordinal: u32) -> PageTally {
        let meta = page.meta();
        let id = SetId { mac: at.mac, epoch: at.epoch, set: meta.set };
        let admitted = self.pages.admits(id);
        let extra = Opened { opened_ms: at.now_ms, ordinal };
        let clear = |set: &mut InfoSet| set.clear_for(at.node, at.own_node);
        let fill = |set: &mut InfoSet| stage(set, page);
        let step = self.pages.take_page(Page { id, meta, now_ms: at.now_ms, extra }, clear, fill, |landing| {
            changed_from_shown(&landing)
        });
        self.behind = (self.behind || step.opened || (step.stale && admitted)) && !step.taken;
        let PageStep { stale, abandoned, opened, taken, changed, skipped } = step;
        PageTally { stale, abandoned, taken, changed, opened, skipped }
    }

    fn forget(&mut self) -> bool {
        self.behind = false;
        self.pages.forget()
    }

    fn hold_in_reach(&mut self, now_ms: u32) {
        self.pages.hold_in_reach(now_ms);
    }
}

fn stage(set: &mut InfoSet, page: &InfoPage<'_>) -> u16 {
    let mut skipped = 0_u16;
    for element in page.elements() {
        skipped = skipped.saturating_add(u16::from(set.take(&element).skipped));
    }
    skipped
}

impl InfoCache {
    pub fn take_page(&mut self, at: Arrival, page: &InfoPage<'_>) -> PageTally {
        let Some(node) = self.nodes.get_mut(usize::from(at.node)) else {
            return PageTally { stale: true, ..PageTally::default() };
        };
        let tally = node.take_page(at, page, self.opened.wrapping_add(1));
        if tally.opened {
            self.opened = self.opened.wrapping_add(1);
        }
        if tally.changed {
            self.changes = self.changes.wrapping_add(1);
        }
        tally
    }

    pub fn forget(&mut self, node: u8) {
        if self.nodes.get_mut(usize::from(node)).is_some_and(NodeInfo::forget) {
            self.changes = self.changes.wrapping_add(1);
        }
    }

    pub fn clear(&mut self) {
        let dropped = self.nodes.iter_mut().fold(false, |dropped, node| node.forget() || dropped);
        if dropped {
            self.changes = self.changes.wrapping_add(1);
        }
    }

    pub const fn changes(&self) -> u32 {
        self.changes
    }

    pub fn hold_in_reach(&mut self, now_ms: u32) {
        self.nodes.iter_mut().for_each(|node| node.hold_in_reach(now_ms));
    }

    pub fn shown(&self, node: u8) -> Option<&InfoSet> {
        self.nodes.get(usize::from(node))?.shown_set()
    }

    pub const fn opened(&self) -> u32 {
        self.opened
    }

    pub fn homes_opened_after(&self, node: u8, since: u32) -> Option<u8> {
        let info = self.nodes.get(usize::from(node)).filter(|info| !info.behind)?;
        info.pages.shown_mark().filter(|shown| opened_after(shown.extra.ordinal, since))?;
        info.shown_set().map(InfoSet::scene_select_homes)
    }

    pub fn behind(&self, node: u8) -> bool {
        self.nodes.get(usize::from(node)).is_some_and(|info| info.behind)
    }

    pub fn held(&self, node: u8, now_ms: u32) -> Option<HeldNode> {
        let info = self.nodes.get(usize::from(node))?;
        let shown = info.pages.shown_mark()?;
        let skipped = info.shown_set().map_or(0, |set| set.skipped);
        let (age_ms, opened_age_ms) = (elapsed_ms(now_ms, shown.heard_ms), elapsed_ms(now_ms, shown.extra.opened_ms));
        Some(HeldNode { mac: shown.id.mac, set: shown.id.set, age_ms, opened_age_ms, skipped })
    }

    pub fn absence_proven(&mut self, node: u8, (kind, record): (ClusterRecordKind, ClusterRecordRef), naming: Naming) -> bool {
        let pinned = self.named.pin((kind, record), naming, self.opened);
        let Some(info) = self.nodes.get(usize::from(node)) else {
            return false;
        };
        let empty = info.shown_set().is_some_and(|set| set.record_view(kind, record.number).is_none());
        empty && info.pages.shown_mark().is_some_and(|shown| opened_after(shown.extra.ordinal, pinned))
    }

    pub fn counts(&self, node: u8, kind: ClusterRecordKind) -> Option<(u8, u8)> {
        self.shown(node).map(|set| set.count(kind))
    }
}

pub(crate) fn placed_cache() -> PsramBox<InfoCache> {
    // SAFETY: every field is written once below: each node's sets, the indices, the counters, the namings.
    unsafe {
        PsramBox::new_with(|place: &mut MaybeUninit<InfoCache>| {
            let cache = place.as_mut_ptr();
            let nodes = ptr::addr_of_mut!((*cache).nodes).cast::<NodeInfo>();
            for index in 0..NODES {
                init_node(nodes.add(index));
            }
            ptr::addr_of_mut!((*cache).changes).write(0);
            ptr::addr_of_mut!((*cache).opened).write(0);
            NamedRecords::init(ptr::addr_of_mut!((*cache).named));
        })
    }
}

pub(crate) fn placed_set() -> PsramBox<InfoSet> {
    // SAFETY: `InfoSet::init` writes every field of the place once.
    unsafe { PsramBox::new_with(|place: &mut MaybeUninit<InfoSet>| InfoSet::init(place.as_mut_ptr())) }
}

unsafe fn init_node(node: *mut NodeInfo) {
    // SAFETY: the caller hands a place of `NodeInfo`; the pager initialises its own fields in place, then `behind` is written.
    unsafe {
        Pager::init(ptr::addr_of_mut!((*node).pages));
        ptr::addr_of_mut!((*node).behind).write(false);
    }
}
