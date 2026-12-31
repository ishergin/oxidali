use std::sync::Arc;

use super::{Place, Stage, Stages};
use crate::rooms::presence::Glow;
use crate::rooms::together::Links;
use crate::rooms::{RoomLampsReadPort, RoomLight, RoomSightReadPort, RoomsReadPort, Sight};

pub type LitMaster = (u8, Option<bool>);

pub trait MasterLightReadPort: Send + Sync {
    fn lit_masters(&self) -> Vec<LitMaster>;
}

pub struct LightOfMasters {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub sight: Arc<dyn RoomSightReadPort>,
}

impl MasterLightReadPort for LightOfMasters {
    fn lit_masters(&self) -> Vec<LitMaster> {
        let rooms = &self.rooms.rooms_table().rooms;
        if rooms.masters().is_empty() {
            return Vec::new();
        }
        let lamps = self.lamps.room_lamps();
        let of_a_master = |id: u8| rooms.stages_of(id, &lamps).map(|stages| (id, stages));
        let masters: Vec<(u8, Stages)> = rooms.masters().iter().filter_map(|held| of_a_master(held.id)).collect();
        let links = Links::of(rooms, &lamps);
        let mut channels: Vec<u8> = masters.iter().flat_map(|(_, stages)| stages.channels()).chain(links.channels_that_lead()).collect();
        channels.sort_unstable();
        channels.dedup();
        let sight = self.sight.sight(&channels);
        let lights = links.lights_by_what_burns(&sight);
        let lights: Vec<(u8, RoomLight)> = lights.into_iter().map(|(id, light)| (id, light.that_its_room_leads())).collect();
        masters.iter().map(|(id, stages)| (*id, stages.are_lit(&lights, &sight))).collect()
    }
}

impl Stages {
    #[must_use]
    pub fn are_lit(&self, lights: &[(u8, RoomLight)], sight: &Sight) -> Option<bool> {
        let lights_nothing = !self.iter().any(|stage| stage.is_lit_by_its_master());
        let tells = |stage: &&Stage| if lights_nothing { stage.is_put_out_by_its_master() } else { stage.is_lit_by_its_master() };
        let glows: Vec<Glow> = self.iter().filter(tells).map(|stage| {
            let of_the_room = |room: u8| lights.iter().find(|(id, _)| *id == room).map(|(_, light)| light);
            let room = if let Place::Room(room) = stage.place { of_the_room(room) } else { None };
            stage.now(room, sight, false).glow
        }).collect();
        let is_nothing_known = !glows.is_empty() && glows.iter().all(|glow| *glow == Glow::Unknown);
        (!is_nothing_known).then(|| glows.contains(&Glow::Lit))
    }
}
