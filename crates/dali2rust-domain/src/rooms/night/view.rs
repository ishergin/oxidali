use super::hours::Evening;
use super::plan::{Hours, Scope};
use super::state::Watch;
use super::{Night, Now, RoomSet, Turned};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeView {
    pub begun: Option<Turned>,
    pub until: Option<u32>,
    pub dark_since: Option<u32>,
    pub comes_at: Option<u32>,
    pub latest_at: Option<u32>,
    pub is_over: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NightView {
    pub is_everywhere: bool,
    pub house: ScopeView,
    pub house_ended: Option<Turned>,
    pub rooms: Vec<(u8, ScopeView)>,
}

impl Night {
    #[must_use]
    pub fn view(&self, now: Now) -> NightView {
        NightView {
            is_everywhere: self.is_everywhere(),
            house: ScopeView { begun: self.house, ..self.waited_for(Scope::House, now) },
            house_ended: self.house_ended,
            rooms: self.plan.rooms.iter().map(|room| (room, self.of_a_room(room, now))).collect(),
        }
    }

    fn of_a_room(&self, room: u8, now: Now) -> ScopeView {
        let begun = self.begun.get(&room).copied();
        let is_over = self.usual_till_evening.contains(room) && self.is_an_evening_of(room, now);
        if self.plan.by_themselves.contains(room) {
            return ScopeView { begun, is_over, ..self.waited_for(Scope::Room(room), now) };
        }
        ScopeView { begun, is_over, until: self.until_with_its_leaders(room, now), ..ScopeView::default() }
    }

    fn until(&self, scope: Scope, now: Now) -> Option<u32> {
        Some(self.plan.hours.get(&scope)?.clock.next_until(now.local_minute?))
    }

    fn until_with_its_leaders(&self, room: u8, now: Now) -> Option<u32> {
        let leaders = self.plan.leaders_of(room).and(self.rooms());
        let until = |scope| self.until(scope, now);
        let of_the_house = until(Scope::House).filter(|_| self.house.is_some() || leaders == RoomSet::default());
        leaders.iter().map(Scope::Room).filter_map(until).chain(of_the_house).max()
    }

    fn is_an_evening_of(&self, room: u8, now: Now) -> bool {
        let is_evening = |hours: &Hours| now.local_minute.and_then(|local| hours.clock.evening_at(local)).is_some();
        self.plan.hours.values().any(|hours| hours.rooms.contains(room) && is_evening(hours))
    }

    fn waited_for(&self, scope: Scope, now: Now) -> ScopeView {
        let Some((watch, hours)) = self.watches.get(&scope).zip(self.plan.hours.get(&scope)) else { return ScopeView::default() };
        let is_over = watch.is_over && now.local_minute.and_then(|local| hours.clock.evening_at(local)).is_some();
        let dark_since = watch.went_dark_at.filter(|_| watch.dark_since_ms.is_some());
        let coming = now.local_minute.and_then(|local| self.evening_to_come(watch, hours, local));
        let comes_at = coming.and_then(|evening| evening.comes_after_dark(dark_since?, hours.dark_minutes));
        let latest_at = coming.and_then(|evening| self.at_the_latest(scope, watch, &evening, now));
        ScopeView { begun: None, until: self.until(scope, now), dark_since, comes_at, latest_at, is_over }
    }

    fn evening_to_come(&self, watch: &Watch, hours: &Hours, local: u32) -> Option<Evening> {
        let evening = hours.clock.evening_ahead(local);
        let awake = hours.rooms.without(self.rooms());
        let to_come = if evening.starts > local {
            awake
        } else if watch.is_over {
            RoomSet::default()
        } else {
            awake.without(self.usual_till_evening)
        };
        (!to_come.is_empty()).then_some(evening)
    }

    fn at_the_latest(&self, scope: Scope, watch: &Watch, evening: &Evening, now: Now) -> Option<u32> {
        let is_ahead = evening.starts > now.local_minute?;
        let only_dark_brings_it = watch.waits_for_dark && (!is_ahead || self.begun_in(scope).is_some());
        let at = watch.keys_rest_at(now, self.plan.quiet_minutes).map_or(evening.latest, |rest| rest.max(evening.latest));
        evening.is_before_its_end(at).filter(|_| !only_dark_brings_it)
    }
}
