use dali2rust_domain::lighting::service::FADE_TIME_MS;

// IEC 62386-102 §9.5.4, Table 7
const EXTENDED_MULTIPLIER_MS: [u64; 5] = [0, 100, 1_000, 10_000, 60_000];
const EXTENDED_BASE_BITS: u8 = 0x0F;
const EXTENDED_MULTIPLIER_SHIFT: u8 = 4;

#[derive(Debug, Clone, Default)]
pub(crate) struct Fader {
    pub(crate) now_ms: u64,
    pub(crate) running: Option<RunningFade>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RunningFade {
    pub(crate) from: u8,
    pub(crate) target: u8,
    pub(crate) started_ms: u64,
    pub(crate) lasts_ms: u64,
}

impl RunningFade {
    pub(crate) fn over(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.started_ms) >= self.lasts_ms
    }

    // IEC 62386-102 §9.5.1
    pub(crate) fn level_at(&self, now_ms: u64, min_level: u8) -> u8 {
        if self.over(now_ms) {
            return self.target;
        }
        let end = if self.target == 0 { min_level } else { self.target };
        let elapsed = now_ms.saturating_sub(self.started_ms);
        let moved = u64::from(self.from.abs_diff(end)) * elapsed / self.lasts_ms;
        let moved = u8::try_from(moved).unwrap_or(u8::MAX);
        if end < self.from {
            self.from.saturating_sub(moved)
        } else {
            self.from.saturating_add(moved)
        }
    }
}

// IEC 62386-102 §9.5.5
pub(crate) fn fade_time_ms(fade_time: u8, extended_fade_time: u8) -> u64 {
    if fade_time > 0 {
        let index = usize::from(fade_time).min(FADE_TIME_MS.len() - 1);
        return u64::from(FADE_TIME_MS[index]);
    }
    let multiplier = usize::from(extended_fade_time >> EXTENDED_MULTIPLIER_SHIFT);
    let base = u64::from(extended_fade_time & EXTENDED_BASE_BITS) + 1;
    base * EXTENDED_MULTIPLIER_MS.get(multiplier).copied().unwrap_or(0)
}
