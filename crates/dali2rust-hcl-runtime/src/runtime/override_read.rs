use dali2rust_contracts::msg::HclTargetScope;
use dali2rust_domain::registry::{HclHoldsPort, HclHoldsView, HclOverrideReadPort, HclOverrideTargetView, HclOverrideView};

use super::overrides::SuspendedTarget;
use super::scheduler_worker::{lock_ledger, SharedOverrideLedger};

pub struct HclOverrideLedgerRead {
    ledger: SharedOverrideLedger,
}

impl HclOverrideLedgerRead {
    pub fn new(ledger: SharedOverrideLedger) -> Self {
        Self { ledger }
    }
}

impl HclOverrideReadPort for HclOverrideLedgerRead {
    fn hcl_override_view(&self, schedule_id: &str) -> HclOverrideView {
        let rows = lock_ledger(&self.ledger).suspended_targets(schedule_id);
        HclOverrideView {
            suspended: !rows.is_empty(),
            since_local_minutes: rows.iter().map(|row| row.since_local_minutes).min(),
            targets: rows.iter().map(target_view).collect(),
        }
    }
}

impl HclHoldsPort for HclOverrideLedgerRead {
    fn hcl_holds(&self) -> HclHoldsView {
        lock_ledger(&self.ledger).holds()
    }

    fn waits_for_the_peer(&self) -> bool {
        lock_ledger(&self.ledger).waits_for_the_peer()
    }

    fn peer_was_asked(&self) {
        lock_ledger(&self.ledger).peer_was_asked();
    }
}

fn target_view(row: &SuspendedTarget) -> HclOverrideTargetView {
    HclOverrideTargetView {
        adapter_id: row.target.adapter_id,
        scope: row.target.scope,
        group_id: match row.target.scope {
            HclTargetScope::Broadcast => None,
            HclTargetScope::Group => Some(row.target.group_id),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::overrides::{Causes, OverrideLedger};
    use dali2rust_contracts::msg::HclOverrideTarget;
    use dali2rust_domain::registry::HclHoldsRow;
    use crate::runtime::plan::TargetKey;
    use std::sync::{Arc, Mutex};

    fn ledger_with(entries: &[(TargetKey, u16)]) -> HclOverrideLedgerRead {
        let mut ledger = OverrideLedger::new();
        for (target, since) in entries {
            ledger.suspend("morning", *target, *since, Causes::of_hold(HclOverrideTarget::Broadcast));
        }
        HclOverrideLedgerRead::new(Arc::new(Mutex::new(ledger)))
    }

    fn group(group_id: u8) -> TargetKey {
        TargetKey {
            adapter_id: 0,
            scope: HclTargetScope::Group,
            group_id,
        }
    }

    fn broadcast() -> TargetKey {
        TargetKey {
            adapter_id: 0,
            scope: HclTargetScope::Broadcast,
            group_id: 0,
        }
    }

    #[test]
    fn a_schedule_with_no_flags_reports_running() {
        let view = ledger_with(&[]).hcl_override_view("morning");
        assert_eq!(view, HclOverrideView::default());
    }

    #[test]
    fn the_reported_time_is_when_the_override_started() {
        let view = ledger_with(&[(group(3), 900), (group(5), 861)]).hcl_override_view("morning");
        assert!(view.suspended);
        assert_eq!(view.since_local_minutes, Some(861));
        assert_eq!(view.targets.len(), 2);
    }

    #[test]
    fn broadcast_reports_no_group_id() {
        let view = ledger_with(&[(broadcast(), 861)]).hcl_override_view("morning");
        assert_eq!(view.targets[0].group_id, None);
        assert_eq!(view.targets[0].scope, HclTargetScope::Broadcast);
    }

    #[test]
    fn another_schedule_is_unaffected() {
        let view = ledger_with(&[(group(3), 861)]).hcl_override_view("evening");
        assert!(!view.suspended);
        assert!(view.targets.is_empty());
    }

    #[test]
    fn the_holds_of_a_schedule_name_what_was_held_by_hand_and_the_day_it_was_held_on() {
        let mut ledger = OverrideLedger::new();
        assert_eq!(ledger.holds(), HclHoldsView::default());
        ledger.roll_over_to(200);
        let lamp = |virtual_lamp_id| Causes::of_hold(HclOverrideTarget::VirtualLamp { virtual_lamp_id });
        ledger.suspend("night", broadcast(), 900, Causes::of_hold(HclOverrideTarget::Broadcast));
        ledger.suspend("day", group(3), 900, lamp(63));
        ledger.suspend("day", group(5), 901, lamp(0));
        ledger.suspend("day", group(5), 902, Causes::of_hold(HclOverrideTarget::Group { group_id: 15 }));
        let row = |schedule: &str, broadcast, group_ids: &[u8], virtual_lamp_ids: &[u8]| HclHoldsRow {
            schedule_id: schedule.to_owned(),
            adapter_id: 0,
            broadcast,
            group_ids: group_ids.to_vec(),
            virtual_lamp_ids: virtual_lamp_ids.to_vec(),
        };
        let rows = vec![row("day", false, &[15], &[0, 63]), row("night", true, &[], &[])];
        assert_eq!(ledger.holds(), HclHoldsView { year_day: Some(200), rows });
        ledger.roll_over_to(201);
        assert_eq!(ledger.holds(), HclHoldsView { year_day: Some(201), rows: vec![] });
    }
}
