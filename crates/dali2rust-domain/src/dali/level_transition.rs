use dali2rust_contracts::msg::LevelTransition;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LevelContext {
    pub target_level: Option<u8>,
    pub min_level: Option<u8>,
    pub max_level: Option<u8>,
    pub last_active_level: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionOutcome {
    Level(u8),
    Unchanged,
    OnAtUnknownLevel,
    Unknown,
}

#[must_use]
pub fn resolve(transition: LevelTransition, ctx: &LevelContext) -> TransitionOutcome {
    match transition {
        LevelTransition::RecallMaxLevel => absolute(ctx.max_level, ctx.target_level),
        LevelTransition::RecallMinLevel => absolute(ctx.min_level, ctx.target_level),
        LevelTransition::GoToLastActiveLevel => absolute(ctx.last_active_level, ctx.target_level),
        LevelTransition::StepUp
        | LevelTransition::StepDown
        | LevelTransition::StepDownAndOff
        | LevelTransition::OnAndStepUp => step(transition, ctx),
        LevelTransition::Up | LevelTransition::Down => dim(transition, ctx),
    }
}

fn absolute(value: Option<u8>, stored: Option<u8>) -> TransitionOutcome {
    match (value, stored) {
        (None, _) => TransitionOutcome::OnAtUnknownLevel,
        (Some(level), Some(stored)) if level == stored => TransitionOutcome::Unchanged,
        (Some(level), _) => TransitionOutcome::Level(level),
    }
}

// IEC 62386-102 §9.5.9, §11.3.5, §11.3.6, §11.3.9, §11.3.10
fn step(transition: LevelTransition, ctx: &LevelContext) -> TransitionOutcome {
    let Some(stored) = ctx.target_level else {
        return unresolved(transition);
    };
    if stored == 0 {
        return step_from_dark(transition, ctx.min_level);
    }
    let (Some(min), Some(max)) = (ctx.min_level, ctx.max_level) else {
        return unresolved(transition);
    };
    if min > max {
        return unresolved(transition);
    }
    let held = stored.clamp(min, max);
    let next = match transition {
        LevelTransition::StepDownAndOff if held == min => 0,
        LevelTransition::StepDown | LevelTransition::StepDownAndOff => held.saturating_sub(1).max(min),
        _ => held.saturating_add(1).min(max),
    };
    absolute(Some(next), Some(stored))
}

fn step_from_dark(transition: LevelTransition, min_level: Option<u8>) -> TransitionOutcome {
    match transition {
        LevelTransition::OnAndStepUp => absolute(min_level, None),
        _ => TransitionOutcome::Unchanged,
    }
}

// IEC 62386-102 §11.3.3, §11.3.4
fn dim(transition: LevelTransition, ctx: &LevelContext) -> TransitionOutcome {
    let Some(target) = ctx.target_level else {
        return TransitionOutcome::Unknown;
    };
    let at_bound = match transition {
        LevelTransition::Up => ctx.max_level.is_some_and(|max| target >= max),
        _ => ctx.min_level.is_some_and(|min| target <= min),
    };
    if target == 0 || at_bound {
        TransitionOutcome::Unchanged
    } else {
        TransitionOutcome::OnAtUnknownLevel
    }
}

// IEC 62386-102 §11.3.10
fn unresolved(transition: LevelTransition) -> TransitionOutcome {
    match transition {
        LevelTransition::OnAndStepUp => TransitionOutcome::OnAtUnknownLevel,
        _ => TransitionOutcome::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(target: u8, min: u8, max: u8) -> LevelContext {
        LevelContext {
            target_level: Some(target),
            min_level: Some(min),
            max_level: Some(max),
            last_active_level: Some(200),
        }
    }

    #[test]
    fn an_up_or_down_leaves_a_lit_gear_on_at_a_level_nobody_computed() {
        for transition in [LevelTransition::Up, LevelTransition::Down] {
            assert_eq!(resolve(transition, &ctx(100, 10, 254)), TransitionOutcome::OnAtUnknownLevel);
        }
        let unbounded = LevelContext { target_level: Some(100), ..LevelContext::default() };
        assert_eq!(resolve(LevelTransition::Up, &unbounded), TransitionOutcome::OnAtUnknownLevel);
    }

    #[test]
    fn an_up_or_down_moves_nothing_on_dark_gear_at_its_bound_or_at_an_unknown_level() {
        for transition in [LevelTransition::Up, LevelTransition::Down] {
            assert_eq!(resolve(transition, &ctx(0, 10, 254)), TransitionOutcome::Unchanged);
            let unknown = LevelContext { target_level: None, ..ctx(0, 10, 254) };
            assert_eq!(resolve(transition, &unknown), TransitionOutcome::Unknown);
        }
        assert_eq!(resolve(LevelTransition::Up, &ctx(254, 10, 254)), TransitionOutcome::Unchanged);
        assert_eq!(resolve(LevelTransition::Down, &ctx(10, 10, 254)), TransitionOutcome::Unchanged);
        assert_eq!(resolve(LevelTransition::Down, &ctx(254, 10, 254)), TransitionOutcome::OnAtUnknownLevel);
        assert_eq!(resolve(LevelTransition::Up, &ctx(10, 10, 254)), TransitionOutcome::OnAtUnknownLevel);
    }

    #[test]
    fn a_step_up_walks_one_and_holds_at_the_ceiling() {
        assert_eq!(
            resolve(LevelTransition::StepUp, &ctx(100, 10, 254)),
            TransitionOutcome::Level(101)
        );
        assert_eq!(
            resolve(LevelTransition::StepUp, &ctx(254, 10, 254)),
            TransitionOutcome::Unchanged
        );
    }

    #[test]
    fn a_step_up_from_dark_stays_dark_and_on_and_step_up_does_not() {
        assert_eq!(
            resolve(LevelTransition::StepUp, &ctx(0, 10, 254)),
            TransitionOutcome::Unchanged
        );
        assert_eq!(
            resolve(LevelTransition::OnAndStepUp, &ctx(0, 10, 254)),
            TransitionOutcome::Level(10)
        );
    }

    #[test]
    fn step_down_holds_at_min_and_step_down_and_off_switches_off() {
        assert_eq!(
            resolve(LevelTransition::StepDown, &ctx(10, 10, 254)),
            TransitionOutcome::Unchanged
        );
        assert_eq!(
            resolve(LevelTransition::StepDownAndOff, &ctx(10, 10, 254)),
            TransitionOutcome::Level(0)
        );
    }

    #[test]
    fn a_step_without_bounds_is_unknown_not_a_guess() {
        let bare = LevelContext {
            target_level: Some(100),
            ..LevelContext::default()
        };
        for verb in [
            LevelTransition::StepUp,
            LevelTransition::StepDown,
            LevelTransition::StepDownAndOff,
        ] {
            assert_eq!(resolve(verb, &bare), TransitionOutcome::Unknown, "{verb:?}");
        }
        assert_eq!(
            resolve(LevelTransition::OnAndStepUp, &bare),
            TransitionOutcome::OnAtUnknownLevel,
            "ON AND STEP UP lights the gear whatever its bounds"
        );
    }

    #[test]
    fn an_absolute_verb_whose_level_is_unread_still_lights_the_gear() {
        for verb in [
            LevelTransition::RecallMaxLevel,
            LevelTransition::RecallMinLevel,
            LevelTransition::GoToLastActiveLevel,
        ] {
            assert_eq!(
                resolve(verb, &LevelContext::default()),
                TransitionOutcome::OnAtUnknownLevel,
                "{verb:?}"
            );
        }
    }

    #[test]
    fn the_absolute_verbs_read_one_attribute_each() {
        assert_eq!(
            resolve(LevelTransition::RecallMaxLevel, &ctx(100, 10, 254)),
            TransitionOutcome::Level(254)
        );
        assert_eq!(
            resolve(LevelTransition::RecallMinLevel, &ctx(10, 10, 254)),
            TransitionOutcome::Unchanged
        );
        assert_eq!(
            resolve(LevelTransition::GoToLastActiveLevel, &ctx(100, 10, 254)),
            TransitionOutcome::Level(200)
        );
        let never_lit = LevelContext {
            target_level: Some(0),
            ..LevelContext::default()
        };
        assert_eq!(
            resolve(LevelTransition::GoToLastActiveLevel, &never_lit),
            TransitionOutcome::OnAtUnknownLevel,
            "a gear never seen lit has no level to name, yet it is lit"
        );
    }

    #[test]
    fn a_step_from_dark_moves_nothing_even_when_the_bounds_are_unread() {
        let dark = LevelContext { target_level: Some(0), ..LevelContext::default() };
        for verb in [LevelTransition::StepUp, LevelTransition::StepDown, LevelTransition::StepDownAndOff] {
            assert_eq!(resolve(verb, &dark), TransitionOutcome::Unchanged, "{verb:?}");
        }
        assert_eq!(resolve(LevelTransition::OnAndStepUp, &dark), TransitionOutcome::OnAtUnknownLevel);
    }

    #[test]
    fn a_step_counts_from_the_level_the_gear_holds_not_from_the_one_it_was_asked() {
        for (verb, asked, expected) in [
            (LevelTransition::StepUp, 10, TransitionOutcome::Level(86)),
            (LevelTransition::OnAndStepUp, 10, TransitionOutcome::Level(86)),
            (LevelTransition::StepDown, 10, TransitionOutcome::Level(85)),
            (LevelTransition::StepDownAndOff, 10, TransitionOutcome::Level(0)),
            (LevelTransition::StepUp, 254, TransitionOutcome::Level(200)),
            (LevelTransition::StepDown, 254, TransitionOutcome::Level(199)),
            (LevelTransition::StepDownAndOff, 254, TransitionOutcome::Level(199)),
        ] {
            assert_eq!(resolve(verb, &ctx(asked, 85, 200)), expected, "{verb:?} after {asked}");
        }
    }

    #[test]
    fn a_step_between_bounds_that_contradict_each_other_is_unknown() {
        assert_eq!(resolve(LevelTransition::StepUp, &ctx(100, 200, 85)), TransitionOutcome::Unknown);
    }
}
