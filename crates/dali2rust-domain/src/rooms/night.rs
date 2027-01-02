use std::collections::BTreeMap;
use std::sync::Arc;

use dali2rust_contracts::msg::{KeyAddress, NightAdoptCommand, NightChangedEvent, Origin};

mod hours;
mod plan;
mod set;
mod state;
mod told;
mod view;

pub use hours::{NightClock, NightRefusal, NightSettings, DARK_MINUTES, QUIET_MINUTES};
pub use plan::{NightBegins, NightPlan, OwnNight};
pub use set::RoomSet;
pub use view::{NightView, ScopeView};

use plan::Scope;
use state::Watch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub mono_ms: u64,
    pub local_minute: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NightCause {
    Dark,
    Late,
    Restart,
    OtherController,
    Key(KeyAddress),
    HomeAssistant,
    Rule,
    Screen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turned {
    pub at: Option<u32>,
    pub by: NightCause,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Begun {
    pub house: bool,
    pub rooms: RoomSet,
}

impl Begun {
    #[must_use]
    pub const fn is_nothing(&self) -> bool {
        !self.house && self.rooms.is_empty()
    }

    #[must_use]
    pub fn without(self, rooms: RoomSet, is_the_house: bool) -> Self {
        if is_the_house { Self::default() } else { Self { rooms: self.rooms.without(rooms), ..self } }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Night {
    plan: NightPlan,
    begun: BTreeMap<u8, Turned>,
    house: Option<Turned>,
    house_ended: Option<Turned>,
    usual_till_evening: RoomSet,
    watches: BTreeMap<Scope, Watch>,
    lit: RoomSet,
    put_out_by_its_key: RoomSet,
    found: RoomSet,
    is_past_a_restart: bool,
    is_left: Option<bool>,
    begun_without_a_clock_ms: BTreeMap<Scope, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NightReport {
    pub rooms: RoomSet,
    pub found: RoomSet,
    pub view: NightView,
    pub told: NightAdoptCommand,
    pub is_known: bool,
}

impl NightReport {
    #[must_use]
    pub fn says_the_same(&self, other: &Self) -> bool {
        let said = |report: &Self| (report.rooms, report.view.is_everywhere, report.is_known, report.view.rooms.is_empty());
        self.told == other.told && said(self) == said(other)
    }

    #[must_use]
    pub fn news(&self) -> NightChangedEvent {
        let all: RoomSet = self.view.rooms.iter().map(|(room, _)| *room).collect();
        NightChangedEvent {
            rooms: self.rooms.mask(),
            everywhere: self.view.is_everywhere,
            awake: all.without(self.rooms).mask(),
            found: self.found.mask(),
        }
    }
}

pub trait NightReadPort: Send + Sync {
    fn night(&self) -> Arc<NightReport>;

    fn waits_for_the_peer(&self) -> bool;

    fn peer_was_asked(&self);
}

impl From<Origin> for NightCause {
    fn from(origin: Origin) -> Self {
        match origin {
            Origin::Mqtt => Self::HomeAssistant,
            Origin::Rules => Self::Rule,
            _ => Self::Screen,
        }
    }
}

impl Night {
    #[must_use]
    pub const fn is_the_house_left(&self) -> bool {
        matches!(self.is_left, Some(true))
    }

    pub const fn leave_the_house(&mut self, is_left: bool) {
        self.is_left = Some(is_left);
    }

    #[must_use]
    pub fn report(&self, now: Now) -> NightReport {
        NightReport { rooms: self.rooms(), found: self.found, view: self.view(now), told: self.told(), is_known: self.is_past_a_restart }
    }
}

#[cfg(test)]
mod tests;
