use super::{LightSource, Link, LinkState, LinkTime, Links};
use crate::rooms::night::RoomSet;
use crate::rooms::presence::Glow;
use crate::rooms::{Column, HeldBy, LampSet, RoomLamps, RoomLight, RoomRow, RoomTarget, Rooms, Sight, TimedCommand, WHOLE_HOUSE};

pub const COMPANY_STAYS_MS: u64 = 10 * 60_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MovedBy {
    #[default]
    Hand,
    Sensors,
    GoodNight,
}

pub struct Look<'a> {
    pub rooms: &'a Rooms,
    pub lamps: &'a RoomLamps,
    pub sight: &'a Sight,
    pub as_read: &'a Sight,
    pub nights: RoomSet,
    pub is_the_sun_down: Option<bool>,
    pub now_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub room: u8,
    pub target: RoomTarget,
    pub commands: Vec<TimedCommand>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Holds {
    #[default]
    No,
    Yes,
    Until(u64),
}

#[derive(Clone, Copy, Debug)]
struct Held {
    link: Link,
    was_lit: Option<bool>,
    holds: Holds,
    is_refused: bool,
}

#[derive(Clone, Debug)]
struct Shared {
    room: u8,
    target: RoomTarget,
    is_led_by_its_room: bool,
    links: Vec<Held>,
    is_its_rooms: bool,
    banned_until_ms: u64,
    has_burnt: bool,
    is_leaving: bool,
    is_going_out: bool,
    is_a_nightlight: bool,
    is_new: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Moved {
    lit: LampSet,
    out: LampSet,
}

#[derive(Debug, Default)]
pub struct Company {
    shared: Vec<Shared>,
    moved: Moved,
    by: Vec<(u8, MovedBy)>,
    was_the_sun_down: Option<bool>,
    is_running: bool,
}

#[derive(Clone, Copy)]
struct Told {
    glow: Glow,
    is_lit_by_a_command: bool,
    is_out_by_a_command: bool,
    by: MovedBy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    Stays,
    Asks,
    IsFoundLit,
    Leaves,
}

struct Scene<'a> {
    look: &'a Look<'a>,
    light: &'a RoomLight,
    column: Column,
    glow: Glow,
    is_the_sunset: bool,
}

impl Held {
    const fn new(link: Link) -> Self {
        Self { link, was_lit: None, holds: Holds::No, is_refused: false }
    }

    fn turns(&mut self, told: &Told, scene: &Scene<'_>) -> Turn {
        let is_lit = match told.glow {
            Glow::Lit => true,
            Glow::Dark => false,
            Glow::Unknown => return Turn::Stays,
        };
        match (self.was_lit.replace(is_lit), is_lit) {
            (Some(false), true) => Turn::Asks,
            (None, true) if told.is_lit_by_a_command => Turn::Asks,
            (None, true) => Turn::IsFoundLit,
            (Some(true), false) => Turn::Leaves,
            (None, false) if told.is_out_by_a_command && scene.glow != Glow::Dark && self.is_the_time(scene) => {
                self.holds = Holds::Yes;
                Turn::Leaves
            }
            (Some(true), true) if scene.is_the_sunset && self.waits_for_the_sunset() => Turn::Asks,
            _ => Turn::Stays,
        }
    }

    fn waits_for_the_sunset(&self) -> bool {
        self.link.when == LinkTime::AfterSunset && self.holds == Holds::No && !self.is_refused
    }

    fn is_the_time(&self, scene: &Scene<'_>) -> bool {
        match self.link.when {
            LinkTime::Always => true,
            LinkTime::AfterSunset => scene.look.is_the_sun_down.unwrap_or(true),
            LinkTime::AtNight => scene.column == Column::Night,
        }
    }

    fn leaves(&mut self, by: MovedBy, now_ms: u64) {
        let stays = by == MovedBy::Sensors || self.link.when == LinkTime::AtNight && by != MovedBy::GoodNight;
        if self.holds == Holds::Yes {
            self.holds = if stays { Holds::Until(now_ms + COMPANY_STAYS_MS) } else { Holds::No };
        }
    }

    fn is_put_out(&mut self) {
        self.is_refused |= self.was_lit == Some(true);
        self.holds = Holds::No;
    }

    fn follows_the_clock(&mut self, now_ms: u64) {
        if matches!(self.holds, Holds::Until(at_ms) if at_ms <= now_ms) {
            self.holds = Holds::No;
        }
    }
}

impl Shared {
    fn of((before, is_running): (&[Self], bool), room: u8, row: &RoomRow) -> Self {
        let held = before.iter().find(|one| (one.room, one.target) == (room, row.target));
        let was = |link: &Link| held.and_then(|held| held.links.iter().find(|one| one.link.source == link.source));
        let links = row.with.others.iter().map(|link| was(link).map_or_else(|| Held::new(*link), |held| Held { link: *link, ..*held }));
        let new = Self {
            room,
            target: row.target,
            is_led_by_its_room: row.with.own,
            links: Vec::new(),
            is_its_rooms: false,
            banned_until_ms: 0,
            has_burnt: false,
            is_leaving: false,
            is_going_out: false,
            is_a_nightlight: row.is_nightlight,
            is_new: !is_running,
        };
        let held = held.cloned().unwrap_or(new);
        let is_its_rooms = held.is_its_rooms && (row.with.own || !held.is_led_by_its_room);
        Self { is_led_by_its_room: row.with.own, is_a_nightlight: row.is_nightlight, links: links.collect(), is_its_rooms, ..held }
    }

    fn has_neighbours(&self) -> bool {
        self.links.iter().any(|held| held.holds != Holds::No)
    }

    fn held_by(&self) -> HeldBy {
        match (self.has_neighbours() || self.is_leaving, self.is_its_rooms) {
            (false, _) => HeldBy::ItsRoom,
            (true, true) => HeldBy::Both,
            (true, false) => HeldBy::Neighbours,
        }
    }

    fn is_put_out(&mut self, now_ms: u64) {
        let was_its_neighbours = self.held_by() == HeldBy::Neighbours;
        self.lets_go();
        (self.is_leaving, self.is_going_out, self.banned_until_ms) = (was_its_neighbours, true, now_ms + COMPANY_STAYS_MS);
    }

    fn lets_go(&mut self) {
        self.links.iter_mut().for_each(Held::is_put_out);
        (self.is_its_rooms, self.has_burnt, self.is_leaving) = (false, false, false);
    }

    fn starts_anew(&mut self) {
        self.links.iter_mut().for_each(|held| *held = Held::new(held.link));
        (self.is_its_rooms, self.has_burnt, self.is_leaving) = (false, false, false);
        (self.is_new, self.is_going_out, self.banned_until_ms) = (true, false, 0);
    }

    fn settles(&mut self, told: &[Told], scene: &Scene<'_>) -> Vec<TimedCommand> {
        let as_read = scene.light.glow_of(self.target, scene.look.as_read);
        let is_dark = as_read == Glow::Dark && scene.glow == Glow::Dark;
        if self.has_burnt && is_dark {
            self.lets_go();
        }
        (self.is_leaving, self.is_going_out) = (self.is_leaving && !is_dark, self.is_going_out && !is_dark);
        self.has_burnt |= as_read == Glow::Lit;
        let turns: Vec<Turn> = self.links.iter_mut().zip(told).map(|(held, told)| held.turns(told, scene)).collect();
        let had_neighbours = self.has_neighbours();
        let mut commands = Vec::new();
        for (at, turn) in turns.into_iter().enumerate() {
            let told = self.takes(at, (turn, told[at].by), scene);
            commands = if told.is_empty() { commands } else { told };
        }
        self.looks_who_lit_it(scene);
        self.links.iter_mut().for_each(|held| held.follows_the_clock(scene.look.now_ms));
        let is_left = had_neighbours && !self.has_neighbours() && !self.is_its_rooms;
        self.is_leaving |= is_left;
        if is_left { scene.light.out_alone(self.target) } else { commands }
    }

    fn takes(&mut self, at: usize, (turn, by): (Turn, MovedBy), scene: &Scene<'_>) -> Vec<TimedCommand> {
        match turn {
            Turn::Stays => Vec::new(),
            Turn::Leaves => {
                self.links[at].leaves(by, scene.look.now_ms);
                Vec::new()
            }
            Turn::IsFoundLit => {
                let is_held = scene.glow != Glow::Dark && self.links[at].is_the_time(scene);
                self.links[at].holds = if is_held { Holds::Yes } else { Holds::No };
                Vec::new()
            }
            Turn::Asks => self.is_asked_by(at, by, scene),
        }
    }

    fn is_asked_by(&mut self, at: usize, by: MovedBy, scene: &Scene<'_>) -> Vec<TimedCommand> {
        let is_banned = by == MovedBy::Sensors && scene.look.now_ms < self.banned_until_ms;
        self.links[at].is_refused = is_banned;
        if is_banned || !self.links[at].is_the_time(scene) {
            return Vec::new();
        }
        let burns_on = scene.glow == Glow::Lit && !self.is_leaving && !self.is_going_out;
        let commands = if burns_on { Vec::new() } else { scene.light.lit_alone(self.target, scene.column) };
        if burns_on || !commands.is_empty() {
            self.is_its_rooms |= burns_on && !self.has_neighbours();
            self.links[at].holds = Holds::Yes;
            (self.banned_until_ms, self.is_leaving, self.is_going_out) = (0, false, false);
        }
        self.has_burnt &= burns_on;
        commands
    }

    fn looks_who_lit_it(&mut self, scene: &Scene<'_>) {
        let is_known = scene.glow != Glow::Unknown && self.links.iter().all(|held| held.was_lit.is_some());
        if !is_known || !std::mem::take(&mut self.is_new) {
            return;
        }
        let is_nobodys = !self.is_led_by_its_room && !self.has_neighbours() && scene.glow == Glow::Lit;
        if let Some(first) = self.links.first_mut().filter(|_| is_nobodys) {
            first.holds = Holds::Until(scene.look.now_ms + COMPANY_STAYS_MS);
        }
    }
}

impl Company {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.shared.is_empty()
    }

    pub fn follow(&mut self, rooms: &Rooms) {
        let before = std::mem::take(&mut self.shared);
        let every = rooms.iter().flat_map(|one| one.room.rows.iter().map(move |row| (one.id, row)));
        self.shared = every.filter(|(_, row)| row.is_led()).map(|(room, row)| Shared::of((&before, self.is_running), room, row)).collect();
        self.by.retain(|(room, _)| rooms.room(*room).is_some());
    }

    pub fn runs(&mut self) {
        self.is_running = true;
    }

    #[must_use]
    pub fn channels(&self) -> Vec<u8> {
        let of_a_link = |held: &Held| match held.link.source {
            LightSource::Light(target) => target.channel(),
            LightSource::Room(_) => None,
        };
        self.shared.iter().flat_map(|one| &one.links).filter_map(of_a_link).collect()
    }

    #[must_use]
    pub fn held_by(&self, room: u8, target: RoomTarget) -> HeldBy {
        let shared = self.shared.iter().find(|one| (one.room, one.target) == (room, target));
        shared.map_or(HeldBy::ItsRoom, Shared::held_by)
    }

    pub fn starts_anew(&mut self) {
        self.shared.iter_mut().for_each(Shared::starts_anew);
        (self.moved, self.was_the_sun_down) = (Moved::default(), None);
        self.by.clear();
    }

    pub fn were_moved(&mut self, lamps: &LampSet, is_lit: bool) {
        let (now, before) = if is_lit { (&mut self.moved.lit, &mut self.moved.out) } else { (&mut self.moved.out, &mut self.moved.lit) };
        (*now, *before) = (now.or(lamps), before.without(lamps));
    }

    pub fn is_moved_by(&mut self, room: u8, by: MovedBy) {
        self.by.retain(|(one, _)| *one != room);
        self.by.push((room, by));
    }

    pub fn is_lit_by_its_room(&mut self, room: u8, light: &RoomLight, lit: &[RoomTarget]) {
        for one in self.shared.iter_mut().filter(|one| one.room == room && one.is_led_by_its_room) {
            if light.is_the_row_among(one.target, lit) {
                (one.is_its_rooms, one.is_leaving, one.is_going_out, one.banned_until_ms) = (true, false, false, 0);
            }
        }
    }

    pub fn were_not_told(&mut self, lamps: &LampSet, lights: &[(u8, RoomLight)]) {
        for one in &mut self.shared {
            let its = lights.iter().find(|(room, _)| *room == one.room).map(|(_, light)| light.lamps_of_the_row(one.target));
            if its.is_some_and(|its| !its.and(lamps).is_empty()) {
                (one.is_leaving, one.is_going_out) = (false, false);
            }
        }
    }

    #[must_use]
    pub fn is_asked_for(&self, room: u8, target: RoomTarget) -> bool {
        self.shared.iter().any(|one| (one.room, one.target) == (room, target) && one.has_neighbours())
    }

    pub fn is_put_out_by_its_room(&mut self, room: u8, now_ms: u64) {
        let is_there = |one: &&mut Shared| one.room == room && one.is_led_by_its_room;
        self.shared.iter_mut().filter(is_there).for_each(|one| one.is_put_out(now_ms));
    }

    pub fn is_put_out_by_a_master(&mut self, room: u8, now_ms: u64) {
        let is_there = |one: &&mut Shared| one.room == room && one.is_led_by_its_room && !one.is_a_nightlight;
        for one in self.shared.iter_mut().filter(is_there) {
            match one.held_by() {
                HeldBy::ItsRoom => one.is_put_out(now_ms),
                HeldBy::Both | HeldBy::Neighbours => one.is_its_rooms = false,
            }
        }
    }

    pub fn goes_dark_for_the_night(&mut self, led: u8, now_ms: u64) {
        let is_there = |one: &&mut Shared| (led == WHOLE_HOUSE || one.room == led) && !one.is_a_nightlight;
        self.shared.iter_mut().filter(is_there).for_each(|one| one.is_put_out(now_ms));
    }

    pub fn is_left_by_its_sensors(&mut self, room: u8, with_nightlights: bool) {
        let is_there = |one: &&mut Shared| one.room == room && (with_nightlights || !one.is_a_nightlight);
        self.shared.iter_mut().filter(is_there).for_each(|one| one.is_its_rooms = false);
    }

    pub fn are_moved_by_others(&mut self, (lamps, is_lit): (&LampSet, bool), lights: &[(u8, RoomLight)], now_ms: u64) {
        for (room, _) in lights.iter().filter(|(_, light)| !light.lamps().and(lamps).is_empty()) {
            self.is_moved_by(*room, MovedBy::Hand);
        }
        if !is_lit {
            self.are_put_out_by_others(lamps, lights, now_ms);
        }
    }

    fn are_put_out_by_others(&mut self, lamps: &LampSet, lights: &[(u8, RoomLight)], now_ms: u64) {
        for one in &mut self.shared {
            let its = lights.iter().find(|(room, _)| *room == one.room).map(|(_, light)| light.lamps_of_the_row(one.target));
            if its.is_some_and(|its| !its.is_empty() && its.without(lamps).is_empty()) {
                one.is_put_out(now_ms);
            }
        }
    }

    pub fn wants_no_more(&mut self, room: u8, by: MovedBy, now_ms: u64) {
        for held in self.shared.iter_mut().flat_map(|one| &mut one.links) {
            let is_over = held.link.when != LinkTime::AtNight || by == MovedBy::GoodNight;
            let is_let_go = held.link.source == LightSource::Room(room) && is_over;
            if is_let_go && matches!(held.holds, Holds::Until(_)) {
                held.holds = Holds::Until(now_ms);
            }
        }
    }

    #[must_use]
    pub fn as_its_room_leads(&self, room: u8, light: RoomLight) -> RoomLight {
        light.held(|target| self.held_by(room, target)).that_its_room_leads()
    }

    #[must_use]
    pub fn marked(&self, lights: Vec<(u8, RoomLight)>) -> Vec<(u8, RoomLight)> {
        lights.into_iter().map(|(room, light)| (room, light.held(|target| self.held_by(room, target)))).collect()
    }

    #[must_use]
    pub fn look(&mut self, look: &Look<'_>, lights: Vec<(u8, RoomLight)>) -> Vec<Order> {
        let is_the_sunset = self.was_the_sun_down == Some(false) && look.is_the_sun_down == Some(true);
        self.was_the_sun_down = look.is_the_sun_down.or(self.was_the_sun_down);
        let links = Links::among(look.rooms, look.lamps, lights);
        self.is_known_who_lit(&links);
        let told: Vec<Vec<Told>> = self.shared.iter().map(|one| self.told_to(one, &links, look)).collect();
        self.moved = Moved::default();
        let mut orders = Vec::new();
        for (one, told) in self.shared.iter_mut().zip(told) {
            let Some((_, light)) = links.lights.iter().find(|(room, _)| *room == one.room) else { continue };
            let column = if look.nights.contains(one.room) { Column::Night } else { Column::Usual };
            let glow = light.glow_of(one.target, look.sight);
            let commands = one.settles(&told, &Scene { look, light, column, glow, is_the_sunset });
            orders.extend((!commands.is_empty()).then_some(Order { room: one.room, target: one.target, commands }));
        }
        orders
    }

    fn is_known_who_lit(&mut self, links: &Links<'_>) {
        let moved = self.moved.lit.or(&self.moved.out);
        for one in &mut self.shared {
            one.is_new &= links.lamps_of_the_row(one.room, one.target).and(&moved).is_empty();
        }
    }

    fn told_to(&self, one: &Shared, links: &Links<'_>, look: &Look<'_>) -> Vec<Told> {
        let lights = &links.lights;
        let sight = look.sight.of_those_that_answer();
        let works = |held: &Held| links.state(one.room, held.link.source) == LinkState::Works;
        let of_a_link = |held: &Held| match held.link.source {
            _ if !works(held) => self.told(Glow::Dark, &LampSet::default(), WHOLE_HOUSE),
            LightSource::Room(id) => {
                let light = lights.iter().find(|(room, _)| *room == id).map(|(_, light)| light);
                let lamps = light.map_or_else(LampSet::default, |light| light.lamps().without(&light.lamps_of_neighbours()));
                self.told(light.map_or(Glow::Dark, |light| light.glow_as_a_source(&sight, |target| self.is_new(id, target))), &lamps, id)
            }
            LightSource::Light(RoomTarget::Channel(number)) => self.told(sight.glow_of_the_channel(number), &LampSet::default(), WHOLE_HOUSE),
            LightSource::Light(source) => {
                let lamps = links.lamps_that_lead(source);
                let its_room = lights.iter().find(|(_, light)| !light.lamps().and(&lamps).is_empty()).map_or(WHOLE_HOUSE, |(room, _)| *room);
                self.told(sight.glow_of(&lamps), &lamps, its_room)
            }
        };
        one.links.iter().map(of_a_link).collect()
    }

    fn is_new(&self, room: u8, target: RoomTarget) -> bool {
        self.shared.iter().any(|one| (one.room, one.target) == (room, target) && one.is_new)
    }

    fn told(&self, glow: Glow, lamps: &LampSet, room: u8) -> Told {
        Told {
            glow,
            is_lit_by_a_command: !self.moved.lit.and(lamps).is_empty(),
            is_out_by_a_command: !self.moved.out.and(lamps).is_empty(),
            by: self.by.iter().find(|(one, _)| *one == room).map_or(MovedBy::Hand, |(_, by)| *by),
        }
    }
}

#[cfg(test)]
mod tests;
