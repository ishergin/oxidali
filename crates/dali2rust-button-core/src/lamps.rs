use dali2rust_button_record::{Action, Step, Target};

use crate::frame::{Reply, FORWARD_16, FORWARD_24};

const OFF: u8 = 0x00;
const UP: u8 = 0x01;
const DOWN: u8 = 0x02;
const STEP_UP: u8 = 0x03;
const STEP_DOWN: u8 = 0x04;
const RECALL_MAX: u8 = 0x05;
const RECALL_MIN: u8 = 0x06;
const STEP_DOWN_AND_OFF: u8 = 0x07;
const ON_AND_STEP_UP: u8 = 0x08;
const GO_TO_LAST_ACTIVE: u8 = 0x0A;
const GO_TO_SCENE: u8 = 0x10;
const QUERY_CONTROL_GEAR_PRESENT: u8 = 0x91;
const QUERY_LAMP_POWER_ON: u8 = 0x93;
const QUERY_ACTUAL_LEVEL: u8 = 0xA0;
const LEVEL_MASK: u8 = 0xFF;

const DTR0: u8 = 0xA3;
const DTR1: u8 = 0xC3;
const DTR2: u8 = 0xC5;
const ENABLE_DEVICE_TYPE_8: u16 = 0xC108;
const ACTIVATE: u8 = 0xE2;
const SET_TEMPORARY_TEMPERATURE: u8 = 0xE7;
const STEP_COOLER: u8 = 0xE8;
const STEP_WARMER: u8 = 0xE9;
const SET_TEMPORARY_RGB: u8 = 0xEB;
const SET_TEMPORARY_WAF: u8 = 0xEC;

const REMEMBERED_TARGETS: usize = 8;
const UNIT_FRAMES: usize = 13;

pub const HUES: u8 = 192;
const SECTOR: u8 = 32;
const HUE_STEP: u8 = 8;
const HUE_SLOPE: u8 = 8;
const FULL: u8 = 254;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lit {
    Known(bool),
    AskPresence,
    Remembered,
}

#[must_use]
pub const fn level_query(target: Target) -> u16 {
    let opcode = match target {
        Target::Short(_) => QUERY_ACTUAL_LEVEL,
        Target::Group(_) | Target::Broadcast => QUERY_LAMP_POWER_ON,
    };
    to(target, opcode)
}

#[must_use]
pub const fn presence_query(target: Target) -> u16 {
    to(target, QUERY_CONTROL_GEAR_PRESENT)
}

#[must_use]
pub const fn lit_by_level(target: Target, answer: Reply) -> Lit {
    match (target, answer) {
        (Target::Short(_), Reply::Byte(LEVEL_MASK) | Reply::None | Reply::Violation) => Lit::Remembered,
        (Target::Short(_), Reply::Byte(level)) => Lit::Known(level > 0),
        (Target::Group(_) | Target::Broadcast, Reply::None) => Lit::AskPresence,
        (Target::Group(_) | Target::Broadcast, _) => Lit::Known(true),
    }
}

#[must_use]
pub const fn lit_by_presence(answer: Reply) -> Lit {
    match answer {
        Reply::None => Lit::Remembered,
        Reply::Byte(_) | Reply::Violation => Lit::Known(false),
    }
}

const fn to(target: Target, opcode: u8) -> u16 {
    u16::from_be_bytes([target.command_byte(), opcode])
}

const fn level(target: Target, level: u8) -> u16 {
    u16::from_be_bytes([target.level_byte(), level])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unit {
    frames: [u32; UNIT_FRAMES],
    count: u8,
    pub bits: u8,
    pub steps: u8,
}

impl Unit {
    const EMPTY: Self = Self { frames: [0; UNIT_FRAMES], count: 0, bits: FORWARD_16, steps: 1 };

    fn gear(frames: &[u16]) -> Self {
        let mut unit = Self::EMPTY;
        unit.extend(frames);
        unit
    }

    fn repeated(frame: u32, bits: u8, twice: bool) -> Self {
        let mut unit = Self { bits, count: 1 + u8::from(twice), ..Self::EMPTY };
        unit.frames[..2].fill(frame);
        unit
    }

    fn extend(&mut self, frames: &[u16]) {
        for (slot, &frame) in self.frames.iter_mut().skip(usize::from(self.count)).zip(frames) {
            *slot = u32::from(frame);
            self.count += 1;
        }
    }

    #[must_use]
    pub fn frame(&self, index: u8) -> Option<u32> {
        (index < self.count).then(|| self.frames.get(usize::from(index)).copied())?
    }

    #[must_use]
    pub const fn len(&self) -> u8 {
        self.count
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    fn activated(mut self, target: Target, next: Option<Step>) -> Self {
        match next {
            Some(Step::Level(other, arc)) if other == target => {
                self.extend(&[level(target, arc)]);
                self.steps = 2;
            }
            _ => self.extend(&[ENABLE_DEVICE_TYPE_8, to(target, ACTIVATE)]),
        }
        self
    }

    fn then_last_active(mut self, target: Target) -> Self {
        self.extend(&[to(target, GO_TO_LAST_ACTIVE)]);
        self.steps = 2;
        self
    }
}

fn dtr(register: u8, value: u8) -> u16 {
    u16::from_be_bytes([register, value])
}

fn temperature(target: Target, mirek: u16, next: Option<Step>) -> Unit {
    let [high, low] = mirek.to_be_bytes();
    let staged =
        [dtr(DTR0, low), dtr(DTR1, high), ENABLE_DEVICE_TYPE_8, to(target, SET_TEMPORARY_TEMPERATURE)];
    Unit::gear(&staged).activated(target, next)
}

fn colour(target: Target, [red, green, blue]: [u8; 3], next: Option<Step>) -> Unit {
    let mut unit = Unit::gear(&[dtr(DTR0, red), dtr(DTR1, green), dtr(DTR2, blue)]);
    unit.extend(&[ENABLE_DEVICE_TYPE_8, to(target, SET_TEMPORARY_RGB)]);
    unit.extend(&[dtr(DTR0, 0), dtr(DTR1, 0), dtr(DTR2, 0)]);
    unit.extend(&[ENABLE_DEVICE_TYPE_8, to(target, SET_TEMPORARY_WAF)]);
    unit.activated(target, next)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Course {
    pub up: bool,
    pub lit: bool,
    pub hue: u8,
}

#[must_use]
pub const fn hue_after(step: &Step, hue: u8) -> u8 {
    match step {
        Step::HueForward(_) => (hue + HUE_STEP) % HUES,
        Step::HueBack(_) => (hue + HUES - HUE_STEP) % HUES,
        _ => hue,
    }
}

const fn hue_colour(hue: u8) -> [u8; 3] {
    let rising = hue % SECTOR * HUE_SLOPE;
    let falling = FULL - rising;
    match hue / SECTOR {
        0 => [FULL, rising, 0],
        1 => [falling, FULL, 0],
        2 => [0, FULL, rising],
        3 => [0, falling, FULL],
        4 => [rising, 0, FULL],
        _ => [FULL, 0, falling],
    }
}

const fn sets_colour(step: &Step) -> bool {
    matches!(step, Step::Temperature(..) | Step::Colour(..) | Step::HueForward(_) | Step::HueBack(_))
}

#[must_use]
pub fn left_on(action: &Action<'_>, asked: Target, lit: bool) -> Option<bool> {
    let steps = || action.steps(lit).filter(|step| step.target().is_some());
    let decides = |step: &Step| step.target() == Some(asked) && !step.is_relative() && !sets_colour(step);
    match steps().filter(decides).last() {
        Some(step) => Some(step.leaves_on().unwrap_or(!lit)),
        None if steps().any(|step| step.is_relative()) => None,
        None => Some(!lit),
    }
}

#[must_use]
pub fn unit(step: Step, next: Option<Step>, course: Course) -> Unit {
    let colour = next.filter(|next| sets_colour(next) && next.target() == step.target());
    match (step, colour) {
        (Step::Level(..), Some(colour)) => single(colour, Some(step), course),
        (Step::LastActive(target), Some(colour)) => single(colour, None, course).then_last_active(target),
        _ => single(step, next, course),
    }
}

fn single(step: Step, next: Option<Step>, course: Course) -> Unit {
    match step {
        Step::Temperature(target, mirek) => temperature(target, mirek, next),
        Step::Colour(target, channels) => colour(target, channels, next),
        Step::HueForward(target) | Step::HueBack(target) => {
            colour(target, hue_colour(hue_after(&step, course.hue)), next)
        }
        Step::Warmer(target) => Unit::gear(&[ENABLE_DEVICE_TYPE_8, to(target, STEP_WARMER)]),
        Step::Cooler(target) => Unit::gear(&[ENABLE_DEVICE_TYPE_8, to(target, STEP_COOLER)]),
        Step::Raw16 { frame, twice } => Unit::repeated(u32::from(frame), FORWARD_16, twice),
        Step::Raw24 { frame: [address, instance, opcode], twice } => {
            Unit::repeated(u32::from_be_bytes([0, address, instance, opcode]), FORWARD_24, twice)
        }
        Step::Pause(_) => Unit { steps: 1, ..Unit::EMPTY },
        plain => brightness(plain, course).map_or(Unit::EMPTY, |frame| Unit::gear(&[frame])),
    }
}

// IEC 62386-102 Table 15
const fn brightness(step: Step, course: Course) -> Option<u16> {
    Some(match step {
        Step::Off(target) => to(target, OFF),
        Step::Max(target) => to(target, RECALL_MAX),
        Step::Min(target) => to(target, RECALL_MIN),
        Step::LastActive(target) => to(target, GO_TO_LAST_ACTIVE),
        Step::Up(target) => to(target, UP),
        Step::Down(target) => to(target, DOWN),
        Step::DimAlternate(target) if course.up => to(target, if course.lit { UP } else { ON_AND_STEP_UP }),
        Step::DimAlternate(target) => to(target, DOWN),
        Step::StepUp(target) => to(target, STEP_UP),
        Step::StepDown(target) => to(target, STEP_DOWN),
        Step::OnAndStepUp(target) => to(target, ON_AND_STEP_UP),
        Step::StepDownAndOff(target) => to(target, STEP_DOWN_AND_OFF),
        Step::StopFading(target) => level(target, LEVEL_MASK),
        Step::Scene(target, scene) => to(target, GO_TO_SCENE + scene),
        Step::Level(target, arc) => level(target, arc),
        _ => return None,
    })
}
