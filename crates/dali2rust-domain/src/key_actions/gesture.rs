use crate::dali::dev103::{instance_type, ButtonEvent};

const TURN: u8 = 0x10;
const PUSH_AND_TURN: u8 = 0x11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyGesture {
    Button(ButtonEvent),
    Turn,
    PushAndTurn,
}

impl KeyGesture {
    pub const TURNS: [Self; 2] = [Self::Turn, Self::PushAndTurn];

    pub fn all() -> impl Iterator<Item = Self> {
        ButtonEvent::ALL.into_iter().map(Self::Button).chain(Self::TURNS)
    }

    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Button(event) => event.code() as u8,
            Self::Turn => TURN,
            Self::PushAndTurn => PUSH_AND_TURN,
        }
    }

    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::all().find(|gesture| gesture.code() == code)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Button(event) => event.name(),
            Self::Turn => "turn",
            Self::PushAndTurn => "push_and_turn",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::all().find(|gesture| gesture.name() == name)
    }

    #[must_use]
    pub const fn is_a_turn(self) -> bool {
        matches!(self, Self::Turn | Self::PushAndTurn)
    }

    #[must_use]
    pub const fn instance_type(self) -> u8 {
        if self.is_a_turn() { instance_type::ABSOLUTE_INPUT } else { instance_type::PUSH_BUTTON }
    }

    #[must_use]
    pub fn is_made_at(kind: u8) -> bool {
        Self::all().any(|gesture| gesture.instance_type() == kind)
    }

    #[must_use]
    pub const fn button(self) -> Option<ButtonEvent> {
        match self {
            Self::Button(event) => Some(event),
            Self::Turn | Self::PushAndTurn => None,
        }
    }

    pub fn made_by(self, repeats: bool) -> impl Iterator<Item = ButtonEvent> {
        let told_in_its_place = self.button().map_or(&[][..], ButtonEvent::told_in_its_place);
        let repeated = repeats.then_some(ButtonEvent::LongPressRepeat);
        self.button().into_iter().chain(told_in_its_place.iter().copied()).chain(repeated)
    }
}

impl From<ButtonEvent> for KeyGesture {
    fn from(event: ButtonEvent) -> Self {
        Self::Button(event)
    }
}
