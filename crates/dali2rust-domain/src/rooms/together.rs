use serde::{Deserialize, Serialize};

use super::masters::{MasterRow, MasterTarget};
use super::presence::Glow;
use super::{is_a_room_id, HeldBy, LampSet, Room, RoomLamps, RoomLight, RoomRefusal, RoomRow, RoomTarget, Rooms, Sight};
use crate::key_actions::{named, KeyTarget};

mod company;

pub use company::{Company, Look, MovedBy, Order, COMPANY_STAYS_MS};

pub const MAX_OTHERS_OF_A_LIGHT: usize = 4;
pub const MAX_LINKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightSource {
    Room(u8),
    Light(RoomTarget),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkTime {
    Always,
    AfterSunset,
    AtNight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub source: LightSource,
    pub when: LinkTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComesOnWith {
    pub own: bool,
    pub others: Vec<Link>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Works,
    Missing,
    CannotLead,
}

pub struct Links<'a> {
    rooms: &'a Rooms,
    lamps: &'a RoomLamps,
    lights: Vec<(u8, RoomLight)>,
    led: LampSet,
    led_channels: Vec<u8>,
}

impl Default for ComesOnWith {
    fn default() -> Self {
        Self { own: true, others: Vec::new() }
    }
}

impl LightSource {
    fn is_valid(self) -> bool {
        match self {
            Self::Room(id) => is_a_room_id(id),
            Self::Light(target) => KeyTarget::from(target).is_valid(),
        }
    }
}

#[must_use]
pub fn link_field(row: usize, link: usize, field: &str) -> String {
    format!("rows[{row}].comes_on_with.others[{link}].{field}")
}

impl ComesOnWith {
    pub fn check(&self) -> Result<(), String> {
        named(self.others.len() <= MAX_OTHERS_OF_A_LIGHT, "comes_on_with.others")?;
        for (at, link) in self.others.iter().enumerate() {
            let once = self.others[..at].iter().all(|before| before.source != link.source);
            named(link.source.is_valid() && once, &format!("comes_on_with.others[{at}].source"))?;
        }
        Ok(())
    }

    fn holds(&self, source: LightSource) -> bool {
        self.others.iter().any(|link| link.source == source)
    }
}

impl RoomRow {
    #[must_use]
    pub fn is_led(&self) -> bool {
        !self.with.others.is_empty()
    }
}

impl Room {
    #[must_use]
    pub fn links(&self) -> usize {
        self.rows.iter().map(|row| row.with.others.len()).sum()
    }

    pub fn links_after_sunset(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let of_a_row = |(row, light): (usize, &RoomRow)| {
            let waits = light.with.others.iter().enumerate().filter(|(_, link)| link.when == LinkTime::AfterSunset);
            waits.map(|(link, _)| (row, link)).collect::<Vec<_>>()
        };
        self.rows.iter().enumerate().flat_map(of_a_row)
    }

    pub(super) fn leave_the_source(&mut self, room: u8) {
        self.rows.iter_mut().for_each(|row| row.with.others.retain(|link| link.source != LightSource::Room(room)));
    }

    pub(super) fn row(&self, target: RoomTarget) -> Option<&RoomRow> {
        self.rows.iter().find(|row| row.target == target)
    }
}

impl<'a> Links<'a> {
    #[must_use]
    pub fn of(rooms: &'a Rooms, lamps: &'a RoomLamps) -> Self {
        Self::among(rooms, lamps, RoomLight::of_every_room(rooms, lamps))
    }

    fn among(rooms: &'a Rooms, lamps: &'a RoomLamps, lights: Vec<(u8, RoomLight)>) -> Self {
        let (mut led, mut led_channels) = (LampSet::default(), Vec::new());
        for (one, (_, light)) in rooms.iter().zip(&lights) {
            for row in one.room.rows.iter().filter(|row| row.is_led()) {
                led = led.or(&light.lamps_of_the_row(row.target));
                led_channels.extend(row.target.channel());
            }
        }
        Self { rooms, lamps, lights, led, led_channels }
    }

    fn lamps_of_the_row(&self, room: u8, target: RoomTarget) -> LampSet {
        let light = self.lights.iter().find(|(id, _)| *id == room);
        light.map_or_else(LampSet::default, |(_, light)| light.lamps_of_the_row(target))
    }

    #[must_use]
    pub fn lamps_that_lead(&self, source: RoomTarget) -> LampSet {
        self.lamps.lit_by(source).without(&self.led)
    }

    #[must_use]
    pub fn state(&self, room: u8, source: LightSource) -> LinkState {
        match source {
            LightSource::Room(id) if id == room => LinkState::CannotLead,
            LightSource::Room(id) if self.rooms.room(id).is_none() => LinkState::Missing,
            LightSource::Room(_) => LinkState::Works,
            LightSource::Light(light) if !self.lamps.knows(light) => LinkState::Missing,
            LightSource::Light(RoomTarget::Channel(number)) if self.led_channels.contains(&number) => LinkState::CannotLead,
            LightSource::Light(RoomTarget::Channel(_)) => LinkState::Works,
            LightSource::Light(light) if self.lamps_that_lead(light).is_empty() => LinkState::CannotLead,
            LightSource::Light(_) => LinkState::Works,
        }
    }

    #[must_use]
    pub fn channels_that_lead(&self) -> Vec<u8> {
        let number = |(_, source, state)| match source {
            LightSource::Light(target) if state == LinkState::Works => target.channel(),
            LightSource::Light(_) | LightSource::Room(_) => None,
        };
        self.every().filter_map(number).collect()
    }

    fn is_lit(&self, source: LightSource, sight: &Sight) -> bool {
        match source {
            LightSource::Room(id) => {
                let (room, light) = (self.rooms.room(id), self.lights.iter().find(|(one, _)| *one == id));
                let is_lit = |row: &RoomRow| !row.is_led() && light.is_some_and(|(_, light)| light.glow_of(row.target, sight) == Glow::Lit);
                room.is_some_and(|room| room.rows.iter().any(is_lit))
            }
            LightSource::Light(RoomTarget::Channel(number)) => sight.glow_of_the_channel(number) == Glow::Lit,
            LightSource::Light(light) => sight.glow_of(&self.lamps_that_lead(light)) == Glow::Lit,
        }
    }

    #[must_use]
    pub fn lights_their_rooms_lead(self, sight: &Sight) -> Vec<(u8, RoomLight)> {
        let sight = sight.of_those_that_answer();
        let is_asked = |row: &RoomRow| row.with.others.iter().any(|link| self.is_lit(link.source, &sight));
        let of_a_room = |(room, light): &(u8, RoomLight)| {
            let row = |target| self.rooms.room(*room).and_then(|held| held.row(target));
            let held_by = |target| if row(target).is_some_and(is_asked) { HeldBy::Neighbours } else { HeldBy::ItsRoom };
            (*room, light.clone().held(held_by).that_its_room_leads())
        };
        self.lights.iter().map(of_a_room).collect()
    }

    fn is_a_part_of(&self, (room, target): (u8, RoomTarget), source: LightSource) -> bool {
        let LightSource::Light(source) = source else { return false };
        source == target || !self.lamps.lit_by(source).and(&self.lamps_of_the_row(room, target)).is_empty()
    }

    fn every(&self) -> impl Iterator<Item = (u8, LightSource, LinkState)> + '_ {
        self.rooms.iter().flat_map(|one| one.room.rows.iter().map(move |row| (one.id, row))).flat_map(move |(room, row)| {
            row.with.others.iter().map(move |link| (room, link.source, self.state(room, link.source)))
        })
    }
}

impl Rooms {
    #[must_use]
    pub fn has_a_channel(&self) -> bool {
        let is_led_by_one = |link: &Link| matches!(link.source, LightSource::Light(RoomTarget::Channel(_)));
        let of_a_room = |row: &RoomRow| row.target.channel().is_some() || row.with.others.iter().any(is_led_by_one);
        let of_a_master = |row: &MasterRow| matches!(row.target, MasterTarget::Light(RoomTarget::Channel(_)));
        self.iter().any(|one| one.room.rows.iter().any(of_a_room)) || self.masters().iter().any(|one| one.master.rows.iter().any(of_a_master))
    }

    pub(super) fn check_how_many_links(&self) -> Result<(), RoomRefusal> {
        let links: usize = self.iter().map(|one| one.room.links()).sum();
        if links > MAX_LINKS { Err(RoomRefusal::TooManyLinks) } else { Ok(()) }
    }

    pub(super) fn check_links(&self, id: u8, after: &Self, lamps: &RoomLamps) -> Result<(), RoomRefusal> {
        after.check_how_many_links()?;
        let (Some(room), links) = (after.room(id), Links::of(after, lamps)) else { return Ok(()) };
        let held = |target: RoomTarget| self.room(id).and_then(|held| held.row(target));
        for (row, light) in room.rows.iter().enumerate() {
            for (link, other) in light.with.others.iter().enumerate() {
                if held(light.target).is_some_and(|held| held.with.holds(other.source)) {
                    continue;
                }
                match links.state(id, other.source) {
                    LinkState::Works => {}
                    LinkState::Missing => return Err(RoomRefusal::SourceUnknown { row, link }),
                    LinkState::CannotLead => return Err(RoomRefusal::SourceCannotLead { row, link }),
                }
            }
        }
        self.check_whom_it_leads(id, room, (&links, lamps))
    }

    fn check_whom_it_leads(&self, id: u8, room: &Room, (links, lamps): (&Links<'_>, &RoomLamps)) -> Result<(), RoomRefusal> {
        let before = Links::of(self, lamps);
        let led_before = |target: RoomTarget| self.room(id).and_then(|held| held.row(target)).is_some_and(RoomRow::is_led);
        let stopped = links.every().filter(|(at, source, state)| {
            *state == LinkState::CannotLead && before.state(*at, *source) == LinkState::Works
        });
        for (room_of_the_other, source, _) in stopped {
            let is_its_source = |row: &RoomRow| row.is_led() && !led_before(row.target) && links.is_a_part_of((id, row.target), source);
            if let Some(row) = room.rows.iter().position(is_its_source) {
                return Err(RoomRefusal::LeadsAnother { row, room: room_of_the_other });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
