use std::collections::VecDeque;

use dali2rust_contracts::msg::{PowerState, RuntimeSource, RuntimeStateChangedEvent};
use dali2rust_domain::rooms::together::{Company, Look, MovedBy, Order};
use dali2rust_domain::rooms::{LampSet, RoomLamps, RoomLight, RoomTarget, RoomsReadPort, TimedCommand, WHOLE_HOUSE};

use super::super::asked::Lights;
use super::super::passes::{Step, Way};
use super::night::House;
use super::{Executor, Seen};

const LOOKS_EVERY_MS: u64 = 1_000;
const LOOKS_NO_SOONER_MS: u64 = 100;

#[derive(Default)]
pub(super) struct Shared {
    pub(super) company: Company,
    steps: VecDeque<(RoomTarget, Step)>,
    looked_at_ms: u64,
    is_due: bool,
    is_away: bool,
}

impl Shared {
    pub(super) fn looks_soon(&mut self) {
        self.is_due = true;
    }

    pub(super) fn stops(&mut self) {
        self.steps.clear();
    }

    pub(super) fn has_steps(&self) -> bool {
        !self.steps.is_empty()
    }

    pub(super) fn next_step(&mut self) -> Option<Step> {
        self.steps.pop_front().map(|(_, step)| step)
    }

    pub(super) fn next_look_at_ms(&self) -> Option<u64> {
        let after_ms = if self.is_due { LOOKS_NO_SOONER_MS } else { LOOKS_EVERY_MS };
        (!self.company.is_empty()).then_some(self.looked_at_ms + after_ms)
    }

    fn drops_what_nobody_asks_for(&mut self) {
        let company = &self.company;
        self.steps.retain(|(row, step)| step.level.is_none() || company.is_asked_for(step.room, *row));
    }
}

impl Executor {
    pub(super) fn follow_the_company(&mut self) {
        self.shared.company.follow(&self.store.rooms_table().rooms);
        self.shared.looks_soon();
    }

    pub(super) fn light_its_room_leads(&self, room: u8) -> Option<RoomLight> {
        let light = RoomLight::of(&self.store.rooms_table().rooms, room, &self.lamps.room_lamps())?;
        Some(light.held(|target| self.shared.company.held_by(room, target)).that_its_room_leads())
    }

    pub(super) fn keep_the_company(&mut self, now_ms: u64) {
        self.shared.company.runs();
        if self.shared.next_look_at_ms().is_none_or(|at_ms| at_ms > now_ms) {
            return;
        }
        (self.shared.looked_at_ms, self.shared.is_due) = (now_ms, false);
        let is_away = !self.seams.sight.is_the_wire_ours();
        if std::mem::replace(&mut self.shared.is_away, is_away) || is_away {
            self.shared.company.starts_anew();
        }
        if !is_away {
            self.look_at_the_company(now_ms);
        }
    }

    fn look_at_the_company(&mut self, now_ms: u64) {
        let House { lights, as_read, sight } = self.look_everywhere(now_ms);
        let lamps = self.lamps.room_lamps();
        let look = Look {
            rooms: &self.store.rooms_table().rooms,
            lamps: &lamps,
            sight: &sight,
            as_read: &as_read,
            nights: self.keeper.rooms_at_night(),
            is_the_sun_down: self.seams.sun.is_down(),
            now_ms,
        };
        for order in self.shared.company.look(&look, lights) {
            self.take_the_order(order, &lamps);
        }
    }

    fn take_the_order(&mut self, Order { room, target: row, commands }: Order, lamps: &RoomLamps) {
        let (lit, out): (Vec<&TimedCommand>, Vec<&TimedCommand>) = commands.iter().partition(|command| command.level.is_some());
        let lit: Vec<RoomTarget> = lit.into_iter().map(|command| command.target).collect();
        self.passes.leave_lit(room, &lit);
        for command in out {
            self.keeper.forgets_what_neighbours_lit(&lamps.lit_by(command.target));
        }
        let step = |command: &TimedCommand| Step { room, target: command.target, level: command.level, cause: None };
        self.shared.steps.extend(commands.iter().map(|command| (row, step(command))));
    }

    pub(super) fn the_company_hears(&mut self, event: &RuntimeStateChangedEvent) {
        let is_lit = match event.state_setpoint.power {
            PowerState::On => true,
            PowerState::Off => false,
            PowerState::Unknown => return,
        };
        self.shared.looks_soon();
        if self.shared.company.is_empty() || event.commit_source.reads_the_gear() {
            return;
        }
        let lamps = LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask());
        self.shared.company.were_moved(&lamps, is_lit);
        if event.commit_source != RuntimeSource::Rooms && !event.commit_source.is_hcl() {
            let lights = RoomLight::of_every_room(&self.store.rooms_table().rooms, &self.lamps.room_lamps());
            self.shared.company.are_moved_by_others((&lamps, is_lit), &lights, self.seams.clock.monotonic_ms());
        }
    }

    pub(super) fn the_company_sees_a_step(&mut self, lights: Lights, is_lit: bool) {
        if let Lights::Lamps(lamps) = lights {
            self.shared.company.were_moved(&lamps, is_lit);
        }
        self.shared.looks_soon();
    }

    pub(super) fn the_company_sees_a_hand(&mut self, way: Way, lit: &[RoomTarget], seen: &Seen) {
        let company = &mut self.shared.company;
        company.is_moved_by(seen.room, MovedBy::Hand);
        match way {
            Way::On => company.is_lit_by_its_room(seen.room, &seen.light, lit),
            Way::Off | Way::OffInAnyCase => {
                company.is_put_out_by_its_room(seen.room, seen.now_ms);
                company.wants_no_more(seen.room, MovedBy::Hand, seen.now_ms);
            }
        }
        self.shared.drops_what_nobody_asks_for();
    }

    pub(super) fn the_company_sees_a_master(&mut self, way: Way, lit: &[RoomTarget], seen: &Seen) {
        if way == Way::On {
            return self.the_company_sees_a_hand(way, lit, seen);
        }
        let company = &mut self.shared.company;
        company.is_moved_by(seen.room, MovedBy::Hand);
        company.is_put_out_by_a_master(seen.room, seen.now_ms);
        company.wants_no_more(seen.room, MovedBy::Hand, seen.now_ms);
        self.shared.drops_what_nobody_asks_for();
    }

    pub(super) fn the_company_sees_the_sensors(&mut self, lit: &[RoomTarget], seen: &Seen) {
        self.shared.company.is_moved_by(seen.room, MovedBy::Sensors);
        self.shared.company.is_lit_by_its_room(seen.room, &seen.light, lit);
    }

    pub(super) fn the_company_is_left_by_the_sensors(&mut self, room: u8, with_nightlights: bool) {
        self.shared.company.is_left_by_its_sensors(room, with_nightlights);
    }

    pub(super) fn the_company_goes_dark(&mut self, led: u8, now_ms: u64) {
        self.shared.company.goes_dark_for_the_night(led, now_ms);
        for one in self.store.rooms_table().rooms.iter().filter(|one| led == WHOLE_HOUSE || one.id == led) {
            self.shared.company.is_moved_by(one.id, MovedBy::GoodNight);
            self.shared.company.wants_no_more(one.id, MovedBy::GoodNight, now_ms);
        }
        self.shared.drops_what_nobody_asks_for();
    }

    pub(super) fn the_company_was_not_told(&mut self, lamps: &LampSet) {
        if !self.shared.company.is_empty() {
            let lights = RoomLight::of_every_room(&self.store.rooms_table().rooms, &self.lamps.room_lamps());
            self.shared.company.were_not_told(lamps, &lights);
        }
        self.shared.looks_soon();
    }
}
