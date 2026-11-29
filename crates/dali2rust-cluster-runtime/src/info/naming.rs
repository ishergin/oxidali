use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::MAX_CLUSTER_PARTS_PER_KIND;

pub(crate) const NAMED_SLOTS: usize = 2 * MAX_CLUSTER_PARTS_PER_KIND;

pub(crate) const SEEN_SLOTS: usize = MAX_CLUSTER_PARTS_PER_KIND;

const SLOTS: usize = NAMED_SLOTS + SEEN_SLOTS;

const HALF_ORDINALS: u32 = 1 << 31;

const REPIN_AFTER: u32 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    Held,
    Seen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Named {
    kind: ClusterRecordKind,
    record: ClusterRecordRef,
    pinned: u32,
    touched: u32,
}

impl Named {
    fn touch(&mut self, touched: u32, opened: u32) -> u32 {
        if opened.wrapping_sub(self.pinned) >= REPIN_AFTER {
            self.pinned = opened;
        }
        self.touched = touched;
        self.pinned
    }
}

pub(crate) struct NamedRecords {
    slots: [Option<Named>; SLOTS],
    touches: u32,
}

#[must_use]
pub(crate) const fn opened_after(set: u32, pinned: u32) -> bool {
    let ahead = set.wrapping_sub(pinned);
    ahead != 0 && ahead < HALF_ORDINALS
}

impl NamedRecords {
    pub(crate) unsafe fn init(place: *mut Self) {
        // SAFETY: the caller hands a place of `NamedRecords`; every field is written once and nothing is read.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*place).slots).cast::<Option<Named>>();
            for index in 0..SLOTS {
                slots.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*place).touches).write(0);
        }
    }

    pub(crate) fn pin(&mut self, (kind, record): (ClusterRecordKind, ClusterRecordRef), naming: Naming, opened: u32) -> u32 {
        self.touches = self.touches.wrapping_add(1);
        let touched = self.touches;
        let found = self.slots.iter().position(|slot| slot.is_some_and(|named| named.kind == kind && named.record == record));
        let promoted = found.filter(|index| naming == Naming::Held && *index >= NAMED_SLOTS);
        let kept = found.filter(|_| promoted.is_none()).and_then(|index| self.slots.get_mut(index)?.as_mut());
        if let Some(named) = kept {
            return named.touch(touched, opened);
        }
        let pinned = promoted.and_then(|index| self.slots.get_mut(index)?.take()).map_or(opened, |named| named.pinned);
        let mut named = Named { kind, record, pinned, touched };
        let pinned = named.touch(touched, opened);
        if let Some(slot) = self.victim(naming) {
            *slot = Some(named);
        }
        pinned
    }

    fn victim(&mut self, naming: Naming) -> Option<&mut Option<Named>> {
        let touches = self.touches;
        let pool = match naming {
            Naming::Held => 0..NAMED_SLOTS,
            Naming::Seen => NAMED_SLOTS..SLOTS,
        };
        let age = |slot: &Option<Named>| slot.map_or(u32::MAX, |named| touches.wrapping_sub(named.touched));
        let oldest = pool.max_by_key(|index| self.slots.get(*index).map_or(0, age))?;
        self.slots.get_mut(oldest)
    }
}
