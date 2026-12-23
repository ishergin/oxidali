use crate::time::Micros;

pub const RX_STOP_US: Micros = 2_400;
pub const RX_HALF_MIN: Micros = 329;
pub const RX_HALF_MAX: Micros = 505;
pub const RX_DOUBLE_MIN: Micros = 662;
pub const RX_DOUBLE_MAX: Micros = 1_005;
pub const RX_MAX_BITS: u32 = 32;
pub const RX_PIN_CONFIRM_US: Micros = 32;

pub const TX_HALF_US: Micros = 417;
pub const CHECK_US: Micros = 64;
pub const EARLY_US: Micros = 3;
pub const LATE_US: Micros = 26;
pub const ECHO_REFERENCE_US: Micros = 32;
pub const TX_STOP_US: Micros = 2_480;
pub const TX_ARM_US: Micros = 64;
pub const BUS_RECHECK_US: Micros = 32;

pub const BUS_DOWN_US: Micros = 45_008;
pub const BUS_FAILURE_US: Micros = 550_000;
pub const QUIET_AFTER_POWER_US: Micros = 110_000;
pub const NO_DEADLINE_US: Micros = 30_000;
pub const EDGE_AHEAD_US: Micros = 100_000;

pub const REPLY_TARGET_US: Micros = 8_000;
pub const REPLY_LATEST_US: Micros = 10_000;
pub const REPLY_BITS: u32 = 9;
pub const ANSWER_LATEST_US: Micros = 12_600;
pub const VIOLATION_US: Micros = 1_600;

pub const BREAK_US: Micros = 1_296;
pub const COLLISION_SHORT_MIN_US: Micros = 116;
pub const COLLISION_SHORT_MAX_US: Micros = 340;
pub const COLLISION_LONG_MIN_US: Micros = 492;
pub const COLLISION_LONG_MAX_US: Micros = 708;
pub const COLLISION_ACTIVE_TIMEOUT_US: Micros = 968;
pub const ATTEMPT_LIMIT: u32 = 2;

pub const DRAW_BITS: u32 = 10;

#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub min: Micros,
    pub span: Micros,
}

impl Window {
    #[must_use]
    pub const fn at(self, entropy: u32) -> Micros {
        self.min + (((entropy & ((1 << DRAW_BITS) - 1)) * self.span) >> DRAW_BITS)
    }
}

pub const RETRY: Window = Window { min: 4_100, span: 400 };

// IEC 62386-101 Table 22
#[must_use]
pub const fn settle(priority: u8) -> Window {
    match priority {
        0 | 1 => Window { min: 13_700, span: 700 },
        2 => Window { min: 15_100, span: 700 },
        3 => Window { min: 16_600, span: 800 },
        4 => Window { min: 18_100, span: 800 },
        _ => Window { min: 19_800, span: 800 },
    }
}
