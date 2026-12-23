use crate::action::{Action, NewAction, Source};

pub const KEYS: usize = 4;
pub const SETTINGS_BYTES: usize = 236;
pub const SETTINGS_WORDS: usize = SETTINGS_BYTES / 4;
pub const POOL_BYTES: usize = SETTINGS_BYTES - POOL;
pub const NO_CONTROLLERS_GROUP: u8 = 0xFF;

const PORT_MODE: usize = 0;
const FLAGS: usize = 1;
const CONTROLLERS_GROUP: usize = 2;
const ENCODER_FLAGS: usize = 3;
const TRANSITIONS_PER_DETENT: usize = 4;
const RESERVED: usize = 5;
const POOL: usize = 8;

const INDICATORS_FITTED: u8 = 1;
const ENCODER_REVERSED: u8 = 1;
const DEFAULT_TRANSITIONS: u8 = 4;
const LAST_DEVICE_GROUP: u8 = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PortMode {
    FourKeys = 0,
    EncoderAndTwoKeys = 1,
    EncoderWithPushAndKey = 2,
}

impl PortMode {
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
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

    #[must_use]
    pub const fn has_push(self) -> bool {
        matches!(self, Self::EncoderWithPushAndKey)
    }

    #[must_use]
    pub const fn instances(self) -> usize {
        if self.has_encoder() { KEYS - 1 } else { KEYS }
    }

    #[must_use]
    pub const fn is_encoder(self, instance: u8) -> bool {
        self.has_encoder() && instance == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordError {
    PortMode,
    Flags,
    ControllersGroup,
    EncoderFlags,
    TransitionsPerDetent,
    Reserved,
    Action { index: u8 },
    ActionTwice { index: u8 },
    Full,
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
        bytes[CONTROLLERS_GROUP] = NO_CONTROLLERS_GROUP;
        bytes[TRANSITIONS_PER_DETENT] = DEFAULT_TRANSITIONS;
        Self { bytes }
    };

    pub fn parse(bytes: &[u8; SETTINGS_BYTES]) -> Result<Self, RecordError> {
        let mode = PortMode::from_byte(bytes[PORT_MODE]).ok_or(RecordError::PortMode)?;
        let group = bytes[CONTROLLERS_GROUP];
        let scalars = [
            (bytes[FLAGS] & !INDICATORS_FITTED == 0, RecordError::Flags),
            (group <= LAST_DEVICE_GROUP || group == NO_CONTROLLERS_GROUP, RecordError::ControllersGroup),
            (bytes[ENCODER_FLAGS] & !ENCODER_REVERSED == 0, RecordError::EncoderFlags),
            (matches!(bytes[TRANSITIONS_PER_DETENT], 1 | 2 | 4), RecordError::TransitionsPerDetent),
            (bytes[RESERVED..POOL].iter().all(|&byte| byte == 0), RecordError::Reserved),
        ];
        if let Some((_, error)) = scalars.into_iter().find(|(valid, _)| !valid) {
            return Err(error);
        }
        check_pool(&bytes[POOL..], mode)?;
        Ok(Self { bytes: *bytes })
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
    pub const fn controllers_group(&self) -> Option<u8> {
        match self.bytes[CONTROLLERS_GROUP] {
            NO_CONTROLLERS_GROUP => None,
            group => Some(group),
        }
    }

    #[must_use]
    pub fn asks_nobody(&self) -> bool {
        self.controllers_group().is_none() && self.actions().next().is_some()
    }

    #[must_use]
    pub const fn encoder_reversed(&self) -> bool {
        self.bytes[ENCODER_FLAGS] & ENCODER_REVERSED != 0
    }

    #[must_use]
    pub const fn transitions_per_detent(&self) -> u8 {
        self.bytes[TRANSITIONS_PER_DETENT]
    }

    pub fn actions(&self) -> impl Iterator<Item = (u8, Action<'_>)> {
        let mode = self.port_mode();
        entries(&self.bytes[POOL..]).filter_map(move |(at, entry)| Some((at, read(entry?, mode)?)))
    }

    #[must_use]
    pub fn action(&self, instance: u8, source: Source) -> Option<(u8, Action<'_>)> {
        self.actions().find(|(_, action)| action.instance == instance && action.source == source)
    }

    #[must_use]
    pub fn action_at(&self, at: u8) -> Option<Action<'_>> {
        self.actions().find_map(|(found, action)| (found == at).then_some(action))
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
        Self::parse(&bytes).ok()
    }
}

fn read(entry: &[u8], mode: PortMode) -> Option<Action<'_>> {
    let action = Action::read(entry, |instance| mode.is_encoder(instance))?;
    let pushes = matches!(action.source, Source::Knob(turn) if turn.is_pressed());
    (usize::from(action.instance) < mode.instances() && (!pushes || mode.has_push())).then_some(action)
}

fn entries(pool: &[u8]) -> impl Iterator<Item = (u8, Option<&[u8]>)> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let length = usize::from(*pool.get(at)?);
        let start = at;
        at = if length == 0 { pool.len() } else { at + length };
        (length != 0).then(|| (start as u8, pool.get(start..start + length)))
    })
}

fn check_pool(pool: &[u8], mode: PortMode) -> Result<(), RecordError> {
    let mut used = 0;
    for (index, (_, entry)) in entries(pool).enumerate() {
        let index = index as u8;
        let entry = entry.ok_or(RecordError::Action { index })?;
        let action = read(entry, mode).ok_or(RecordError::Action { index })?;
        let earlier = entries(pool).take(usize::from(index)).filter_map(|(_, entry)| read(entry?, mode));
        if earlier.into_iter().any(|other| (other.instance, other.source) == (action.instance, action.source)) {
            return Err(RecordError::ActionTwice { index });
        }
        used += entry.len();
    }
    if pool.iter().skip(used).any(|&byte| byte != 0) { Err(RecordError::Reserved) } else { Ok(()) }
}

#[derive(Debug, Clone)]
pub struct SettingsWriter {
    bytes: [u8; SETTINGS_BYTES],
    used: usize,
    actions: u8,
}

impl SettingsWriter {
    #[must_use]
    pub const fn new(mode: PortMode) -> Self {
        let mut bytes = Settings::DEFAULT.bytes;
        bytes[PORT_MODE] = mode as u8;
        Self { bytes, used: POOL, actions: 0 }
    }

    #[must_use]
    pub const fn indicators(mut self, fitted: bool) -> Self {
        self.bytes[FLAGS] = if fitted { INDICATORS_FITTED } else { 0 };
        self
    }

    #[must_use]
    pub const fn controllers_group(mut self, group: Option<u8>) -> Self {
        self.bytes[CONTROLLERS_GROUP] = match group {
            Some(group) => group,
            None => NO_CONTROLLERS_GROUP,
        };
        self
    }

    #[must_use]
    pub const fn encoder(mut self, reversed: bool, transitions_per_detent: u8) -> Self {
        self.bytes[ENCODER_FLAGS] = if reversed { ENCODER_REVERSED } else { 0 };
        self.bytes[TRANSITIONS_PER_DETENT] = transitions_per_detent;
        self
    }

    pub fn action(&mut self, action: &NewAction<'_>) -> Result<(), RecordError> {
        let room = &mut self.bytes[self.used..];
        let Some(written) = action.write(room) else {
            room.fill(0);
            return Err(RecordError::Full);
        };
        self.used += written;
        self.actions += 1;
        Ok(())
    }

    pub fn finish(self) -> Result<Settings, RecordError> {
        Settings::parse(&self.bytes)
    }
}
