use dali2rust_platform::cluster_link::MAX_CLUSTER_DATAGRAM_BYTES;
use serde::{Deserialize, Serialize};

use super::command::Command;
use super::header::Header;
use super::info::InfoPage;
use super::inputs::{InputEvent, InputInfoPage};
use super::lamps::{LampInfoPage, LampStatePage};
use super::note::WireNote;
use super::presence::{Hello, Pulse};
use super::switches::SwitchPage;

pub const PROTOCOL_TAG: [u8; 4] = *b"D2RC";

pub const PROTOCOL_VERSION: u8 = 1;

pub const CHAIN_DEPTH_VERSION: u8 = 2;

pub const PULSE_FLAGS_VERSION: u8 = 2;

pub const LAMP_SHARED_VERSION: u8 = 2;

pub const COMMAND_ORDER_VERSION: u8 = 3;

const NEWEST_VERSION: u8 = 3;

const _: () = assert!(
    COMMAND_ORDER_VERSION <= NEWEST_VERSION && PULSE_FLAGS_VERSION <= NEWEST_VERSION && LAMP_SHARED_VERSION <= NEWEST_VERSION
);

pub const PREAMBLE_BYTES: usize = PROTOCOL_TAG.len() + 2;

const VERSION_AT: usize = PROTOCOL_TAG.len();

const KIND_AT: usize = VERSION_AT + 1;

pub type DatagramBuffer = [u8; MAX_CLUSTER_DATAGRAM_BYTES];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameKind {
    Command = 0,
    Pulse = 1,
    Hello = 2,
    ChannelSceneInfo = 3,
    WireNote = 4,
    LampState = 5,
    LampInfo = 6,
    InputEvent = 7,
    InputInfo = 8,
    SwitchState = 9,
}

impl FrameKind {
    const ALL: [Self; 10] = [
        Self::Command,
        Self::Pulse,
        Self::Hello,
        Self::ChannelSceneInfo,
        Self::WireNote,
        Self::LampState,
        Self::LampInfo,
        Self::InputEvent,
        Self::InputInfo,
        Self::SwitchState,
    ];

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| *kind as u8 == byte)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame<'a> {
    Command(Command),
    Pulse(Pulse<'a>),
    Hello(Hello),
    ChannelSceneInfo(InfoPage<'a>),
    WireNote(WireNote),
    LampState(LampStatePage<'a>),
    LampInfo(LampInfoPage<'a>),
    InputEvent(InputEvent),
    InputInfo(InputInfoPage<'a>),
    SwitchState(SwitchPage<'a>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded<'a> {
    pub header: Header,
    pub frame: Frame<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    NotCluster,
    UnknownVersion(u8),
    UnknownKind(u8),
    TooLarge,
    Malformed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    TooLarge,
    OutOfRange,
    TooManyPages,
}

impl<'a> Frame<'a> {
    const fn kind(&self) -> FrameKind {
        match self {
            Self::Command(_) => FrameKind::Command,
            Self::Pulse(_) => FrameKind::Pulse,
            Self::Hello(_) => FrameKind::Hello,
            Self::ChannelSceneInfo(_) => FrameKind::ChannelSceneInfo,
            Self::WireNote(_) => FrameKind::WireNote,
            Self::LampState(_) => FrameKind::LampState,
            Self::LampInfo(_) => FrameKind::LampInfo,
            Self::InputEvent(_) => FrameKind::InputEvent,
            Self::InputInfo(_) => FrameKind::InputInfo,
            Self::SwitchState(_) => FrameKind::SwitchState,
        }
    }

    const fn version(&self) -> u8 {
        match self {
            Self::Command(_) => COMMAND_ORDER_VERSION,
            Self::Pulse(Pulse { flags: Some(_), .. }) => PULSE_FLAGS_VERSION,
            Self::LampInfo(_) => LAMP_SHARED_VERSION,
            _ => PROTOCOL_VERSION,
        }
    }

    fn in_range(&self) -> bool {
        match self {
            Self::Command(command) => command.in_range(),
            Self::WireNote(note) => note.in_range(),
            Self::Pulse(pulse) => pulse.in_range(),
            Self::InputEvent(event) => event.in_range(),
            Self::SwitchState(page) => page.in_range(),
            Self::Hello(_) | Self::ChannelSceneInfo(_) | Self::LampState(_) | Self::LampInfo(_) | Self::InputInfo(_) => true,
        }
    }

    fn write_body(&self, out: &mut [u8]) -> Result<usize, EncodeError> {
        match self {
            Self::Command(command) => put_command(command, out),
            Self::Pulse(pulse) => put_pulse(pulse, out),
            Self::Hello(hello) => put(hello, out),
            Self::ChannelSceneInfo(page) => page.write(out),
            Self::WireNote(note) => put(note, out),
            Self::LampState(page) => page.write(out),
            Self::LampInfo(page) => page.write(out),
            Self::InputEvent(event) => put(event, out),
            Self::InputInfo(page) => page.write(out),
            Self::SwitchState(page) => page.write(out),
        }
    }

    fn read_body(version: u8, kind: FrameKind, body: &'a [u8]) -> Result<Self, Rejection> {
        let frame = match kind {
            FrameKind::Command => Self::Command(read_command(version, body)?),
            FrameKind::Pulse => Self::Pulse(read_pulse(version, body)?),
            FrameKind::Hello => Self::Hello(whole(body)?),
            FrameKind::ChannelSceneInfo => Self::ChannelSceneInfo(InfoPage::decode(body)?),
            FrameKind::WireNote => Self::WireNote(whole(body)?),
            FrameKind::LampState => Self::LampState(LampStatePage::decode(body)?),
            FrameKind::LampInfo => Self::LampInfo(LampInfoPage::decode(body)?),
            FrameKind::InputEvent => Self::InputEvent(whole(body)?),
            FrameKind::InputInfo => Self::InputInfo(InputInfoPage::decode(body)?),
            FrameKind::SwitchState => Self::SwitchState(SwitchPage::decode(body)?),
        };
        if frame.in_range() {
            Ok(frame)
        } else {
            Err(Rejection::Malformed)
        }
    }
}

pub fn encode(
    header: &Header,
    frame: &Frame<'_>,
    buffer: &mut DatagramBuffer,
) -> Result<usize, EncodeError> {
    if !header.in_range() || !frame.in_range() {
        return Err(EncodeError::OutOfRange);
    }
    let at = write_versioned_head(buffer, frame.version(), frame.kind(), header)?;
    Ok(at + frame.write_body(&mut buffer[at..])?)
}

pub fn decode(datagram: &[u8]) -> Result<Decoded<'_>, Rejection> {
    if datagram.len() > MAX_CLUSTER_DATAGRAM_BYTES {
        return Err(Rejection::TooLarge);
    }
    let (version, kind, rest) = read_preamble(datagram)?;
    let (header, body) =
        postcard::take_from_bytes::<Header>(rest).map_err(|_| Rejection::Malformed)?;
    if !header.in_range() {
        return Err(Rejection::Malformed);
    }
    Ok(Decoded { header, frame: Frame::read_body(version, kind, body)? })
}

fn read_preamble(datagram: &[u8]) -> Result<(u8, FrameKind, &[u8]), Rejection> {
    let Some((preamble, rest)) = datagram.split_first_chunk::<PREAMBLE_BYTES>() else {
        return Err(Rejection::NotCluster);
    };
    if !preamble.starts_with(&PROTOCOL_TAG) {
        return Err(Rejection::NotCluster);
    }
    let version = preamble[VERSION_AT];
    if !(PROTOCOL_VERSION..=NEWEST_VERSION).contains(&version) {
        return Err(Rejection::UnknownVersion(version));
    }
    let kind_byte = preamble[KIND_AT];
    let kind = FrameKind::from_byte(kind_byte).ok_or(Rejection::UnknownKind(kind_byte))?;
    if !known_version(kind, version) {
        return Err(Rejection::UnknownVersion(version));
    }
    Ok((version, kind, rest))
}

const fn known_version(kind: FrameKind, version: u8) -> bool {
    match kind {
        FrameKind::Command => version <= COMMAND_ORDER_VERSION,
        FrameKind::Pulse => version == PROTOCOL_VERSION || version == PULSE_FLAGS_VERSION,
        FrameKind::LampInfo => version == LAMP_SHARED_VERSION,
        _ => version == PROTOCOL_VERSION,
    }
}

pub(crate) fn write_versioned_head(
    buffer: &mut DatagramBuffer,
    version: u8,
    kind: FrameKind,
    header: &Header,
) -> Result<usize, EncodeError> {
    buffer[..VERSION_AT].copy_from_slice(&PROTOCOL_TAG);
    buffer[VERSION_AT] = version;
    buffer[KIND_AT] = kind as u8;
    Ok(PREAMBLE_BYTES + put(header, &mut buffer[PREAMBLE_BYTES..])?)
}

pub(crate) fn put<T: Serialize + ?Sized>(value: &T, out: &mut [u8]) -> Result<usize, EncodeError> {
    postcard::to_slice(value, out)
        .map(|written| written.len())
        .map_err(|_| EncodeError::TooLarge)
}

fn put_command(command: &Command, out: &mut [u8]) -> Result<usize, EncodeError> {
    let at = put(command, out)?;
    let rest = out.get_mut(at..).ok_or(EncodeError::TooLarge)?;
    Ok(at + put(&(command.carried_chain_depth(), command.order), rest)?)
}

fn put_pulse(pulse: &Pulse<'_>, out: &mut [u8]) -> Result<usize, EncodeError> {
    let at = put(pulse, out)?;
    let Some(flags) = pulse.flags else {
        return Ok(at);
    };
    let rest = out.get_mut(at..).ok_or(EncodeError::TooLarge)?;
    Ok(at + put(&flags, rest)?)
}

fn read_pulse(version: u8, body: &[u8]) -> Result<Pulse<'_>, Rejection> {
    if version != PULSE_FLAGS_VERSION {
        return whole(body);
    }
    let (pulse, rest) = postcard::take_from_bytes::<Pulse<'_>>(body).map_err(|_| Rejection::Malformed)?;
    Ok(Pulse { flags: Some(whole(rest)?), ..pulse })
}

fn read_command(version: u8, body: &[u8]) -> Result<Command, Rejection> {
    let (command, rest) = postcard::take_from_bytes::<Command>(body).map_err(|_| Rejection::Malformed)?;
    let (chain_depth, order) = match version {
        COMMAND_ORDER_VERSION => whole(rest)?,
        CHAIN_DEPTH_VERSION => (whole(rest)?, 0),
        _ => whole::<()>(rest).map(|()| (0, 0))?,
    };
    Ok(Command { chain_depth, order, ..command })
}

fn whole<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, Rejection> {
    match postcard::take_from_bytes::<T>(body) {
        Ok((value, [])) => Ok(value),
        _ => Err(Rejection::Malformed),
    }
}
