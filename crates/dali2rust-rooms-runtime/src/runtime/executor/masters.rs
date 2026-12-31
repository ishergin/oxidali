use dali2rust_contracts::msg::{KeyRoom, LightSetpoint, NightScope, PowerState, RoomVerb, RuntimeStateChangedEvent};
use dali2rust_domain::rooms::masters::{Act, AsItWas, MasterNight, MasterOn, MasterPass, Place, Stage, StageNow, Stages, Unsure};
use dali2rust_domain::rooms::presence::Glow;
use dali2rust_domain::rooms::{Column, LampSet, Levels, Placement, RoomLight, RoomTarget, RoomsReadPort, Sight, TimedCommand, WHOLE_HOUSE};

use super::super::asked::Lights;
use super::super::passes::Way;
use super::{targets_lit_by, Executor, Seen};
use running::{Asker, ItsTurn, Light, Memory, Running, Reach};

pub(super) use running::Masters;

mod running;

type LightOfRooms = Vec<(u8, RoomLight)>;

impl Executor {
    pub(crate) fn turn_a_master(&mut self, KeyRoom { room_id: master, verb }: KeyRoom, by: Asker) {
        let stages = self.store.rooms_table().rooms.stages_of(master, &self.lamps.room_lamps());
        let Some(stages) = stages.filter(|_| self.seams.sight.is_the_wire_ours()) else { return };
        let now_ms = self.seams.clock.monotonic_ms();
        let lights = self.light_of_the_rooms();
        let now = self.stages_now(&stages, &lights, now_ms);
        let goes_dark = self.masters.of(master).filter(|one| !one.pass.is_over()).map(|one| one.pass.is_going_dark);
        let is_put_out = match verb {
            RoomVerb::Off => true,
            RoomVerb::Toggle => goes_dark.map_or_else(|| stages.goes_dark(&now), |goes_dark| !goes_dark),
            _ => false,
        };
        match goes_dark {
            Some(goes_dark) if goes_dark == is_put_out => {}
            Some(_) if verb == RoomVerb::Toggle && !is_put_out => self.turn_back(master, by, now_ms),
            _ if is_put_out => self.put_out_by_a_master(master, (stages, &now), (verb == RoomVerb::Off, by), now_ms),
            _ => self.light_by_a_master(master, (stages, &now, &lights), by, now_ms),
        }
    }

    fn light_of_the_rooms(&self) -> LightOfRooms {
        let every = RoomLight::of_every_room(&self.store.rooms_table().rooms, &self.lamps.room_lamps());
        let marked = self.shared.company.marked(every);
        marked.into_iter().map(|(id, light)| (id, light.that_its_room_leads())).collect()
    }

    fn stages_now(&mut self, stages: &Stages, lights: &LightOfRooms, now_ms: u64) -> Vec<StageNow> {
        let sight = self.seen_with(&stages.channels(), now_ms);
        sight.lit_channels.iter().for_each(|number| self.masters.was.forget_channel(*number));
        let on_the_way = self.masters.on_the_way();
        let now = |stage: &Stage| {
            let (light, is_at_night) = match stage.place {
                Place::Room(room) => (light_among(lights, room), self.keeper.column_of(room) == Column::Night),
                Place::Light(_) => (None, false),
            };
            let now = stage.now(light, &sight, is_at_night);
            StageNow { is_to_be_lit: now.is_to_be_lit || on_the_way.meets(stage), ..now }
        };
        stages.iter().map(now).collect()
    }

    fn put_out_by_a_master(&mut self, master: u8, (stages, now): (Stages, &[StageNow]), (in_any_case, by): (bool, Asker), now_ms: u64) {
        let night = self.store.rooms_table().rooms.master(master).map(|master| master.night).unwrap_or_default();
        let scope = match night {
            MasterNight::Nowhere => None,
            MasterNight::ItsRooms => Some(NightScope::Rooms(stages.rooms().mask())),
            MasterNight::WholeHouse => Some(NightScope::House),
        };
        let turns = stages.out_in_turn(now, in_any_case);
        let memory = if stages.puts_a_light_out(now) { Memory::Written } else { Memory::Unused };
        let waited = self.masters.on_the_way();
        if memory == Memory::Written {
            self.remember_the_dark(&stages, now, &waited);
        }
        let own = self.masters.on_the_way_of(master);
        let mut pass = MasterPass::going_dark(master, stages, (turns, in_any_case), now_ms);
        pass.takes_over(|stage| waited.meets(stage) && (stage.is_put_out_by_its_master() || own.meets(stage)));
        pass.begun = scope.map(|scope| self.begin_the_night_of_a_master(scope, by)).unwrap_or_default();
        self.masters.begin(Running { waited, ..Running::of(pass, by, memory) });
    }

    fn remember_the_dark(&mut self, stages: &Stages, now: &[StageNow], waited: &Reach) {
        for (stage, _) in stages.iter().zip(now).filter(|(stage, now)| stage.is_put_out_by_its_master() && now.glow == Glow::Dark) {
            self.masters.was.stay_dark(&stage.lamps.without(&waited.lamps), &waited.others_of(&stage.channels));
        }
    }

    fn light_by_a_master(&mut self, master: u8, (stages, now, lights): (Stages, &[StageNow], &LightOfRooms), by: Asker, now_ms: u64) {
        self.masters.recall_those_on_the_way(&stages);
        let as_remembered = |(stage, now): (&Stage, &StageNow)| {
            let is_to_be_lit = now.is_to_be_lit && !self.is_remembered_dark(stage, lights);
            StageNow { is_to_be_lit, ..*now }
        };
        let of_the_memory = self.masters.remembers_a_light(&stages).then(|| {
            let now: Vec<StageNow> = stages.iter().zip(now).map(as_remembered).collect();
            stages.lit_in_turn(&now)
        });
        let (turns, memory) = match of_the_memory.filter(|turns| !turns.is_empty() || stages.burns(now)) {
            Some(turns) => (turns, Memory::Read),
            None => (stages.lit_in_turn(now), Memory::Unused),
        };
        self.masters.begin(Running::of(MasterPass::lighting(master, stages, turns, now_ms), by, memory));
    }

    fn is_remembered_dark(&self, stage: &Stage, lights: &LightOfRooms) -> bool {
        let was = &self.masters.was;
        let lights_nothing = || match stage.place {
            Place::Room(room) => light_among(lights, room).is_none_or(|light| was.of_a_room(light, Unsure::ByTheTable(Column::Usual)).is_empty()),
            Place::Light(_) => was.lights_nothing(&stage.lamps, &stage.channels),
        };
        self.comes_back_as_it_was(stage) && lights_nothing()
    }

    fn comes_back_as_it_was(&self, stage: &Stage) -> bool {
        let is_led_by_the_night = matches!(stage.place, Place::Room(room) if self.keeper.column_of(room) == Column::Night);
        stage.on == MasterOn::AsItWas && !is_led_by_the_night && self.masters.was.knows(&stage.lamps, &stage.channels)
    }

    fn turn_back(&mut self, master: u8, by: Asker, now_ms: u64) {
        let Some(turned) = self.masters.take(master) else { return };
        self.take_the_night_back(turned.pass.begun, by);
        self.masters.begin(turned.turned_back(by, now_ms));
    }

    pub(super) fn a_master_takes_its_turn(&mut self, now_ms: u64) -> bool {
        let Some(its) = self.masters.due(now_ms) else { return false };
        match its.due.stage.place {
            Place::Room(room) => self.move_a_room_by_a_master(room, &its, now_ms),
            Place::Light(target) => self.move_a_light_by_a_master(target, &its, now_ms),
        }
        true
    }

    pub(super) fn keep_the_masters(&mut self) {
        self.masters.running.retain(|one| !one.pass.is_over());
        if self.masters.running.is_empty() {
            self.forget_what_another_night_left();
        }
    }

    fn forget_what_another_night_left(&mut self) {
        let nights = (self.keeper.rooms_at_night(), self.keeper.is_the_house_at_night());
        let (rooms, of_the_house) = std::mem::replace(&mut self.masters.nights, nights);
        if of_the_house != nights.1 {
            self.masters.was.forget_everything();
        } else if rooms != nights.0 {
            let (table, lamps) = (self.store.rooms_table(), self.lamps.room_lamps());
            let placement = Placement::of(&table.rooms, &lamps);
            let turned = rooms.without(nights.0).or(nights.0.without(rooms));
            turned.iter().for_each(|room| self.masters.was.forget(&placement.lamps_of(room)));
        }
    }

    fn move_a_room_by_a_master(&mut self, room: u8, its: &ItsTurn, now_ms: u64) {
        let Some(seen) = self.look(room).map(|seen| Seen { now_ms, ..seen }) else { return };
        self.keep_how_the_room_burnt(&seen, its);
        let commands = self.commands_of_a_master(&seen, its);
        let lit = targets_lit_by(&commands);
        let way = match its.due.act {
            Act::Out if its.in_any_case => Way::OffInAnyCase,
            Act::Out => Way::Off,
            Act::Back if lit.is_empty() => Way::Off,
            Act::NightLight | Act::Light | Act::Back => Way::On,
        };
        self.a_hand_moved(room, way, seen.now_ms);
        self.the_company_sees_a_master(way, &lit, &seen);
        self.holds.put_aside(room);
        self.passes.begin(room, (way, its.cause), commands, seen.now_ms);
        self.passes.hurry(room);
        self.the_room_moved_otherwise(room);
    }

    fn commands_of_a_master(&mut self, seen: &Seen, its: &ItsTurn) -> Vec<TimedCommand> {
        let (light, sight) = (&seen.light, &seen.sight);
        let unsure = self.unsure_of(its, self.keeper.column_of(seen.room));
        let Some(running) = self.masters.whose_turn_it_is(its) else { return Vec::new() };
        match its.due.act {
            Act::Out => light.turned_off_by_a_master(sight, &running.nightlights, its.in_any_case),
            Act::NightLight => light.lit_to_show_the_way(sight),
            Act::Light => self.room_lit_by_a_master(seen, its),
            Act::Back => light.put_back(&running.before, sight, unsure),
        }
    }

    fn unsure_of(&self, its: &ItsTurn, column: Column) -> Unsure {
        let is_lit = its.due.act == Act::Light || (its.is_moved_whole && its.due.stage.is_lit_by_its_master());
        if is_lit { Unsure::ByTheTable(column) } else { Unsure::LeftAlone(column) }
    }

    fn keep_how_the_room_burnt(&mut self, seen: &Seen, its: &ItsTurn) {
        let (light, sight) = (&seen.light, &seen.sight);
        let (lamps, channels, put_out) = (light.lamps(), light.channels(), light.lamps_of_the_night());
        if its.due.is_put_out_now {
            let burnt_at = self.levels_that_burnt(&put_out);
            let nightlights = if its.due.act == Act::NightLight { light.nightlights_dark_yet(sight) } else { Vec::new() };
            let Some(one) = self.masters.whose_turn_it_is(its) else { return };
            one.before.keeps(&put_out, sight, &burnt_at.lamps);
            one.before.keeps_dark(&light.lamps_of_neighbours());
            nightlights.iter().for_each(|row| one.before.keeps_dark(&light.lamps_of_the_row(*row)));
            one.before.keeps_channels(&channels, sight);
            one.nightlights.extend(nightlights);
        }
        self.masters.remember(its, &lamps, &channels);
    }

    fn levels_that_burnt(&self, lamps: &LampSet) -> Levels {
        let now = Levels { lamps: self.seams.sight.levels(lamps), channels: Vec::new() };
        self.levels_before_every_half().of(lamps).or(now)
    }

    fn room_lit_by_a_master(&mut self, seen: &Seen, its: &ItsTurn) -> Vec<TimedCommand> {
        let (light, sight, column) = (&seen.light, &seen.sight, self.keeper.column_of(seen.room));
        if its.memory == Memory::Read && self.comes_back_as_it_was(&its.due.stage) {
            let unsure = Unsure::ByTheTable(column);
            if let Some(before) = self.masters.taken_over(its, (&light.lamps(), &light.channels())) {
                return light.put_back(&self.masters.was.or(before), sight, unsure);
            }
            return light.lit_at(&self.masters.was.of_a_room(light, unsure).of_the_dark(sight));
        }
        if light.has(column) { light.turned_on_by_a_sensor(column, sight) } else { Vec::new() }
    }

    fn seen_with(&mut self, channels: &[u8], now_ms: u64) -> Sight {
        self.asked.seen_over(self.seams.sight.sight(channels), now_ms)
    }

    fn move_a_light_by_a_master(&mut self, target: RoomTarget, its: &ItsTurn, now_ms: u64) {
        let stage = &its.due.stage;
        let sight = self.seen_with(&stage.channels, now_ms);
        let is_taken_over = self.masters.taken_over(its, (&stage.lamps, &stage.channels)).is_some();
        if its.due.act == Act::Light && !is_taken_over && !stage.now(None, &sight, false).is_to_be_lit {
            return;
        }
        self.keep_how_the_light_burnt(its, &sight);
        let lights = self.light_moved_by_a_master(target, its);
        self.masters.steps.extend(lights.into_iter().map(|light| (light, its.cause)));
    }

    fn light_moved_by_a_master(&mut self, target: RoomTarget, its: &ItsTurn) -> Vec<Light> {
        let (stage, unsure) = (&its.due.stage, self.unsure_of(its, Column::Usual));
        let as_it_was = |was: &AsItWas| was.of_a_light((target, &stage.lamps), unsure);
        let lit = match (its.due.act, stage.on) {
            (Act::Out | Act::NightLight, _) => return vec![(target, LightSetpoint { power: PowerState::Off, ..LightSetpoint::default() })],
            (Act::Back, _) => self.masters.whose_turn_it_is(its).map(|one| as_it_was(&one.before)).unwrap_or_default(),
            (Act::Light, MasterOn::AsItWas) if its.memory == Memory::Read && self.comes_back_as_it_was(stage) => as_it_was(&self.masters.was),
            (Act::Light, MasterOn::AtLevel(level)) => vec![(target, Some(level))],
            (Act::Light, _) => self.store.rooms_table().rooms.lit_by_the_table(target, (&self.lamps.room_lamps(), self.keeper.rooms_at_night())),
        };
        let on = |level| LightSetpoint { power: PowerState::On, level, ..LightSetpoint::default() };
        lit.into_iter().map(|(target, level)| (target, on(level))).collect()
    }

    fn keep_how_the_light_burnt(&mut self, its: &ItsTurn, sight: &Sight) {
        let Stage { lamps, channels, .. } = &its.due.stage;
        if its.due.is_put_out_now {
            let levels = self.levels_that_burnt(lamps);
            let Some(one) = self.masters.whose_turn_it_is(its) else { return };
            one.before.keeps(lamps, sight, &levels.lamps);
            one.before.keeps_channels(channels, sight);
        }
        self.masters.remember(its, lamps, channels);
    }

    pub(super) fn leave_the_rooms_to_the_night(&mut self, led: u8, lights: &LightOfRooms) {
        if led == WHOLE_HOUSE {
            return self.the_masters_leave_every_room(lights);
        }
        if let Some(light) = light_among(lights, led) {
            self.the_masters_leave_the_lights((led, light));
        }
    }

    pub(super) fn the_masters_leave(&mut self, seen: &Seen) {
        self.the_masters_leave_the_lights((seen.room, &seen.light));
    }

    fn the_masters_leave_every_room(&mut self, lights: &LightOfRooms) {
        let mut among = Reach::default();
        for (_, light) in lights {
            among.lamps = among.lamps.or(&light.lamps());
            among.channels.extend(light.channels());
        }
        self.masters.leave(|stage| matches!(stage.place, Place::Room(_)) || among.meets(stage));
        self.drop_steps_of(&among);
    }

    fn the_masters_leave_the_lights(&mut self, (room, light): (u8, &RoomLight)) {
        let among = Reach { lamps: light.lamps(), channels: light.channels() };
        self.masters.leave(|stage| stage.place == Place::Room(room) || among.meets(stage));
        self.drop_steps_of(&among);
    }

    pub(super) fn the_masters_see_a_light(&mut self, event: &RuntimeStateChangedEvent) {
        if !event.commit_source.reads_the_gear() || event.state_setpoint.power != PowerState::On {
            return;
        }
        let lit = LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask());
        let sight = self.asked.seen_over(Sight { lit, ..Sight::default() }, self.seams.clock.monotonic_ms());
        self.masters.sees_a_step(Lights::Lamps(sight.lit.and(&lit)), true);
    }

    pub(super) fn the_masters_see_a_hand(&mut self, event: &RuntimeStateChangedEvent) {
        let lamps = LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask());
        if event.state_setpoint.power == PowerState::On {
            self.masters.was.forget(&lamps);
        }
        if !event.commit_source.is_hcl() {
            let touched = Reach { lamps, channels: Vec::new() };
            self.masters.leave(|stage| touched.meets(stage));
            self.drop_steps_of(&touched);
        }
    }

    fn drop_steps_of(&mut self, touched: &Reach) {
        if self.masters.has_steps() {
            let lamps = self.lamps.room_lamps();
            let is_left = |target: RoomTarget| lamps.lit_by(target).and(&touched.lamps).is_empty();
            self.masters.steps.retain(|((target, _), _)| is_left(*target));
        }
    }
}

fn light_among(lights: &LightOfRooms, room: u8) -> Option<&RoomLight> {
    lights.iter().find(|(id, _)| *id == room).map(|(_, light)| light)
}
