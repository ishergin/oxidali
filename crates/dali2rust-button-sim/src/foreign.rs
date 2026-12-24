use std::collections::VecDeque;

use crate::line::{Meant, HALF_BIT_US, STOP_US};

// IEC 62386-101 Table 22
const SETTLE_US: [(u64, u64); 5] =
    [(13_500, 14_700), (14_900, 16_100), (16_300, 17_700), (17_900, 19_300), (19_500, 21_100)];
// IEC 62386-101 Table 25
const BREAK_US: (u64, u64) = (1_200, 1_400);
const RECOVER_US: (u64, u64) = (4_000, 4_600);
// IEC 62386-101 Table 23, Table 24
const NOISE_US: u64 = 100;
const SHORT_DESTROYED_US: u64 = 357;
const LONG_DESTROYED_US: (u64, u64) = (477, 723);
const ACTIVE_DESTROYED_US: u64 = 944;
const SKEW_US: u64 = 40;
const RELEASE_CHECK_US: u64 = 60;
const LATEST_ANSWER_US: u64 = 13_400;
const FIRST: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Errand {
    pub priority: u8,
    pub frames: Vec<Meant>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub errand: Errand,
    pub asked: u64,
    pub started: u64,
    pub finished: u64,
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForeignCounts {
    pub frames: u32,
    pub yielded: u32,
    pub destroyed: u32,
    pub recovered: u32,
    pub cut_in: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Swing {
    at: u64,
    low: bool,
    inside_bit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Quiet,
    Frame,
    Stop(u64),
    Held { since: u64, inside_bit: bool },
    Break(u64),
    Released(u64),
}

#[derive(Debug)]
struct Current {
    errand: Errand,
    asked: u64,
    started: Option<u64>,
    attempts: u32,
    frame: usize,
}

#[derive(Debug)]
pub struct Foreign {
    draws: u32,
    pub counts: ForeignCounts,
    pub done: Vec<Done>,
    queue: VecDeque<(u64, Errand)>,
    current: Option<Current>,
    meant: Option<Meant>,
    phase: Phase,
    swings: VecDeque<Swing>,
    high: bool,
    edge_at: u64,
    settle: u64,
    last: Swing,
    pulled_inside_bit: bool,
    recovering: bool,
    drives: bool,
}

fn swings_of((data, bits): Meant, from: u64) -> VecDeque<Swing> {
    let ones = std::iter::once(true).chain((0..bits).rev().map(|bit| data >> bit & 1 != 0));
    let halves = ones.flat_map(|one| [(one, false), (!one, true)]).chain([(false, false)]);
    let mut low = false;
    let mut swings = VecDeque::new();
    for (index, (level, inside_bit)) in (0..).zip(halves) {
        if level != low {
            low = level;
            swings.push_back(Swing { at: from + index * HALF_BIT_US, low, inside_bit });
        }
    }
    swings
}

// IEC 62386-101 Table 23, Table 24
fn is_destroyed(width: u64, active: bool, inside_bit: bool) -> bool {
    if (NOISE_US..SHORT_DESTROYED_US).contains(&width) {
        return true;
    }
    if !inside_bit {
        return active && width >= LONG_DESTROYED_US.0;
    }
    (LONG_DESTROYED_US.0..=LONG_DESTROYED_US.1).contains(&width) || active && width >= ACTIVE_DESTROYED_US
}

impl Foreign {
    #[must_use]
    pub fn new(now: u64, high: bool, seed: u32) -> Self {
        Self {
            draws: seed | 1,
            counts: ForeignCounts::default(),
            done: Vec::new(),
            queue: VecDeque::new(),
            current: None,
            meant: None,
            phase: Phase::Quiet,
            swings: VecDeque::new(),
            high,
            edge_at: now,
            settle: SETTLE_US[usize::from(FIRST)].1,
            last: Swing { at: now, low: false, inside_bit: false },
            pulled_inside_bit: false,
            recovering: false,
            drives: false,
        }
    }

    pub fn ask(&mut self, now: u64, errand: Errand) {
        assert!((2..=5).contains(&errand.priority), "IEC 62386-101 §9.2 opens a transaction at priority 2 to 5");
        self.queue.push_back((now, errand));
        self.take_next();
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.current.is_some()
    }

    #[must_use]
    pub const fn meant(&self) -> Option<Meant> {
        self.meant
    }

    fn draw(&mut self, (low, high): (u64, u64)) -> u64 {
        self.draws ^= self.draws << 13;
        self.draws ^= self.draws >> 17;
        self.draws ^= self.draws << 5;
        low + u64::from(self.draws) % (high - low)
    }

    fn take_next(&mut self) {
        if self.current.is_none() {
            self.current = self.queue.pop_front().map(|(asked, errand)| Current {
                errand,
                asked,
                started: None,
                attempts: 0,
                frame: 0,
            });
            self.draw_settle();
        }
    }

    fn draw_settle(&mut self) {
        let Some(current) = &self.current else {
            return;
        };
        let priority = if current.frame == 0 { current.errand.priority } else { FIRST };
        self.settle = self.draw(SETTLE_US[usize::from(priority) - 1]);
    }

    fn start_again(&mut self) {
        if let Some(current) = &mut self.current {
            current.frame = 0;
        }
        self.recovering = false;
        self.phase = Phase::Quiet;
        self.draw_settle();
    }

    pub fn edge(&mut self, now: u64, high: bool) {
        let width = now - self.edge_at;
        (self.edge_at, self.high) = (now, high);
        match self.phase {
            Phase::Frame if !high && !self.drives => self.cut_short(now, width),
            Phase::Held { since, inside_bit } if high => self.judge(now, now - since, true, inside_bit),
            Phase::Quiet if !high && width > LATEST_ANSWER_US && self.current.as_ref().is_some_and(|c| c.frame > 0) => {
                self.counts.cut_in += 1;
                self.start_again();
            }
            Phase::Quiet if !high && self.recovering => self.start_again(),
            Phase::Quiet if !high && self.current.as_ref().is_some_and(|c| c.frame == 0) => self.draw_settle(),
            Phase::Stop(_) if !high => self.judge(now, width, false, self.last.inside_bit),
            _ => {}
        }
    }

    fn cut_short(&mut self, now: u64, width: u64) {
        let inside_bit = self.last.inside_bit;
        let planned = self.swings.front().map_or(u64::MAX, |swing| swing.at);
        if planned > now + SKEW_US {
            self.judge(now, width, false, inside_bit);
        }
    }

    fn judge(&mut self, now: u64, width: u64, active: bool, inside_bit: bool) {
        self.swings.clear();
        if is_destroyed(width, active, inside_bit) {
            self.break_line(now);
        } else {
            self.counts.yielded += 1;
            self.start_again();
        }
    }

    fn break_line(&mut self, now: u64) {
        self.counts.destroyed += 1;
        self.drives = true;
        self.phase = Phase::Break(now + self.draw(BREAK_US));
    }

    #[must_use]
    pub fn next(&self) -> u64 {
        match self.phase {
            Phase::Quiet if self.high && self.current.is_some() => self.edge_at + self.settle,
            Phase::Quiet => u64::MAX,
            Phase::Frame => {
                let swing = self.swings.front().map_or(u64::MAX, |swing| swing.at);
                if self.drives || self.high { swing } else { swing.min(self.last.at + SKEW_US) }
            }
            Phase::Held { since, inside_bit } => since + Self::active_limit(inside_bit),
            Phase::Stop(_) if !self.high => self.last.at + SKEW_US,
            Phase::Stop(at) | Phase::Break(at) | Phase::Released(at) => at,
        }
    }

    const fn active_limit(inside_bit: bool) -> u64 {
        if inside_bit { ACTIVE_DESTROYED_US } else { LONG_DESTROYED_US.0 }
    }

    pub fn advance(&mut self, now: u64) -> bool {
        if now >= self.next() {
            match self.phase {
                Phase::Quiet => self.open_frame(now),
                Phase::Frame => self.frame_step(now),
                Phase::Held { .. } => self.break_line(now),
                Phase::Stop(_) if !self.high => self.hold(),
                Phase::Stop(_) => self.frame_sent(now),
                Phase::Break(_) => {
                    self.drives = false;
                    self.phase = Phase::Released(now + RELEASE_CHECK_US);
                }
                Phase::Released(_) => self.recover(),
            }
        }
        self.drives
    }

    fn recover(&mut self) {
        self.phase = Phase::Quiet;
        if self.high && !self.repeats_the_previous() {
            self.counts.recovered += 1;
            self.recovering = true;
            self.settle = self.draw(RECOVER_US);
        } else {
            self.start_again();
        }
    }

    // IEC 62386-101 §9.3
    fn repeats_the_previous(&self) -> bool {
        self.current.as_ref().is_some_and(|current| {
            let frames = &current.errand.frames;
            current.frame > 0 && frames[current.frame] == frames[current.frame - 1]
        })
    }

    fn open_frame(&mut self, now: u64) {
        let current = self.current.as_mut().expect("a quiet foreign master wakes only with an errand");
        current.attempts += u32::from(current.frame == 0);
        if current.frame == 0 {
            current.started = Some(now);
        }
        self.recovering = false;
        let meant = current.errand.frames[current.frame];
        self.meant = Some(meant);
        self.swings = swings_of(meant, now);
        self.phase = Phase::Frame;
        self.frame_step(now);
    }

    fn frame_step(&mut self, now: u64) {
        if self.swings.front().is_none_or(|swing| now < swing.at) {
            self.hold();
            return;
        }
        let swing = self.swings.pop_front().expect("the swing was just seen");
        self.last = swing;
        self.drives = swing.low;
        if swing.low {
            self.pulled_inside_bit = swing.inside_bit;
        }
        if self.swings.is_empty() {
            self.phase = Phase::Stop(now + STOP_US);
        }
    }

    fn hold(&mut self) {
        self.swings.clear();
        self.phase = Phase::Held { since: self.edge_at, inside_bit: self.pulled_inside_bit };
    }

    fn frame_sent(&mut self, now: u64) {
        self.counts.frames += 1;
        self.phase = Phase::Quiet;
        let current = self.current.as_mut().expect("a frame belongs to an errand");
        current.frame += 1;
        if current.frame == current.errand.frames.len() {
            let current = self.current.take().expect("the errand was just there");
            self.done.push(Done {
                errand: current.errand,
                asked: current.asked,
                started: current.started.unwrap_or(now),
                finished: now,
                attempts: current.attempts,
            });
            self.take_next();
        }
        self.draw_settle();
    }
}
