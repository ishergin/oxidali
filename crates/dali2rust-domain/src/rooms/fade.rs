use std::sync::Arc;

use super::{Placement, RoomLamp, RoomLamps, RoomLampsReadPort, RoomTarget, Rooms, RoomsReadPort};

// IEC 62386-102 §4.2, §9.5.4
const FIRST_VERSION_WITH_EXTENDED_FADE: u8 = 2 << 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LampFade {
    pub lamp: RoomLamp,
    pub short_address: Option<u8>,
    pub fade_time_ms: Option<u32>,
    pub extended_fade_time_ms: Option<u32>,
    pub version: Option<u8>,
    pub fade_rate: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomFade {
    pub lamps: Vec<LampFade>,
    pub channels: Vec<u8>,
}

pub trait LampFadesReadPort: Send + Sync {
    fn lamp_fades(&self, lamps: &[RoomLamp]) -> Vec<LampFade>;
}

pub trait RoomFadeReadPort: Send + Sync {
    fn room_fade(&self, room_id: u8) -> Option<RoomFade>;
}

pub struct FadeOfRooms {
    pub rooms: Arc<dyn RoomsReadPort>,
    pub lamps: Arc<dyn RoomLampsReadPort>,
    pub fades: Arc<dyn LampFadesReadPort>,
}

impl LampFade {
    #[must_use]
    pub fn has_extended_fade_time(&self) -> Option<bool> {
        let by_its_version = self.version.map(|version| version >= FIRST_VERSION_WITH_EXTENDED_FADE);
        self.extended_fade_time_ms.map(|_| true).or(by_its_version)
    }
}

pub(super) fn lights_of(rooms: &Rooms, lamps: &RoomLamps, room_id: u8) -> Option<(Vec<RoomLamp>, Vec<u8>)> {
    let room = rooms.room(room_id)?;
    let mut left = Placement::of(rooms, lamps).lamps_of(room_id);
    let (mut in_order, mut channels) = (Vec::new(), Vec::new());
    for row in &room.rows {
        let of_the_row = lamps.lit_by(row.target).and(&left);
        left = left.without(&of_the_row);
        in_order.extend(of_the_row.iter());
        if let RoomTarget::Channel(number) = row.target {
            channels.push(number);
        }
    }
    Some((in_order, channels))
}

impl RoomFadeReadPort for FadeOfRooms {
    fn room_fade(&self, room_id: u8) -> Option<RoomFade> {
        let (in_order, channels) = lights_of(&self.rooms.rooms_table().rooms, &self.lamps.room_lamps(), room_id)?;
        Some(RoomFade { lamps: self.fades.lamp_fades(&in_order), channels })
    }
}
