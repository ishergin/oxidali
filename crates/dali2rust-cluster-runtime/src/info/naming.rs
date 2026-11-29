use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::MAX_CLUSTER_PARTS_PER_KIND;

pub(crate) const NAMED_SLOTS: usize = 2 * MAX_CLUSTER_PARTS_PER_KIND;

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
    naming: Naming,
}

pub(crate) struct NamedRecords {
    slots: [Option<Named>; NAMED_SLOTS],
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
            for index in 0..NAMED_SLOTS {
                slots.add(index).write(None);
            }
            core::ptr::addr_of_mut!((*place).touches).write(0);
        }
    }

    pub(crate) fn pin(&mut self, (kind, record): (ClusterRecordKind, ClusterRecordRef), naming: Naming, opened: u32) -> u32 {
        self.touches = self.touches.wrapping_add(1);
        let touched = self.touches;
        let held = self.slots.iter_mut().flatten().find(|named| named.kind == kind && named.record == record);
        if let Some(named) = held {
            if opened.wrapping_sub(named.pinned) >= REPIN_AFTER {
                named.pinned = opened;
            }
            named.touched = touched;
            if naming == Naming::Held {
                named.naming = Naming::Held;
            }
            return named.pinned;
        }
        if let Some(slot) = self.victim(naming) {
            *slot = Some(Named { kind, record, pinned: opened, touched, naming });
        }
        opened
    }

    fn victim(&mut self, naming: Naming) -> Option<&mut Option<Named>> {
        let touches = self.touches;
        let rank = |slot: &Option<Named>| match slot {
            None => Some((2, u32::MAX)),
            Some(named) if named.naming == Naming::Seen => Some((1, touches.wrapping_sub(named.touched))),
            Some(named) if naming == Naming::Held => Some((0, touches.wrapping_sub(named.touched))),
            Some(_) => None,
        };
        let ranked = self.slots.iter_mut().filter_map(|slot| rank(slot).map(|key| (key, slot)));
        ranked.max_by_key(|(key, _)| *key).map(|(_, slot)| slot)
    }
}
