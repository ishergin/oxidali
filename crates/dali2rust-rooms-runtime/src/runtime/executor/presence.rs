use dali2rust_contracts::msg::{
    DaliInputEventObservedEvent, PowerState, RoomSensorHeardEvent, RuntimeStateChangedEvent, SensorHeard,
};
use dali2rust_domain::dali::dev103::OccupancyEvent;
use dali2rust_domain::rooms::presence::{Attendance, Glow, Heard, Presence, ToldLast};
use dali2rust_domain::rooms::sensors::{BySensor, DaliSensor, RoomSensor};
use dali2rust_domain::rooms::{Column, HeldRoom, LampSet, Levels, RoomLight, Rooms, RoomsReadPort, Sight, TimedCommand, WHOLE_HOUSE};

use super::super::passes::{Walk, Way};
use super::{targets_lit_by, Executor, Seen};

#[derive(Default)]
pub(super) struct Watch {
    rooms: Vec<Watched>,
    said: Vec<(RoomSensor, (SensorHeard, String))>,
    is_ours: bool,
}

struct Watched {
    room: u8,
    lamps: LampSet,
    main_lamps: LampSet,
    does: BySensor,
    presence: Presence,
}

impl Watch {
    fn of(&mut self, room: u8) -> Option<&mut Watched> {
        self.rooms.iter_mut().find(|watched| watched.room == room)
    }

    fn rooms_with(&self, sensor: &RoomSensor) -> Vec<u8> {
        self.rooms.iter().filter(|watched| watched.presence.listens_to(sensor)).map(|watched| watched.room).collect()
    }

    fn due(&self, now_ms: u64) -> Vec<u8> {
        let is_due = |watched: &&Watched| watched.presence.goes_out_at_ms().is_some_and(|at_ms| at_ms <= now_ms);
        self.rooms.iter().filter(is_due).map(|watched| watched.room).collect()
    }

    fn half_lit(&self) -> Vec<u8> {
        self.rooms.iter().filter(|watched| watched.presence.is_half_lit()).map(|watched| watched.room).collect()
    }

    fn leave_the_half_light(&mut self, is_as_before: impl Fn(u8) -> bool) -> Vec<(u8, Levels)> {
        let changed = self.rooms.iter_mut().filter(|watched| !is_as_before(watched.room));
        changed.filter_map(|watched| Some((watched.room, watched.presence.leaves_the_half_light()?))).collect()
    }

    fn sensors(&self) -> impl Iterator<Item = &(RoomSensor, Attendance)> {
        self.rooms.iter().flat_map(|watched| watched.presence.sensors())
    }

    fn told_last(&self) -> Vec<(u8, Vec<ToldLast>)> {
        let said_by = |sensor: &RoomSensor| self.said.iter().find(|(one, _)| one == sensor).map(|(_, said)| said.clone());
        let told = |(sensor, attendance): &(RoomSensor, Attendance)| ToldLast { attendance: *attendance, said: said_by(sensor) };
        self.rooms.iter().map(|watched| (watched.room, watched.presence.sensors().iter().map(told).collect())).collect()
    }

    fn follow(&mut self, table: &Rooms, before: &Rooms, now_ms: u64) {
        let known: Vec<_> = self.sensors().cloned().collect();
        let mut held = std::mem::take(&mut self.rooms);
        self.rooms = table.iter().filter_map(|one| {
            let watched = held.iter().position(|watched| watched.room == one.id).map(|at| held.swap_remove(at));
            Watched::following(watched, one, before.room(one.id) == Some(&one.room), now_ms)
        }).collect();
        self.rooms.iter_mut().for_each(|watched| watched.presence.knows(&known, now_ms));
        let mut said = std::mem::take(&mut self.said);
        said.retain(|(sensor, _)| self.sensors().any(|(one, _)| one == sensor));
        self.said = said;
    }

    fn hears_said(&mut self, sensor: &RoomSensor, told: &RoomSensorHeardEvent) {
        self.said.retain(|(one, _)| one != sensor);
        self.said.push((sensor.clone(), (told.heard, told.said.as_str().to_owned())));
    }
}

impl Watched {
    fn following(held: Option<Self>, one: &HeldRoom, is_as_before: bool, now_ms: u64) -> Option<Self> {
        let sensing = one.room.sensing.as_ref()?;
        let Some(held) = held else {
            let presence = Presence::new(sensing, now_ms);
            return Some(Self { room: one.id, lamps: LampSet::default(), main_lamps: LampSet::default(), does: sensing.does, presence });
        };
        let presence = if is_as_before { held.presence } else { held.presence.following(sensing, now_ms) };
        Some(Self { does: sensing.does, presence, ..held })
    }

    fn minds(&self, moved: &LampSet) -> bool {
        let minded = if self.presence.is_lit() { &self.lamps } else { &self.main_lamps };
        !minded.and(moved).is_empty()
    }

    fn sees(&mut self, light: &RoomLight, sight: &Sight, column: Column, now_ms: u64) {
        (self.lamps, self.main_lamps) = (light.lamps(), light.lamps_of_the_night());
        self.presence.sees((light.glow(sight, self.presence.minds_nightlights()), column), now_ms);
    }
}

impl Executor {
    pub(super) fn follow_the_sensors(&mut self, before: &Rooms) {
        let (table, now_ms) = (self.store.rooms_table(), self.seams.clock.monotonic_ms());
        let half_lit = self.watch.leave_the_half_light(|room| table.rooms.room(room) == before.room(room));
        self.watch.follow(&table.rooms, before, now_ms);
        for (room, levels) in half_lit {
            if let Some(light) = RoomLight::of(before, room, &self.lamps.room_lamps()) {
                self.light_as_before(room, &light, &levels);
            }
        }
        self.tell_what_was_told();
    }

    pub(super) fn watch_the_lights(&mut self, lights: &[(u8, RoomLight)], sight: &Sight, now_ms: u64) {
        for watched in &mut self.watch.rooms {
            let column = self.keeper.column_of(watched.room);
            if let Some((_, light)) = lights.iter().find(|(room, _)| *room == watched.room) {
                watched.sees(&light.clone().that_its_room_leads(), sight, column, now_ms);
            }
        }
    }

    fn watch_the_room(&mut self, room: u8, now_ms: u64) {
        if let Some(light) = self.light_its_room_leads(room) {
            let sight = self.seams.sight.sight(&light.channels());
            self.watch_the_lights(&[(room, light)], &sight, now_ms);
        }
    }

    pub(super) fn an_occupancy_sensor_tells(&mut self, event: &DaliInputEventObservedEvent) {
        let told = OccupancyEvent::from_info(event.typed_value);
        let (Some(told), Some(short_address), Some(instance)) = (told, event.short_address, event.instance_number) else { return };
        let sensor = RoomSensor::Dali(DaliSensor { adapter_id: event.registry_adapter_id, short_address, instance });
        let heard = match (told.occupied, told.still) {
            (false, _) => Heard::Nobody,
            (true, true) => Heard::StillSomebody,
            (true, false) => Heard::Somebody,
        };
        self.a_sensor_tells(&sensor, heard);
    }

    pub(crate) fn a_topic_tells(&mut self, told: &RoomSensorHeardEvent) {
        let is_told = |sensor: &RoomSensor| sensor.mqtt().is_some_and(|mqtt| mqtt.tag() == told.sensor);
        let Some((sensor, before)) = self.watch.sensors().find(|(sensor, _)| is_told(sensor)).cloned() else { return };
        self.watch.hears_said(&sensor, told);
        let heard = match told.heard {
            SensorHeard::Somebody => Heard::Somebody,
            SensorHeard::Nobody => Heard::Nobody,
            SensorHeard::NeitherWord | SensorHeard::NoSuchKey | SensorHeard::TooLong => return self.tell_what_was_told(),
        };
        let is_no_news = told.retained && before != Attendance::Nobody;
        if is_no_news { self.a_topic_told_before(&sensor, heard) } else { self.a_sensor_tells(&sensor, heard) }
    }

    fn a_topic_told_before(&mut self, sensor: &RoomSensor, heard: Heard) {
        let now_ms = self.seams.clock.monotonic_ms();
        for room in self.watch.rooms_with(sensor) {
            self.watch_the_room(room, now_ms);
            if let Some(watched) = self.watch.of(room) {
                watched.presence.was_told_before(sensor, heard, now_ms);
            }
        }
        self.tell_what_was_told();
    }

    pub(crate) fn the_topics_are_silent(&mut self) {
        let now_ms = self.seams.clock.monotonic_ms();
        self.watch.said.clear();
        for watched in &mut self.watch.rooms {
            watched.presence.loses(|sensor| sensor.mqtt().is_some(), now_ms);
        }
        self.tell_what_was_told();
    }

    fn a_sensor_tells(&mut self, sensor: &RoomSensor, heard: Heard) {
        let now_ms = self.seams.clock.monotonic_ms();
        for room in self.watch.rooms_with(sensor) {
            self.watch_the_room(room, now_ms);
            let presence = self.watch.of(room).map(|watched| &mut watched.presence);
            let is_seen = presence.is_some_and(|presence| presence.hears(sensor, heard, now_ms));
            if !self.end_the_half_light(room, now_ms) && is_seen && !self.keeper.is_the_house_left() {
                self.light_for_somebody(room, now_ms);
            }
        }
        self.tell_what_was_told();
    }

    fn light_for_somebody(&mut self, room: u8, now_ms: u64) {
        let Some(watched) = self.watch.of(room) else { return };
        if let Some(levels) = watched.presence.comes_back(now_ms) {
            self.light_again(room, &levels);
        } else if watched.presence.may_light(now_ms) {
            self.light_by_a_sensor(room);
        }
    }

    fn end_the_half_light(&mut self, room: u8, now_ms: u64) -> bool {
        let Some(Watched { presence, .. }) = self.watch.of(room) else { return false };
        let is_by_a_sensor = !presence.is_half_light_touched();
        let Some(levels) = presence.ends_the_half_light(now_ms) else { return false };
        if let Some(seen) = self.look(room) {
            let left = levels.of(&seen.sight.lit);
            if is_by_a_sensor {
                self.is_lit_again(room, &left, now_ms);
            }
            self.move_by_a_sensor(&seen, Walk::of(Way::On, None), seen.light.lit_at(&left));
        }
        true
    }

    fn light_again(&mut self, room: u8, levels: &Levels) {
        let Some(seen) = self.look(room) else { return };
        self.is_lit_again(room, levels, seen.now_ms);
        self.move_by_a_sensor(&seen, Walk::of(Way::On, None), seen.light.lit_at(levels));
    }

    fn is_lit_again(&mut self, room: u8, levels: &Levels, now_ms: u64) {
        let fade_ms = self.seams.sight.slowest_fade_ms(&levels.lamp_set());
        if let Some(watched) = self.watch.of(room) {
            watched.presence.is_lit_again(fade_ms, now_ms);
        }
    }

    fn light_by_a_sensor(&mut self, room: u8) {
        let Some(seen) = self.look(room) else { return };
        let column = self.keeper.column_of(room);
        let is_lit = seen.light.glow(&seen.sight, false) == Glow::Lit || seen.light.is_all_lit_in(column, &seen.sight);
        let is_the_sun_down = || self.seams.sun.is_down().unwrap_or(true);
        let Some(watched) = self.watch.rooms.iter_mut().find(|watched| watched.room == room) else { return };
        if is_lit || !seen.light.has(column) || !watched.does.lights_in(column, is_the_sun_down) {
            return;
        }
        let fade_ms = self.seams.sight.slowest_fade_ms(&seen.light.lamps_in(column));
        watched.presence.lights(fade_ms, seen.light.are_nightlights_dark(&seen.sight), seen.now_ms);
        let walk = Walk { way: Way::On, column: Some(column), cause: None };
        self.move_by_a_sensor(&seen, walk, seen.light.turned_on_by_a_sensor(column, &seen.sight));
    }

    pub(super) fn keep_the_presence(&mut self, now_ms: u64) {
        let is_ours = self.seams.sight.is_the_wire_ours();
        let was_ours = std::mem::replace(&mut self.watch.is_ours, is_ours);
        if !is_ours {
            return;
        }
        if !was_ours {
            self.watch.rooms.iter_mut().for_each(|watched| watched.presence.takes_over(now_ms));
        }
        for room in self.watch.half_lit() {
            self.end_the_half_light(room, now_ms);
        }
        for room in self.watch.due(now_ms) {
            self.put_out_by_the_sensors(room);
        }
    }

    fn put_out_by_the_sensors(&mut self, room: u8) {
        let Some(seen) = self.look(room) else { return };
        let known = self.levels_now(&seen.light.lamps());
        let column = self.keeper.column_of(room);
        let Some(Watched { presence, .. }) = self.watch.of(room) else { return };
        let with_nightlights = presence.minds_nightlights();
        let levels = seen.light.known_levels(&seen.sight, &known, with_nightlights);
        let half = levels.halved();
        if presence.takes_half_the_light_first() && !half.is_empty() {
            return self.halve_the_light(&seen, (levels, &half));
        }
        presence.goes_out(levels.or(seen.light.levels_by_the_table(&seen.sight, column, with_nightlights)), seen.now_ms);
        let commands = seen.light.turned_off_by_a_sensor(&seen.sight, with_nightlights);
        self.the_company_is_left_by_the_sensors(room, with_nightlights);
        self.move_by_a_sensor(&seen, Walk::of(Way::Off, None), commands);
    }

    fn halve_the_light(&mut self, seen: &Seen, (levels, half): (Levels, &Levels)) {
        let fade_ms = self.seams.sight.slowest_fade_ms(&half.lamp_set());
        if let Some(watched) = self.watch.of(seen.room) {
            watched.presence.halves(levels, fade_ms, seen.now_ms);
        }
        self.move_by_a_sensor(seen, Walk::of(Way::On, None), seen.light.lit_at(half));
    }

    fn move_by_a_sensor(&mut self, seen: &Seen, walk: Walk, commands: Vec<TimedCommand>) {
        self.the_company_sees_the_sensors(&targets_lit_by(&commands), seen);
        self.holds.put_aside(seen.room);
        self.passes.begin(seen.room, walk, commands, seen.now_ms);
        self.passes.hurry(seen.room);
        self.the_room_moved_otherwise(seen.room);
    }

    pub(super) fn is_half_lit(&mut self, room: u8) -> bool {
        self.watch.of(room).is_some_and(|watched| watched.presence.is_half_lit())
    }

    pub(super) fn levels_before_every_half(&self) -> Levels {
        let halved = self.watch.rooms.iter().filter_map(|watched| watched.presence.levels_before_the_half());
        halved.fold(Levels::default(), |all, levels| all.or(levels.as_they_burnt()))
    }

    pub(super) fn is_lit_beyond_the_nightlights(&mut self, seen: &Seen) -> bool {
        let minds_nightlights = self.watch.of(seen.room).is_some_and(|watched| watched.presence.minds_nightlights());
        seen.light.glow(&seen.sight, minds_nightlights) == Glow::Lit
    }

    pub(super) fn a_hand_moved(&mut self, room: u8, way: Way, now_ms: u64) {
        match (self.watch.of(room), way) {
            (Some(watched), Way::On) => watched.presence.is_touched(now_ms),
            (Some(watched), Way::Off | Way::OffInAnyCase) => watched.presence.is_put_out(now_ms),
            (None, _) => {}
        }
    }

    pub(super) fn a_good_night_moved(&mut self, led: u8, now_ms: u64) {
        if led != WHOLE_HOUSE {
            return self.a_hand_moved(led, Way::OffInAnyCase, now_ms);
        }
        self.watch.rooms.iter_mut().for_each(|watched| watched.presence.is_put_out_with_the_house(now_ms));
    }

    pub(super) fn somebody_moved_the_lamps(&mut self, event: &RuntimeStateChangedEvent) {
        if event.state_setpoint.power != PowerState::On || event.commit_source.is_hcl() {
            return;
        }
        let (moved, now_ms) = (LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask()), self.seams.clock.monotonic_ms());
        for watched in self.watch.rooms.iter_mut().filter(|watched| watched.minds(&moved)) {
            watched.presence.is_touched_in(&moved, now_ms);
        }
    }

    pub(super) fn guards_the_light(&mut self, seen: &Seen) -> bool {
        self.watch.of(seen.room).is_some_and(|watched| watched.presence.guards_the_light(seen.now_ms))
    }

    pub(super) fn the_light_before_the_half(&mut self, seen: &Seen) -> Option<Vec<TimedCommand>> {
        let levels = self.watch.of(seen.room)?.presence.leaves_the_half_light()?;
        seen.is_lit().then(|| seen.light.lit_at(&levels.of(&seen.sight.lit)))
    }

    fn light_as_before(&mut self, room: u8, light: &RoomLight, levels: &Levels) {
        let still_lit = self.seams.sight.sight(&[]).lit;
        self.passes.begin(room, Walk::of(Way::On, None), light.lit_at(&levels.of(&still_lit)), self.seams.clock.monotonic_ms());
    }

    pub(super) fn the_house_is_left_or_not(&mut self, event: &DaliInputEventObservedEvent, leaves: bool, now_ms: u64) {
        let is_the_same_press = self.leaving.takes(leaves, event, now_ms);
        if leaves {
            self.passes.stop_lighting();
            self.masters.stop_lighting();
            self.by_hcl.stops();
            self.holds.put_all_aside();
            self.a_good_night_moved(WHOLE_HOUSE, now_ms);
            self.the_company_goes_dark(WHOLE_HOUSE, now_ms);
        }
        self.keeper.leave_the_house(leaves || is_the_same_press && self.keeper.is_the_house_left());
        self.tell_the_night();
    }

    fn tell_what_was_told(&self) {
        self.store.replace_told_last(self.watch.told_last());
    }
}
