use super::super::input::InputEventKind;

pub(super) const PAUSE_MS: u64 = 1_500;
// IEC 62386-302 §9.4.3
const LAST_POSITION: i32 = 1_023;
const CENTRE: i32 = 512;
const DETENTS_IN_ONE_REPORT: i32 = 64;
const DETENTS_AFTER_A_PAUSE: i32 = 4;
const SHARE_AFTER_A_PAUSE: i32 = 64;
const SHARE_IN_ONE_REPORT: i32 = 767;
const FAR_FROM_THE_CENTRE: i32 = 256;
// IEC 62386-301 §9.4.1
const PRESS_LASTS_MS: u64 = 21_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Travel {
    Detents(i32),
    Up { by: i32, of: i32 },
    Down { by: i32, of: i32 },
}

impl Travel {
    pub(super) const fn is_clockwise(self) -> bool {
        matches!(self, Self::Detents(1..) | Self::Up { .. })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Dial {
    position: Option<i32>,
    heard_ms: u64,
    recentre_at_ms: Option<u64>,
}

impl Dial {
    pub(super) const fn rests(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.heard_ms) >= PAUSE_MS
    }

    pub(super) fn turned(&mut self, position: u16, now_ms: u64, counts_detents: bool) -> Option<Travel> {
        let position = i32::from(position).min(LAST_POSITION);
        let rested = self.rests(now_ms);
        self.heard_ms = now_ms;
        let before = self.position.replace(position);
        let far = (position - CENTRE).abs() >= FAR_FROM_THE_CENTRE;
        self.recentre_at_ms = far.then(|| now_ms.saturating_add(PAUSE_MS));
        if counts_detents {
            return detents(position, before, rested);
        }
        share(position, before?, rested)
    }

    pub(super) const fn recentre_at_ms(&self) -> Option<u64> {
        self.recentre_at_ms
    }

    pub(super) fn is_to_be_centred(&mut self, now_ms: u64) -> bool {
        self.recentre_at_ms.take_if(|at| *at <= now_ms).is_some()
    }
}

// A recentring puts the position back to the centre without an event
fn detents(position: i32, before: Option<i32>, rested: bool) -> Option<Travel> {
    let is_a_step = |by: &i32| by.abs() <= DETENTS_AFTER_A_PAUSE;
    let (moved, from_the_centre) = (before.map(|before| position - before), Some(position - CENTRE));
    let believed = if rested || before.is_none() {
        let turned_on = moved.map(|by| by.clamp(-DETENTS_AFTER_A_PAUSE, DETENTS_AFTER_A_PAUSE));
        moved.filter(is_a_step).or(from_the_centre.filter(is_a_step)).or(turned_on)?
    } else {
        moved.filter(|by| by.abs() <= DETENTS_IN_ONE_REPORT)?
    };
    (believed != 0).then_some(Travel::Detents(believed))
}

fn share(position: i32, before: i32, rested: bool) -> Option<Travel> {
    let moved = position - before;
    if moved == 0 || moved.abs() > SHARE_IN_ONE_REPORT {
        return None;
    }
    let by = if rested { moved.abs().min(SHARE_AFTER_A_PAUSE) } else { moved.abs() };
    Some(if moved > 0 { Travel::Up { by, of: LAST_POSITION - before } } else { Travel::Down { by, of: before } })
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Push {
    until_ms: Option<u64>,
}

impl Push {
    pub(super) const fn hear(&mut self, kind: InputEventKind, now_ms: u64) {
        match kind {
            InputEventKind::Press
            | InputEventKind::LongPressStart
            | InputEventKind::LongPressRepeat
            | InputEventKind::ButtonStuck => self.until_ms = Some(now_ms.saturating_add(PRESS_LASTS_MS)),
            InputEventKind::Release
            | InputEventKind::ShortPress
            | InputEventKind::LongPressStop
            | InputEventKind::ButtonFree => self.until_ms = None,
            _ => {}
        }
    }

    pub(super) fn is_down(&self, now_ms: u64) -> bool {
        self.until_ms.is_some_and(|until| now_ms < until)
    }
}
