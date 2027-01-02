use std::collections::VecDeque;

use dali2rust_bus::{publish_or_drop, BusChannel};
use dali2rust_contracts::msg::{DaliSetTargetStateCommand, DaliTargetScope, LightSetpoint, Origin, PowerState, RuntimeStateChangedEvent};
use dali2rust_domain::rooms::{level_said_of, said_of, Brightness, LampSet, Levels, RoomLamp, RoomTarget, RoomsReadPort};
use dali2rust_platform::wall_clock::local_minute;

use super::Executor;

const MS_IN_A_MINUTE: u64 = 60_000;
const MINUTES_A_NUMBER_IS_KNOWN_BY: u16 = 2;
const BETWEEN_MOVES_MS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    Off,
    AsItWas,
    At(Brightness),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Apart {
    pub(super) lamp: RoomLamp,
    pub(super) level: u8,
    pub(super) cause: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Follower {
    lamp: RoomLamp,
    told: u8,
    stands_at: u8,
}

pub(super) struct NewNumber {
    lamp: RoomLamp,
    level: u8,
    over: u8,
}

#[derive(Default)]
pub(super) struct ByHcl {
    followers: Vec<Follower>,
    minute: Option<u32>,
    moves: VecDeque<(RoomLamp, u8)>,
    moved_at_ms: Option<u64>,
    apart: VecDeque<Apart>,
}

impl Told {
    pub(super) fn setpoint(self) -> LightSetpoint {
        let (power, level) = match self {
            Self::Off => (PowerState::Off, None),
            Self::AsItWas => (PowerState::On, None),
            Self::At(brightness) => (PowerState::On, Some(brightness.in_silence())),
        };
        LightSetpoint { power, level, ..LightSetpoint::default() }
    }
}

impl ByHcl {
    pub(super) fn has_steps(&self) -> bool {
        !self.apart.is_empty() || !self.moves.is_empty()
    }

    pub(super) fn has_lights_apart(&self) -> bool {
        !self.apart.is_empty()
    }

    pub(super) fn next_apart(&mut self) -> Option<Apart> {
        self.apart.pop_front()
    }

    pub(super) fn next_move_at_ms(&self) -> Option<u64> {
        let at_ms = self.moved_at_ms.map_or(0, |at_ms| at_ms + BETWEEN_MOVES_MS);
        (!self.moves.is_empty()).then_some(at_ms)
    }

    pub(super) fn next_move(&mut self, now_ms: u64) -> Option<NewNumber> {
        self.next_move_at_ms().filter(|at_ms| *at_ms <= now_ms)?;
        self.moved_at_ms = Some(now_ms);
        let (lamp, level) = self.moves.pop_front()?;
        let over = self.followers.iter().find(|one| one.lamp == lamp)?.stands_at;
        Some(NewNumber { lamp, level, over })
    }

    pub(super) fn stops(&mut self) {
        self.moves.clear();
        self.apart.clear();
    }

    pub(super) fn leaves(&mut self, lamps: &LampSet) {
        self.followers.retain(|one| !lamps.contains(one.lamp));
        self.moves.retain(|(lamp, _)| !lamps.contains(*lamp));
    }

    fn keeps_only(&mut self, lamps: &LampSet) {
        self.followers.retain(|one| lamps.contains(one.lamp));
        self.moves.retain(|(lamp, _)| lamps.contains(*lamp));
    }

    fn follows(&mut self, lamps: &LampSet, level: u8) {
        self.followers.extend(lamps.iter().map(|lamp| Follower { lamp, told: level, stands_at: level }));
    }

    fn is_moved(&mut self, lamps: &LampSet, level: u8) {
        self.of(lamps).for_each(|one| (one.told, one.stands_at) = (level, level));
    }

    fn is_found_at(&mut self, lamps: &LampSet, level: u8) {
        self.of(lamps).for_each(|one| one.stands_at = level);
    }

    fn of<'a>(&'a mut self, lamps: &'a LampSet) -> impl Iterator<Item = &'a mut Follower> {
        self.followers.iter_mut().filter(|one| lamps.contains(one.lamp))
    }

    fn is_following(&self, lamp: RoomLamp) -> bool {
        self.followers.iter().any(|one| one.lamp == lamp)
    }
}

impl Executor {
    pub(super) fn send_light(&mut self, (target, told): (RoomTarget, Told), cause: Option<u64>, now_ms: u64) {
        let Told::At(Brightness::ByHcl { in_silence }) = told else {
            return self.send_told((target, told.setpoint()), cause, now_ms);
        };
        let says = self.seams.says.schedules_say(0);
        let number = |lamp| level_said_of(&says, lamp).unwrap_or(in_silence);
        let numbers: Vec<(RoomLamp, u8)> = self.lamps.room_lamps().lit_by(target).iter().map(|lamp| (lamp, number(lamp))).collect();
        let first = numbers.first().map_or(in_silence, |(_, level)| *level);
        if numbers.iter().any(|(_, level)| *level != first) {
            return self.by_hcl.apart.extend(numbers.into_iter().map(|(lamp, level)| Apart { lamp, level, cause }));
        }
        self.send_told((target, Told::At(Brightness::Level(first)).setpoint()), cause, now_ms);
    }

    pub(super) fn levels_now(&self, lamps: &LampSet) -> Levels {
        let mut now = Levels::known(self.seams.sight.levels(lamps));
        for (_, level) in now.lamps.iter_mut().filter(|(lamp, _)| self.by_hcl.is_following(*lamp)) {
            *level = Brightness::ByHcl { in_silence: level.in_silence() };
        }
        now
    }

    fn lamps_by_hcl(&self) -> LampSet {
        let table = self.store.rooms_table();
        if !table.rooms.asks_the_schedules() {
            return LampSet::default();
        }
        table.rooms.lamps_by_hcl(&self.lamps.room_lamps(), self.keeper.rooms_at_night())
    }

    pub(super) fn follow_no_other_lamps(&mut self) {
        if !self.by_hcl.followers.is_empty() {
            let lamps = self.lamps_by_hcl();
            self.by_hcl.keeps_only(&lamps);
        }
    }

    pub(super) fn the_schedules_see_a_light(&mut self, event: &RuntimeStateChangedEvent) {
        let moved = LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask());
        let level = event.state_setpoint.dapc_level();
        if event.commit_source.reads_the_gear() {
            return level.into_iter().for_each(|level| self.by_hcl.is_found_at(&moved, level));
        }
        if event.commit_source.is_hcl() {
            return level.into_iter().for_each(|level| self.by_hcl.is_moved(&moved, level));
        }
        self.by_hcl.leaves(&moved);
        if let Some(level) = level {
            self.follow_where_it_is_said(&moved, level);
        }
    }

    fn follow_where_it_is_said(&mut self, moved: &LampSet, level: u8) {
        let mut asked = self.lamps_by_hcl().and(moved).without(&self.levels_before_every_half().lamp_set());
        if asked.is_empty() {
            return;
        }
        if self.by_hcl.followers.is_empty() {
            self.by_hcl.minute = local_minute(self.seams.wall.as_ref());
        }
        for minutes_ago in 0..=MINUTES_A_NUMBER_IS_KNOWN_BY {
            let says = self.seams.says.schedules_say(minutes_ago);
            let told: LampSet = asked.iter().filter(|lamp| level_said_of(&says, *lamp) == Some(level)).collect();
            self.by_hcl.follows(&told, level);
            asked = asked.without(&told);
            if asked.is_empty() {
                return;
            }
        }
    }

    pub(super) fn keep_to_the_schedules(&mut self) {
        if self.by_hcl.followers.is_empty() {
            return;
        }
        if !self.seams.sight.is_the_wire_ours() {
            self.by_hcl = ByHcl::default();
            return;
        }
        let minute = local_minute(self.seams.wall.as_ref());
        if std::mem::replace(&mut self.by_hcl.minute, minute) == minute {
            return;
        }
        self.follow_no_other_lamps();
        let (says, lit) = (self.seams.says.schedules_say(0), self.seams.sight.sight(&[]).lit);
        let new_number = |one: &Follower| {
            let said = said_of(&says, one.lamp).filter(|said| lit.contains(one.lamp) && !said.held.contains(one.lamp))?;
            said.level.filter(|level| *level != one.told).map(|level| (one.lamp, level))
        };
        self.by_hcl.moves = self.by_hcl.followers.iter().filter_map(new_number).collect();
    }

    pub(super) fn next_minute_at_ms(&self) -> Option<u64> {
        let of_the_minute = self.seams.wall.now_ms().filter(|_| !self.by_hcl.followers.is_empty())? % MS_IN_A_MINUTE;
        Some(self.seams.clock.monotonic_ms() + MS_IN_A_MINUTE - of_the_minute)
    }

    pub(super) fn send_the_new_number(&self, NewNumber { lamp, level, over }: NewNumber) {
        if !self.lamps_by_hcl().contains(lamp) {
            return;
        }
        let command = DaliSetTargetStateCommand {
            registry_adapter_id: lamp.adapter_id,
            scope: DaliTargetScope::VirtualLamp,
            virtual_lamp_id: lamp.id,
            short_address: 0,
            group_id: 0,
            setpoint: Told::At(Brightness::Level(level)).setpoint(),
            hold_hcl: false,
            over_level: Some(over),
        };
        publish_or_drop(&self.publisher, BusChannel::Commands, self.frame_of(Origin::Hcl, None, command), "rooms-by-hcl");
    }
}
