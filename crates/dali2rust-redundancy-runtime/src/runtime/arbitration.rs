use dali2rust_domain::registry::RedundancySettingsView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionReason {
    PeerSilent = 0,
    PeerAnswered = 1,
    Manual = 2,
    Handover = 3,
    Boot = 4,
}

impl TransitionReason {
    #[must_use]
    pub fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArbitrationState {
    Disabled,
    Listening { until_ms: u32 },
    Passive { missed: u8, first_miss_ms: u32 },
    Active,
}

impl ArbitrationState {
    pub const PASSIVE: Self = Self::Passive { missed: 0, first_miss_ms: 0 };

    #[must_use]
    pub const fn missed(self) -> u8 {
        match self {
            Self::Passive { missed, .. } => missed,
            _ => 0,
        }
    }
}

pub const MISS_STREAK_WINDOW_INTERVALS: u32 = 2;

pub const ROLE_SHOWS_WITHIN_MS: u32 = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AskedRole {
    active: bool,
    asked_ms: u32,
    before: ArbitrationState,
}

impl AskedRole {
    #[must_use]
    pub const fn at(now_ms: u32, active: bool, before: ArbitrationState) -> Self {
        Self { active, asked_ms: now_ms, before }
    }

    #[must_use]
    pub const fn is_shown(self, application_active: bool) -> bool {
        application_active == self.active
    }

    #[must_use]
    pub const fn stands(self, now_ms: u32, application_active: bool) -> bool {
        !self.is_shown(application_active) && now_ms.wrapping_sub(self.asked_ms) < ROLE_SHOWS_WITHIN_MS
    }

    pub fn hears(&mut self, verdict: Option<bool>) {
        if verdict == Some(true) && self.before != ArbitrationState::Active {
            self.before = ArbitrationState::PASSIVE;
        }
    }

    #[must_use]
    pub const fn taken_back(self, now_ms: u32) -> ArbitrationState {
        match self.before {
            ArbitrationState::Passive { missed: missed @ 1.., first_miss_ms } => {
                let stood_ms = now_ms.wrapping_sub(self.asked_ms);
                ArbitrationState::Passive { missed, first_miss_ms: first_miss_ms.wrapping_add(stood_ms) }
            }
            before => before,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArbitrationAction {
    Idle,
    Probe,
    Claim(TransitionReason),
    StandDown(TransitionReason),
}

impl ArbitrationAction {
    #[must_use]
    pub const fn asks_for_a_role(self) -> bool {
        matches!(self, Self::Claim(_) | Self::StandDown(_))
    }
}

#[must_use]
pub fn arbitration_step(
    state: ArbitrationState,
    now_ms: u32,
    settings: RedundancySettingsView,
    application_active: bool,
    verdict: Option<bool>,
) -> (ArbitrationState, ArbitrationAction) {
    if !settings.enabled {
        return (ArbitrationState::Disabled, ArbitrationAction::Idle);
    }
    match state {
        ArbitrationState::Disabled => listening_turn(
            now_ms.wrapping_add(settings.boot_listen_ms),
            now_ms,
            settings,
            application_active,
        ),
        ArbitrationState::Listening { until_ms } => {
            listening_turn(until_ms, now_ms, settings, application_active)
        }
        ArbitrationState::Passive { missed, first_miss_ms } => {
            passive_turn((missed, first_miss_ms), now_ms, settings, application_active, verdict)
        }
        ArbitrationState::Active => active_turn(settings, application_active, verdict),
    }
}

fn listening_turn(
    until_ms: u32,
    now_ms: u32,
    settings: RedundancySettingsView,
    application_active: bool,
) -> (ArbitrationState, ArbitrationAction) {
    if (until_ms.wrapping_sub(now_ms) as i32) > 0 {
        return (ArbitrationState::Listening { until_ms }, ArbitrationAction::Idle);
    }
    // IEC 62386-103 §9.9.1
    if application_active {
        return (ArbitrationState::Active, ArbitrationAction::Idle);
    }
    if settings.standby_role {
        return (ArbitrationState::PASSIVE, ArbitrationAction::Probe);
    }
    (ArbitrationState::PASSIVE, ArbitrationAction::Idle)
}

fn passive_turn(
    (missed, first_miss_ms): (u8, u32),
    now_ms: u32,
    settings: RedundancySettingsView,
    application_active: bool,
    verdict: Option<bool>,
) -> (ArbitrationState, ArbitrationAction) {
    if application_active {
        return (ArbitrationState::Active, ArbitrationAction::Idle);
    }
    let unchanged = ArbitrationState::Passive { missed, first_miss_ms };
    if !settings.standby_role {
        // DiiA 351 §5
        return (unchanged, ArbitrationAction::Idle);
    }
    match verdict {
        Some(true) => (ArbitrationState::PASSIVE, ArbitrationAction::Probe),
        Some(false) => count_miss((missed, first_miss_ms), now_ms, settings),
        None => (unchanged, ArbitrationAction::Probe),
    }
}

fn count_miss(
    (missed, first_miss_ms): (u8, u32),
    now_ms: u32,
    settings: RedundancySettingsView,
) -> (ArbitrationState, ArbitrationAction) {
    let threshold = settings.takeover_after_missed.max(1);
    let window_ms = u32::from(threshold)
        .saturating_mul(settings.probe_interval_ms)
        .saturating_mul(MISS_STREAK_WINDOW_INTERVALS);
    let stale = missed == 0 || now_ms.wrapping_sub(first_miss_ms) > window_ms;
    let (missed, first_miss_ms) = if stale {
        (1, now_ms)
    } else {
        (missed.saturating_add(1), first_miss_ms)
    };
    if missed >= threshold {
        return (ArbitrationState::Active, ArbitrationAction::Claim(TransitionReason::PeerSilent));
    }
    (ArbitrationState::Passive { missed, first_miss_ms }, ArbitrationAction::Probe)
}

fn active_turn(
    settings: RedundancySettingsView,
    application_active: bool,
    verdict: Option<bool>,
) -> (ArbitrationState, ArbitrationAction) {
    if !application_active {
        return (ArbitrationState::PASSIVE, ArbitrationAction::Idle);
    }
    if !settings.standby_role {
        return (ArbitrationState::Active, ArbitrationAction::Idle);
    }
    // DiiA 351 §7
    match verdict {
        Some(true) => (
            ArbitrationState::PASSIVE,
            ArbitrationAction::StandDown(TransitionReason::PeerAnswered),
        ),
        _ => (ArbitrationState::Active, ArbitrationAction::Probe),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(enabled: bool, standby: bool) -> RedundancySettingsView {
        RedundancySettingsView {
            enabled,
            standby_role: standby,
            probe_interval_ms: 400,
            takeover_after_missed: 2,
            boot_listen_ms: 2_000,
            peer_device_short_address: None,
            peer_url: String::new(),
        }
    }

    fn step(
        state: ArbitrationState,
        now: u32,
        standby: bool,
        active: bool,
        verdict: Option<bool>,
    ) -> (ArbitrationState, ArbitrationAction) {
        arbitration_step(state, now, settings(true, standby), active, verdict)
    }

    #[test]
    fn switched_off_it_neither_probes_nor_claims() {
        let (s, a) = arbitration_step(
            ArbitrationState::Active,
            1_000,
            settings(false, true),
            true,
            Some(false),
        );
        assert_eq!(s, ArbitrationState::Disabled);
        assert_eq!(a, ArbitrationAction::Idle);
    }

    #[test]
    fn a_booting_standby_listens_before_it_probes() {
        let (s, a) = step(ArbitrationState::Disabled, 1_000, true, false, None);
        assert_eq!(s, ArbitrationState::Listening { until_ms: 3_000 });
        assert_eq!(a, ArbitrationAction::Idle);
        let (s, a) = step(s, 2_999, true, false, None);
        assert_eq!(a, ArbitrationAction::Idle);
        let (s, a) = step(s, 3_000, true, false, None);
        assert_eq!(s, ArbitrationState::PASSIVE);
        assert_eq!(a, ArbitrationAction::Probe);
    }

    #[test]
    fn a_zero_listening_window_settles_on_the_turn_it_is_read() {
        let mut view = settings(true, true);
        view.boot_listen_ms = 0;
        let (s, a) = arbitration_step(ArbitrationState::Disabled, 1_000, view, false, None);
        assert_eq!(s, ArbitrationState::PASSIVE);
        assert_eq!(a, ArbitrationAction::Probe);
    }

    #[test]
    fn two_unanswered_probes_take_the_bus_and_one_does_not() {
        let (s, a) = step(ArbitrationState::PASSIVE, 1_000, true, false, Some(false));
        assert_eq!(s, missed_once_at(1_000));
        assert_eq!(a, ArbitrationAction::Probe);
        let (s, a) = step(s, 1_400, true, false, Some(false));
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Claim(TransitionReason::PeerSilent));
    }

    #[test]
    fn an_answered_probe_resets_the_count_rather_than_decrementing_it() {
        let (s, _) = step(missed_once_at(0), 1_000, true, false, Some(true));
        assert_eq!(s, ArbitrationState::PASSIVE);
    }

    #[test]
    fn a_probe_with_no_verdict_is_not_a_miss() {
        let (s, a) = step(missed_once_at(0), 1_000, true, false, None);
        assert_eq!(s, missed_once_at(0));
        assert_eq!(a, ArbitrationAction::Probe);
    }

    #[test]
    fn an_active_standby_keeps_probing_and_stands_down_when_the_primary_answers() {
        let (s, a) = step(ArbitrationState::Active, 1_000, true, true, Some(false));
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Probe);
        let (s, a) = step(s, 1_400, true, true, Some(true));
        assert_eq!(s, ArbitrationState::PASSIVE);
        assert_eq!(a, ArbitrationAction::StandDown(TransitionReason::PeerAnswered));
    }

    #[test]
    fn a_primary_never_probes() {
        let (s, a) = step(ArbitrationState::Active, 1_000, false, true, None);
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Idle);
        let (s, a) = step(ArbitrationState::PASSIVE, 1_000, false, false, None);
        assert_eq!(s, ArbitrationState::PASSIVE);
        assert_eq!(a, ArbitrationAction::Idle);
    }

    #[test]
    fn a_standby_that_took_the_bus_comes_back_still_holding_it() {
        let (s, a) = step(ArbitrationState::Disabled, 1_000, true, true, None);
        assert_eq!(s, ArbitrationState::Listening { until_ms: 3_000 });
        assert_eq!(a, ArbitrationAction::Idle);
        let (s, a) = step(s, 3_000, true, true, None);
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Idle);
    }

    #[test]
    fn a_stood_down_primary_stays_down_across_its_own_reboot() {
        let (s, a) = step(ArbitrationState::Listening { until_ms: 0 }, 1_000, false, false, None);
        assert_eq!(s, ArbitrationState::PASSIVE);
        assert_eq!(a, ArbitrationAction::Idle);
    }

    #[test]
    fn an_external_flip_is_followed_rather_than_argued_with() {
        let (s, _) = step(ArbitrationState::Passive { missed: 3, first_miss_ms: 0 }, 1_000, true, true, None);
        assert_eq!(s, ArbitrationState::Active);
        let (s, _) = step(ArbitrationState::Active, 1_000, true, false, None);
        assert_eq!(s, ArbitrationState::PASSIVE);
    }

    #[test]
    fn a_role_asked_for_stands_until_the_registry_shows_it_or_its_time_is_over() {
        for (asked_ms, active) in [(1_000, true), (u32::MAX - 100, false)] {
            let asked = AskedRole::at(asked_ms, active, ArbitrationState::PASSIVE);
            let last_ms = asked_ms.wrapping_add(ROLE_SHOWS_WITHIN_MS - 1);
            assert!(asked.stands(asked_ms, !active) && asked.stands(last_ms, !active));
            assert!(!asked.stands(asked_ms, active), "the registry shows it");
            assert!(!asked.stands(last_ms.wrapping_add(1), !active), "its time is over");
        }
    }

    #[test]
    fn a_takeover_threshold_of_zero_still_needs_one_silence() {
        let mut view = settings(true, true);
        view.takeover_after_missed = 0;
        let (s, a) = arbitration_step(
            ArbitrationState::PASSIVE,
            1_000,
            view,
            false,
            Some(false),
        );
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Claim(TransitionReason::PeerSilent));
    }

    fn missed_once_at(at_ms: u32) -> ArbitrationState {
        ArbitrationState::Passive { missed: 1, first_miss_ms: at_ms }
    }

    #[test]
    fn misses_far_apart_never_add_up_to_a_takeover() {
        let (s, a) = step(missed_once_at(1_000), 61_000, true, false, Some(false));
        assert_eq!(s, missed_once_at(61_000), "a stale streak restarts at this miss");
        assert_eq!(a, ArbitrationAction::Probe);
    }

    #[test]
    fn misses_inside_the_window_take_the_bus_across_probes_with_no_verdict() {
        let (s, _) = step(missed_once_at(1_000), 1_400, true, false, None);
        let (s, _) = step(s, 1_800, true, false, None);
        assert_eq!(s, missed_once_at(1_000), "no verdict neither counts nor resets");
        let (s, a) = step(s, 2_600, true, false, Some(false));
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Claim(TransitionReason::PeerSilent));
    }

    #[test]
    fn a_miss_just_past_the_window_starts_a_new_streak() {
        let (s, a) = step(missed_once_at(1_000), 2_601, true, false, Some(false));
        assert_eq!(s, missed_once_at(2_601));
        assert_eq!(a, ArbitrationAction::Probe);
    }

    #[test]
    fn the_window_survives_the_millisecond_clock_wrapping() {
        let first = u32::MAX - 100;
        let (s, a) = step(missed_once_at(first), first.wrapping_add(1_600), true, false, Some(false));
        assert_eq!(s, ArbitrationState::Active);
        assert_eq!(a, ArbitrationAction::Claim(TransitionReason::PeerSilent));
        let past = first.wrapping_add(1_601);
        let (s, a) = step(missed_once_at(first), past, true, false, Some(false));
        assert_eq!((s, a), (missed_once_at(past), ArbitrationAction::Probe));
    }
}
