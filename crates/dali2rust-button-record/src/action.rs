use crate::bytes::{Reader, Writer};
use crate::settings::KEYS;
use crate::step::{Step, Target};

pub const MAX_STEPS: usize = 8;

const HEAD: usize = 4;
const GESTURE_MASK: u8 = 0x0F;
const INSTANCE_SHIFT: u32 = 4;
const INSTANCE_MASK: u8 = 0x30;
const REPEATS: u8 = 0x40;
const ALWAYS: u8 = 0xFD;
const REMEMBERED: u8 = 0xFE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Gesture {
    Released,
    Pressed,
    Short,
    Double,
    LongStart,
    LongRepeat,
    LongStop,
    Free,
    Stuck,
}

const GESTURES: [Gesture; 9] = [
    Gesture::Released, Gesture::Pressed, Gesture::Short, Gesture::Double, Gesture::LongStart, Gesture::LongRepeat,
    Gesture::LongStop, Gesture::Free, Gesture::Stuck,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Turn {
    Clockwise,
    CounterClockwise,
    PressedClockwise,
    PressedCounterClockwise,
}

const TURNS: [Turn; 4] =
    [Turn::Clockwise, Turn::CounterClockwise, Turn::PressedClockwise, Turn::PressedCounterClockwise];

impl Turn {
    #[must_use]
    pub const fn new(clockwise: bool, pressed: bool) -> Self {
        match (pressed, clockwise) {
            (false, true) => Self::Clockwise,
            (false, false) => Self::CounterClockwise,
            (true, true) => Self::PressedClockwise,
            (true, false) => Self::PressedCounterClockwise,
        }
    }

    #[must_use]
    pub const fn is_pressed(self) -> bool {
        matches!(self, Self::PressedClockwise | Self::PressedCounterClockwise)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Key(Gesture),
    Knob(Turn),
}

impl Source {
    const fn code(self) -> u8 {
        match self {
            Self::Key(gesture) => gesture as u8,
            Self::Knob(turn) => turn as u8,
        }
    }

    fn from_code(code: u8, encoder: bool) -> Option<Self> {
        let code = usize::from(code);
        if encoder { TURNS.get(code).copied().map(Self::Knob) } else { GESTURES.get(code).copied().map(Self::Key) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    Always,
    Remembered,
    Lamp(Target),
}

impl Condition {
    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            ALWAYS => Some(Self::Always),
            REMEMBERED => Some(Self::Remembered),
            _ => Target::from_byte(byte).map(Self::Lamp),
        }
    }

    const fn to_byte(self) -> u8 {
        match self {
            Self::Always => ALWAYS,
            Self::Remembered => REMEMBERED,
            Self::Lamp(target) => target.to_byte(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Action<'a> {
    pub instance: u8,
    pub source: Source,
    pub repeats: bool,
    pub condition: Condition,
    lit: usize,
    dark: usize,
    steps: &'a [u8],
}

impl<'a> Action<'a> {
    pub(crate) fn read(entry: &'a [u8], encoder: impl Fn(u8) -> bool) -> Option<Self> {
        let (&[_, origin, condition, counts], steps) = entry.split_first_chunk::<HEAD>()?;
        let instance = (origin & INSTANCE_MASK) >> INSTANCE_SHIFT;
        let action = Self {
            instance,
            source: Source::from_code(origin & GESTURE_MASK, encoder(instance))?,
            repeats: origin & REPEATS != 0,
            condition: Condition::from_byte(condition)?,
            lit: usize::from(counts & 0x0F),
            dark: usize::from(counts >> 4),
            steps,
        };
        (origin & !(GESTURE_MASK | INSTANCE_MASK | REPEATS) == 0 && action.is_valid()).then_some(action)
    }

    fn is_valid(&self) -> bool {
        let held = self.source == Source::Key(Gesture::LongStart);
        let branches = match self.condition {
            Condition::Always => self.lit > 0 && self.dark == 0,
            Condition::Remembered => self.lit + self.dark > 0 && self.first_target().is_some(),
            Condition::Lamp(_) => self.lit + self.dark > 0,
        };
        let mut reader = Reader::new(self.steps);
        let complete = (0..self.lit + self.dark).all(|_| Step::read(&mut reader).is_some());
        branches && complete && reader.is_empty() && self.lit <= MAX_STEPS && self.dark <= MAX_STEPS
            && (held || !self.repeats)
            && !(self.repeats && self.steps(true).chain(self.steps(false)).any(|step| matches!(step, Step::Pause(_))))
    }

    pub fn steps(&self, lit: bool) -> impl Iterator<Item = Step> + 'a {
        let mut reader = Reader::new(self.steps);
        let (skipped, count) = if lit || self.condition == Condition::Always { (0, self.lit) } else { (self.lit, self.dark) };
        core::iter::from_fn(move || Step::read(&mut reader)).skip(skipped).take(count)
    }

    #[must_use]
    pub fn first_target(&self) -> Option<Target> {
        self.steps(true).chain(self.steps(false)).find_map(|step| step.target())
    }

    #[must_use]
    pub fn asked(&self) -> Option<Target> {
        match self.condition {
            Condition::Always => None,
            Condition::Remembered => self.first_target(),
            Condition::Lamp(target) => Some(target),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewAction<'a> {
    pub instance: u8,
    pub source: Source,
    pub repeats: bool,
    pub condition: Condition,
    pub lit: &'a [Step],
    pub dark: &'a [Step],
}

impl NewAction<'_> {
    pub(crate) fn write(&self, room: &mut [u8]) -> Option<usize> {
        let fits = self.lit.len() <= MAX_STEPS && self.dark.len() <= MAX_STEPS && usize::from(self.instance) < KEYS;
        let mut writer = Writer::new(room);
        let origin = self.source.code() | self.instance << INSTANCE_SHIFT | if self.repeats { REPEATS } else { 0 };
        let counts = self.lit.len() as u8 | (self.dark.len() as u8) << 4;
        writer.put(&[0, origin, self.condition.to_byte(), counts])?;
        for step in self.lit.iter().chain(self.dark) {
            step.write(&mut writer)?;
        }
        let length = u8::try_from(writer.used).ok()?;
        writer.set(0, length);
        fits.then_some(writer.used)
    }
}
