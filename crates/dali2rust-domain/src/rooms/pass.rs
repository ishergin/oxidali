use dali2rust_contracts::msg::ClusterRecordRef;

use super::presence::Glow;
pub use levels::Levels;
pub use shared::HeldBy;
use super::{Brightness, HeldRoom, LampSet, OffOrder, Placement, Room, RoomLamp, RoomLamps, RoomRow, RoomTarget, Rooms};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    #[default]
    Usual,
    Night,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    pub lit: LampSet,
    pub unknown: LampSet,
    pub silent: LampSet,
    pub lit_channels: Vec<u8>,
    pub unknown_channels: Vec<u8>,
}

pub trait RoomSightReadPort: Send + Sync {
    fn sight(&self, channels: &[u8]) -> Sight;
    fn slowest_fade_ms(&self, lamps: &LampSet) -> u32;
    fn channel(&self, number: u8) -> Option<ClusterRecordRef>;
    fn is_the_wire_ours(&self) -> bool;
    fn levels(&self, lamps: &LampSet) -> Vec<(RoomLamp, u8)>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedCommand {
    pub after_ms: u32,
    pub target: RoomTarget,
    pub level: Option<Brightness>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Light {
    Lamps { lamps: LampSet, whole: Option<RoomTarget> },
    Channel(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    target: RoomTarget,
    light: Light,
    usual: Option<Brightness>,
    night: Option<Brightness>,
    pause_ms: u16,
    is_nightlight: bool,
    is_led_by_its_room: bool,
    held_by: HeldBy,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoomLight {
    rows: Vec<Row>,
    off_order: OffOrder,
}

impl Sight {
    pub(super) fn of_those_that_answer(&self) -> Self {
        let (lit, unknown) = (self.lit.without(&self.silent), self.unknown.without(&self.silent));
        Self { lit, unknown, silent: LampSet::default(), ..self.clone() }
    }

    pub(super) fn glow_of(&self, lamps: &LampSet) -> Glow {
        Light::Lamps { lamps: *lamps, whole: None }.glow(self)
    }

    pub(super) fn glow_of_the_channel(&self, number: u8) -> Glow {
        Light::Channel(number).glow(self)
    }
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
            target: row.target,
            light: light_of(row, &mut free, lamps),
            usual: row.brightness(Column::Usual),
            night: row.brightness(Column::Night),
            pause_ms: row.pause_ms.unwrap_or(room.pause_ms),
            is_nightlight: row.is_nightlight,
            is_led_by_its_room: row.with.own,
            held_by: HeldBy::default(),
        });
        Self { rows: rows.collect(), off_order: room.off_order }
    }

    #[must_use]
    pub fn of_every_room(rooms: &Rooms, lamps: &RoomLamps) -> Vec<(u8, Self)> {
        let placement = Placement::of(rooms, lamps);
        rooms.iter().map(|one| (one.id, Self::placed(&one.room, placement.lamps_of(one.id), lamps))).collect()
    }

    #[must_use]
    pub fn lamps_by_row(held: &HeldRoom, placement: &Placement<'_>, lamps: &RoomLamps) -> Vec<LampSet> {
        let light = Self::placed(&held.room, placement.lamps_of(held.id), lamps);
        light.rows.iter().map(|row| lamps_of(std::iter::once(row))).collect()
    }

    pub(super) fn levels_in(column: Column, room: &Room, held: LampSet, lamps: &RoomLamps) -> Vec<(RoomLamp, Brightness)> {
        let level_of_each = |row: &Row| match (row.light, row.level(column).or(row.usual)) {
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
    pub fn column_in_force(&self, is_at_night: bool) -> Column {
        let has_a_night = self.rows.iter().any(|row| row.night.is_some());
        if is_at_night && has_a_night { Column::Night } else { Column::Usual }
    }

    fn rows_of_the_night(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| !row.is_nightlight && row.held_by.has_its_room())
    }

    #[must_use]
    pub fn puts_the_night_off(&self, sight: &Sight) -> bool {
        let answering = sight.of_those_that_answer();
        self.rows_of_the_night().any(|row| row.light.is_lit(&answering))
    }

    fn rows_a_sensor_minds(&self, with_nightlights: bool) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(move |row| (with_nightlights || !row.is_nightlight) && row.held_by.has_its_room())
    }

    fn rows_a_sensor_moves(&self, with_nightlights: bool) -> impl Iterator<Item = &Row> {
        self.rows_a_sensor_minds(with_nightlights).filter(|row| !row.held_by.has_neighbours())
    }

    #[must_use]
    pub fn glow(&self, sight: &Sight, with_nightlights: bool) -> Glow {
        let answering = sight.of_those_that_answer();
        let minds = || self.rows_a_sensor_minds(with_nightlights);
        if minds().any(|row| row.light.is_lit(&answering)) {
            Glow::Lit
        } else if minds().any(|row| row.light.may_be_lit(&answering)) {
            Glow::Unknown
        } else {
            Glow::Dark
        }
    }

    #[must_use]
    pub fn are_nightlights_dark(&self, sight: &Sight) -> bool {
        !self.rows.iter().any(|row| row.is_nightlight && row.light.is_lit(sight))
    }

    #[must_use]
    pub fn has(&self, column: Column) -> bool {
        self.rows.iter().any(|row| row.level(column).is_some())
    }

    #[must_use]
    pub fn is_all_lit_in(&self, column: Column, sight: &Sight) -> bool {
        self.rows.iter().filter(|row| row.level(column).is_some()).all(|row| row.light.is_whole_lit(sight))
    }

    #[must_use]
    pub fn turned_off_by_a_sensor(&self, sight: &Sight, with_nightlights: bool) -> Vec<TimedCommand> {
        self.told_to_go_out(sight, |row| (with_nightlights || !row.is_nightlight) && !row.held_by.has_neighbours())
    }

    fn told_to_go_out(&self, sight: &Sight, goes_out: impl Fn(&Row) -> bool) -> Vec<TimedCommand> {
        let mut series = Series::default();
        self.in_off_order(|row| goes_out(row) && row.light.may_be_lit(sight)).for_each(|(_, row)| series.now(row.light, None));
        series.commands
    }

    #[must_use]
    pub fn lamps(&self) -> LampSet {
        lamps_of(self.rows.iter())
    }

    #[must_use]
    pub fn lamps_in(&self, column: Column) -> LampSet {
        lamps_of(self.rows.iter().filter(|row| row.level(column).is_some()))
    }

    #[must_use]
    pub fn lamps_by_hcl(&self) -> LampSet {
        lamps_of(self.rows.iter().filter(|row| matches!(row.usual, Some(Brightness::ByHcl { .. }))))
    }

    #[must_use]
    pub fn lamps_of_the_night(&self) -> LampSet {
        lamps_of(self.rows_of_the_night())
    }

    #[must_use]
    pub fn turned_off_for_the_night(&self, sight: &Sight) -> Vec<TimedCommand> {
        self.all_told_to_go_out(sight, |row| !row.is_nightlight)
    }

    #[must_use]
    pub fn turned_off_by_a_master(&self, sight: &Sight, nightlights: &[RoomTarget], in_any_case: bool) -> Vec<TimedCommand> {
        let goes_out = |row: &Row| (!row.is_nightlight || nightlights.contains(&row.target)) && !row.held_by.has_neighbours();
        if in_any_case { self.all_told_to_go_out(sight, goes_out) } else { self.told_to_go_out(sight, goes_out) }
    }

    fn all_told_to_go_out(&self, sight: &Sight, goes_out: impl Fn(&Row) -> bool) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for may_be_lit in [true, false] {
            let wanted = |row: &Row| goes_out(row) && row.light.may_be_lit(sight) == may_be_lit;
            self.in_off_order(wanted).for_each(|(_, row)| series.now(row.light, None));
        }
        series.commands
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
    pub fn targets_of(&self, column: Column) -> Vec<RoomTarget> {
        self.rows.iter().filter(|row| row.level(column).is_some()).flat_map(|row| row.light.targets()).collect()
    }

    #[must_use]
    pub fn turned_on(&self, column: Column, sight: &Sight) -> Vec<TimedCommand> {
        self.lit_in(column, sight, |_| true)
    }

    fn lit_in(&self, column: Column, sight: &Sight, may_go_out: impl Fn(&Row) -> bool) -> Vec<TimedCommand> {
        let mut series = Series::default();
        for row in self.rows.iter().filter(|row| row.level(column).is_none() && row.light.may_be_lit(sight) && may_go_out(row)) {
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
    const fn level(&self, column: Column) -> Option<Brightness> {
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

    fn glow(&self, sight: &Sight) -> Glow {
        if self.is_lit(sight) {
            Glow::Lit
        } else if self.may_be_lit(sight) {
            Glow::Unknown
        } else {
            Glow::Dark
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
    fn now(&mut self, light: Light, level: Option<Brightness>) {
        let after_ms = self.now_ms;
        self.commands.extend(light.targets().into_iter().map(|target| TimedCommand { after_ms, target, level }));
    }

    fn next(&mut self, at: usize, row: &Row, level: Option<Brightness>) {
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

fn lamps_of<'a>(rows: impl Iterator<Item = &'a Row>) -> LampSet {
    rows.fold(LampSet::default(), |all, row| match row.light {
        Light::Lamps { lamps, .. } => all.or(&lamps),
        Light::Channel(_) => all,
    })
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

mod levels;
mod shared;
#[cfg(test)]
mod tests;
