use dali2rust_contracts::msg::{NightAdoptCommand, NightMarks};

use super::plan::Scope;
use super::{Night, NightCause, Now, RoomSet, Turned};

fn marked<'a>(scopes: impl Iterator<Item = &'a Scope>) -> NightMarks {
    scopes.fold(NightMarks::default(), |marks, scope| match scope {
        Scope::House => NightMarks { house: true, ..marks },
        Scope::Room(room) => NightMarks { rooms: marks.rooms | RoomSet::one(*room).mask(), ..marks },
    })
}

const fn names(marks: &NightMarks, scope: Scope) -> bool {
    match scope {
        Scope::House => marks.house,
        Scope::Room(room) => RoomSet::from_mask(marks.rooms).contains(room),
    }
}

impl Night {
    #[must_use]
    pub fn told(&self) -> NightAdoptCommand {
        NightAdoptCommand {
            begun: NightMarks { house: self.house.is_some(), rooms: self.rooms().mask() },
            usual_till_evening: self.usual_till_evening.mask(),
            waits_for_dark: marked(self.watches.iter().filter(|(_, watch)| watch.waits_for_dark).map(|(scope, _)| scope)),
            is_over: marked(self.watches.iter().filter(|(_, watch)| watch.is_over).map(|(scope, _)| scope)),
            is_left: self.is_the_house_left(),
        }
    }

    pub fn find(&mut self, told: &NightAdoptCommand, now: Now) {
        let (before, is_left) = (self.rooms(), self.is_left);
        self.hear(told, now);
        self.is_left = is_left.or(self.is_left);
        self.found = self.found.or(self.rooms().without(before));
    }

    pub fn hear(&mut self, told: &NightAdoptCommand, now: Now) {
        let begun = Turned { at: None, by: NightCause::OtherController };
        let is_turned = self.told().begun != told.begun;
        let rooms = RoomSet::from_mask(told.begun.rooms).and(self.plan.rooms);
        let is_first = !std::mem::replace(&mut self.is_past_a_restart, true);
        self.found = self.found.or(if is_first { rooms.without(self.rooms()) } else { RoomSet::default() }).and(rooms);
        self.house = told.begun.house.then(|| self.house.unwrap_or(begun));
        self.house_ended = self.house_ended.filter(|_| !told.begun.house);
        self.is_left = Some(told.is_left);
        self.begun_without_a_clock_ms.clear();
        self.begun = rooms.iter().map(|room| (room, *self.begun.get(&room).unwrap_or(&begun))).collect();
        self.usual_till_evening = RoomSet::from_mask(told.usual_till_evening).and(self.plan.rooms);
        for (scope, watch) in &mut self.watches {
            watch.follow_the_clock(self.plan.hours.get(scope).map(|hours| hours.clock), now.local_minute);
            (watch.waits_for_dark, watch.is_over) = (names(&told.waits_for_dark, *scope), names(&told.is_over, *scope));
            watch.dark_since_ms = watch.dark_since_ms.filter(|_| !is_turned);
            watch.began_by_itself &= !is_turned;
        }
    }
}
