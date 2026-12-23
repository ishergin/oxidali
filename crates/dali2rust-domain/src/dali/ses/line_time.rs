use super::session::DaliPriority;
use crate::dali::frame::forward_frame_us;

pub const LEVEL_FRAMES: u32 = 1;
pub const TEMPERATURE_FRAMES: u32 = 6;
pub const COLOUR_FRAMES: u32 = 12;

const DATA_BITS: u8 = 16;
const US_PER_MS: u32 = 1_000;

// IEC 62386-101 Table 22
#[must_use]
pub const fn unit_us(frames: u32) -> u32 {
    let inside = DaliPriority::Transaction.max_settle_us() * frames.saturating_sub(1);
    DaliPriority::UserAction.max_settle_us() + inside + forward_frame_us(DATA_BITS) * frames
}

#[must_use]
pub const fn unit_ms(frames: u32) -> u32 {
    unit_us(frames).div_ceil(US_PER_MS)
}
