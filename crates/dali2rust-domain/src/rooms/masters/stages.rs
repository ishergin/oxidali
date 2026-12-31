use super::{Master, MasterOff, MasterOn, MasterRow, MasterTarget};
use crate::rooms::night::RoomSet;
use crate::rooms::{LampSet, Placement, RoomLamps, RoomTarget, Rooms};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Room(u8),
    Light(RoomTarget),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    pub place: Place,
    pub lamps: LampSet,
    pub channels: Vec<u8>,
    pub off: MasterOff,
    pub on: MasterOn,
    pub pause_ms: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Twice {
    pub(super) places: [MasterTarget; 2],
    pub(super) light: Option<RoomTarget>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stages(pub(super) Vec<Stage>);

struct Lights<'a> {
    rooms: &'a Rooms,
    lamps: &'a RoomLamps,
    placement: Placement<'a>,
}

impl Twice {
    pub(super) fn is_of_the_places(&self, [one, other]: [MasterTarget; 2]) -> bool {
        self.places == [one, other] || self.places == [other, one]
    }
}

impl From<Place> for MasterTarget {
    fn from(place: Place) -> Self {
        match place {
            Place::Room(id) => Self::Room(id),
            Place::Light(target) => Self::Light(target),
        }
    }
}

impl Lights<'_> {
    fn stage(&self, place: Place, row: &MasterRow, pause_ms: u16) -> Stage {
        let (lamps, channels) = match place {
            Place::Room(id) => (self.placement.lamps_of(id), self.channels_of(id)),
            Place::Light(target) => (self.lamps.lit_by(target), target.channel().into_iter().collect()),
        };
        Stage { place, lamps, channels, off: row.off, on: row.on, pause_ms }
    }

    fn channels_of(&self, room: u8) -> Vec<u8> {
        self.rooms.room(room).map(|room| room.rows.iter().filter_map(|row| row.target.channel()).collect()).unwrap_or_default()
    }

    fn stages_of(&self, master: &Master) -> Vec<Stage> {
        let of_a_row = |row: &MasterRow| {
            let pause_ms = row.pause_ms.unwrap_or(master.pause_ms);
            match row.target {
                MasterTarget::Room(id) => vec![self.stage(Place::Room(id), row, pause_ms)],
                MasterTarget::Light(target) => vec![self.stage(Place::Light(target), row, pause_ms)],
                MasterTarget::Master(id) => self.stages_of_a_part(id, row, pause_ms),
            }
        };
        master.rows.iter().flat_map(of_a_row).collect()
    }

    fn stages_of_a_part(&self, id: u8, row: &MasterRow, pause_ms: u16) -> Vec<Stage> {
        let mut stages = self.rooms.master(id).map(|part| self.stages_of(part)).unwrap_or_default();
        for stage in &mut stages {
            if row.off == MasterOff::LeaveAlone {
                stage.off = MasterOff::LeaveAlone;
            }
            if row.on == MasterOn::LeaveAlone {
                stage.on = MasterOn::LeaveAlone;
            }
        }
        if let Some(last) = stages.last_mut() {
            last.pause_ms = pause_ms;
        }
        stages
    }
}

impl Rooms {
    #[must_use]
    pub fn stages_of(&self, master: u8, lamps: &RoomLamps) -> Option<Stages> {
        let lights = Lights { rooms: self, lamps, placement: Placement::of(self, lamps) };
        Some(Stages(lights.stages_of(self.master(master)?)))
    }
}

impl Rooms {
    #[must_use]
    pub fn rooms_led_by(&self, id: u8) -> RoomSet {
        let of_a_row = |row: &MasterRow| match row.target {
            MasterTarget::Room(id) => RoomSet::one(id),
            MasterTarget::Light(_) => RoomSet::default(),
            MasterTarget::Master(part) => self.rooms_led_by_a_part(part),
        };
        let led = self.master(id).map(|master| master.rows.iter().map(of_a_row).fold(RoomSet::default(), RoomSet::or));
        led.unwrap_or_else(|| RoomSet::one(id))
    }

    fn rooms_led_by_a_part(&self, id: u8) -> RoomSet {
        let rows = self.master(id).into_iter().flat_map(|part| &part.rows);
        rows.filter_map(|row| if let MasterTarget::Room(id) = row.target { Some(id) } else { None }).collect()
    }
}

impl Stage {
    #[must_use]
    pub fn shares_a_light(&self, other: &Self) -> bool {
        self.shared_light(other).is_some()
    }

    fn shared_light(&self, other: &Self) -> Option<RoomTarget> {
        let shared = self.lamps.and(&other.lamps);
        let first = if shared.is_empty() { None } else { shared.iter().next() };
        let lamp = first.map(|lamp| RoomTarget::Lamp { adapter_id: lamp.adapter_id, id: lamp.id });
        let channel = || self.channels.iter().find(|number| other.channels.contains(number));
        lamp.or_else(|| channel().map(|number| RoomTarget::Channel(*number)))
    }
}

impl Stages {
    pub fn iter(&self) -> impl Iterator<Item = &Stage> {
        self.0.iter()
    }

    #[must_use]
    pub fn rooms(&self) -> RoomSet {
        let room = |stage: &Stage| match stage.place {
            Place::Room(id) => Some(id),
            Place::Light(_) => None,
        };
        self.0.iter().filter_map(room).collect()
    }

    #[must_use]
    pub fn channels(&self) -> Vec<u8> {
        self.0.iter().flat_map(|stage| stage.channels.iter().copied()).collect()
    }

    pub(super) fn twice(&self) -> Vec<Twice> {
        let pairs = self.0.iter().enumerate().flat_map(|(at, other)| self.0[..at].iter().map(move |one| (one, other)));
        let is_twice = |(one, other): (&Stage, &Stage)| {
            let light = one.shared_light(other);
            let places = [one.place.into(), other.place.into()];
            (one.place == other.place || light.is_some()).then_some(Twice { places, light })
        };
        pairs.filter_map(is_twice).collect()
    }
}
