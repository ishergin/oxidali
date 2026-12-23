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
const _: () = assert!(FAR_FROM_THE_CENTRE > 2 * DETENTS_IN_ONE_REPORT, "only one reading of a position is possible");
const LONGEST_WAIT_AFTER: u32 = 5;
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
    moved_ms: u64,
    centring: bool,
    recentre_at_ms: Option<u64>,
    refusals: u32,
}

impl Dial {
    pub(super) const fn rests(&self, now_ms: u64) -> bool {
        self.position.is_none() || now_ms.saturating_sub(self.moved_ms) >= PAUSE_MS
    }

    pub(super) fn turned(&mut self, position: u16, now_ms: u64, counts_detents: bool) -> Option<Travel> {
        let position = i32::from(position).min(LAST_POSITION);
        if self.position == Some(position) {
            return None;
        }
        let (rested, centring) = (self.rests(now_ms), self.centring);
        let before = self.position.replace(position);
        self.moved_ms = now_ms;
        let far = is_far(position);
        self.recentre_at_ms = far.then(|| now_ms.saturating_add(PAUSE_MS));
        self.centring &= far;
        self.refusals = 0;
        if counts_detents {
            return detents(position, before, centring, rested);
        }
        share(position, before?, rested)
    }

    pub(super) const fn recentre_at_ms(&self) -> Option<u64> {
        self.recentre_at_ms
    }

    pub(super) fn is_to_be_centred(&mut self, now_ms: u64) -> bool {
        self.recentre_at_ms.take_if(|at| *at <= now_ms).is_some()
    }

    pub(super) const fn recentre_asked(&mut self) {
        self.centring = true;
    }

    pub(super) fn recentre_refused(&mut self, now_ms: u64) {
        if self.recentre_at_ms.is_none() && self.position.is_some_and(is_far) {
            self.recentre_at_ms = Some(now_ms.saturating_add(PAUSE_MS << self.refusals));
            self.refusals = (self.refusals + 1).min(LONGEST_WAIT_AFTER);
        }
    }
}

const fn is_far(position: i32) -> bool {
    (position - CENTRE).abs() >= FAR_FROM_THE_CENTRE
}

fn detents(position: i32, before: Option<i32>, centring: bool, rested: bool) -> Option<Travel> {
    let at_most = if before.is_some() { DETENTS_IN_ONE_REPORT } else { DETENTS_AFTER_A_PAUSE };
    let from_the_centre = (centring || before.is_none()).then_some(CENTRE);
    let mut readings = [before, from_the_centre].into_iter().flatten().map(|from| position - from);
    let by = readings.find(|by| by.abs() <= at_most)?;
    let by = if rested { by.clamp(-DETENTS_AFTER_A_PAUSE, DETENTS_AFTER_A_PAUSE) } else { by };
    (by != 0).then_some(Travel::Detents(by))
}

fn share(position: i32, before: i32, rested: bool) -> Option<Travel> {
    let moved = position - before;
    if moved.abs() > SHARE_IN_ONE_REPORT {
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
