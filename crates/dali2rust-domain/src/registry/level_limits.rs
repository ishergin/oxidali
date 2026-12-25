use core::num::NonZeroU8;

use crate::dali::device::MAX_ARC_POWER_LEVEL;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelLimits {
    min: Option<NonZeroU8>,
    max: Option<NonZeroU8>,
}

impl LevelLimits {
    // IEC 62386-102 §9.6
    #[must_use]
    pub fn known(min: Option<u8>, max: Option<u8>) -> Self {
        let level = |value: Option<u8>| value.filter(|value| *value <= MAX_ARC_POWER_LEVEL).and_then(NonZeroU8::new);
        let limits = Self { min: level(min), max: level(max) };
        if limits.min.zip(limits.max).is_some_and(|(min, max)| min > max) { Self::default() } else { limits }
    }

    #[must_use]
    pub fn min(self) -> Option<u8> {
        self.min.map(NonZeroU8::get)
    }

    #[must_use]
    pub fn max(self) -> Option<u8> {
        self.max.map(NonZeroU8::get)
    }

    #[must_use]
    pub fn around(self, other: Self) -> Self {
        Self { min: self.min.into_iter().chain(other.min).min(), max: self.max.into_iter().chain(other.max).max() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_that_is_no_level_or_stands_the_wrong_way_round_is_unknown() {
        let limits = |min, max| (LevelLimits::known(min, max).min(), LevelLimits::known(min, max).max());
        assert_eq!(limits(Some(85), Some(254)), (Some(85), Some(254)));
        assert_eq!(limits(Some(0), Some(255)), (None, None));
        assert_eq!(limits(Some(85), None), (Some(85), None));
        assert_eq!(limits(Some(200), Some(200)), (Some(200), Some(200)));
        assert_eq!(limits(Some(201), Some(200)), (None, None));
    }

    #[test]
    fn several_lamps_have_the_lowest_minimum_and_the_highest_maximum_that_are_known() {
        let (one, other) = (LevelLimits::known(Some(85), Some(200)), LevelLimits::known(Some(10), None));
        assert_eq!(one.around(other), LevelLimits::known(Some(10), Some(200)));
        assert_eq!(other.around(one), one.around(other));
        assert_eq!(LevelLimits::default().around(one), one);
        assert_eq!(size_of::<LevelLimits>(), 2);
    }
}
