use dali2rust_domain::dali::ses::line_time::{unit_ms, COLOUR_FRAMES, LEVEL_FRAMES, TEMPERATURE_FRAMES};

use super::deed::Deed;

const SHARE_OF_THE_LINE: u64 = 2;

pub(super) type Line = Option<u8>;

#[derive(Debug, Clone, Default)]
pub(super) struct Lines(Vec<(Line, u64)>);

impl Lines {
    pub(super) fn free_at(&self, line: Line) -> u64 {
        self.0.iter().find(|(at, _)| *at == line).map_or(0, |(_, free_ms)| *free_ms)
    }

    pub(super) fn take(&mut self, line: Line, now_ms: u64, deed: Deed) {
        let frames = match deed {
            Deed::Brightness => LEVEL_FRAMES,
            Deed::Temperature { .. } => TEMPERATURE_FRAMES,
            Deed::Colour => COLOUR_FRAMES,
        };
        let free_ms = self.free_at(line).max(now_ms).saturating_add(u64::from(unit_ms(frames)) * SHARE_OF_THE_LINE);
        self.0.retain(|(at, _)| *at != line);
        self.0.push((line, free_ms));
    }
}
