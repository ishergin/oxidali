use crate::settings::KEYS;

const SHED_BELOW_MV: u16 = 6_300;
const RELIGHT_ABOVE_MV: u16 = 6_600;
const FULL_GRANT_MV: u16 = 6_900;
const FULL: u16 = 255;

#[derive(Debug, Clone, Copy)]
pub struct Governor {
    store_mv: u16,
    lit: bool,
}

impl Governor {
    pub const DARK: Self = Self { store_mv: 0, lit: false };

    pub fn measured(&mut self, store_mv: u16) {
        self.store_mv = store_mv;
        let threshold = if self.lit { SHED_BELOW_MV } else { RELIGHT_ABOVE_MV };
        self.lit = store_mv >= threshold;
    }

    #[must_use]
    pub fn grant(&self, wanted: [u8; KEYS], bus_work_waits: bool) -> [u8; KEYS] {
        if !self.lit || bus_work_waits {
            return [0; KEYS];
        }
        let above = self.store_mv.saturating_sub(SHED_BELOW_MV).min(FULL_GRANT_MV - SHED_BELOW_MV);
        let grant = u32::from(above) * u32::from(FULL) / u32::from(FULL_GRANT_MV - SHED_BELOW_MV);
        wanted.map(|duty| (u32::from(duty) * grant / u32::from(FULL)) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WANTED: [u8; KEYS] = [255, 0, 128, 255];

    #[test]
    fn falling_energy_dims_and_then_sheds_with_hysteresis() {
        let mut governor = Governor::DARK;
        governor.measured(FULL_GRANT_MV);
        assert_eq!(governor.grant(WANTED, false), WANTED);
        governor.measured(6_600);
        assert_eq!(governor.grant(WANTED, false)[0], 127);
        governor.measured(SHED_BELOW_MV - 1);
        assert_eq!(governor.grant(WANTED, false), [0; KEYS]);
        governor.measured(RELIGHT_ABOVE_MV - 1);
        assert_eq!(governor.grant(WANTED, false), [0; KEYS], "not relit below the upper threshold");
    }

    #[test]
    fn a_waiting_frame_darkens_everything() {
        let mut governor = Governor::DARK;
        governor.measured(FULL_GRANT_MV);
        assert_eq!(governor.grant(WANTED, true), [0; KEYS]);
    }
}
