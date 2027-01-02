use dali2rust_contracts::msg::NightScope;

use super::hours::Evening;
use super::plan::{Hours, NightPlan, Scope};
use super::{Begun, Night, NightCause, NightClock, Now, RoomSet, Turned};

const MS_A_MINUTE: u64 = 60_000;
const COUNTS_EARLIER_MINUTES: u32 = 60;
const NO_EVENING_YET: u32 = 0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Watch {
    until: Option<u32>,
    evening: Option<u32>,
    pub(super) waits_for_dark: bool,
    pub(super) is_over: bool,
    pub(super) began_by_itself: bool,
    pub(super) dark_since_ms: Option<u64>,
    pub(super) went_dark_at: Option<u32>,
    touched_ms: u64,
}

impl Now {
    fn is_past(&self, since_ms: u64, minutes: u8) -> bool {
        self.mono_ms.saturating_sub(since_ms) >= u64::from(minutes) * MS_A_MINUTE
    }

    fn local_at(&self, before_ms: u64) -> Option<u32> {
        let minutes = self.mono_ms.saturating_sub(before_ms) / MS_A_MINUTE;
        self.local_minute?.checked_sub(u32::try_from(minutes).ok()?)
    }
}

impl Evening {
    pub(super) const fn counts(&self, went_dark_at: u32) -> bool {
        went_dark_at + COUNTS_EARLIER_MINUTES >= self.starts
    }

    pub(super) fn comes_after_dark(&self, went_dark_at: u32, dark_minutes: u8) -> Option<u32> {
        let at = self.starts.max(went_dark_at + u32::from(dark_minutes));
        self.is_before_its_end(at).filter(|_| self.counts(went_dark_at))
    }

    pub(super) fn is_before_its_end(&self, at: u32) -> Option<u32> {
        (at < self.ends).then_some(at)
    }
}

impl Watch {
    const fn from(now_ms: u64) -> Self {
        Self {
            until: None,
            evening: None,
            waits_for_dark: false,
            is_over: false,
            began_by_itself: false,
            dark_since_ms: None,
            went_dark_at: None,
            touched_ms: now_ms,
        }
    }

    pub(super) fn follow_the_clock(&mut self, clock: Option<NightClock>, local: Option<u32>) {
        let read = clock.zip(local);
        self.until = read.map(|(clock, local)| clock.next_until(local));
        self.evening = read.map(|(clock, local)| clock.evening_at(local).map_or(NO_EVENING_YET, |evening| evening.starts));
    }

    fn reads_a_new_clock(&mut self) {
        (self.until, self.evening) = (None, None);
    }

    fn counts_anew(&mut self, dark_since_ms: Option<u64>) {
        (self.evening, self.waits_for_dark, self.is_over) = (Some(NO_EVENING_YET), false, false);
        self.dark_since_ms = dark_since_ms;
    }

    fn enters_an_evening(&mut self, evening: Option<&Evening>, is_at_night: bool) -> bool {
        let entered = evening.map(|evening| evening.starts).or(self.evening).unwrap_or(NO_EVENING_YET);
        let is_new = self.evening.replace(entered).is_some_and(|before| before != entered);
        if is_new {
            (self.waits_for_dark, self.is_over) = (self.waits_for_dark && is_at_night, false);
        }
        is_new
    }

    pub(super) fn keys_rest_at(&self, now: Now, quiet_minutes: u8) -> Option<u32> {
        Some(now.local_at(self.touched_ms)? + u32::from(quiet_minutes))
    }

    pub(super) fn reads_when_it_went_dark(&mut self, now: Now) {
        let at = self.dark_since_ms.and_then(|since| now.local_at(since));
        let is_as_told = self.went_dark_at.zip(at).is_some_and(|(told, at)| told.abs_diff(at) <= 1);
        if !is_as_told {
            self.went_dark_at = at;
        }
    }

    fn comes(&self, hours: &Hours, evening: &Evening, now: Now, (is_restarted, quiet_minutes): (bool, u8)) -> Option<NightCause> {
        if self.is_over {
            return None;
        }
        let counted_since = self.dark_since_ms.filter(|_| self.went_dark_at.is_some_and(|at| evening.counts(at)));
        if counted_since.is_some_and(|since| now.is_past(since, hours.dark_minutes)) {
            return Some(NightCause::Dark);
        }
        if self.waits_for_dark || now.local_minute? < evening.latest {
            return None;
        }
        if is_restarted {
            return Some(NightCause::Restart);
        }
        now.is_past(self.touched_ms, quiet_minutes).then_some(NightCause::Late)
    }
}

impl Night {
    #[must_use]
    pub fn new(plan: NightPlan, now_ms: u64) -> Self {
        let mut night = Self::default();
        night.follow(plan, now_ms);
        night
    }

    pub fn follow(&mut self, plan: NightPlan, now_ms: u64) {
        self.begun.retain(|room, _| plan.rooms.contains(*room));
        self.house = self.house.filter(|_| !plan.rooms.is_empty());
        self.found = self.found.and(plan.rooms);
        self.forget_the_begins_of_ended_nights();
        if let Some(house) = self.house {
            let added = plan.rooms.without(self.plan.rooms);
            self.begun.extend(added.iter().map(|room| (room, house)));
            self.found = self.found.or(added);
        }
        self.usual_till_evening = self.usual_till_evening.and(plan.rooms);
        self.put_out_by_its_key = self.put_out_by_its_key.and(plan.by_themselves);
        self.lit = self.lit.and(plan.rooms);
        self.watch_the_hours_of(&plan, now_ms);
        self.plan = plan;
    }

    fn watch_the_hours_of(&mut self, plan: &NightPlan, now_ms: u64) {
        let is_the_first_room = self.is_past_a_restart && self.plan.rooms.is_empty() && !plan.rooms.is_empty();
        self.watches.retain(|scope, _| !is_the_first_room && plan.hours.contains_key(scope));
        for (scope, hours) in &plan.hours {
            let new = || Watch { waits_for_dark: is_the_first_room, ..Watch::from(now_ms) };
            let watch = self.watches.entry(*scope).or_insert_with(new);
            if self.plan.hours.get(scope).is_none_or(|before| before.clock != hours.clock) {
                watch.reads_a_new_clock();
            }
        }
    }

    #[must_use]
    pub fn rooms(&self) -> RoomSet {
        self.begun.keys().copied().collect()
    }

    #[must_use]
    pub fn is_everywhere(&self) -> bool {
        let is_somewhere = self.house.is_some() || !self.begun.is_empty();
        is_somewhere && self.plan.rooms.without(self.rooms()).is_empty()
    }

    #[must_use]
    pub const fn is_the_house_at_night(&self) -> bool {
        self.house.is_some()
    }

    pub fn only_these_were_lit(&mut self, rooms: RoomSet) {
        self.lit = self.lit.and(rooms);
    }

    pub fn see(&mut self, (lit, went_out_unseen): (RoomSet, RoomSet), now_ms: u64) {
        let was_lit = self.lit.or(went_out_unseen);
        let (went_dark, is_the_house_dark) = (was_lit.without(lit), !was_lit.is_empty() && lit.is_empty());
        for (scope, watch) in &mut self.watches {
            let (is_lit, is_put_out) = match scope {
                Scope::House => (!lit.is_empty(), is_the_house_dark),
                Scope::Room(room) => (lit.contains(*room), went_dark.and(self.put_out_by_its_key).contains(*room)),
            };
            if is_lit || is_put_out {
                watch.dark_since_ms = is_put_out.then_some(now_ms);
            }
        }
        self.put_out_by_its_key = self.put_out_by_its_key.without(lit.without(self.lit));
        self.lit = lit;
    }

    pub fn put_out_by_its_key(&mut self, (room, was_lit): (u8, bool), now_ms: u64) {
        self.put_out_by_its_key = self.put_out_by_its_key.or(RoomSet::one(room).and(self.plan.by_themselves));
        if was_lit {
            self.lit = self.lit.or(RoomSet::one(room));
        } else if let Some(watch) = self.watches.get_mut(&Scope::Room(room)) {
            watch.dark_since_ms = Some(now_ms);
        }
    }

    pub fn moved_otherwise(&mut self, room: u8) {
        self.put_out_by_its_key = self.put_out_by_its_key.without(RoomSet::one(room));
    }

    pub fn touched(&mut self, rooms: RoomSet, now_ms: u64) {
        let is_touched = |scope: &Scope| scope.room().is_none_or(|room| rooms.contains(room));
        self.watches.iter_mut().filter(|(scope, _)| is_touched(scope)).for_each(|(_, watch)| watch.touched_ms = now_ms);
    }

    pub fn on_time(&mut self, now: Now) {
        let Some(local) = now.local_minute else { return };
        self.keep_time(local, now);
        let seen = (!std::mem::replace(&mut self.is_past_a_restart, true), self.plan.quiet_minutes);
        self.watches.values_mut().for_each(|watch| watch.reads_when_it_went_dark(now));
        for (scope, hours) in self.plan.hours.clone() {
            let evening = hours.clock.evening_at(local).filter(|_| !self.plan.rooms.is_empty());
            if let Some(by) = evening.and_then(|evening| self.watches.get(&scope)?.comes(&hours, &evening, now, seen)) {
                self.comes_by_itself(scope, hours.rooms, Turned { at: Some(local), by });
            }
        }
    }

    fn comes_by_itself(&mut self, scope: Scope, rooms: RoomSet, begins: Turned) {
        let is_new = self.begun_in(scope).is_none();
        self.begin_in(rooms.without(self.usual_till_evening), scope == Scope::House, begins);
        self.watches.entry(scope).and_modify(|watch| watch.began_by_itself |= is_new);
    }

    pub(super) fn begun_in(&self, scope: Scope) -> Option<Turned> {
        scope.room().map_or(self.house, |room| self.begun.get(&room).copied())
    }

    fn keep_time(&mut self, local: u32, now: Now) {
        self.wakes_from_nights_without_a_clock(local, now);
        for (scope, hours) in self.plan.hours.clone() {
            let (until, evening, begun) = (hours.clock.next_until(local), hours.clock.evening_at(local), self.begun_in(scope));
            let Some(watch) = self.watches.get_mut(&scope) else { continue };
            let of_the_begun = || begun.and_then(|begun| begun.at).map(|at| hours.clock.next_until(at));
            let is_morning = watch.until.replace(until).or_else(of_the_begun).is_some_and(|before| before < until);
            let is_too_early = evening.is_none() && watch.began_by_itself;
            let is_new = watch.enters_an_evening(evening.as_ref(), begun.is_some());
            if is_morning {
                self.ends_in_the_morning(scope, self.rooms_that_end(scope.into()));
            } else if is_too_early {
                self.takes_back(scope, now.mono_ms);
            }
            if is_new {
                self.usual_till_evening = self.usual_till_evening.without(hours.rooms);
            }
        }
    }

    fn wakes_from_nights_without_a_clock(&mut self, local: u32, now: Now) {
        self.forget_the_begins_of_ended_nights();
        if self.begun_without_a_clock_ms.is_empty() {
            return;
        }
        let begun = std::mem::take(&mut self.begun_without_a_clock_ms);
        let at = |scope: &Scope| now.local_at(*begun.get(scope).or_else(|| begun.get(&Scope::House))?);
        for (scope, hours) in self.plan.hours.clone() {
            let is_past_its_morning = |scope: &Scope| at(scope).is_some_and(|at| hours.clock.next_until(at) < hours.clock.next_until(local));
            let rooms = self.rooms_that_end(scope.into()).iter().filter(|room| is_past_its_morning(&Scope::Room(*room))).collect();
            if is_past_its_morning(&scope) {
                self.ends_in_the_morning(scope, rooms);
                self.watches.entry(scope).and_modify(|watch| watch.counts_anew(watch.dark_since_ms));
            } else {
                self.drop_rooms(rooms);
            }
        }
    }

    fn forget_the_begins_of_ended_nights(&mut self) {
        let (house, begun) = (self.house, &self.begun);
        self.begun_without_a_clock_ms.retain(|scope, _| scope.room().map_or(house.is_some(), |room| begun.contains_key(&room)));
    }

    fn ends_in_the_morning(&mut self, scope: Scope, rooms: RoomSet) {
        self.drop_rooms(rooms);
        match scope {
            Scope::House => (self.house, self.house_ended) = (None, None),
            Scope::Room(room) => self.usual_till_evening = self.usual_till_evening.or(RoomSet::one(room)),
        }
        self.watches.entry(scope).and_modify(|watch| watch.began_by_itself = false);
    }

    fn takes_back(&mut self, scope: Scope, now_ms: u64) {
        let begun = self.begun_in(scope);
        let came_with_it = self.begun.iter().filter(|(_, turned)| Some(**turned) == begun).map(|(room, _)| *room).collect();
        let rooms = self.rooms_that_end(scope.into()).or(came_with_it);
        self.drop_rooms(rooms);
        if scope == Scope::House {
            self.house = None;
        }
        self.watches.entry(scope).and_modify(|watch| watch.began_by_itself = false);
        for scope in self.scopes_among(rooms, scope == Scope::House) {
            let dark_since_ms = self.is_dark_in(scope).then_some(now_ms);
            self.watches.entry(scope).and_modify(|watch| watch.counts_anew(dark_since_ms));
        }
    }

    fn is_dark_in(&self, scope: Scope) -> bool {
        scope.room().map_or(self.lit.is_empty(), |room| self.put_out_by_its_key.contains(room) && !self.lit.contains(room))
    }

    fn begin_in(&mut self, rooms: RoomSet, is_the_house: bool, begins: Turned) {
        let falls_asleep = rooms.without(self.rooms());
        self.begun.extend(falls_asleep.iter().map(|room| (room, begins)));
        if begins.by == NightCause::Restart {
            self.found = self.found.or(falls_asleep);
        }
        if is_the_house {
            self.house.get_or_insert(begins);
            self.house_ended = None;
        }
        for scope in self.scopes_among(rooms, is_the_house) {
            self.watches.entry(scope).and_modify(|watch| (watch.waits_for_dark, watch.dark_since_ms) = (true, None));
        }
    }

    fn scopes_among(&self, rooms: RoomSet, is_the_house: bool) -> Vec<Scope> {
        let own = rooms.and(self.plan.by_themselves).iter().map(Scope::Room);
        is_the_house.then_some(Scope::House).into_iter().chain(own).collect()
    }

    #[must_use]
    pub fn rooms_that_begin(&self, within: NightScope) -> RoomSet {
        match within {
            NightScope::House => self.plan.rooms,
            NightScope::RoomAndItsOwn(room) => RoomSet::one(room).or(self.plan.taken_by(room)),
            NightScope::Rooms(rooms) => RoomSet::from_mask(rooms),
        }
    }

    pub fn begin(&mut self, within: NightScope, by: NightCause, now: Now) {
        self.is_turned_by_hand(now);
        let rooms = self.rooms_that_begin(within);
        let (rooms, is_the_house) = (rooms.and(self.plan.rooms), within == NightScope::House && !self.plan.rooms.is_empty());
        self.usual_till_evening = self.usual_till_evening.without(rooms);
        self.begin_in(rooms, is_the_house, Turned { at: now.local_minute, by });
        for scope in self.scopes_among(rooms, is_the_house) {
            self.watches.entry(scope).and_modify(|watch| watch.is_over = false);
        }
        if now.local_minute.is_none() {
            let covered = is_the_house.then_some(Scope::House).into_iter().chain(rooms.iter().map(Scope::Room));
            self.begun_without_a_clock_ms.extend(covered.map(|scope| (scope, now.mono_ms)));
        }
    }

    pub fn end(&mut self, within: NightScope, by: NightCause, now: Now) {
        self.is_turned_by_hand(now);
        let rooms = self.rooms_that_end(within);
        self.drop_rooms(rooms);
        let with_the_house = self.plan.with_the_house();
        let is_the_last = !with_the_house.is_empty() && with_the_house.and(self.rooms()).is_empty();
        let is_the_house = within == NightScope::House || self.house.is_some() && is_the_last;
        if is_the_house {
            (self.house, self.house_ended) = (None, Some(Turned { at: now.local_minute, by }));
        }
        self.wait_for_the_dark(rooms, is_the_house, now);
    }

    pub fn begin_where_it_is_evening(&mut self, within: NightScope, by: NightCause, now: Now) -> Begun {
        let Some(within) = self.where_it_is_evening(within, now) else { return Begun::default() };
        let (rooms, house) = (self.rooms(), self.house.is_some());
        self.begin(within, by, now);
        Begun { house: self.house.is_some() && !house, rooms: self.rooms().without(rooms) }
    }

    fn where_it_is_evening(&self, within: NightScope, now: Now) -> Option<NightScope> {
        let NightScope::Rooms(rooms) = within else {
            return self.is_evening(Scope::House, now).then_some(within);
        };
        let of_the_evening: RoomSet = RoomSet::from_mask(rooms).iter().filter(|room| self.is_evening_in(*room, now)).collect();
        (!of_the_evening.is_empty()).then_some(NightScope::Rooms(of_the_evening.mask()))
    }

    fn is_evening(&self, scope: Scope, now: Now) -> bool {
        let clock = self.plan.hours.get(&scope).map(|hours| hours.clock);
        clock.zip(now.local_minute).is_some_and(|(clock, local)| clock.evening_at(local).is_some())
    }

    fn is_evening_in(&self, room: u8, now: Now) -> bool {
        if self.plan.by_themselves.contains(room) {
            return self.is_evening(Scope::Room(room), now);
        }
        let of_a_leader = |leader: u8| self.is_evening(Scope::Room(leader), now);
        self.is_evening(Scope::House, now) || self.plan.leaders_of(room).iter().any(of_a_leader)
    }

    pub fn take_back(&mut self, begun: Begun, by: NightCause, now: Now) {
        self.is_turned_by_hand(now);
        self.drop_rooms(begun.rooms);
        if begun.house {
            (self.house, self.house_ended) = (None, Some(Turned { at: now.local_minute, by }));
        }
        self.wait_for_the_dark(begun.rooms, begun.house, now);
    }

    pub fn starts_without_rooms(&mut self) {
        self.is_past_a_restart = true;
    }

    fn is_turned_by_hand(&mut self, now: Now) {
        if let Some(local) = now.local_minute {
            self.keep_time(local, now);
        }
        self.is_past_a_restart = true;
    }

    fn rooms_that_end(&self, within: NightScope) -> RoomSet {
        let at_night = |leaders: RoomSet| self.plan.taken_by_any(leaders.and(self.rooms()));
        match within {
            NightScope::House => self.plan.with_the_house().without(at_night(self.plan.by_themselves)),
            NightScope::RoomAndItsOwn(room) => {
                let (own, others) = (RoomSet::one(room), self.plan.by_themselves.without(RoomSet::one(room)));
                let along = if self.house.is_some() { RoomSet::default() } else { self.plan.taken_by(room) };
                own.or(along.without(at_night(others)))
            }
            NightScope::Rooms(rooms) => RoomSet::from_mask(rooms),
        }
    }

    fn drop_rooms(&mut self, rooms: RoomSet) {
        self.begun.retain(|room, _| !rooms.contains(*room));
        self.found = self.found.without(rooms);
    }

    fn wait_for_the_dark(&mut self, rooms: RoomSet, is_the_house: bool, now: Now) {
        for (scope, hours) in &self.plan.hours {
            let its_own = scope.room().map_or(self.plan.with_the_house(), RoomSet::one).and(rooms);
            let is_whole = if *scope == Scope::House { is_the_house } else { !its_own.is_empty() };
            let Some(watch) = self.watches.get_mut(scope).filter(|_| is_whole || !its_own.is_empty()) else { continue };
            watch.dark_since_ms = None;
            let Some((local, evening)) = now.local_minute.and_then(|local| Some((local, hours.clock.evening_at(local)?))) else { continue };
            let is_late = local >= evening.comes_back_before;
            if is_whole {
                (watch.waits_for_dark, watch.is_over, watch.began_by_itself) = (true, is_late, false);
            }
            if is_late {
                self.usual_till_evening = self.usual_till_evening.or(its_own);
            }
        }
    }
}
