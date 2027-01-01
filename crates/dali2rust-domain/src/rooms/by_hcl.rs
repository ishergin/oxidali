use super::night::RoomSet;
use super::{LampSet, Placement, RoomLamp, RoomLamps, RoomLight, Rooms};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brightness {
    Level(u8),
    ByHcl { in_silence: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleSays {
    pub schedule_id: String,
    pub is_enabled: bool,
    pub lamps: LampSet,
    pub held: LampSet,
    pub level: Option<u8>,
}

pub trait SchedulesSayReadPort: Send + Sync {
    fn schedules_say(&self, minutes_ago: u16) -> Vec<ScheduleSays>;
}

pub trait LampsInRoomsReadPort: Send + Sync {
    fn lamps_in_rooms(&self) -> LampSet;
}

pub struct NoSchedules;

pub struct NoRooms;

impl LampsInRoomsReadPort for NoRooms {
    fn lamps_in_rooms(&self) -> LampSet {
        LampSet::default()
    }
}

impl SchedulesSayReadPort for NoSchedules {
    fn schedules_say(&self, _minutes_ago: u16) -> Vec<ScheduleSays> {
        Vec::new()
    }
}

impl Brightness {
    #[must_use]
    pub const fn in_silence(self) -> u8 {
        match self {
            Self::Level(level) | Self::ByHcl { in_silence: level } => level,
        }
    }

    #[must_use]
    pub const fn known(self) -> Option<u8> {
        match self {
            Self::Level(level) => Some(level),
            Self::ByHcl { .. } => None,
        }
    }

    #[must_use]
    pub fn when_said(self, said: Option<u8>) -> u8 {
        match self {
            Self::Level(level) => level,
            Self::ByHcl { in_silence } => said.unwrap_or(in_silence),
        }
    }
}

#[must_use]
pub fn said_of(says: &[ScheduleSays], lamp: RoomLamp) -> Option<&ScheduleSays> {
    let leads = || says.iter().rev().filter(|one| one.is_enabled && one.lamps.contains(lamp));
    leads().find(|one| one.level.is_some()).or_else(|| leads().next())
}

#[must_use]
pub fn level_said_of(says: &[ScheduleSays], lamp: RoomLamp) -> Option<u8> {
    said_of(says, lamp)?.level
}

impl Rooms {
    #[must_use]
    pub fn asks_the_schedules(&self) -> bool {
        self.iter().any(|one| one.room.rows.iter().any(|row| row.is_by_hcl))
    }

    #[must_use]
    pub fn lamps_by_hcl(&self, lamps: &RoomLamps, at_night: RoomSet) -> LampSet {
        if !self.asks_the_schedules() {
            return LampSet::default();
        }
        let by_day = RoomLight::of_every_room(self, lamps).into_iter().filter(|(room, _)| !at_night.contains(*room));
        by_day.fold(LampSet::default(), |all, (_, light)| all.or(&light.lamps_by_hcl()))
    }

    #[must_use]
    pub fn lamps_in_rooms(&self, lamps: &RoomLamps) -> LampSet {
        let placement = Placement::of(self, lamps);
        self.iter().fold(LampSet::default(), |all, one| all.or(&placement.lamps_of(one.id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rooms::together::ComesOnWith;
    use crate::rooms::{AdapterLamps, Room, RoomRow, RoomTarget};

    const LAMP: RoomLamp = RoomLamp { adapter_id: 0, id: 3 };

    fn says(schedule_id: &str, lamp: RoomLamp, level: Option<u8>) -> ScheduleSays {
        ScheduleSays { schedule_id: schedule_id.to_owned(), is_enabled: true, lamps: LampSet::one(lamp), held: LampSet::default(), level }
    }

    fn heard(says: &[ScheduleSays]) -> Option<(&str, Option<u8>)> {
        said_of(says, LAMP).map(|one| (one.schedule_id.as_str(), one.level))
    }

    #[test]
    fn the_last_schedule_that_speaks_gives_the_number_and_the_last_silent_one_is_named() {
        let (early, late) = (says("early", LAMP, Some(90)), says("late", LAMP, Some(40)));
        let (mute, dumb) = (says("mute", LAMP, None), says("dumb", LAMP, None));
        let of_another = says("zeal", RoomLamp { adapter_id: 1, id: 3 }, Some(7));
        assert_eq!(heard(&[early.clone(), late, of_another.clone()]), Some(("late", Some(40))));
        assert_eq!(heard(&[early, mute.clone()]), Some(("early", Some(90))), "a silent one does not hush the one before it");
        assert_eq!(heard(&[dumb, mute]), Some(("mute", None)));
        assert_eq!(heard(&[of_another]), None);
        let off = ScheduleSays { is_enabled: false, ..says("yard", LAMP, Some(200)) };
        assert_eq!(heard(&[says("early", LAMP, Some(90)), off.clone()]), Some(("early", Some(90))));
        assert_eq!(heard(&[off]), None, "one that is switched off leads nothing");
        assert_eq!(level_said_of(&[], LAMP), None);
    }

    fn row(target: RoomTarget, is_by_hcl: bool) -> RoomRow {
        RoomRow { target, usual: Some(120), night: Some(3), pause_ms: None, is_nightlight: false, is_by_hcl, with: ComesOnWith::default() }
    }

    fn rooms_of(rooms: &[&[RoomRow]], lamps: &RoomLamps) -> Rooms {
        (1..).zip(rooms).fold(Rooms::default(), |all, (id, rows)| {
            all.with(id, Room { rows: rows.to_vec(), ..Room::named(&format!("Room {id}")) }, lamps).expect("a room")
        })
    }

    #[test]
    fn the_lamps_by_hcl_are_those_of_such_rows_in_rooms_without_night() {
        let mut line = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        line.groups[2] = 0b111 << 20;
        let lamps = RoomLamps { adapters: vec![line] };
        let one = |id| RoomTarget::Lamp { adapter_id: 0, id };
        let group = RoomTarget::Group { adapter_id: 0, id: 2 };
        let rooms = rooms_of(&[&[row(one(1), true), row(one(2), false)], &[row(group, true), row(one(21), false)]], &lamps);
        let of = |mask| LampSet::of_adapter(0, mask);
        assert!(rooms.asks_the_schedules());
        assert_eq!(rooms.lamps_by_hcl(&lamps, RoomSet::default()), of(1 << 1 | 1 << 20 | 1 << 22), "a lamp of its own row goes by that row");
        assert_eq!(rooms.lamps_by_hcl(&lamps, RoomSet::one(2)), of(1 << 1));
        assert_eq!(rooms.lamps_in_rooms(&lamps), of(1 << 1 | 1 << 2 | 0b111 << 20));
        let by_numbers = rooms_of(&[&[row(one(1), false)]], &lamps);
        assert!(!by_numbers.asks_the_schedules());
        assert_eq!(by_numbers.lamps_by_hcl(&lamps, RoomSet::default()), LampSet::default());
    }

    #[test]
    fn a_light_that_does_not_come_on_and_a_channel_cannot_go_by_hcl() {
        let lamps = RoomLamps { adapters: vec![AdapterLamps { known: u64::MAX, ..AdapterLamps::default() }] };
        let lamp = row(RoomTarget::Lamp { adapter_id: 0, id: 1 }, true);
        let with = |row| Rooms::default().with(1, Room { rows: vec![row], ..Room::named("Hall") }, &lamps).map(drop);
        assert_eq!(with(lamp.clone()), Ok(()));
        let refused = |row| format!("{:?}", with(row).expect_err("refused"));
        assert!(refused(RoomRow { usual: None, ..lamp }).contains("usual_by_hcl"));
        assert!(refused(row(RoomTarget::Channel(4), true)).contains("usual_by_hcl"));
    }

    #[test]
    fn a_row_by_the_schedule_takes_its_own_number_only_in_silence() {
        let by_hcl = Brightness::ByHcl { in_silence: 120 };
        assert_eq!((by_hcl.when_said(Some(60)), by_hcl.when_said(None), by_hcl.known()), (60, 120, None));
        let own = Brightness::Level(120);
        assert_eq!((own.when_said(Some(60)), own.when_said(None), own.known()), (120, 120, Some(120)));
    }
}
