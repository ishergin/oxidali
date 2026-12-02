mod cache;
mod copy_set;
mod naming;
mod set;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::{ClusterBirthMark, ClusterRecordKind, ClusterRecordRef, FixedText64};
use dali2rust_domain::registry::{ClusterPartKeys, ClusterPartView, ClusterRecordNumbers, ClusterRecordView};
use dali2rust_platform::liveness::monotonic_ms;

pub use cache::{Arrival, HeldNode, InfoCache, PageTally, SetId};
pub use naming::Naming;
pub(crate) use cache::{placed_cache, placed_set};
pub(crate) use copy_set::{placed_copy_set, CopySet};
pub use set::{HeldPart, HeldRecord, InfoSet, Kept, OwnPorts, BLOCK_SLOTS, MAP_SLOTS, PART_SLOTS};

use crate::frame::InfoPage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoHeldView {
    pub node: u8,
    pub mac: [u8; 6],
    pub set: u32,
    pub age_ms: u32,
    pub skipped: u16,
    pub channels: u8,
    pub scenes: u8,
    pub channel_parts: u8,
    pub scene_parts: u8,
}

pub trait ClusterInfoReadPort: Send + Sync {
    fn info_held(&self, node: u8) -> Option<InfoHeldView>;

    fn info_record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView>;

    fn info_record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers;

    fn info_part(&self, node: u8, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartView>;

    fn info_part_keys(&self, node: u8, kind: ClusterRecordKind) -> ClusterPartKeys;

    fn info_absence_proven(&self, node: u8, named: (ClusterRecordKind, ClusterRecordRef), naming: Naming) -> bool;

    fn info_group_map(&self, _node: u8, _adapter: u8) -> Option<u16> {
        None
    }

    fn info_group_name(&self, _node: u8, _adapter: u8, _group: u8) -> Option<FixedText64> {
        None
    }

    fn info_tombstone(&self, _node: u8, _number: u8) -> Option<ClusterBirthMark> {
        None
    }

    fn info_scene_select_homes(&self, _node: u8) -> u8 {
        0
    }

    fn own_scene_select_homes(&self, _own_node: u8) -> u8 {
        0
    }

    fn held_scene_select_homes(&self) -> u8 {
        0
    }

    fn info_behind(&self, node: u8) -> bool;
}

pub(crate) trait HandOverProof {
    fn opened(&self) -> u32;

    fn homes_opened_after(&self, node: u8, since: u32) -> Option<u8>;
}

const OWN_HOMES_HELD: u32 = 1 << 31;

pub struct ClusterInfo {
    cache: Mutex<PsramBox<InfoCache>>,
    era: AtomicU32,
    own_homes: AtomicU32,
    held_homes: AtomicU32,
}

impl Default for ClusterInfo {
    fn default() -> Self {
        Self::new()
    }
}

impl ClusterInfo {
    pub fn new() -> Self {
        Self { cache: Mutex::new(placed_cache()), era: AtomicU32::new(0), own_homes: AtomicU32::new(0), held_homes: AtomicU32::new(0) }
    }

    fn lock(&self) -> MutexGuard<'_, PsramBox<InfoCache>> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn era(&self) -> u32 {
        self.era.load(Relaxed)
    }

    pub(crate) fn take_page(&self, at: Arrival, page: &InfoPage<'_>, era: u32) -> PageTally {
        let mut cache = self.lock();
        if self.era.load(Relaxed) != era {
            return PageTally::default();
        }
        cache.take_page(at, page)
    }

    pub(crate) fn with_shown<R>(&self, node: u8, now_ms: u32, read: impl FnOnce(&InfoSet, HeldNode) -> R) -> Option<R> {
        let cache = self.lock();
        let held = cache.held(node, now_ms)?;
        cache.shown(node).map(|set| read(set, held))
    }

    pub(crate) fn forget(&self, node: u8) {
        self.lock().forget(node);
    }

    pub(crate) fn clear(&self) {
        let mut cache = self.lock();
        self.era.fetch_add(1, Relaxed);
        cache.clear();
        self.own_homes.store(0, Relaxed);
    }

    pub(crate) fn note_held_scene_select_homes(&self, homes: u8) {
        self.held_homes.store(u32::from(homes), Relaxed);
    }

    pub(crate) fn note_own_scene_select_homes(&self, own_node: u8, homes: u8) {
        self.own_homes.store(u32::from(own_node) << u8::BITS | u32::from(homes) | OWN_HOMES_HELD, Relaxed);
    }

    pub(crate) fn changes(&self, now_ms: u32) -> u32 {
        let mut cache = self.lock();
        cache.hold_in_reach(now_ms);
        cache.changes()
    }

    fn held_view(cache: &InfoCache, node: u8, now_ms: u32) -> Option<InfoHeldView> {
        let held = cache.held(node, now_ms)?;
        let (channels, channel_parts) = cache.counts(node, ClusterRecordKind::Channel)?;
        let (scenes, scene_parts) = cache.counts(node, ClusterRecordKind::Scene)?;
        let HeldNode { mac, set, age_ms, skipped, .. } = held;
        Some(InfoHeldView { node, mac, set, age_ms, skipped, channels, scenes, channel_parts, scene_parts })
    }
}

impl ClusterInfoReadPort for ClusterInfo {
    fn info_held(&self, node: u8) -> Option<InfoHeldView> {
        Self::held_view(&self.lock(), node, monotonic_ms())
    }

    fn info_record(&self, node: u8, kind: ClusterRecordKind, number: u8) -> Option<ClusterRecordView> {
        self.lock().shown(node)?.record_view(kind, number)
    }

    fn info_record_numbers(&self, node: u8, kind: ClusterRecordKind) -> ClusterRecordNumbers {
        self.lock().shown(node).map(|set| set.record_numbers(kind)).unwrap_or_default()
    }

    fn info_part(&self, node: u8, kind: ClusterRecordKind, adapter: u8, local: u8) -> Option<ClusterPartView> {
        self.lock().shown(node)?.part_view(kind, adapter, local)
    }

    fn info_part_keys(&self, node: u8, kind: ClusterRecordKind) -> ClusterPartKeys {
        self.lock().shown(node).map(|set| set.part_key_set(kind)).unwrap_or_default()
    }

    fn info_absence_proven(&self, node: u8, named: (ClusterRecordKind, ClusterRecordRef), naming: Naming) -> bool {
        self.lock().absence_proven(node, named, naming)
    }

    fn info_group_map(&self, node: u8, adapter: u8) -> Option<u16> {
        self.lock().shown(node)?.group_map(adapter)
    }

    fn info_group_name(&self, node: u8, adapter: u8, group: u8) -> Option<FixedText64> {
        self.lock().shown(node)?.group_name(adapter, group).cloned()
    }

    fn info_tombstone(&self, node: u8, number: u8) -> Option<ClusterBirthMark> {
        self.lock().shown(node)?.tombstone(number)
    }

    fn info_scene_select_homes(&self, node: u8) -> u8 {
        self.lock().shown(node).map_or(0, InfoSet::scene_select_homes)
    }

    fn own_scene_select_homes(&self, own_node: u8) -> u8 {
        let held = self.own_homes.load(Relaxed);
        let sent_as = u8::try_from(held >> u8::BITS & u32::from(u8::MAX)).ok();
        let homes = u8::try_from(held & u32::from(u8::MAX)).unwrap_or(0);
        if held & OWN_HOMES_HELD != 0 && sent_as == Some(own_node) {
            homes
        } else {
            0
        }
    }

    fn held_scene_select_homes(&self) -> u8 {
        u8::try_from(self.held_homes.load(Relaxed)).unwrap_or(0)
    }

    fn info_behind(&self, node: u8) -> bool {
        self.lock().behind(node)
    }
}

impl HandOverProof for ClusterInfo {
    fn opened(&self) -> u32 {
        self.lock().opened()
    }

    fn homes_opened_after(&self, node: u8, since: u32) -> Option<u8> {
        self.lock().homes_opened_after(node, since)
    }
}
