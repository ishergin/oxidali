use core::mem::MaybeUninit;
use core::ptr;

use dali2rust_bsp::psram::PsramBox;

use crate::frame::{InputEvent, InputInfoPage, NODE_COUNT};
use crate::info::SetId;
use crate::pager::{Landing, Mark, Page, PageStep, Pager};
use crate::presence::{in_reach, HALF_CLOCK_MS};

use super::set::{InputSet, Received};

const NODES: usize = NODE_COUNT as usize;

pub(crate) const REPLAYED_EVENTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputArrival {
    pub node: u8,
    pub mac: [u8; 6],
    pub epoch: u32,
    pub now_ms: u32,
}


#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputTally {
    pub stale: bool,
    pub abandoned: bool,
    pub taken: bool,
    pub changed: bool,
    pub skipped: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputHeard {
    Applied,
    Older,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Applied {
    mac: [u8; 6],
    epoch: u32,
    seq: u32,
}

const fn after(seq: u32, than: u32) -> bool {
    let ahead = seq.wrapping_sub(than);
    ahead != 0 && ahead < HALF_CLOCK_MS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Recent {
    event: InputEvent,
    heard_ms: u32,
}

pub struct NodeInputs {
    pages: Pager<InputSet, SetId, ()>,
    applied: Option<Applied>,
    recent: [Option<Recent>; REPLAYED_EVENTS],
    recent_next: usize,
}

impl NodeInputs {
    pub(crate) fn shown_set(&self) -> Option<&InputSet> {
        self.pages.shown()
    }

    pub(crate) const fn shown(&self) -> Option<Mark<SetId, ()>> {
        self.pages.shown_mark()
    }

    fn take_page(&mut self, at: InputArrival, page: &InputInfoPage<'_>) -> InputTally {
        let meta = page.meta();
        let id = SetId { mac: at.mac, epoch: at.epoch, set: meta.set };
        let fill = |set: &mut InputSet| stage(set, page, Received { now_ms: at.now_ms });
        let (applied, recent, recent_next) = (self.applied, &self.recent, self.recent_next);
        let land = |landing: Landing<'_, InputSet, SetId>| {
            settle(landing, |set, now_ms| replay_recent(set, (applied, id), (recent, recent_next), now_ms))
        };
        let step = self.pages.take_page(Page { id, meta, now_ms: at.now_ms, extra: () }, InputSet::clear, fill, land);
        let PageStep { stale, abandoned, taken, changed, skipped, .. } = step;
        InputTally { stale, abandoned, taken, changed, skipped }
    }

    fn admit_event(&mut self, at: InputArrival, seq: u32) -> InputHeard {
        let same_run = |applied: &Applied| applied.mac == at.mac && applied.epoch == at.epoch;
        if self.applied.is_some_and(|applied| same_run(&applied) && !after(seq, applied.seq)) {
            return InputHeard::Older;
        }
        if !self.applied.is_some_and(|applied| same_run(&applied)) {
            self.recent = [None; REPLAYED_EVENTS];
        }
        self.applied = Some(Applied { mac: at.mac, epoch: at.epoch, seq });
        InputHeard::Applied
    }

    fn remember(&mut self, event: &InputEvent, heard_ms: u32) {
        if let Some(place) = self.recent.get_mut(self.recent_next) {
            *place = Some(Recent { event: *event, heard_ms });
        }
        self.recent_next = (self.recent_next + 1) % REPLAYED_EVENTS;
    }

    fn hear_event(&mut self, at: InputArrival, event: &InputEvent) -> bool {
        let mut heard = false;
        for (set, id) in self.pages.live_mut() {
            if id.mac == at.mac {
                heard |= set.hear_event(event, at.now_ms);
            }
        }
        heard
    }

    fn forget(&mut self) -> bool {
        self.recent = [None; REPLAYED_EVENTS];
        self.pages.forget()
    }

    fn note_run(&mut self, at: InputArrival) -> bool {
        self.pages.drop_where(|id| id.mac == at.mac && id.epoch != at.epoch)
    }

    fn hold_in_reach(&mut self, now_ms: u32) {
        self.pages.hold_in_reach(now_ms);
        self.pages.sets_mut().for_each(|set| set.hold_in_reach(now_ms));
        for recent in self.recent.iter_mut().flatten() {
            recent.heard_ms = in_reach(now_ms, recent.heard_ms);
        }
    }
}

fn stage(set: &mut InputSet, page: &InputInfoPage<'_>, received: Received) -> u16 {
    let mut skipped = 0_u16;
    for element in page.elements() {
        skipped = skipped.saturating_add(u16::from(!set.take(&element, received)));
    }
    set.skipped = set.skipped.saturating_add(skipped);
    skipped
}

fn settle(landing: Landing<'_, InputSet, SetId>, replay: impl FnOnce(&mut InputSet, u32)) -> bool {
    let Landing { incoming, shown, id, now_ms } = landing;
    let same_run = |held_id: &SetId| held_id.mac == id.mac && held_id.epoch == id.epoch;
    if let Some((held, _)) = shown.filter(|(_, held_id)| same_run(held_id)) {
        incoming.keep_newer_from(held, now_ms);
    }
    replay(incoming, now_ms);
    shown.is_none_or(|(held, _)| !incoming.same_but_values(held))
}

fn replay_recent(
    set: &mut InputSet,
    (applied, id): (Option<Applied>, SetId),
    (recent, recent_next): (&[Option<Recent>; REPLAYED_EVENTS], usize),
    now_ms: u32,
) {
    if !applied.is_some_and(|applied| applied.mac == id.mac && applied.epoch == id.epoch) {
        return;
    }
    let oldest_first = recent.iter().cycle().skip(recent_next).take(REPLAYED_EVENTS);
    for recent in oldest_first.flatten() {
        set.replay_event(&recent.event, recent.heard_ms, now_ms);
    }
}

pub struct InputCache {
    nodes: [NodeInputs; NODES],
    changes: u32,
}

impl InputCache {
    pub fn take_page(&mut self, at: InputArrival, page: &InputInfoPage<'_>) -> InputTally {
        let Some(node) = self.nodes.get_mut(usize::from(at.node)) else {
            return InputTally { stale: true, ..InputTally::default() };
        };
        let tally = node.take_page(at, page);
        if tally.changed {
            self.changes = self.changes.wrapping_add(1);
        }
        tally
    }

    pub fn hear_event(&mut self, at: InputArrival, seq: u32, event: &InputEvent) -> InputHeard {
        let Some(node) = self.nodes.get_mut(usize::from(at.node)) else {
            return InputHeard::Older;
        };
        let heard = node.admit_event(at, seq);
        if heard == InputHeard::Applied {
            node.hear_event(at, event);
            node.remember(event, at.now_ms);
        }
        heard
    }

    pub fn forget(&mut self, node: u8) {
        if self.nodes.get_mut(usize::from(node)).is_some_and(NodeInputs::forget) {
            self.changes = self.changes.wrapping_add(1);
        }
    }

    pub fn note_run(&mut self, at: InputArrival) {
        if self.nodes.get_mut(usize::from(at.node)).is_some_and(|node| node.note_run(at)) {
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

    pub fn node(&self, node: u8) -> Option<&NodeInputs> {
        self.nodes.get(usize::from(node)).filter(|inputs| inputs.shown().is_some())
    }
}

pub(crate) fn placed_input_cache() -> PsramBox<InputCache> {
    // SAFETY: every field of every node is written once below: both sets in place, then the marks and `changes`.
    unsafe {
        PsramBox::new_with(|place: &mut MaybeUninit<InputCache>| {
            let cache = place.as_mut_ptr();
            let nodes = ptr::addr_of_mut!((*cache).nodes).cast::<NodeInputs>();
            for index in 0..NODES {
                init_node(nodes.add(index));
            }
            ptr::addr_of_mut!((*cache).changes).write(0);
        })
    }
}

unsafe fn init_node(node: *mut NodeInputs) {
    // SAFETY: the caller hands a place of `NodeInputs`; the pager initialises its own fields in place, then the rest is written once.
    unsafe {
        Pager::init(ptr::addr_of_mut!((*node).pages));
        ptr::addr_of_mut!((*node).applied).write(None);
        ptr::addr_of_mut!((*node).recent).write([None; REPLAYED_EVENTS]);
        ptr::addr_of_mut!((*node).recent_next).write(0);
    }
}
