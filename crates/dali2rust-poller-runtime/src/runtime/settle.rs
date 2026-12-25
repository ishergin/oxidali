use dali2rust_contracts::msg::{
    DaliLevelTransitionAppliedEvent, DaliObservedFrameEvent, DaliStopFadeAppliedEvent, DaliTargetScope,
    DaliTargetStateAppliedEvent, LevelTransition, ObservedKind, PowerState,
};
use dali2rust_domain::registry::PollTargetView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftUnknown {
    OnEveryGear,
    WithoutALastActiveLevel,
    WithoutLevelLimits,
}

impl LeftUnknown {
    // IEC 62386-102 §9.7.2, §9.8.2, §11.3.3, §11.3.4, §11.3.12
    const fn by(transition: LevelTransition) -> Option<Self> {
        match transition {
            LevelTransition::Up | LevelTransition::Down => Some(Self::OnEveryGear),
            LevelTransition::GoToLastActiveLevel => Some(Self::WithoutALastActiveLevel),
            LevelTransition::RecallMaxLevel
            | LevelTransition::RecallMinLevel
            | LevelTransition::StepUp
            | LevelTransition::StepDown
            | LevelTransition::StepDownAndOff
            | LevelTransition::OnAndStepUp => Some(Self::WithoutLevelLimits),
        }
    }

    fn on(self, gear: &PollTargetView) -> bool {
        match self {
            Self::OnEveryGear => true,
            Self::WithoutALastActiveLevel => !gear.last_active_level_known,
            Self::WithoutLevelLimits => !gear.level_limits_known,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct UnsettledTarget {
    pub adapter_id: u8,
    scope: DaliTargetScope,
    short_address: Option<u8>,
    group_id: Option<u8>,
    left_unknown: LeftUnknown,
}

pub(super) fn moved_by_us(body: &DaliLevelTransitionAppliedEvent) -> Option<UnsettledTarget> {
    LeftUnknown::by(body.transition).map(|left_unknown| UnsettledTarget {
        adapter_id: body.registry_adapter_id,
        scope: body.scope,
        short_address: body.short_address,
        group_id: body.group_id,
        left_unknown,
    })
}

// IEC 62386-102 §11.3.12
pub(super) fn switched_on_by_us(body: &DaliTargetStateAppliedEvent) -> Option<UnsettledTarget> {
    let recalls = body.setpoint.power == PowerState::On && body.setpoint.dapc_level().is_none();
    recalls.then_some(UnsettledTarget {
        adapter_id: body.registry_adapter_id,
        scope: body.scope,
        short_address: body.short_address,
        group_id: body.group_id,
        left_unknown: LeftUnknown::WithoutALastActiveLevel,
    })
}

// IEC 62386-102 §9.5.9
pub(super) fn stopped_by_us(body: &DaliStopFadeAppliedEvent) -> UnsettledTarget {
    UnsettledTarget {
        adapter_id: body.registry_adapter_id,
        scope: body.scope,
        short_address: body.short_address,
        group_id: body.group_id,
        left_unknown: LeftUnknown::OnEveryGear,
    }
}

pub(super) fn moved_by_a_foreign_master(body: &DaliObservedFrameEvent) -> Option<UnsettledTarget> {
    let left_unknown = match body.observed_kind {
        ObservedKind::FadeStopObserved => Some(LeftUnknown::OnEveryGear),
        ObservedKind::DimmingObserved | ObservedKind::LevelTransitionObserved => {
            body.level_transition.and_then(LeftUnknown::by)
        }
        _ => None,
    };
    left_unknown.map(|left_unknown| UnsettledTarget {
        adapter_id: body.registry_adapter_id,
        scope: body.scope,
        short_address: body.short_address,
        group_id: body.group_id,
        left_unknown,
    })
}

pub(super) fn settle_shorts(moved: &UnsettledTarget, targets: impl FnOnce() -> Vec<PollTargetView>) -> Vec<u8> {
    let names_one = matches!(moved.scope, DaliTargetScope::Short | DaliTargetScope::VirtualLamp);
    if names_one && moved.left_unknown == LeftUnknown::OnEveryGear {
        return moved.short_address.into_iter().collect();
    }
    let reached = |gear: &PollTargetView| match moved.scope {
        DaliTargetScope::Short | DaliTargetScope::VirtualLamp => moved.short_address == Some(gear.short_address),
        DaliTargetScope::Group => {
            let bit = moved.group_id.and_then(|group| 1u16.checked_shl(u32::from(group)));
            bit.is_some_and(|bit| gear.dali_groups & bit != 0)
        }
        DaliTargetScope::Broadcast => true,
        DaliTargetScope::AddressRange => false,
    };
    targets()
        .into_iter()
        .filter(|gear| reached(gear) && moved.left_unknown.on(gear))
        .map(|gear| gear.short_address)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::RuntimeSource;

    fn applied(scope: DaliTargetScope, transition: LevelTransition) -> DaliLevelTransitionAppliedEvent {
        DaliLevelTransitionAppliedEvent {
            registry_adapter_id: 0,
            scope,
            virtual_lamp_id: (scope == DaliTargetScope::VirtualLamp).then_some(1),
            short_address: matches!(scope, DaliTargetScope::Short | DaliTargetScope::VirtualLamp).then_some(5),
            group_id: (scope == DaliTargetScope::Group).then_some(3),
            transition,
            source: RuntimeSource::Rules,
            applied_at_mono_ms: 0,
            hold_hcl: true,
        }
    }

    fn settled(body: &DaliLevelTransitionAppliedEvent) -> Vec<u8> {
        moved_by_us(body).map_or_else(Vec::new, |moved| settle_shorts(&moved, installation))
    }

    fn gear(short_address: u8, dali_groups: u16) -> PollTargetView {
        PollTargetView {
            short_address,
            is_dt8: false,
            is_dt6: false,
            declares_energy: false,
            declares_diagnostics: false,
            declares_switching: false,
            dali_groups,
            last_active_level_known: short_address != 4,
            level_limits_known: short_address != 2,
        }
    }

    fn installation() -> Vec<PollTargetView> {
        vec![gear(1, 1 << 3), gear(2, 0), gear(4, (1 << 3) | 1)]
    }

    #[test]
    fn a_lamp_or_a_device_settles_the_short_its_frame_went_to() {
        for scope in [DaliTargetScope::Short, DaliTargetScope::VirtualLamp] {
            assert_eq!(settled(&applied(scope, LevelTransition::Up)), vec![5]);
        }
    }

    #[test]
    fn a_group_settles_its_members_and_broadcast_settles_every_listed_gear() {
        assert_eq!(settled(&applied(DaliTargetScope::Group, LevelTransition::Down)), vec![1, 4]);
        assert_eq!(
            settled(&applied(DaliTargetScope::Broadcast, LevelTransition::Up)),
            vec![1, 2, 4]
        );
    }

    #[test]
    fn a_transition_the_registry_computes_from_the_limits_settles_the_gear_whose_limits_nobody_read() {
        let bounded = [
            LevelTransition::RecallMaxLevel,
            LevelTransition::RecallMinLevel,
            LevelTransition::StepUp,
            LevelTransition::StepDown,
            LevelTransition::StepDownAndOff,
            LevelTransition::OnAndStepUp,
        ];
        for transition in bounded {
            assert_eq!(settled(&applied(DaliTargetScope::Broadcast, transition)), vec![2], "{transition:?}");
            assert!(settled(&applied(DaliTargetScope::Group, transition)).is_empty(), "{transition:?}");
        }
    }

    #[test]
    fn a_recall_of_the_last_active_level_settles_the_gear_whose_level_nobody_knows() {
        let recall = LevelTransition::GoToLastActiveLevel;
        assert_eq!(settled(&applied(DaliTargetScope::Broadcast, recall)), vec![4]);
        let to = |short_address| DaliLevelTransitionAppliedEvent {
            short_address: Some(short_address),
            ..applied(DaliTargetScope::Short, recall)
        };
        assert_eq!((settled(&to(4)), settled(&to(1))), (vec![4], vec![]));
    }
}
