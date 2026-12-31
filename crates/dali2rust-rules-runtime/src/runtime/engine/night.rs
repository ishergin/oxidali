use std::sync::Arc;

use dali2rust_domain::rooms::masters::number_of_a_master;
use dali2rust_domain::rooms::night::{NightReadPort, NightReport, RoomSet};
use dali2rust_domain::rooms::{Rooms, RoomsReadPort, RoomsTable};
use dali2rust_rules_model::{NightTransition, RoomRef};

use super::eval::{EvalResult, Unevaluable};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NightSeen {
    pub rooms: RoomSet,
    pub is_everywhere: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NightHere {
    pub table: Arc<RoomsTable>,
    pub seen: Option<NightSeen>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NightTurned {
    pub started: RoomSet,
    pub ended: RoomSet,
    pub everywhere: Option<NightTransition>,
}

impl NightSeen {
    #[must_use]
    pub fn of(report: &NightReport) -> Self {
        Self { rooms: report.rooms, is_everywhere: report.view.is_everywhere }
    }
}

impl NightHere {
    #[must_use]
    pub fn read(rooms: &dyn RoomsReadPort, night: &dyn NightReadPort) -> Self {
        let report = night.night();
        Self { table: rooms.rooms_table(), seen: report.is_known.then(|| NightSeen::of(&report)) }
    }

    pub(super) fn is_night(&self, room: Option<&RoomRef>) -> EvalResult<bool> {
        let seen = self.seen.ok_or(Unevaluable)?;
        let Some(room) = room else { return Ok(seen.is_everywhere) };
        room_id(&self.table.rooms, room).map(|id| seen.rooms.contains(id)).ok_or(Unevaluable)
    }

    pub(super) fn hears(&self, turned: &NightTurned, transition: NightTransition, room: Option<&RoomRef>) -> bool {
        let Some(room) = room else { return turned.everywhere == Some(transition) };
        let rooms = match transition {
            NightTransition::Starts => turned.started,
            NightTransition::Ends => turned.ended,
        };
        room_id(&self.table.rooms, room).is_some_and(|id| rooms.contains(id))
    }
}

pub(crate) fn room_id(rooms: &Rooms, room: &RoomRef) -> Option<u8> {
    rooms.held().iter().find(|held| is_named(room, held.id, &held.room.name)).map(|held| held.id)
}

pub(crate) fn master_id(rooms: &Rooms, master: &RoomRef) -> Option<u8> {
    rooms.masters().iter().find(|held| is_named(master, number_of_a_master(held.id), &held.master.name)).map(|held| held.id)
}

fn is_named(asked: &RoomRef, number: u8, name: &str) -> bool {
    match asked {
        RoomRef::Number(asked) => number == *asked,
        RoomRef::Name(asked) => name == asked,
    }
}
