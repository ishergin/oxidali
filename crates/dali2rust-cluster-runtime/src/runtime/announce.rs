use core::hash::{Hash, Hasher};
use std::collections::hash_map::DefaultHasher;

use dali2rust_bsp::psram::PsramBox;
use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_domain::registry::{
    cluster_block, ClusterCopyReadPort, ClusterFace, ClusterGroupMapReadPort, ClusterPartReadPort, ClusterRecordReadPort, CLUSTER_RECORD_KINDS, MAX_CLUSTER_COPIES_PER_KIND,
};

use crate::frame::{DatagramBuffer, EncodeError, Header, PageCursor, NODE_COUNT};
use crate::info::{placed_copy_set, placed_set, CopySet, HandOverProof, InfoSet, OwnPorts};
use crate::presence::{in_reach, PresenceTiming, HALF_CLOCK_MS};

#[cfg(test)]
mod tests;

pub(crate) const PAGE_GAP_MS: u32 = 10;

#[derive(Clone, Copy)]
pub(crate) struct OwnInfo<'a> {
    pub(crate) records: &'a dyn ClusterRecordReadPort,
    pub(crate) parts: &'a dyn ClusterPartReadPort,
    pub(crate) groups: &'a dyn ClusterGroupMapReadPort,
    pub(crate) copies: &'a dyn ClusterCopyReadPort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Turn {
    pub(crate) running: bool,
    pub(crate) node: u8,
    pub(crate) now_ms: u32,
    pub(crate) hello: bool,
    pub(crate) split: bool,
    pub(crate) timing: PresenceTiming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FaceStanding {
    Face,
    Settling,
    Beside { face: Option<u8> },
}

impl FaceStanding {
    pub(crate) const fn of(face: ClusterFace) -> Self {
        match face {
            ClusterFace::Publishing => Self::Face,
            ClusterFace::Pending => Self::Settling,
            ClusterFace::Elsewhere { node } => Self::Beside { face: Some(node) },
            ClusterFace::Off | ClusterFace::FellSilent { .. } => Self::Beside { face: None },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Paging {
    cursor: PageCursor,
    next_ms: u32,
}

pub(crate) struct Announcer {
    snapshot: PsramBox<InfoSet>,
    copies: PsramBox<CopySet>,
    announced: Option<u64>,
    dirty: bool,
    due_ms: Option<u32>,
    refresh_ms: Option<u32>,
    paging: Option<Paging>,
    next_set: u32,
    sets_sent: [Option<u32>; 2],
    split: bool,
    scene_select_homes: u8,
    face: bool,
    handing: bool,
    stepped_aside: Option<u32>,
    cluster: Option<u32>,
}

impl Announcer {
    pub(crate) fn new() -> Self {
        Self {
            snapshot: placed_set(),
            copies: placed_copy_set(),
            announced: None,
            dirty: false,
            due_ms: None,
            refresh_ms: None,
            paging: None,
            next_set: 0,
            sets_sent: [None; 2],
            split: false,
            scene_select_homes: 0,
            face: false,
            handing: false,
            stepped_aside: None,
            cluster: None,
        }
    }

    pub(crate) fn note_settings_changed(&mut self) {
        self.dirty = true;
    }

    pub(crate) fn note_scene_select_homes(&mut self, homes: u8) {
        self.dirty |= self.scene_select_homes != homes;
        self.scene_select_homes = homes;
    }

    pub(crate) fn note_standing(&mut self, standing: FaceStanding, proof: &dyn HandOverProof) {
        let stated = self.stated_homes();
        match standing {
            FaceStanding::Face => {
                self.face = true;
                self.handing = false;
                self.stepped_aside = None;
            }
            FaceStanding::Settling => {}
            FaceStanding::Beside { face } => self.step_aside(face, proof),
        }
        self.dirty |= self.stated_homes() != stated;
    }

    fn step_aside(&mut self, face: Option<u8>, proof: &dyn HandOverProof) {
        if self.face {
            self.stepped_aside = Some(proof.opened());
        }
        let carried = face.zip(self.stepped_aside).and_then(|(node, since)| proof.homes_opened_after(node, since));
        self.handing = (self.handing || self.face) && carried.is_none_or(|carried| self.scene_select_homes & !carried != 0);
        self.face = false;
        if !self.handing {
            self.scene_select_homes = 0;
            self.stepped_aside = None;
        }
    }

    pub(crate) fn note_cluster(&mut self, tag: u32) {
        if self.cluster.replace(tag).is_none_or(|held| held == tag) {
            return;
        }
        self.dirty |= self.stated_homes() != 0;
        self.face = false;
        self.handing = false;
        self.stepped_aside = None;
        self.scene_select_homes = 0;
    }

    pub(crate) fn announced_homes(&self) -> u8 {
        self.snapshot.scene_select_homes()
    }

    pub(crate) const fn stated_homes(&self) -> u8 {
        if self.face || self.handing {
            self.scene_select_homes
        } else {
            0
        }
    }

    pub(crate) const fn announced(&self) -> Option<u64> {
        self.announced
    }

    pub(crate) fn sets_sent(&self, now_ms: u32) -> [Option<u32>; 2] {
        self.sets_sent.map(|sent_ms| sent_ms.map(|sent_ms| in_reach(now_ms, sent_ms)))
    }

    pub(crate) fn plan(&mut self, turn: Turn, own: OwnInfo<'_>, slot_free: bool) {
        self.split = turn.split;
        self.sets_sent = if turn.split { [None; 2] } else { self.sets_sent(turn.now_ms) };
        if !turn.running {
            self.stand_down();
            return;
        }
        self.notice_change(turn, own);
        if turn.hello {
            self.schedule(turn.now_ms.wrapping_add(hello_delay_ms(turn)));
        }
        let refresh_ms = *self.refresh_ms.get_or_insert_with(|| refresh_phase(turn));
        if reached(turn.now_ms, refresh_ms) {
            self.schedule(turn.now_ms);
            self.refresh_ms = Some(refresh_phase(turn));
        }
        if slot_free {
            self.start_due(turn, own);
        }
    }

    fn notice_change(&mut self, turn: Turn, own: OwnInfo<'_>) {
        if !self.dirty && self.announced.is_some() {
            return;
        }
        self.dirty = false;
        if self.announced != Some(fingerprint(turn.node, own, self.stated_homes())) {
            self.schedule(turn.now_ms.wrapping_add(turn.timing.info_coalesce_ms()));
        }
    }

    fn stand_down(&mut self) {
        self.announced = None;
        self.due_ms = None;
        self.refresh_ms = None;
        self.paging = None;
    }

    fn schedule(&mut self, at_ms: u32) {
        self.due_ms = Some(match self.due_ms {
            Some(due_ms) if !reached(due_ms, at_ms) => due_ms,
            _ => at_ms,
        });
    }

    fn start_due(&mut self, turn: Turn, own: OwnInfo<'_>) {
        let due = self.due_ms.is_some_and(|due_ms| reached(turn.now_ms, due_ms));
        if self.paging.is_some() || !due {
            return;
        }
        self.due_ms = None;
        let homes = self.stated_homes();
        self.announced = Some(fingerprint(turn.node, own, homes));
        let ports = OwnPorts { records: own.records, parts: own.parts, groups: own.groups, scene_select_homes: homes };
        self.snapshot.fill(turn.node, &ports);
        self.copies.fill(own.copies);
        self.paging = Some(Paging { cursor: PageCursor::new(self.next_set), next_ms: turn.now_ms });
        self.next_set = self.next_set.wrapping_add(1);
    }

    pub(crate) const fn paging(&self) -> bool {
        self.paging.is_some()
    }

    pub(crate) fn page_due(&self, now_ms: u32) -> bool {
        self.paging.is_some_and(|paging| reached(now_ms, paging.next_ms))
    }

    pub(crate) fn write_page(
        &mut self,
        buffer: &mut DatagramBuffer,
        header: &Header,
        now_ms: u32,
    ) -> Result<usize, EncodeError> {
        let Some(paging) = self.paging.as_mut() else {
            return Err(EncodeError::TooManyPages);
        };
        let written = paging.cursor.write_next(buffer, header, self.snapshot.elements().chain(self.copies.elements()));
        let closes_set = paging.cursor.finished();
        paging.next_ms = now_ms.wrapping_add(PAGE_GAP_MS);
        if closes_set && written.is_ok() && !self.split {
            self.sets_sent = [self.sets_sent[1], Some(now_ms)];
        }
        if closes_set || written.is_err() {
            self.paging = None;
        }
        written?.ok_or(EncodeError::TooManyPages)
    }

    pub(crate) fn deadline(&self) -> Option<u32> {
        let paging = self.paging.map(|paging| paging.next_ms);
        let due_ms = self.due_ms.filter(|_| paging.is_none());
        [due_ms, paging, self.refresh_ms].into_iter().flatten().reduce(|earliest, at_ms| {
            if reached(at_ms, earliest) {
                earliest
            } else {
                at_ms
            }
        })
    }
}

pub(crate) const fn reached(now_ms: u32, at_ms: u32) -> bool {
    now_ms.wrapping_sub(at_ms) < HALF_CLOCK_MS
}

fn refresh_phase(turn: Turn) -> u32 {
    let period_ms = turn.timing.info_refresh_ms().max(1);
    let offset_ms = period_ms / u32::from(NODE_COUNT) * u32::from(turn.node);
    next_phase(turn.now_ms, period_ms, offset_ms)
}

pub(crate) const fn next_phase(now_ms: u32, period_ms: u32, offset_ms: u32) -> u32 {
    let start_ms = now_ms.wrapping_sub(now_ms % period_ms).wrapping_add(offset_ms);
    if reached(now_ms, start_ms) {
        start_ms.wrapping_add(period_ms)
    } else {
        start_ms
    }
}

pub(crate) const fn hello_delay_ms(turn: Turn) -> u32 {
    turn.timing.info_coalesce_ms().saturating_mul(1 + turn.node as u32)
}

fn fingerprint(node: u8, own: OwnInfo<'_>, scene_select_homes: u8) -> u64 {
    let mut hasher = DefaultHasher::new();
    (node, scene_select_homes).hash(&mut hasher);
    for number in cluster_block(node) {
        own.records.cluster_tombstone(ClusterRecordKind::Channel, number).map(|mark| (mark.generation, mark.nonce)).hash(&mut hasher);
    }
    for kind in CLUSTER_RECORD_KINDS {
        for number in own.records.cluster_record_numbers(kind).iter() {
            let record = own.records.cluster_record(kind, number);
            (number, record.map(|view| (view.mark.generation, view.mark.nonce, view.revision))).hash(&mut hasher);
        }
        for (adapter, local) in own.parts.cluster_part_keys(kind).iter() {
            let part = own.parts.cluster_part(kind, adapter, local);
            let held = part.map(|view| {
                let record = (view.record.number, view.record.mark.generation, view.record.mark.nonce);
                (record, view.send, view.accept, view.revision, view.lamps.taken, view.lamps.desired, view.lamps.written)
            });
            (adapter, local, held).hash(&mut hasher);
        }
        let copies = (0..MAX_CLUSTER_COPIES_PER_KIND).map_while(|index| own.copies.cluster_copy_at(kind, index));
        for view in copies {
            (view.number, view.mark.generation, view.mark.nonce, view.revision).hash(&mut hasher);
        }
    }
    hash_groups(own.groups, &mut hasher);
    hasher.finish()
}

fn hash_groups(groups: &dyn ClusterGroupMapReadPort, hasher: &mut DefaultHasher) {
    for adapter in 0..dali2rust_domain::registry::MAX_ADAPTERS {
        let occupied = groups.group_occupancy(adapter).map(|map| map.occupied());
        (adapter, occupied).hash(hasher);
        for group in (0..dali2rust_domain::registry::CLUSTER_PART_LOCALS).filter(|group| occupied.unwrap_or(0) & (1 << group) != 0) {
            groups.group_name(adapter, group).as_ref().map(|name| name.as_str()).hash(hasher);
        }
    }
}
