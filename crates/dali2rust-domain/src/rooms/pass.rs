use dali2rust_contracts::msg::ClusterRecordRef;

use super::{LampSet, OffOrder, Placement, Room, RoomLamp, RoomLamps, RoomRow, RoomTarget, Rooms};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Usual,
    Night,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    pub lit: LampSet,
    pub unknown: LampSet,
    pub lit_channels: Vec<u8>,
    pub unknown_channels: Vec<u8>,
}

pub trait RoomSightReadPort: Send + Sync {
    fn sight(&self, channels: &[u8]) -> Sight;
    fn slowest_fade_ms(&self, lamps: &LampSet) -> u32;
    fn channel(&self, number: u8) -> Option<ClusterRecordRef>;
    fn is_the_wire_ours(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedCommand {
    pub after_ms: u32,
    pub target: RoomTarget,
    pub level: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Light {
    Lamps { lamps: LampSet, whole: Option<RoomTarget> },
    Channel(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    light: Light,
    usual: Option<u8>,
    night: Option<u8>,
    pause_ms: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomLight {
    rows: Vec<Row>,
    off_order: OffOrder,
}

#[derive(Default)]
struct Series {
    commands: Vec<TimedCommand>,
    now_ms: u32,
    last: Option<(usize, u16)>,
}

impl RoomLight {
    #[must_use]
    pub fn of(rooms: &Rooms, id: u8, lamps: &RoomLamps) -> Option<Self> {
        Some(Self::placed(rooms.room(id)?, Placement::of(rooms, lamps).lamps_of(id), lamps))
    }

    fn placed(room: &Room, held: LampSet, lamps: &RoomLamps) -> Self {
        let mut free = held.without(&super::lamps::own_lamps(&room.rows));
        let rows = room.rows.iter().map(|row| Row {
            light: light_of(row, &mut free, lamps),
            usual: row.usual,
            night: row.night,
            pause_ms: row.pause_ms.unwrap_or(room.pause_ms),
        });
        Self { rows: rows.collect(), off_order: room.off_order }
    }

    pub(super) fn usual_levels(room: &Room, held: LampSet, lamps: &RoomLamps) -> Vec<(RoomLamp, u8)> {
        let level_of_each = |row: &Row| match (row.light, row.usual) {
            (Light::Lamps { lamps, .. }, Some(level)) => lamps.iter().map(|lamp| (lamp, level)).collect(),
            _ => Vec::new(),
        };
        Self::placed(room, held, lamps).rows.iter().flat_map(level_of_each).collect()
    }

    #[must_use]
    pub fn channels(&self) -> Vec<u8> {
        let number = |row: &Row| match row.light {
            Light::Channel(number) => Some(number),
            Light::Lamps { .. } => None,
        };
        self.rows.iter().filter_map(number).collect()
    }

    #[must_use]
    pub fn is_lit(&self, sight: &Sight) -> bool {
        self.rows.iter().any(|row| row.light.is_lit(sight))
    }

    #[must_use]
    pub fn lit_targets(&self, sight: &Sight) -> Vec<RoomTarget> {
        let part = |light: Light| if light.is_one_target() { light } else { light.lit_part(sight) };
        self.rows.iter().filter(|row| row.light.is_lit(sight)).flat_map(|row| part(row.light).targets()).collect()
    }

    #[must_use]
    pub fn turned_on(&self, column: Column, sight: &Sight) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for row in self.rows.iter().filter(|row| row.level(column).is_none() && row.light.may_be_lit(sight)) {
            series.now(row.light, None);
        }
        let mut in_turn = Series::default();
        for (at, row) in self.rows.iter().enumerate() {
            let Some(level) = row.level(column) else { continue };
            if row.light.is_whole_lit(sight) {
                series.now(row.light, Some(level));
                continue;
            }
            in_turn.next(at, row, Some(level));
            if in_turn.now_ms > 0 {
                series.now(row.light.lit_part(sight), Some(level));
            }
        }
        series.commands.extend(in_turn.commands);
        series.commands
    }

    #[must_use]
    pub fn turned_off(&self, sight: &Sight) -> Vec<TimedCommand> {
        let mut series = Series::default();
        self.in_off_order(|row| row.light.may_be_lit(sight)).for_each(|(at, row)| series.next(at, row, None));
        series.commands
    }

    #[must_use]
    pub fn turned_off_in_any_case(&self, sight: &Sight) -> Vec<TimedCommand> {
        let mut commands = self.turned_off(sight);
        let after_ms = commands.last().map_or(0, |last| last.after_ms);
        let mut dark = Series { now_ms: after_ms, ..Series::default() };
        self.in_off_order(|row| !row.light.may_be_lit(sight)).for_each(|(_, row)| dark.now(row.light, None));
        commands.extend(dark.commands);
        commands
    }

    fn in_off_order<'a>(&'a self, wanted: impl Fn(&Row) -> bool + 'a) -> impl Iterator<Item = (usize, &'a Row)> + 'a {
        let count = self.rows.len();
        let place = move |at: usize| if self.off_order == OffOrder::Reversed { count - 1 - at } else { at };
        (0..count).map(place).map(|at| (at, &self.rows[at])).filter(move |(_, row)| wanted(row))
    }
}

impl Row {
    const fn level(&self, column: Column) -> Option<u8> {
        match column {
            Column::Usual => self.usual,
            Column::Night => self.night,
        }
    }
}

impl Light {
    fn is_lit(&self, sight: &Sight) -> bool {
        match self {
            Self::Lamps { lamps, .. } => !lamps.and(&sight.lit).is_empty(),
            Self::Channel(number) => sight.lit_channels.contains(number),
        }
    }

    fn may_be_lit(&self, sight: &Sight) -> bool {
        self.is_lit(sight)
            || match self {
                Self::Lamps { lamps, .. } => !lamps.and(&sight.unknown).is_empty(),
                Self::Channel(number) => sight.unknown_channels.contains(number),
            }
    }

    fn is_whole_lit(&self, sight: &Sight) -> bool {
        match self {
            Self::Lamps { lamps, .. } => lamps.without(&sight.lit).is_empty(),
            Self::Channel(_) => self.is_lit(sight),
        }
    }

    fn lit_part(&self, sight: &Sight) -> Self {
        match self {
            Self::Lamps { lamps, .. } => Self::Lamps { lamps: lamps.and(&sight.lit), whole: None },
            Self::Channel(_) => Self::Lamps { lamps: LampSet::default(), whole: None },
        }
    }

    fn targets(&self) -> Vec<RoomTarget> {
        match self {
            Self::Lamps { whole: Some(target), .. } => vec![*target],
            Self::Lamps { lamps, whole: None } => {
                lamps.iter().map(|lamp| RoomTarget::Lamp { adapter_id: lamp.adapter_id, id: lamp.id }).collect()
            }
            Self::Channel(number) => vec![RoomTarget::Channel(*number)],
        }
    }

    const fn is_one_target(&self) -> bool {
        matches!(self, Self::Channel(_) | Self::Lamps { whole: Some(_), .. })
    }

    fn is_nothing(&self) -> bool {
        matches!(self, Self::Lamps { lamps, .. } if lamps.is_empty())
    }
}

impl Series {
    fn now(&mut self, light: Light, level: Option<u8>) {
        let after_ms = self.now_ms;
        self.commands.extend(light.targets().into_iter().map(|target| TimedCommand { after_ms, target, level }));
    }

    fn next(&mut self, at: usize, row: &Row, level: Option<u8>) {
        if row.light.is_nothing() {
            return;
        }
        if let Some((before, pause_ms)) = self.last {
            self.now_ms += u32::from(if before < at { pause_ms } else { row.pause_ms });
        }
        self.last = Some((at, row.pause_ms));
        self.now(row.light, level);
    }
}

fn light_of(row: &RoomRow, free: &mut LampSet, lamps: &RoomLamps) -> Light {
    let known = lamps.knows(row.target);
    match row.target {
        RoomTarget::Channel(number) => Light::Channel(number),
        RoomTarget::Lamp { .. } => {
            Light::Lamps { lamps: if known { lamps.lit_by(row.target) } else { LampSet::default() }, whole: None }
        }
        RoomTarget::Group { .. } => {
            let members = lamps.in_group(row.target);
            let mine = members.and(free);
            *free = free.without(&mine);
            Light::Lamps { lamps: mine, whole: (mine == members && lamps.is_one_on_the_wire(row.target)).then_some(row.target) }
        }
    }
}

#[cfg(test)]
mod tests;
