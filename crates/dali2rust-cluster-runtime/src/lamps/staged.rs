use crate::frame::PageMeta;
use crate::pager::{changed_from_shown, Page, Pager};

use super::set::LampSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LampTally {
    pub unheld: bool,
    pub stale: bool,
    pub abandoned: bool,
    pub taken: bool,
    pub changed: bool,
}

pub type Staged<S> = Pager<S, u32, ()>;

pub(crate) fn take_page<S: LampSet>(staged: &mut Staged<S>, meta: PageMeta, now_ms: u32, fill: impl FnOnce(&mut S)) -> LampTally {
    let page = Page { id: meta.set, meta, now_ms, extra: () };
    let fill = |set: &mut S| {
        fill(set);
        0
    };
    let step = staged.take_page(page, S::clear, fill, |landing| changed_from_shown(&landing));
    LampTally { unheld: false, stale: step.stale, abandoned: step.abandoned, taken: step.taken, changed: step.changed }
}
