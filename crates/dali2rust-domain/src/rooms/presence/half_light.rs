use super::{Attendance, Presence, A_MOMENT_LASTS_MS, MS_IN_A_SECOND, ONCE_IN_MS};
use crate::rooms::{LampSet, Levels};

const LEFT_TO_THE_HAND_MS: u64 = 1_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Dusk {
    Half { levels: Levels, since_ms: u64, goes_out_at_ms: u64, touched: LampSet, ends_at_ms: Option<u64> },
    Out { levels: Levels, had_nightlights: bool, was_by_hand: bool, until_ms: u64 },
}

impl Dusk {
    pub(super) const fn goes_out_at_ms(&self) -> Option<Option<u64>> {
        match self {
            Self::Half { goes_out_at_ms, ends_at_ms: None, .. } => Some(Some(*goes_out_at_ms)),
            Self::Half { .. } => Some(None),
            Self::Out { .. } => None,
        }
    }
}

impl Presence {
    #[must_use]
    pub const fn is_half_lit(&self) -> bool {
        matches!(self.dusk, Some(Dusk::Half { .. }))
    }

    #[must_use]
    pub const fn is_half_light_touched(&self) -> bool {
        matches!(self.dusk, Some(Dusk::Half { ends_at_ms: Some(_), .. }))
    }

    #[must_use]
    pub fn takes_half_the_light_first(&self) -> bool {
        self.does.half_light_s > 0 && self.is_lit() && !self.is_half_lit() && !self.is_put_out_unseen
    }

    pub fn halves(&mut self, levels: Levels, fade_ms: u32, now_ms: u64) {
        let goes_out_at_ms = now_ms + u64::from(fade_ms) + u64::from(self.does.half_light_s) * MS_IN_A_SECOND;
        self.dusk = Some(Dusk::Half { levels, since_ms: now_ms, goes_out_at_ms, touched: LampSet::default(), ends_at_ms: None });
    }

    pub(super) fn is_dark_from(&mut self, now_ms: u64, burnt: Levels) {
        let levels = self.leaves_the_half_light().unwrap_or_default().or(burnt);
        let (had_nightlights, was_by_hand) = (self.minds_nightlights, self.is_by_hand);
        self.dusk = Some(Dusk::Out { levels, had_nightlights, was_by_hand, until_ms: now_ms + ONCE_IN_MS });
    }

    pub fn leaves_the_half_light(&mut self) -> Option<Levels> {
        match self.dusk.take()? {
            Dusk::Half { levels, touched, .. } => Some(levels.of(&levels.lamp_set().without(&touched))),
            Dusk::Out { .. } => None,
        }
    }

    #[must_use]
    pub fn levels_before_the_half(&self) -> Option<&Levels> {
        match &self.dusk {
            Some(Dusk::Half { levels, .. }) => Some(levels),
            Some(Dusk::Out { .. }) | None => None,
        }
    }

    pub fn is_touched_in(&mut self, lamps: &LampSet, now_ms: u64) {
        let dusk = self.dusk.take();
        self.is_touched(now_ms);
        if let Some(Dusk::Half { levels, since_ms, goes_out_at_ms, touched, .. }) = dusk {
            let ends_at_ms = Some(now_ms + LEFT_TO_THE_HAND_MS);
            self.dusk = Some(Dusk::Half { levels, since_ms, goes_out_at_ms, touched: touched.or(lamps), ends_at_ms });
        }
    }

    pub fn ends_the_half_light(&mut self, now_ms: u64) -> Option<Levels> {
        let Some(Dusk::Half { since_ms, ends_at_ms, .. }) = &self.dusk else { return None };
        let was_seen = || self.empty_since_ms.is_none_or(|at_ms| at_ms >= *since_ms);
        let is_over = ends_at_ms.map_or_else(was_seen, |at_ms| at_ms <= now_ms);
        if is_over { self.leaves_the_half_light() } else { None }
    }

    pub fn comes_back(&mut self, now_ms: u64) -> Option<Levels> {
        let may_come_back = self.may_light(now_ms) && (!self.is_lit() || self.is_our_dark_on_the_way(now_ms));
        let is_back = matches!(&self.dusk, Some(Dusk::Out { until_ms, levels, .. }) if now_ms <= *until_ms && !levels.is_empty());
        if !may_come_back || !is_back {
            return None;
        }
        let Some(Dusk::Out { levels, had_nightlights, was_by_hand, .. }) = self.dusk.take() else { return None };
        (self.minds_nightlights, self.is_by_hand) = (had_nightlights, was_by_hand);
        Some(levels)
    }

    #[must_use]
    pub fn is_somebody_there(&self, now_ms: u64) -> bool {
        let was_just_seen = self.moment_ms.is_some_and(|at_ms| now_ms < at_ms + A_MOMENT_LASTS_MS);
        was_just_seen || self.people().any(|attendance| attendance == Attendance::Somebody)
    }
}
