use crate::button::Gesture;
use crate::time::{Micros, SECOND};

pub const KEYS: usize = 4;
pub const GESTURES: usize = 9;
pub const SETTINGS_BYTES: usize = 116;
pub const SETTINGS_WORDS: usize = SETTINGS_BYTES / 4;
pub const FORMAT_VERSION: u8 = 1;

const PORT_MODE: usize = 0;
const FLAGS: usize = 1;
const LOSS_TIMEOUT_S: usize = 2;
const RETURN_QUERIES: usize = 3;
const LEVEL_CHECK: usize = 4;
const ENCODER_FLAGS: usize = 5;
const TRANSITIONS_PER_DETENT: usize = 6;
const RESERVED: usize = 7;
const ACTIONS: usize = 8;
const ACTION_BYTES: usize = 3;

const INDICATORS_FITTED: u8 = 1;
const ENCODER_REVERSED: u8 = 1;
const KEY_MASK: u8 = 0x0F;
const DEFAULT_LOSS_TIMEOUT_S: u8 = 30;
const DEFAULT_RETURN_QUERIES: u8 = 2;
const DEFAULT_TRANSITIONS: u8 = 4;
const MIN_LOSS_TIMEOUT_S: u8 = 10;
const MAX_RETURN_QUERIES: u8 = 10;

const SHORT_TARGETS: u8 = 0x40;
const GROUP_TARGET: u8 = 0x40;
const GROUP_TARGET_END: u8 = 0x4F;
const BROADCAST_TARGET: u8 = 0xFF;
const LAST_SCENE: u8 = 15;
const LAST_LEVEL: u8 = 254;

const _: () = assert!(ACTIONS + KEYS * GESTURES * ACTION_BYTES == SETTINGS_BYTES);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortMode {
    FourKeys,
    EncoderAndTwoKeys,
    EncoderWithPushAndKey,
}

impl PortMode {
    const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::FourKeys),
            1 => Some(Self::EncoderAndTwoKeys),
            2 => Some(Self::EncoderWithPushAndKey),
            _ => None,
        }
    }

    #[must_use]
    pub const fn has_encoder(self) -> bool {
        !matches!(self, Self::FourKeys)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Short(u8),
    Group(u8),
    Broadcast,
}

impl Target {
    const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0..SHORT_TARGETS => Some(Self::Short(byte)),
            GROUP_TARGET..=GROUP_TARGET_END => Some(Self::Group(byte - GROUP_TARGET)),
            BROADCAST_TARGET => Some(Self::Broadcast),
            _ => None,
        }
    }

    // IEC 62386-102 §7.2.2
    #[must_use]
    pub const fn level_byte(self) -> u8 {
        match self {
            Self::Short(address) => address << 1,
            Self::Group(group) => 0x80 | (group << 1),
            Self::Broadcast => 0xFE,
        }
    }

    #[must_use]
    pub const fn command_byte(self) -> u8 {
        self.level_byte() | 1
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Off,
    Max,
    Min,
    Scene(u8),
    Level(u8),
    Toggle { on: OnCommand },
    DimUp,
    DimDown,
    DimAlternate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnCommand {
    Max,
    Level(u8),
    LastActive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Action {
    pub target: Target,
    pub verb: Verb,
}

impl Action {
    #[must_use]
    pub const fn is_dim(&self) -> bool {
        matches!(self.verb, Verb::DimUp | Verb::DimDown | Verb::DimAlternate)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    Empty,
    Mapped(Action),
    Invalid,
}

impl Verb {
    const fn from_bytes(verb: u8, argument: u8) -> Option<Self> {
        Some(match (verb, argument) {
            (1, 0) => Self::Off,
            (2, 0) => Self::Max,
            (3, 0) => Self::Min,
            (4, 0..=LAST_SCENE) => Self::Scene(argument),
            (5, 0..=LAST_LEVEL) => Self::Level(argument),
            (6, 0) => Self::Toggle { on: OnCommand::Max },
            (6, 1..=LAST_LEVEL) => Self::Toggle { on: OnCommand::Level(argument) },
            (6, _) => Self::Toggle { on: OnCommand::LastActive },
            (7, 0) => Self::DimUp,
            (8, 0) => Self::DimDown,
            (9, 0) => Self::DimAlternate,
            _ => return None,
        })
    }
}

fn entry(bytes: &[u8]) -> Entry {
    let &[target, verb, argument] = bytes else {
        return Entry::Invalid;
    };
    if verb == 0 {
        return Entry::Empty;
    }
    match (Target::from_byte(target), Verb::from_bytes(verb, argument)) {
        (Some(target), Some(verb)) => Entry::Mapped(Action { target, verb }),
        _ => Entry::Invalid,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    bytes: [u8; SETTINGS_BYTES],
}

impl Default for Settings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Settings {
    pub const DEFAULT: Self = {
        let mut bytes = [0; SETTINGS_BYTES];
        bytes[LOSS_TIMEOUT_S] = DEFAULT_LOSS_TIMEOUT_S;
        bytes[RETURN_QUERIES] = DEFAULT_RETURN_QUERIES;
        bytes[TRANSITIONS_PER_DETENT] = DEFAULT_TRANSITIONS;
        Self { bytes }
    };

    #[must_use]
    pub fn parse(bytes: &[u8; SETTINGS_BYTES]) -> Option<Self> {
        let scalars_valid = PortMode::from_byte(bytes[PORT_MODE]).is_some()
            && bytes[FLAGS] & !INDICATORS_FITTED == 0
            && bytes[LOSS_TIMEOUT_S] >= MIN_LOSS_TIMEOUT_S
            && (1..=MAX_RETURN_QUERIES).contains(&bytes[RETURN_QUERIES])
            && bytes[LEVEL_CHECK] & !KEY_MASK == 0
            && bytes[ENCODER_FLAGS] & !ENCODER_REVERSED == 0
            && matches!(bytes[TRANSITIONS_PER_DETENT], 1 | 2 | 4)
            && bytes[RESERVED] == 0;
        let actions_valid = bytes[ACTIONS..]
            .chunks_exact(ACTION_BYTES)
            .all(|chunk| entry(chunk) != Entry::Invalid);
        (scalars_valid && actions_valid).then_some(Self { bytes: *bytes })
    }

    #[must_use]
    pub const fn bytes(&self) -> &[u8; SETTINGS_BYTES] {
        &self.bytes
    }

    #[must_use]
    pub fn port_mode(&self) -> PortMode {
        PortMode::from_byte(self.bytes[PORT_MODE]).unwrap_or(PortMode::FourKeys)
    }

    #[must_use]
    pub const fn indicators_fitted(&self) -> bool {
        self.bytes[FLAGS] & INDICATORS_FITTED != 0
    }

    #[must_use]
    pub fn loss_timeout(&self) -> Micros {
        Micros::from(self.bytes[LOSS_TIMEOUT_S]) * SECOND
    }

    #[must_use]
    pub const fn return_queries(&self) -> u8 {
        self.bytes[RETURN_QUERIES]
    }

    #[must_use]
    pub const fn checks_level(&self, instance: usize) -> bool {
        self.bytes[LEVEL_CHECK] >> instance & 1 != 0
    }

    #[must_use]
    pub const fn encoder_reversed(&self) -> bool {
        self.bytes[ENCODER_FLAGS] & ENCODER_REVERSED != 0
    }

    #[must_use]
    pub const fn transitions_per_detent(&self) -> u8 {
        self.bytes[TRANSITIONS_PER_DETENT]
    }

    #[must_use]
    pub fn action(&self, instance: usize, gesture: Gesture) -> Option<Action> {
        self.action_at(instance, gesture as usize)
    }

    #[must_use]
    pub fn turn_action(&self, instance: usize, clockwise: bool) -> Option<Action> {
        self.action_at(instance, usize::from(!clockwise))
    }

    fn action_at(&self, instance: usize, slot: usize) -> Option<Action> {
        let start = ACTIONS + (instance * GESTURES + slot) * ACTION_BYTES;
        match entry(self.bytes.get(start..start + ACTION_BYTES)?) {
            Entry::Mapped(action) => Some(action),
            Entry::Empty | Entry::Invalid => None,
        }
    }

    #[must_use]
    pub fn to_words(&self) -> [u32; SETTINGS_WORDS] {
        let mut words = [0; SETTINGS_WORDS];
        for (word, chunk) in words.iter_mut().zip(self.bytes.chunks_exact(4)) {
            *word = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        words
    }

    #[must_use]
    pub fn from_words(words: &[u32]) -> Option<Self> {
        let mut bytes = [0; SETTINGS_BYTES];
        for (chunk, word) in bytes.chunks_exact_mut(4).zip(words) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        Self::parse(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(edits: &[(usize, u8)]) -> [u8; SETTINGS_BYTES] {
        let mut bytes = Settings::DEFAULT.bytes;
        for &(at, value) in edits {
            bytes[at] = value;
        }
        bytes
    }

    #[test]
    fn the_defaults_are_valid_and_map_nothing() {
        let settings = Settings::parse(&Settings::DEFAULT.bytes).expect("defaults parse");
        assert_eq!(settings.port_mode(), PortMode::FourKeys);
        assert_eq!(settings.loss_timeout(), 30 * SECOND);
        assert!((0..KEYS).all(|key| settings.action(key, Gesture::Short).is_none()));
    }

    #[test]
    fn each_field_out_of_range_is_refused_on_its_own() {
        let refused = [
            (PORT_MODE, 3), (FLAGS, 2), (LOSS_TIMEOUT_S, 9), (RETURN_QUERIES, 0),
            (RETURN_QUERIES, 11), (LEVEL_CHECK, 0x10), (ENCODER_FLAGS, 2),
            (TRANSITIONS_PER_DETENT, 3), (RESERVED, 1), (ACTIONS + 1, 10),
        ];
        for edit in refused {
            assert!(Settings::parse(&with(&[edit])).is_none(), "{edit:?} must be refused");
        }
    }

    #[test]
    fn an_action_needs_a_valid_target_and_argument() {
        let at = ACTIONS + Gesture::Short as usize * ACTION_BYTES;
        let toggle = with(&[(at, 0x43), (at + 1, 6), (at + 2, 255)]);
        let expected = Action { target: Target::Group(3), verb: Verb::Toggle { on: OnCommand::LastActive } };
        assert_eq!(Settings::parse(&toggle).and_then(|s| s.action(0, Gesture::Short)), Some(expected));
        assert!(Settings::parse(&with(&[(at, 0x50), (at + 1, 1)])).is_none(), "no such target");
        assert!(Settings::parse(&with(&[(at + 1, 4), (at + 2, 16)])).is_none(), "no such scene");
        assert!(Settings::parse(&with(&[(at + 1, 1), (at + 2, 1)])).is_none(), "OFF takes no argument");
    }

    #[test]
    fn words_round_trip() {
        let settings = Settings::parse(&with(&[(PORT_MODE, 2), (LEVEL_CHECK, 5)])).expect("valid");
        assert_eq!(Settings::from_words(&settings.to_words()), Some(settings));
    }

    #[test]
    fn targets_encode_as_part_102_addresses() {
        assert_eq!(Target::Short(5).command_byte(), 0x0B);
        assert_eq!(Target::Group(3).command_byte(), 0x87);
        assert_eq!(Target::Broadcast.command_byte(), 0xFF);
        assert_eq!(Target::Group(3).level_byte(), 0x86);
    }
}
