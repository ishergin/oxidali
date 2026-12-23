use crate::bytes::{Reader, Writer};
use crate::raw::{endangers_the_devices, endangers_the_gear};

const GROUP: u8 = 0x40;
const GROUP_LAST: u8 = 0x4F;
const BROADCAST: u8 = 0xFF;
const SHORT_LAST: u8 = 0x3F;
const LAST_SCENE: u8 = 15;
pub const LEVEL_MAX: u8 = 254;
pub const PAUSE_MAX_MS: u16 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Short(u8),
    Group(u8),
    Broadcast,
}

impl Target {
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0..=SHORT_LAST => Some(Self::Short(byte)),
            GROUP..=GROUP_LAST => Some(Self::Group(byte - GROUP)),
            BROADCAST => Some(Self::Broadcast),
            _ => None,
        }
    }

    #[must_use]
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::Short(address) => address,
            Self::Group(group) => GROUP | group,
            Self::Broadcast => BROADCAST,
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
pub enum Step {
    Off(Target),
    Max(Target),
    Min(Target),
    LastActive(Target),
    Up(Target),
    Down(Target),
    DimAlternate(Target),
    StepUp(Target),
    StepDown(Target),
    OnAndStepUp(Target),
    StepDownAndOff(Target),
    StopFading(Target),
    Warmer(Target),
    Cooler(Target),
    HueForward(Target),
    HueBack(Target),
    Level(Target, u8),
    Scene(Target, u8),
    Temperature(Target, u16),
    Colour(Target, [u8; 3]),
    Pause(u16),
    Raw16 { frame: u16, twice: bool },
    Raw24 { frame: [u8; 3], twice: bool },
}

const LEVEL: u8 = 17;
const SCENE: u8 = 18;
const TEMPERATURE: u8 = 19;
const COLOUR: u8 = 20;
const PAUSE: u8 = 21;
const RAW_16: u8 = 22;
const RAW_16_TWICE: u8 = 23;
const RAW_24: u8 = 24;
const RAW_24_TWICE: u8 = 25;

const PLAIN: [fn(Target) -> Step; 16] = [
    Step::Off, Step::Max, Step::Min, Step::LastActive, Step::Up, Step::Down, Step::DimAlternate, Step::StepUp,
    Step::StepDown, Step::OnAndStepUp, Step::StepDownAndOff, Step::StopFading, Step::Warmer, Step::Cooler,
    Step::HueForward, Step::HueBack,
];

impl Step {
    pub(crate) fn read(reader: &mut Reader<'_>) -> Option<Self> {
        let verb = reader.byte()?;
        if verb >= PAUSE {
            return Self::read_untargeted(verb, reader).filter(Self::is_valid);
        }
        let target = Target::from_byte(reader.byte()?)?;
        let step = match verb {
            LEVEL => Self::Level(target, reader.byte()?),
            SCENE => Self::Scene(target, reader.byte()?),
            TEMPERATURE => Self::Temperature(target, u16::from_be_bytes(reader.take()?)),
            COLOUR => Self::Colour(target, reader.take()?),
            _ => PLAIN.get(usize::from(verb.checked_sub(1)?))?(target),
        };
        step.is_valid().then_some(step)
    }

    fn read_untargeted(verb: u8, reader: &mut Reader<'_>) -> Option<Self> {
        Some(match verb {
            PAUSE => Self::Pause(u16::from_be_bytes(reader.take()?)),
            RAW_16 | RAW_16_TWICE => {
                Self::Raw16 { frame: u16::from_be_bytes(reader.take()?), twice: verb == RAW_16_TWICE }
            }
            RAW_24 | RAW_24_TWICE => Self::Raw24 { frame: reader.take()?, twice: verb == RAW_24_TWICE },
            _ => return None,
        })
    }

    pub(crate) fn write(&self, writer: &mut Writer<'_>) -> Option<()> {
        match *self {
            Self::Level(target, level) => writer.put(&[LEVEL, target.to_byte(), level]),
            Self::Scene(target, scene) => writer.put(&[SCENE, target.to_byte(), scene]),
            Self::Temperature(target, mirek) => {
                let [high, low] = mirek.to_be_bytes();
                writer.put(&[TEMPERATURE, target.to_byte(), high, low])
            }
            Self::Colour(target, [red, green, blue]) => writer.put(&[COLOUR, target.to_byte(), red, green, blue]),
            Self::Pause(time) => {
                let [high, low] = time.to_be_bytes();
                writer.put(&[PAUSE, high, low])
            }
            Self::Raw16 { frame, twice } => {
                let [address, opcode] = frame.to_be_bytes();
                writer.put(&[RAW_16 + u8::from(twice), address, opcode])
            }
            Self::Raw24 { frame: [address, instance, opcode], twice } => {
                writer.put(&[RAW_24 + u8::from(twice), address, instance, opcode])
            }
            _ => writer.put(&[self.plain_verb()?, self.target()?.to_byte()]),
        }
    }

    fn plain_verb(&self) -> Option<u8> {
        let target = self.target()?;
        PLAIN.iter().position(|make| make(target) == *self).map(|index| index as u8 + 1)
    }

    #[must_use]
    pub fn is_valid(&self) -> bool {
        match *self {
            Self::Level(_, level) => level <= LEVEL_MAX,
            Self::Scene(_, scene) => scene <= LAST_SCENE,
            Self::Temperature(_, mirek) => mirek != 0 && mirek != u16::MAX,
            Self::Colour(_, channels) => channels.iter().all(|&channel| channel <= LEVEL_MAX),
            Self::Pause(time) => time != 0 && time <= PAUSE_MAX_MS,
            Self::Raw16 { frame, .. } => !endangers_the_gear(frame),
            Self::Raw24 { frame, .. } => !endangers_the_devices(frame),
            _ => true,
        }
    }

    #[must_use]
    pub const fn target(&self) -> Option<Target> {
        match *self {
            Self::Off(target) | Self::Max(target) | Self::Min(target) | Self::LastActive(target) | Self::Up(target)
            | Self::Down(target) | Self::DimAlternate(target) | Self::StepUp(target) | Self::StepDown(target)
            | Self::OnAndStepUp(target) | Self::StepDownAndOff(target) | Self::StopFading(target)
            | Self::Warmer(target) | Self::Cooler(target) | Self::HueForward(target) | Self::HueBack(target)
            | Self::Level(target, _) | Self::Scene(target, _) | Self::Temperature(target, _)
            | Self::Colour(target, _) => Some(target),
            Self::Pause(_) | Self::Raw16 { .. } | Self::Raw24 { .. } => None,
        }
    }

    #[must_use]
    pub const fn is_relative(&self) -> bool {
        matches!(
            self,
            Self::Up(_) | Self::Down(_) | Self::DimAlternate(_) | Self::StepUp(_) | Self::StepDown(_)
                | Self::StopFading(_) | Self::Warmer(_) | Self::Cooler(_) | Self::HueForward(_) | Self::HueBack(_)
        )
    }

    // IEC 62386-102 Table 15
    #[must_use]
    pub const fn leaves_on(&self) -> Option<bool> {
        match *self {
            Self::Off(_) => Some(false),
            Self::Level(_, level) => Some(level > 0),
            Self::Max(_) | Self::Min(_) | Self::LastActive(_) | Self::OnAndStepUp(_) => Some(true),
            _ => None,
        }
    }
}
