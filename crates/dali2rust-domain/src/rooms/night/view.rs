use super::plan::Scope;
use super::{Night, Now, RoomSet, Turned};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeView {
    pub begun: Option<Turned>,
    pub until: Option<u32>,
    pub dark_since: Option<u32>,
    pub comes_at: Option<u32>,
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
        let is_over = self.usual_till_evening.contains(room);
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

    fn waited_for(&self, scope: Scope, now: Now) -> ScopeView {
        let Some((watch, hours)) = self.watches.get(&scope).zip(self.plan.hours.get(&scope)) else { return ScopeView::default() };
        let dark_since = watch.went_dark_at.filter(|_| watch.dark_since_ms.is_some());
        let is_waited_for = !watch.is_over && self.begun_in(scope).is_none();
        let comes_at = dark_since.zip(now.local_minute).filter(|_| is_waited_for).and_then(|(since, local)| {
            let evening = hours.clock.evening_ahead(local);
            evening.counts(since).then(|| evening.starts.max(since + u32::from(hours.dark_minutes)))
        });
        ScopeView { begun: None, until: self.until(scope, now), dark_since, comes_at, is_over: watch.is_over }
    }
}
