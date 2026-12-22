use crate::frame::Reply;
use crate::settings::{Action, OnCommand, Settings, Target, Verb};
use crate::time::{Micros, Timer};

const OFF: u8 = 0x00;
const UP: u8 = 0x01;
const DOWN: u8 = 0x02;
const RECALL_MAX: u8 = 0x05;
const RECALL_MIN: u8 = 0x06;
const ON_AND_STEP_UP: u8 = 0x08;
const GO_TO_LAST_ACTIVE: u8 = 0x0A;
const GO_TO_SCENE: u8 = 0x10;
const QUERY_LAMP_POWER_ON: u8 = 0x93;
const QUERY_ACTUAL_LEVEL: u8 = 0xA0;
const LEVEL_MASK: u8 = 0xFF;

const REMEMBERED_TARGETS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Supervision {
    deadline: Timer,
    lost: bool,
    heard: u8,
}

impl Supervision {
    #[must_use]
    pub fn starting(now: Micros, settings: &Settings) -> Self {
        Self { deadline: Timer::until(now.wrapping_add(settings.loss_timeout())), lost: false, heard: 0 }
    }

    #[must_use]
    pub const fn is_lost(&self) -> bool {
        self.lost
    }

    pub fn query_heard(&mut self, now: Micros, settings: &Settings) {
        self.expire(now);
        self.deadline = Timer::until(now.wrapping_add(settings.loss_timeout()));
        self.heard = self.heard.saturating_add(1);
        if self.heard >= settings.return_queries() {
            self.lost = false;
        }
    }

    pub fn expire(&mut self, now: Micros) {
        if self.deadline.take_expired(now) {
            self.lost = true;
            self.heard = 0;
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct LampMemory {
    entries: [Option<(Target, bool)>; REMEMBERED_TARGETS],
    next: u8,
}

impl LampMemory {
    pub const EMPTY: Self = Self { entries: [None; REMEMBERED_TARGETS], next: 0 };

    #[must_use]
    pub fn is_on(&self, target: Target) -> bool {
        self.entries.iter().flatten().any(|&(known, on)| known == target && on)
    }

    pub fn remember(&mut self, target: Target, on: bool) {
        let known = self.entries.iter().position(|entry| matches!(entry, Some((known, _)) if *known == target));
        let slot = known.unwrap_or(usize::from(self.next));
        if known.is_none() {
            self.next = (self.next + 1) % REMEMBERED_TARGETS as u8;
        }
        self.entries[slot] = Some((target, on));
    }
}

#[must_use]
pub const fn level_query(target: Target) -> u16 {
    let opcode = match target {
        Target::Short(_) => QUERY_ACTUAL_LEVEL,
        Target::Group(_) | Target::Broadcast => QUERY_LAMP_POWER_ON,
    };
    u16::from_be_bytes([target.command_byte(), opcode])
}

#[must_use]
pub fn lamp_is_on(target: Target, answer: Reply, remembered: bool) -> bool {
    match (target, answer) {
        (_, Reply::None) | (Target::Short(_), Reply::Violation | Reply::Byte(LEVEL_MASK)) => remembered,
        (Target::Short(_), Reply::Byte(level)) => level > 0,
        (Target::Group(_) | Target::Broadcast, _) => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LampCommand {
    pub frame: u16,
    pub leaves_on: Option<bool>,
}

// IEC 62386-102 Table 15
#[must_use]
pub const fn lamp_command(action: Action, on: bool, dim_up: bool) -> LampCommand {
    let target = action.target;
    let (opcode, leaves_on) = match action.verb {
        Verb::Off => (OFF, Some(false)),
        Verb::Max => (RECALL_MAX, Some(true)),
        Verb::Min => (RECALL_MIN, Some(true)),
        Verb::Scene(scene) => (GO_TO_SCENE + scene, None),
        Verb::Level(level) => return dapc(target, level),
        Verb::Toggle { .. } if on => (OFF, Some(false)),
        Verb::Toggle { on: OnCommand::Level(level) } => return dapc(target, level),
        Verb::Toggle { on: OnCommand::Max } => (RECALL_MAX, Some(true)),
        Verb::Toggle { on: OnCommand::LastActive } => (GO_TO_LAST_ACTIVE, Some(true)),
        Verb::DimDown => (DOWN, None),
        Verb::DimAlternate if !dim_up => (DOWN, None),
        Verb::DimUp | Verb::DimAlternate if on => (UP, None),
        Verb::DimUp | Verb::DimAlternate => (ON_AND_STEP_UP, Some(true)),
    };
    LampCommand { frame: u16::from_be_bytes([target.command_byte(), opcode]), leaves_on }
}

const fn dapc(target: Target, level: u8) -> LampCommand {
    LampCommand { frame: u16::from_be_bytes([target.level_byte(), level]), leaves_on: Some(level > 0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::SECOND;

    const GROUP: Target = Target::Group(3);
    const LAMP: Target = Target::Short(5);

    #[test]
    fn the_controller_is_lost_after_the_timeout_and_back_after_two_queries() {
        let settings = Settings::DEFAULT;
        let mut supervision = Supervision::starting(0, &settings);
        supervision.query_heard(10 * SECOND, &settings);
        supervision.expire(40 * SECOND - 1);
        assert!(!supervision.is_lost());
        supervision.expire(40 * SECOND);
        assert!(supervision.is_lost());
        supervision.query_heard(50 * SECOND, &settings);
        assert!(supervision.is_lost(), "one query is not enough");
        supervision.query_heard(60 * SECOND, &settings);
        assert!(!supervision.is_lost());
    }

    #[test]
    fn return_queries_must_be_consecutive() {
        let settings = Settings::DEFAULT;
        let mut supervision = Supervision::starting(0, &settings);
        supervision.expire(30 * SECOND);
        supervision.query_heard(50 * SECOND, &settings);
        supervision.query_heard(90 * SECOND, &settings);
        assert!(supervision.is_lost(), "the first query is older than the loss timeout");
    }

    #[test]
    fn answers_decide_the_state_and_silence_leaves_it_to_memory() {
        assert!(lamp_is_on(GROUP, Reply::Violation, false));
        assert!(lamp_is_on(GROUP, Reply::Byte(0xFF), false));
        assert!(lamp_is_on(LAMP, Reply::Byte(1), false));
        assert!(!lamp_is_on(LAMP, Reply::Byte(0), true));
        for (target, answer) in [(LAMP, Reply::Violation), (LAMP, Reply::Byte(255)), (LAMP, Reply::None), (GROUP, Reply::None)] {
            assert!(lamp_is_on(target, answer, true), "{target:?} {answer:?}");
            assert!(!lamp_is_on(target, answer, false), "{target:?} {answer:?}");
        }
    }

    #[test]
    fn verbs_become_part_102_frames() {
        let frame = |verb, on, up| lamp_command(Action { target: GROUP, verb }, on, up).frame;
        assert_eq!(frame(Verb::Toggle { on: OnCommand::Max }, false, false), 0x8705);
        assert_eq!(frame(Verb::Toggle { on: OnCommand::Max }, true, false), 0x8700);
        assert_eq!(frame(Verb::Toggle { on: OnCommand::Level(100) }, false, false), 0x8664);
        assert_eq!(frame(Verb::Toggle { on: OnCommand::LastActive }, false, false), 0x870A);
        assert_eq!(frame(Verb::Scene(4), false, false), 0x8714);
        assert_eq!(frame(Verb::DimAlternate, true, true), 0x8701);
        assert_eq!(frame(Verb::DimAlternate, false, true), 0x8708);
        assert_eq!(frame(Verb::DimAlternate, true, false), 0x8702);
    }

    #[test]
    fn memory_keeps_the_last_state_of_each_target() {
        let mut memory = LampMemory::EMPTY;
        memory.remember(GROUP, true);
        memory.remember(LAMP, true);
        memory.remember(GROUP, false);
        assert!(!memory.is_on(GROUP));
        assert!(memory.is_on(LAMP));
        for address in 10..18 {
            memory.remember(Target::Short(address), true);
        }
        assert!(!memory.is_on(LAMP), "the oldest target makes room");
    }
}
