use dali2rust_platform::civil_time::{ring_step, RingStep};
use std::collections::HashMap;

use dali2rust_contracts::msg::{
    HclLevelMode, HclOverrideTarget, HclSchedulePointRow, HclTargetScope, IdSet, RuntimeSource,
    SetpointDimensions,
};
use dali2rust_domain::registry::{GroupReadPort, HclHoldsRow, HclHoldsView};
use dali2rust_platform::small_sort::insertion_sort_by;

use super::plan::TargetKey;

use dali2rust_domain::registry::GROUP_COUNT;

const YEAR_DAY_RING: u16 = 366;

pub fn driven_dimensions(points: &[HclSchedulePointRow]) -> SetpointDimensions {
    SetpointDimensions {
        level: points
            .iter()
            .any(|point| point.level_mode != HclLevelMode::None),
        color: points
            .iter()
            .any(|point| point.color_temperature_kelvin.is_some()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeCommit {
    pub adapter_id: u8,
    pub virtual_lamps: IdSet,
    pub value_source: Option<RuntimeSource>,
    pub states: SetpointDimensions,
    pub holds_hcl: bool,
    pub in_rooms: IdSet,
}

impl RuntimeCommit {
    fn is_foreign(&self) -> bool {
        match self.value_source {
            None => false,
            Some(source) => !source.is_hcl() && !source.reads_the_gear(),
        }
    }

    pub(crate) fn overrides(&self) -> bool {
        self.holds_hcl && self.is_foreign()
    }

    fn lamps_that_suspend(&self, driven: SetpointDimensions) -> IdSet {
        if self.states.color && driven.color {
            return self.virtual_lamps;
        }
        IdSet::from_mask(self.virtual_lamps.mask() & !self.in_rooms.mask())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuspendedTarget {
    pub target: TargetKey,
    pub since_local_minutes: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Causes {
    lamps: u64,
    groups: u16,
    broadcast: bool,
}

impl Causes {
    pub fn of_hold(held: HclOverrideTarget) -> Self {
        match held {
            HclOverrideTarget::Broadcast => Self::broadcast(),
            HclOverrideTarget::Group { group_id } => Self::group(group_id),
            HclOverrideTarget::VirtualLamp { virtual_lamp_id } => Self::of_lamps(IdSet::one(virtual_lamp_id)),
        }
    }

    fn of_lamps(lamps: IdSet) -> Self {
        Self { lamps: lamps.mask(), ..Self::default() }
    }

    fn group(group_id: u8) -> Self {
        let groups = 1u16.checked_shl(u32::from(group_id)).unwrap_or(0);
        Self { groups, ..Self::default() }
    }

    fn broadcast() -> Self {
        Self { broadcast: true, ..Self::default() }
    }

    fn join(&mut self, other: Causes) {
        self.lamps |= other.lamps;
        self.groups |= other.groups;
        self.broadcast |= other.broadcast;
    }

    fn without(self, other: Causes) -> Causes {
        Causes {
            lamps: self.lamps & !other.lamps,
            groups: self.groups & !other.groups,
            broadcast: self.broadcast && !other.broadcast,
        }
    }

    pub(crate) fn lamps_covered(self, read_port: &dyn GroupReadPort, adapter_id: u8) -> u64 {
        if self.broadcast {
            return u64::MAX;
        }
        let of_groups = set_bits(u64::from(self.groups)).into_iter().map(|group| member_lamps(read_port, adapter_id, group));
        of_groups.fold(self.lamps, |all, members| all | members)
    }

    fn is_empty(self) -> bool {
        self.lamps == 0 && self.groups == 0 && !self.broadcast
    }

    fn row(self, schedule_id: &str, adapter_id: u8) -> HclHoldsRow {
        HclHoldsRow {
            schedule_id: schedule_id.to_owned(),
            adapter_id,
            broadcast: self.broadcast,
            group_ids: set_bits(u64::from(self.groups)),
            virtual_lamp_ids: set_bits(self.lamps),
        }
    }
}

fn set_bits(mask: u64) -> Vec<u8> {
    (0..=u8::MAX).take(u64::BITS as usize).filter(|bit| mask & lamp_bit(*bit) != 0).collect()
}

fn lamp_bit(virtual_lamp_id: u8) -> u64 {
    1u64.checked_shl(u32::from(virtual_lamp_id)).unwrap_or(0)
}

struct Flag {
    since: u16,
    causes: Causes,
    by_word: Causes,
}

#[derive(Default)]
pub struct OverrideLedger {
    day: Option<u16>,
    suspended: HashMap<String, HashMap<TargetKey, Flag>>,
    waits_for_the_peer: bool,
}

impl OverrideLedger {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn that_waits_for_the_peer(waits_for_the_peer: bool) -> Self {
        Self { waits_for_the_peer, ..Self::default() }
    }

    pub fn waits_for_the_peer(&self) -> bool {
        self.waits_for_the_peer
    }

    pub fn peer_was_asked(&mut self) {
        self.waits_for_the_peer = false;
    }

    #[must_use]
    pub fn holds(&self) -> HclHoldsView {
        let mut held: Vec<(&str, u8, Causes)> = Vec::new();
        for (schedule, target, flag) in self.flags() {
            match held.iter_mut().find(|(id, adapter, _)| (*id, *adapter) == (schedule, target.adapter_id)) {
                Some((_, _, causes)) => causes.join(flag.causes),
                None => held.push((schedule, target.adapter_id, flag.causes)),
            }
        }
        insertion_sort_by(&mut held, |a, b| (a.0, a.1) > (b.0, b.1));
        HclHoldsView { year_day: self.day, rows: held.into_iter().map(|(id, adapter, causes)| causes.row(id, adapter)).collect() }
    }

    fn flags(&self) -> impl Iterator<Item = (&str, &TargetKey, &Flag)> {
        self.suspended.iter().flat_map(|(id, targets)| targets.iter().map(move |(target, flag)| (id.as_str(), target, flag)))
    }

    pub fn roll_over_to(&mut self, year_day: u16) -> Option<usize> {
        let rolled_forward = match self.day {
            None => true,
            Some(prev) => match ring_step(u32::from(prev), u32::from(year_day), u32::from(YEAR_DAY_RING)) {
                RingStep::Still => return None,
                RingStep::Forward(_) => true,
                RingStep::Backward(_) => false,
            },
        };
        if !rolled_forward {
            return None;
        }
        let cleared = self.len();
        self.day = Some(year_day);
        self.suspended.clear();
        Some(cleared)
    }

    pub fn is_suspended(&self, schedule: &str, target: TargetKey) -> bool {
        self.suspended
            .get(schedule)
            .is_some_and(|targets| targets.contains_key(&target))
    }

    pub fn suspend(&mut self, schedule: &str, target: TargetKey, at_minutes: u16, cause: Causes) -> bool {
        let targets = self.suspended.entry(schedule.to_string()).or_default();
        let started = !targets.contains_key(&target);
        let fresh = Flag { since: at_minutes, causes: Causes::default(), by_word: Causes::default() };
        targets.entry(target).or_insert(fresh).causes.join(cause);
        started
    }

    pub fn hold_by_word(&mut self, schedule: &str, target: TargetKey, at_minutes: u16, word: Causes) -> bool {
        let started = self.suspend(schedule, target, at_minutes, word);
        if let Some(flag) = self.suspended.get_mut(schedule).and_then(|targets| targets.get_mut(&target)) {
            flag.by_word.join(word);
        }
        started
    }

    pub(crate) fn held_by_word(&self, schedule: &str) -> Vec<(u8, Causes)> {
        let targets = self.suspended.get(schedule).into_iter().flatten();
        targets.map(|(target, flag)| (target.adapter_id, flag.by_word)).collect()
    }

    pub fn clear_schedule(&mut self, schedule: &str) -> usize {
        self.suspended
            .remove(schedule)
            .map_or(0, |targets| targets.len())
    }

    pub fn resume(&mut self, adapter_id: u8, removal: Causes) -> usize {
        let mut lifted = 0;
        for targets in self.suspended.values_mut() {
            targets.retain(|target, flag| {
                if target.adapter_id != adapter_id {
                    return true;
                }
                flag.causes = flag.causes.without(removal);
                flag.by_word = flag.by_word.without(removal);
                let holds = !flag.causes.is_empty();
                lifted += usize::from(!holds);
                holds
            });
        }
        self.suspended.retain(|_, targets| !targets.is_empty());
        lifted
    }

    pub fn suspended_targets(&self, schedule: &str) -> Vec<SuspendedTarget> {
        let Some(targets) = self.suspended.get(schedule) else {
            return Vec::new();
        };
        let mut rows: Vec<SuspendedTarget> = targets
            .iter()
            .map(|(target, flag)| SuspendedTarget {
                target: *target,
                since_local_minutes: flag.since,
            })
            .collect();
        insertion_sort_by(&mut rows, |a, b| sort_key(&a.target) > sort_key(&b.target));
        rows
    }

    pub fn len(&self) -> usize {
        self.suspended.values().map(HashMap::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn sort_key(target: &TargetKey) -> (u8, u8, u8) {
    let scope_rank = match target.scope {
        HclTargetScope::Broadcast => 0,
        HclTargetScope::Group => 1,
    };
    (target.adapter_id, scope_rank, target.group_id)
}

pub fn commit_causes(
    read_port: &dyn GroupReadPort,
    commit: &RuntimeCommit,
    target: TargetKey,
    driven: SetpointDimensions,
) -> Option<Causes> {
    if !commit.overrides() || !commit.states.intersects(driven) || commit.adapter_id != target.adapter_id {
        return None;
    }
    if commit.virtual_lamps.is_empty() {
        return (target.scope == HclTargetScope::Broadcast).then(Causes::broadcast);
    }
    let hit = lamps_in_target(read_port, commit.lamps_that_suspend(driven), target);
    (!hit.is_empty()).then(|| Causes::of_lamps(hit))
}

pub fn hold_covers_target(
    read_port: &dyn GroupReadPort,
    adapter_id: u8,
    held: HclOverrideTarget,
    target: TargetKey,
) -> bool {
    if adapter_id != target.adapter_id {
        return false;
    }
    match held {
        HclOverrideTarget::Broadcast => true,
        HclOverrideTarget::Group { group_id } => {
            group_covers_target(read_port, adapter_id, group_id, target)
        }
        HclOverrideTarget::VirtualLamp { virtual_lamp_id } => {
            !lamps_in_target(read_port, IdSet::one(virtual_lamp_id), target).is_empty()
        }
    }
}

pub fn resume_removal(
    read_port: &dyn GroupReadPort,
    adapter_id: u8,
    resumed: HclOverrideTarget,
) -> Causes {
    match resumed {
        HclOverrideTarget::Broadcast => Causes { lamps: u64::MAX, groups: u16::MAX, broadcast: true },
        HclOverrideTarget::Group { group_id } => Causes {
            lamps: member_lamps(read_port, adapter_id, group_id),
            ..Causes::group(group_id)
        },
        HclOverrideTarget::VirtualLamp { virtual_lamp_id } => Causes {
            lamps: lamp_bit(virtual_lamp_id),
            ..Causes::default()
        },
    }
}

pub(crate) fn member_lamps(read_port: &dyn GroupReadPort, adapter_id: u8, group_id: u8) -> u64 {
    read_port.applied_group_member_mask(adapter_id, group_id).unwrap_or(0)
}

fn group_covers_target(
    read_port: &dyn GroupReadPort,
    adapter_id: u8,
    group_id: u8,
    target: TargetKey,
) -> bool {
    let members_groups = groups_of_members(read_port, adapter_id, group_id);
    match target.scope {
        HclTargetScope::Broadcast => members_groups != 0,
        HclTargetScope::Group => {
            target.group_id == group_id
                || (target.group_id < GROUP_COUNT && members_groups & (1u16 << target.group_id) != 0)
        }
    }
}

fn groups_of_members(read_port: &dyn GroupReadPort, adapter_id: u8, group_id: u8) -> u16 {
    if group_id >= GROUP_COUNT {
        return 0;
    }
    let Some(snapshot) = read_port.group_apply_snapshot(adapter_id) else {
        return 0;
    };
    snapshot
        .rows
        .iter()
        .filter(|row| row.applied_groups_mask & (1u16 << group_id) != 0)
        .fold(0, |groups, row| groups | row.applied_groups_mask)
}

fn lamps_in_target(read_port: &dyn GroupReadPort, lamps: IdSet, target: TargetKey) -> IdSet {
    match target.scope {
        HclTargetScope::Broadcast => lamps,
        HclTargetScope::Group => {
            IdSet::from_mask(lamps.mask() & member_lamps(read_port, target.adapter_id, target.group_id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::{ColorMode, ColorValue, HclTargetScope, LightSetpoint, PowerState};
    use dali2rust_domain::registry::{
        AdapterReadPort, AdapterView, GroupApplyRowView, GroupApplySnapshot,
        GroupMembershipMatrixView, GroupView,
    };

    struct MembershipStub {
        rows: Vec<GroupApplyRowView>,
    }

    impl MembershipStub {
        fn with_lamp_in_groups(virtual_lamp_id: u8, groups: &[u8]) -> Self {
            Self { rows: Vec::new() }.and_lamp_in_groups(virtual_lamp_id, groups)
        }

        fn and_lamp_in_groups(mut self, virtual_lamp_id: u8, groups: &[u8]) -> Self {
            let applied = groups.iter().fold(0u16, |mask, group| mask | (1u16 << group));
            self.rows.push(GroupApplyRowView {
                virtual_lamp_id,
                desired_groups_mask: applied,
                applied_groups_mask: applied,
                binding_short: Some(virtual_lamp_id),
            });
            self
        }
    }

    impl AdapterReadPort for MembershipStub {
        fn adapter_count(&self) -> u8 {
            1
        }
        fn adapter_view(&self, _adapter_id: u8) -> Option<AdapterView> {
            None
        }
        fn list_adapter_views(&self) -> Vec<AdapterView> {
            Vec::new()
        }
    }

    impl GroupReadPort for MembershipStub {
        fn group_view(&self, _adapter_id: u8, _group_id: u8) -> Option<GroupView> {
            None
        }
        fn list_group_views(&self, _adapter_id: u8) -> Vec<GroupView> {
            Vec::new()
        }
        fn group_membership_matrix_view(&self, _adapter_id: u8) -> Option<GroupMembershipMatrixView> {
            None
        }
        fn group_apply_snapshot(&self, adapter_id: u8) -> Option<GroupApplySnapshot> {
            Some(GroupApplySnapshot {
                adapter_id,
                rows: self.rows.clone(),
            })
        }
    }

    fn group_target(group_id: u8) -> TargetKey {
        TargetKey {
            adapter_id: 0,
            scope: HclTargetScope::Group,
            group_id,
        }
    }

    fn broadcast_target() -> TargetKey {
        TargetKey {
            adapter_id: 0,
            scope: HclTargetScope::Broadcast,
            group_id: 0,
        }
    }

    fn commit(source: RuntimeSource, lamp: Option<u8>) -> RuntimeCommit {
        RuntimeCommit {
            adapter_id: 0,
            virtual_lamps: IdSet::from(lamp),
            value_source: Some(source),
            states: SetpointDimensions {
                level: true,
                color: false,
            },
            holds_hcl: true,
            in_rooms: IdSet::default(),
        }
    }

    fn drives_level() -> SetpointDimensions {
        SetpointDimensions {
            level: true,
            color: false,
        }
    }

    fn foreign_commit(setpoint: LightSetpoint) -> RuntimeCommit {
        RuntimeCommit {
            adapter_id: 0,
            virtual_lamps: IdSet::one(1),
            value_source: Some(RuntimeSource::Api),
            states: setpoint.dimensions(),
            holds_hcl: true,
            in_rooms: IdSet::default(),
        }
    }

    fn commit_hits_target(
        read_port: &dyn GroupReadPort,
        commit: &RuntimeCommit,
        target: TargetKey,
        driven: SetpointDimensions,
    ) -> bool {
        commit_causes(read_port, commit, target, driven).is_some()
    }

    #[test]
    fn a_commit_of_many_lamps_holds_each_group_for_its_own_members_only() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]).and_lamp_in_groups(2, &[4]);
        let both = RuntimeCommit { virtual_lamps: [1, 2, 5].into_iter().collect(), ..commit(RuntimeSource::Api, None) };
        let held_by = |target| commit_causes(&stub, &both, target, drives_level());
        assert_eq!(held_by(group_target(3)), Some(Causes::of_lamps(IdSet::one(1))));
        assert_eq!(held_by(group_target(4)), Some(Causes::of_lamps(IdSet::one(2))));
        assert_eq!(held_by(group_target(5)), None, "no lamp of the commit is a member");
        assert_eq!(held_by(broadcast_target()), Some(Causes::of_lamps(both.virtual_lamps)));
    }

    fn drives_color() -> SetpointDimensions {
        SetpointDimensions {
            level: false,
            color: true,
        }
    }

    fn point(level_mode: HclLevelMode, level: Option<u8>, kelvin: Option<u16>) -> HclSchedulePointRow {
        HclSchedulePointRow {
            time_ref: dali2rust_contracts::msg::HclTimeRef::Absolute,
            offset_minutes: 0,
            level_mode,
            level,
            color_temperature_kelvin: kelvin,
        }
    }

    #[test]
    fn the_schedules_own_commits_never_override_it() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::Hcl, Some(1)),
            group_target(3),
            drives_level()
        ));
    }

    #[test]
    fn a_neighbour_s_hcl_tick_is_no_manual_intervention_here() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::ClusterHcl, Some(1)),
            group_target(3),
            drives_level()
        ));
    }

    #[test]
    fn a_manual_commit_on_a_member_lamp_hits_the_group() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        for source in [
            RuntimeSource::Api,
            RuntimeSource::Mqtt,
            RuntimeSource::Sniffer,
            RuntimeSource::Cluster,
        ] {
            assert!(
                commit_hits_target(&stub, &commit(source, Some(1)), group_target(3), drives_level()),
                "{source:?} must suspend the schedule"
            );
        }
    }

    #[test]
    fn a_commit_that_does_not_hold_leaves_the_schedule_running() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let spared = RuntimeCommit {
            holds_hcl: false,
            ..commit(RuntimeSource::Rules, Some(1))
        };
        assert!(
            !commit_hits_target(&stub, &spared, group_target(3), drives_level()),
            "a rule that said hold_hcl false moved the lamp without overriding the schedule"
        );
        assert!(
            commit_hits_target(&stub, &commit(RuntimeSource::Rules, Some(1)), group_target(3), drives_level()),
            "the same rule commit that holds does stand the schedule down"
        );
    }

    #[test]
    fn a_level_command_leaves_a_colour_only_schedule_running() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let dimmed = foreign_commit(LightSetpoint::from_level(200, None));
        assert!(
            !commit_hits_target(&stub, &dimmed, group_target(3), drives_color()),
            "a curve that only shifts colour owns no brightness to be overridden"
        );
        assert!(
            commit_hits_target(&stub, &dimmed, group_target(3), drives_level()),
            "the same command against a curve that does drive the level still stands it down"
        );
    }

    #[test]
    fn a_colour_command_stands_down_a_colour_only_schedule() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let recoloured = foreign_commit(LightSetpoint {
            power: PowerState::Unknown,
            level: None,
            color: Some(ColorValue {
                mode: ColorMode::Cct,
                color_temperature_kelvin: 3000,
                ..ColorValue::default()
            }),
        });
        assert!(commit_hits_target(
            &stub,
            &recoloured,
            group_target(3),
            drives_color()
        ));
        assert!(
            !commit_hits_target(&stub, &recoloured, group_target(3), drives_level()),
            "somebody else's colour is not a claim on the brightness"
        );
    }

    #[test]
    fn a_commit_that_states_nothing_overrides_nothing() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let silent = foreign_commit(LightSetpoint::default());
        for driven in [drives_level(), drives_color()] {
            assert!(!commit_hits_target(&stub, &silent, group_target(3), driven));
        }
    }

    #[test]
    fn a_schedule_drives_every_dimension_any_of_its_points_names() {
        let colour_only = [point(HclLevelMode::None, None, Some(4000))];
        assert_eq!(
            driven_dimensions(&colour_only),
            SetpointDimensions {
                level: false,
                color: true
            }
        );
        let mixed = [
            point(HclLevelMode::Absolute, Some(80), None),
            point(HclLevelMode::None, None, Some(4000)),
        ];
        assert_eq!(
            driven_dimensions(&mixed),
            SetpointDimensions {
                level: true,
                color: true
            }
        );
        let recall = [point(HclLevelMode::LastActive, None, None)];
        assert_eq!(
            driven_dimensions(&recall),
            SetpointDimensions {
                level: true,
                color: false
            }
        );
        assert_eq!(
            driven_dimensions(&[point(HclLevelMode::None, None, None)]),
            SetpointDimensions::default(),
            "a point that says nothing drives nothing"
        );
    }

    #[test]
    fn a_poller_readback_never_overrides_the_schedule() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(
            !commit_hits_target(&stub, &commit(RuntimeSource::Poller, Some(1)), group_target(3), drives_level()),
            "a background read reports the schedule's own level back at it"
        );
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::Poller, Some(1)),
            broadcast_target(),
            drives_level()
        ));
    }

    #[test]
    fn an_on_demand_readback_never_overrides_the_schedule() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(
            !commit_hits_target(&stub, &commit(RuntimeSource::Readback, Some(1)), group_target(3), drives_level()),
            "an operator's attribute read reports the gear, it does not drive it"
        );
        assert!(
            commit_hits_target(&stub, &commit(RuntimeSource::Api, Some(1)), group_target(3), drives_level()),
            "an operator's WRITE still stands the schedule down"
        );
    }

    #[test]
    fn a_lamp_with_no_row_and_a_group_beyond_the_mask_are_both_simply_not_members() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::Api, Some(2)),
            group_target(3),
            drives_level()
        ));
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::Api, Some(1)),
            group_target(GROUP_COUNT),
            drives_level()
        ));
    }

    #[test]
    fn a_commit_on_a_lamp_outside_the_group_leaves_the_schedule_running() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        assert!(!commit_hits_target(
            &stub,
            &commit(RuntimeSource::Api, Some(1)),
            group_target(5),
            drives_level()
        ));
    }

    #[test]
    fn broadcast_targets_take_any_foreign_commit_on_their_adapter() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[]);
        assert!(commit_hits_target(
            &stub,
            &commit(RuntimeSource::Api, Some(1)),
            broadcast_target(),
            drives_level()
        ));
        let other_adapter = RuntimeCommit {
            adapter_id: 1,
            ..commit(RuntimeSource::Api, Some(1))
        };
        assert!(!commit_hits_target(
            &stub,
            &other_adapter,
            broadcast_target(),
            drives_level()
        ));
    }

    #[test]
    fn a_group_without_members_covers_itself_and_not_the_broadcast_key_that_shares_its_id() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let group_zero = HclOverrideTarget::Group { group_id: 0 };
        assert!(hold_covers_target(&stub, 0, group_zero, group_target(0)));
        assert!(
            !hold_covers_target(&stub, 0, group_zero, broadcast_target()),
            "a broadcast key carries group id 0 too; the scope tells them apart"
        );
        assert!(!hold_covers_target(&stub, 0, group_zero, group_target(3)));
        assert!(!hold_covers_target(&stub, 1, group_zero, group_target(0)), "another adapter");
    }

    #[test]
    fn a_group_hold_covers_what_a_commit_on_any_member_would() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3, 5]).and_lamp_in_groups(2, &[6]);
        let group_three = HclOverrideTarget::Group { group_id: 3 };
        for target in [group_target(3), group_target(5), group_target(6), broadcast_target()] {
            let member_commit = commit(RuntimeSource::Api, Some(1));
            assert_eq!(
                hold_covers_target(&stub, 0, group_three, target),
                commit_hits_target(&stub, &member_commit, target, drives_level()),
                "{target:?}"
            );
        }
        assert!(hold_covers_target(&stub, 0, group_three, broadcast_target()));
        assert!(hold_covers_target(&stub, 0, group_three, group_target(5)), "a shared member");
        assert!(!hold_covers_target(&stub, 0, group_three, group_target(6)));
        assert!(!hold_covers_target(&stub, 1, group_three, broadcast_target()), "another adapter");
    }

    #[test]
    fn a_broadcast_hold_covers_every_target_on_its_adapter() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[0]);
        for target in [broadcast_target(), group_target(0), group_target(9)] {
            assert!(hold_covers_target(&stub, 0, HclOverrideTarget::Broadcast, target), "{target:?}");
        }
        assert!(!hold_covers_target(&stub, 1, HclOverrideTarget::Broadcast, group_target(0)));
    }

    fn causes_of(stub: &MembershipStub, commit: &RuntimeCommit, target: TargetKey) -> Causes {
        commit_causes(stub, commit, target, drives_level()).expect("the commit reaches the target")
    }

    fn held(ledger: &mut OverrideLedger, target: TargetKey, cause: Causes) {
        ledger.suspend("morning", target, 600, cause);
    }

    #[test]
    fn a_resume_takes_away_only_the_causes_that_lie_inside_its_target() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3, 4]).and_lamp_in_groups(2, &[3]);
        let group = |group_id| HclOverrideTarget::Group { group_id };
        let mut ledger = OverrideLedger::new();
        held(&mut ledger, broadcast_target(), Causes::of_hold(group(3)));
        held(&mut ledger, broadcast_target(), causes_of(&stub, &commit(RuntimeSource::Api, Some(5)), broadcast_target()));

        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, group(3))), 0, "lamp 5 still holds it");
        let lamp_five = HclOverrideTarget::VirtualLamp { virtual_lamp_id: 5 };
        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, lamp_five)), 1, "no cause is left");
    }

    #[test]
    fn a_group_resume_takes_the_commits_of_its_lamps_and_nothing_else() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3, 4]).and_lamp_in_groups(2, &[3]);
        let mut ledger = OverrideLedger::new();
        held(&mut ledger, group_target(3), causes_of(&stub, &commit(RuntimeSource::Api, Some(1)), group_target(3)));
        held(&mut ledger, group_target(4), Causes::of_hold(HclOverrideTarget::Broadcast));

        let room = HclOverrideTarget::Group { group_id: 4 };
        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, room)), 1, "lamp 1 is in the room");
        assert!(ledger.is_suspended("morning", group_target(4)), "a broadcast hold waits for a broadcast resume");
        assert_eq!(ledger.resume(1, resume_removal(&stub, 1, HclOverrideTarget::Broadcast)), 0, "another adapter");
        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, HclOverrideTarget::Broadcast)), 1);
    }

    #[test]
    fn a_commit_without_a_lamp_is_a_broadcast_cause() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let mut ledger = OverrideLedger::new();
        held(&mut ledger, broadcast_target(), causes_of(&stub, &commit(RuntimeSource::Api, None), broadcast_target()));
        let group_three = HclOverrideTarget::Group { group_id: 3 };
        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, group_three)), 0);
        assert_eq!(ledger.resume(0, resume_removal(&stub, 0, HclOverrideTarget::Broadcast)), 1);
    }

    #[test]
    fn a_lamp_hold_covers_exactly_what_a_commit_on_that_lamp_would() {
        let stub = MembershipStub::with_lamp_in_groups(1, &[3]);
        let lamp = HclOverrideTarget::VirtualLamp { virtual_lamp_id: 1 };
        for target in [group_target(3), group_target(5), broadcast_target()] {
            let commit = commit(RuntimeSource::Api, Some(1));
            assert_eq!(
                hold_covers_target(&stub, 0, lamp, target),
                commit_hits_target(&stub, &commit, target, drives_level()),
                "{target:?}"
            );
        }
        assert!(hold_covers_target(&stub, 0, lamp, group_target(3)));
        assert!(!hold_covers_target(&stub, 0, lamp, group_target(5)));
        assert!(!hold_covers_target(&stub, 1, lamp, broadcast_target()), "another adapter");
    }

    #[test]
    fn a_flag_lasts_until_the_local_date_changes() {
        let mut ledger = OverrideLedger::new();
        let schedule = "morning";
        ledger.roll_over_to(172);
        assert!(ledger.suspend(schedule, group_target(3), 861, Causes::broadcast()));
        assert!(
            !ledger.suspend(schedule, group_target(3), 900, Causes::broadcast()),
            "already flagged"
        );
        assert!(ledger.is_suspended(schedule, group_target(3)));

        assert_eq!(
            ledger.roll_over_to(172),
            None,
            "the same day changes nothing"
        );
        assert!(ledger.is_suspended(schedule, group_target(3)));

        assert_eq!(
            ledger.roll_over_to(173),
            Some(1),
            "midnight clears the ledger"
        );
        assert!(!ledger.is_suspended(schedule, group_target(3)));
    }

    #[test]
    fn a_backwards_clock_correction_does_not_wipe_the_ledger() {
        let mut ledger = OverrideLedger::new();
        let _ = ledger.roll_over_to(172);
        ledger.suspend("morning", group_target(3), 861, Causes::broadcast());
        assert_eq!(ledger.roll_over_to(171), None);
        assert!(
            ledger.is_suspended("morning", group_target(3)),
            "yesterday again is not a new day"
        );
        assert_eq!(ledger.roll_over_to(173), Some(1));
        assert!(
            !ledger.is_suspended("morning", group_target(3)),
            "the next forward midnight still clears"
        );
    }

    #[test]
    fn the_year_wrap_is_a_forward_roll() {
        let mut ledger = OverrideLedger::new();
        let _ = ledger.roll_over_to(365);
        ledger.suspend("nye", group_target(3), 1420, Causes::broadcast());
        assert_eq!(ledger.roll_over_to(0), Some(1));
        assert!(!ledger.is_suspended("nye", group_target(3)));
    }

    #[test]
    fn overriding_one_target_leaves_the_schedules_other_targets_running() {
        let mut ledger = OverrideLedger::new();
        let schedule = "morning";
        ledger.suspend(schedule, group_target(3), 861, Causes::broadcast());
        assert!(!ledger.is_suspended(schedule, group_target(5)));
        assert!(!ledger.is_suspended("evening", group_target(3)));
    }

    #[test]
    fn a_repeat_commit_keeps_the_time_the_override_started() {
        let mut ledger = OverrideLedger::new();
        ledger.suspend("morning", group_target(3), 861, Causes::broadcast());
        ledger.suspend("morning", group_target(3), 1020, Causes::broadcast());
        assert_eq!(
            ledger.suspended_targets("morning")[0].since_local_minutes,
            861
        );
    }

    #[test]
    fn a_reset_lifts_one_schedule_and_reports_what_it_held() {
        let mut ledger = OverrideLedger::new();
        ledger.suspend("morning", group_target(3), 861, Causes::broadcast());
        ledger.suspend("morning", broadcast_target(), 870, Causes::broadcast());
        ledger.suspend("evening", group_target(3), 880, Causes::broadcast());

        assert_eq!(ledger.clear_schedule("morning"), 2);
        assert!(ledger.suspended_targets("morning").is_empty());
        assert!(
            ledger.is_suspended("evening", group_target(3)),
            "a reset is per schedule"
        );
        assert_eq!(ledger.clear_schedule("morning"), 0, "nothing left to lift");
    }

    #[test]
    fn suspended_targets_report_in_a_stable_order() {
        let mut ledger = OverrideLedger::new();
        ledger.suspend("morning", group_target(9), 900, Causes::broadcast());
        ledger.suspend("morning", group_target(3), 861, Causes::broadcast());
        ledger.suspend("morning", broadcast_target(), 870, Causes::broadcast());
        let rows = ledger.suspended_targets("morning");
        let groups: Vec<u8> = rows.iter().map(|row| row.target.group_id).collect();
        assert_eq!(groups, vec![0, 3, 9], "broadcast first, then groups by id");
    }
}
