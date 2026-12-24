use std::sync::atomic::{AtomicBool, Ordering};

use dali2rust_platform::slice_store::SliceKey;

use super::store::RegistryStore;

#[derive(Debug, Default)]
pub(crate) struct OwnWrites {
    stands_by: AtomicBool,
    in_the_lead: AtomicBool,
}

impl RegistryStore {
    pub(crate) fn follow_the_lead(&self) -> bool {
        let (leads, stands_by) = {
            let inner = self.read_inner();
            (inner.dali_settings.application_active, inner.redundancy_settings.standby_role)
        };
        let led = self.own_writes.in_the_lead.load(Ordering::Acquire);
        let unsaved = self.dirty.any_dirty() || self.dirty.hcl_switches_waiting();
        self.own_writes.stands_by.store(stands_by, Ordering::Release);
        self.own_writes.in_the_lead.store(leads || (led && unsaved), Ordering::Release);
        leads
    }

    pub fn stands_by(&self) -> bool {
        self.own_writes.stands_by.load(Ordering::Acquire)
    }

    pub fn a_user_changed(&self, key: SliceKey) -> bool {
        self.dirty.edits.holds(key)
    }

    pub fn writes_in_the_lead(&self) -> bool {
        self.own_writes.in_the_lead.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leads(store: &RegistryStore, active: bool) {
        store.write_inner().dali_settings.application_active = active;
        store.follow_the_lead();
    }

    #[test]
    fn a_change_made_in_the_lead_is_written_as_one_after_the_lead_has_passed() {
        let store = RegistryStore::with_adapter_count(1);
        leads(&store, true);
        assert!(store.writes_in_the_lead());
        store.dirty.mark_policies_dirty();
        leads(&store, false);
        assert!(store.writes_in_the_lead(), "the change is not on the flash yet");
        store.dirty.take_policies_dirty();
        leads(&store, false);
        assert!(!store.writes_in_the_lead());
        store.dirty.mark_policies_dirty();
        leads(&store, false);
        assert!(!store.writes_in_the_lead(), "a passive unit's own observation is no change made in the lead");
    }

    #[test]
    fn a_schedule_switch_waiting_for_its_write_is_unsaved_too() {
        let store = RegistryStore::with_adapter_count(1);
        leads(&store, true);
        store.dirty.note_hcl_switch();
        leads(&store, false);
        assert!(store.writes_in_the_lead());
        store.dirty.take_hcl_switches_waiting();
        leads(&store, false);
        assert!(!store.writes_in_the_lead());
    }

    #[test]
    fn the_configured_role_is_the_one_the_settings_name() {
        let store = RegistryStore::with_adapter_count(1);
        store.follow_the_lead();
        assert!(!store.stands_by());
        store.write_inner().redundancy_settings.standby_role = true;
        store.follow_the_lead();
        assert!(store.stands_by());
    }
}
