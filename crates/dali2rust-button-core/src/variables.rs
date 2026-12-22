use crate::settings::{PortMode, KEYS};

pub const VARIABLE_WORDS: usize = 13;
pub const MASK: u8 = 0xFF;
pub const ADDRESS_MAX: u8 = 63;
pub const GROUP_MAX: u8 = 31;
pub const RANDOM_MASK: u32 = 0x00FF_FFFF;
pub const SCHEME_MAX: u8 = 4;

pub const TYPE_BUTTON: u8 = 1;
pub const TYPE_ENCODER: u8 = 2;

pub const PRIORITY_MIN: u8 = 2;
pub const PRIORITY_MAX: u8 = 5;
const DEFAULT_PRIORITY: u8 = 3;

const BUTTON_FILTER: u8 = 0xF4;
pub const ENCODER_FILTER: u8 = 0x01;
const BUTTON_TIMERS: [u8; 4] = [25, 0, 8, 20];
const ENCODER_TIMERS: [u8; 4] = [2, 0, 0, 0];

pub const SHORT_MIN: u8 = 10;
pub const DOUBLE_MIN: u8 = 10;
const DOUBLE_MAX: u8 = 100;
const REPEAT_MIN: u8 = 5;
const REPEAT_MAX: u8 = 100;
const STUCK_MIN: u8 = 5;

const STORED_MASK_GROUP: u32 = 0x3F;
const STORED_MASK_ADDRESS: u32 = 0x7F;
const STORED_ACTIVE: u32 = 0x80;
const STORED_NOTIFICATION: u8 = 0x80;
const FEEDBACK_AT: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceKind {
    Button,
    Encoder,
}

impl InstanceKind {
    #[must_use]
    pub const fn type_number(self) -> u8 {
        match self {
            Self::Button => TYPE_BUTTON,
            Self::Encoder => TYPE_ENCODER,
        }
    }
}

#[must_use]
pub const fn instance_count(mode: PortMode) -> usize {
    if mode.has_encoder() { KEYS - 1 } else { KEYS }
}

#[must_use]
pub const fn instance_kind(mode: PortMode, instance: usize) -> InstanceKind {
    if mode.has_encoder() && instance == 0 { InstanceKind::Encoder } else { InstanceKind::Button }
}

#[must_use]
pub const fn key_of(mode: PortMode, instance: usize) -> usize {
    if mode.has_encoder() { instance + 1 } else { instance }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Instance {
    pub groups: [u8; 3],
    pub filter: u8,
    pub priority: u8,
    pub scheme: u8,
    pub active: bool,
    pub timers: [u8; 4],
}

impl Instance {
    #[must_use]
    pub const fn factory(kind: InstanceKind) -> Self {
        let (filter, timers) = match kind {
            InstanceKind::Button => (BUTTON_FILTER, BUTTON_TIMERS),
            InstanceKind::Encoder => (ENCODER_FILTER, ENCODER_TIMERS),
        };
        Self {
            groups: [MASK; 3], filter, priority: DEFAULT_PRIORITY, scheme: 0, active: true, timers,
        }
    }

    #[must_use]
    pub const fn reset(self, kind: InstanceKind) -> Self {
        Self { active: self.active, ..Self::factory(kind) }
    }

    #[must_use]
    pub fn accepts_timer(kind: InstanceKind, timer: usize, value: u8) -> bool {
        match (kind, timer) {
            (InstanceKind::Encoder, 0 | 1) => true,
            (InstanceKind::Encoder, _) => false,
            (InstanceKind::Button, 0) => value >= SHORT_MIN,
            (InstanceKind::Button, 1) => value == 0 || (DOUBLE_MIN..=DOUBLE_MAX).contains(&value),
            (InstanceKind::Button, 2) => (REPEAT_MIN..=REPEAT_MAX).contains(&value),
            (InstanceKind::Button, _) => value >= STUCK_MIN,
        }
    }

    fn to_words(self) -> [u32; 2] {
        let groups = self.groups.iter().rev().fold(0, |word, &group| {
            word << 6 | if group == MASK { STORED_MASK_GROUP } else { u32::from(group) }
        });
        let first = groups
            | u32::from(self.filter) << 18
            | u32::from(self.priority - PRIORITY_MIN) << 26
            | u32::from(self.scheme) << 28
            | u32::from(self.active) << 31;
        [first, u32::from_le_bytes(self.timers)]
    }

    fn from_words(first: u32, second: u32, kind: InstanceKind) -> Option<Self> {
        let field = |shift: u32, mask: u32| (first >> shift & mask) as u8;
        let group = |shift| match field(shift, STORED_MASK_GROUP) {
            value if u32::from(value) == STORED_MASK_GROUP => Some(MASK),
            value if value <= GROUP_MAX => Some(value),
            _ => None,
        };
        let timers = second.to_le_bytes();
        let instance = Self {
            groups: [group(0)?, group(6)?, group(12)?],
            filter: field(18, 0xFF),
            priority: field(26, 3) + PRIORITY_MIN,
            scheme: field(28, 7),
            active: first >> 31 != 0,
            timers,
        };
        instance.is_valid(kind).then_some(instance)
    }

    fn is_valid(&self, kind: InstanceKind) -> bool {
        let timers = match kind {
            InstanceKind::Button => 4,
            InstanceKind::Encoder => 2,
        };
        self.scheme <= SCHEME_MAX
            && (kind == InstanceKind::Button || self.filter <= ENCODER_FILTER)
            && (0..timers).all(|timer| Self::accepts_timer(kind, timer, self.timers[timer]))
            && self.timers[timers..].iter().all(|&unused| unused == 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedbackVariables {
    pub timing: u8,
    pub active_brightness: u8,
    pub inactive_brightness: u8,
}

impl FeedbackVariables {
    pub const FACTORY: Self = Self { timing: 255, active_brightness: 255, inactive_brightness: 0 };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variables {
    pub address: u8,
    pub random: u32,
    pub groups: u32,
    pub application_active: bool,
    pub power_notification: bool,
    pub instances: [Instance; KEYS],
    pub feedback: [FeedbackVariables; KEYS],
}

impl Variables {
    #[must_use]
    pub const fn factory(mode: PortMode) -> Self {
        let mut instances = [Instance::factory(InstanceKind::Button); KEYS];
        instances[0] = Instance::factory(instance_kind(mode, 0));
        Self {
            address: MASK,
            random: RANDOM_MASK,
            groups: 0,
            application_active: true,
            power_notification: false,
            instances,
            feedback: [FeedbackVariables::FACTORY; KEYS],
        }
    }

    pub fn reset(&mut self, mode: PortMode) {
        self.groups = 0;
        self.random = RANDOM_MASK;
        self.feedback = [FeedbackVariables::FACTORY; KEYS];
        for (index, instance) in self.instances.iter_mut().enumerate() {
            *instance = instance.reset(instance_kind(mode, index));
        }
    }

    // IEC 62386-103 §9.16.2.1
    #[must_use]
    pub fn is_reset(&self, mode: PortMode) -> bool {
        let mut reset = *self;
        reset.reset(mode);
        *self == reset
    }

    // IEC 62386-103 §9.6.3
    pub fn settle_schemes(&mut self) {
        let (address, groups) = (self.address, self.groups);
        for instance in &mut self.instances {
            let possible = match instance.scheme {
                1 | 2 => address != MASK,
                3 => groups != 0,
                4 => instance.groups[0] != MASK,
                _ => true,
            };
            if !possible {
                instance.scheme = 0;
            }
        }
    }

    #[must_use]
    pub fn to_words(&self) -> [u32; VARIABLE_WORDS] {
        let mut words = [0; VARIABLE_WORDS];
        let address = if self.address == MASK { STORED_MASK_ADDRESS } else { u32::from(self.address) };
        let active = if self.application_active { STORED_ACTIVE } else { 0 };
        words[0] = (address | active) << 24 | self.random;
        words[1] = self.groups;
        for (pair, instance) in words[2..FEEDBACK_AT].chunks_exact_mut(2).zip(&self.instances) {
            pair.copy_from_slice(&instance.to_words());
        }
        if self.power_notification {
            words[3] |= u32::from(STORED_NOTIFICATION) << 24;
        }
        self.feedback_words(&mut words[FEEDBACK_AT..]);
        words
    }

    fn feedback_words(&self, words: &mut [u32]) {
        for (index, feedback) in self.feedback.iter().enumerate() {
            let fields = [feedback.timing, feedback.active_brightness, feedback.inactive_brightness];
            for (field, value) in fields.into_iter().enumerate() {
                let at = index * fields.len() + field;
                words[at / 4] |= u32::from(value) << (at % 4 * 8);
            }
        }
    }

    #[must_use]
    pub fn from_words(words: &[u32], mode: PortMode) -> Option<Self> {
        let &[first, groups, ref rest @ ..] = words else {
            return None;
        };
        let mut restored = Self::factory(mode);
        restored.random = first & RANDOM_MASK;
        restored.groups = groups;
        restored.application_active = first >> 24 & STORED_ACTIVE != 0;
        restored.address = stored_address(first >> 24 & STORED_MASK_ADDRESS)?;
        restored.power_notification = rest.get(1)?.to_le_bytes()[3] & STORED_NOTIFICATION != 0;
        if restored.restore_instances(rest, mode).is_some() {
            restored.restore_feedback(rest.get(FEEDBACK_AT - 2..)?);
        } else {
            restored.instances = Self::factory(mode).instances;
        }
        restored.settle_schemes();
        Some(restored)
    }

    fn restore_instances(&mut self, words: &[u32], mode: PortMode) -> Option<()> {
        for (index, instance) in self.instances.iter_mut().enumerate() {
            let first = *words.get(index * 2)?;
            let mut second = *words.get(index * 2 + 1)?;
            if index == 0 {
                second &= !(u32::from(STORED_NOTIFICATION) << 24);
            }
            *instance = Instance::from_words(first, second, instance_kind(mode, index))?;
        }
        Some(())
    }

    fn restore_feedback(&mut self, words: &[u32]) {
        let byte = |at: usize| words.get(at / 4).map_or(0, |word| word.to_le_bytes()[at % 4]);
        for (index, feedback) in self.feedback.iter_mut().enumerate() {
            let at = index * 3;
            *feedback = FeedbackVariables {
                timing: byte(at),
                active_brightness: byte(at + 1),
                inactive_brightness: byte(at + 2),
            };
        }
    }
}

const fn stored_address(value: u32) -> Option<u8> {
    match value {
        STORED_MASK_ADDRESS => Some(MASK),
        0..=63 => Some(value as u8),
        _ => None,
    }
}
