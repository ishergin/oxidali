use core::ptr;

use crate::frame::PageMeta;
use crate::presence::{in_reach, HALF_CLOCK_MS};

const BUFFERS: usize = 2;

pub trait PageId: Copy + Eq {
    fn follows(self, held: Self) -> bool;
}

impl PageId for u32 {
    fn follows(self, held: Self) -> bool {
        let ahead = self.wrapping_sub(held);
        ahead != 0 && ahead < HALF_CLOCK_MS
    }
}

pub trait PagedSet {
    /// # Safety
    /// `place` is a place of `Self` that nothing reads before this call writes every field once.
    unsafe fn init(place: *mut Self);
}

pub trait Reach: Copy {
    fn hold_in_reach(&mut self, now_ms: u32);
}

impl Reach for () {
    fn hold_in_reach(&mut self, _now_ms: u32) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark<I, X> {
    pub id: I,
    pub heard_ms: u32,
    pub extra: X,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Staging<I, X> {
    id: I,
    next_page: u8,
    extra: X,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Page<I, X> {
    pub(crate) id: I,
    pub(crate) meta: PageMeta,
    pub(crate) now_ms: u32,
    pub(crate) extra: X,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PageStep {
    pub(crate) stale: bool,
    pub(crate) abandoned: bool,
    pub(crate) opened: bool,
    pub(crate) taken: bool,
    pub(crate) changed: bool,
    pub(crate) skipped: u16,
}

pub(crate) struct Landing<'a, S, I> {
    pub(crate) incoming: &'a mut S,
    pub(crate) shown: Option<(&'a S, I)>,
    pub(crate) id: I,
    pub(crate) now_ms: u32,
}

pub struct Pager<S, I, X> {
    buffers: [S; BUFFERS],
    shown_at: usize,
    shown: Option<Mark<I, X>>,
    staging: Option<Staging<I, X>>,
}

impl<S: PagedSet, I: PageId, X: Reach> Pager<S, I, X> {
    /// # Safety
    /// `place` is a place of `Self` that nothing reads before this call writes every field once.
    pub(crate) unsafe fn init(place: *mut Self) {
        // SAFETY: both buffers are initialised in place by `PagedSet::init`, then the three marks are written.
        unsafe {
            let buffers = ptr::addr_of_mut!((*place).buffers).cast::<S>();
            for index in 0..BUFFERS {
                S::init(buffers.add(index));
            }
            ptr::addr_of_mut!((*place).shown_at).write(0);
            ptr::addr_of_mut!((*place).shown).write(None);
            ptr::addr_of_mut!((*place).staging).write(None);
        }
    }

    const fn staging_at(&self) -> usize {
        (self.shown_at + 1) % BUFFERS
    }

    pub(crate) fn shown(&self) -> Option<&S> {
        self.shown.and(self.buffers.get(self.shown_at))
    }

    pub(crate) const fn shown_mark(&self) -> Option<Mark<I, X>> {
        self.shown
    }

    pub(crate) fn admits(&self, id: I) -> bool {
        let after_staging = self.staging.is_none_or(|staging| id.follows(staging.id));
        self.shown.is_none_or(|shown| id.follows(shown.id)) && after_staging
    }

    fn open(&mut self, page: Page<I, X>, clear: impl FnOnce(&mut S)) -> Option<bool> {
        if !self.admits(page.id) {
            return None;
        }
        let abandoned = self.staging.take().is_some();
        let at = self.staging_at();
        if let Some(set) = self.buffers.get_mut(at) {
            clear(set);
        }
        self.staging = Some(Staging { id: page.id, next_page: 0, extra: page.extra });
        Some(abandoned)
    }

    pub(crate) fn take_page(
        &mut self,
        page: Page<I, X>,
        clear: impl FnOnce(&mut S),
        fill: impl FnOnce(&mut S) -> u16,
        land: impl FnOnce(Landing<'_, S, I>) -> bool,
    ) -> PageStep {
        let mut step = PageStep::default();
        if page.meta.page == 0 {
            let Some(abandoned) = self.open(page, clear) else {
                return PageStep { stale: true, ..step };
            };
            (step.abandoned, step.opened) = (abandoned, true);
        }
        let Some(staging) = self.staging_for(page, &mut step) else {
            return PageStep { stale: true, ..step };
        };
        let at = self.staging_at();
        step.skipped = self.buffers.get_mut(at).map_or(0, fill);
        self.advance(staging, page, land, &mut step);
        step
    }

    fn staging_for(&mut self, page: Page<I, X>, step: &mut PageStep) -> Option<Staging<I, X>> {
        let staging = self.staging.filter(|staging| staging.id == page.id && staging.next_page == page.meta.page);
        if staging.is_none() {
            step.abandoned |= self.staging.take_if(|staging| staging.id == page.id).is_some();
        }
        staging
    }

    fn advance(
        &mut self,
        staging: Staging<I, X>,
        page: Page<I, X>,
        land: impl FnOnce(Landing<'_, S, I>) -> bool,
        step: &mut PageStep,
    ) {
        if !page.meta.last {
            let next = staging.next_page.checked_add(1);
            self.staging = next.map(|next_page| Staging { next_page, ..staging });
            step.abandoned |= next.is_none();
            return;
        }
        let incoming = self.staging_at();
        step.changed = self.land(incoming, staging.id, page.now_ms, land);
        step.taken = true;
        self.shown_at = incoming;
        self.shown = Some(Mark { id: staging.id, heard_ms: page.now_ms, extra: staging.extra });
        self.staging = None;
    }

    fn land(&mut self, incoming: usize, id: I, now_ms: u32, land: impl FnOnce(Landing<'_, S, I>) -> bool) -> bool {
        let shown_id = self.shown.map(|shown| shown.id);
        let [first, second] = &mut self.buffers;
        let (staged, held) = if incoming == 0 { (first, &*second) } else { (second, &*first) };
        land(Landing { incoming: staged, shown: shown_id.map(|shown_id| (held, shown_id)), id, now_ms })
    }

    pub(crate) fn forget(&mut self) -> bool {
        self.staging = None;
        self.shown.take().is_some()
    }

    pub(crate) fn drop_where(&mut self, stale: impl Fn(I) -> bool) -> bool {
        self.staging.take_if(|staging| stale(staging.id));
        self.shown.take_if(|shown| stale(shown.id)).is_some()
    }

    pub(crate) fn hold_in_reach(&mut self, now_ms: u32) {
        if let Some(shown) = self.shown.as_mut() {
            shown.heard_ms = in_reach(now_ms, shown.heard_ms);
            shown.extra.hold_in_reach(now_ms);
        }
    }

    pub(crate) fn sets_mut(&mut self) -> impl Iterator<Item = &mut S> {
        self.buffers.iter_mut()
    }

    pub(crate) fn live_mut(&mut self) -> impl Iterator<Item = (&mut S, I)> {
        let (shown_at, staging_at) = (self.shown_at, self.staging_at());
        let shown = self.shown.map(|shown| shown.id);
        let staging = self.staging.map(|staging| staging.id);
        self.buffers.iter_mut().enumerate().filter_map(move |(index, set)| {
            let id = if index == shown_at { shown } else if index == staging_at { staging } else { None };
            id.map(|id| (set, id))
        })
    }
}

pub(crate) fn changed_from_shown<S: PartialEq, I>(landing: &Landing<'_, S, I>) -> bool {
    landing.shown.as_ref().is_none_or(|(shown, _)| *landing.incoming != **shown)
}
