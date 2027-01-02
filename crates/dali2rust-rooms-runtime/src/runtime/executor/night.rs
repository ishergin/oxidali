use std::collections::VecDeque;
use std::sync::Arc;

use dali2rust_contracts::msg::{
    DaliLampPowerReadCommand, DaliLampPowerReadEvent, DaliTargetScope, KeyAddress, KeyRoom, NightAdoptCommand, NightScope, Origin, PowerState,
    RoomVerb, RuntimeSource, RuntimeStateChangedEvent,
};
use dali2rust_contracts::{mass_correlation, CORRELATION_NONE};
use dali2rust_domain::rooms::night::{Begun, Night, NightCause, NightPlan, NightReadPort, Now, RoomSet, ScopeView};
use dali2rust_domain::rooms::{Column, LampSet, RoomLamp, RoomLight, RoomsReadPort, Sight, WHOLE_HOUSE};
use dali2rust_platform::wall_clock::{local_minute, WallClock};

use super::super::passes::{Walk, Way};
use super::{Executor, Seen};

const TICK_MS: u64 = 1_000;
const LOOK_ANYWAY_MS: u64 = 5_000;
const ONE_ASKED_EVERY_MS: u64 = 100;
const ASKED_BEFORE_IT_COMES_MINUTES: u32 = 1;
const TURNS_KEPT_FOR_THE_PEERS_ANSWER: usize = 8;

pub(super) struct Keeper {
    night: Night,
    wall: Arc<dyn WallClock>,
    tick_at_ms: u64,
    look_at_ms: u64,
    is_moved: bool,
    untold: Option<(Origin, u64)>,
    is_table_new: bool,
    unknown: Vec<(u8, LampSet)>,
    unknown_lately: LampSet,
    lit_lately: LampSet,
    put_out_unseen: LampSet,
    asks: Asks,
    turned_meanwhile: VecDeque<ByHand>,
}

pub(super) struct House {
    pub(super) lights: Vec<(u8, RoomLight)>,
    pub(super) as_read: Sight,
    pub(super) sight: Sight,
}

#[derive(Clone, Copy)]
pub(crate) struct ByHand {
    pub(crate) begins: bool,
    pub(crate) scope: NightScope,
    pub(crate) cause: NightCause,
}

#[derive(Default)]
struct Asks {
    morning: Option<u32>,
    asked: LampSet,
    asked_again: LampSet,
    answered_lit: LampSet,
    left: VecDeque<RoomLamp>,
    next_at_ms: u64,
}

impl Asks {
    fn ask(&mut self, lamps: &LampSet, morning: Option<u32>) {
        if self.morning != morning {
            *self = Self { morning, next_at_ms: self.next_at_ms, ..Self::default() };
        }
        let new = lamps.without(&self.asked);
        self.asked = self.asked.or(&new);
        self.left.extend(new.iter());
    }

    fn answered(&mut self, lamp: RoomLamp, lit: Option<bool>) {
        let one = LampSet::one(lamp);
        let others = self.answered_lit.without(&one);
        self.answered_lit = if lit == Some(true) { others.or(&one) } else { others };
        let is_first_silence = lit.is_none() && self.asked.contains(lamp) && !self.asked_again.contains(lamp);
        if is_first_silence {
            self.asked_again = self.asked_again.or(&one);
            self.left.push_back(lamp);
        }
    }
}

impl Keeper {
    pub(super) fn new(wall: Arc<dyn WallClock>) -> Self {
        Self {
            night: Night::default(),
            wall,
            tick_at_ms: 0,
            look_at_ms: 0,
            is_moved: true,
            untold: None,
            is_table_new: false,
            unknown: Vec::new(),
            unknown_lately: LampSet::default(),
            lit_lately: LampSet::default(),
            put_out_unseen: LampSet::default(),
            asks: Asks::default(),
            turned_meanwhile: VecDeque::new(),
        }
    }

    fn at(&self, mono_ms: u64) -> Now {
        Now { mono_ms, local_minute: local_minute(self.wall.as_ref()) }
    }

    pub(super) fn column_of(&self, room: u8) -> Column {
        if self.night.rooms().contains(room) { Column::Night } else { Column::Usual }
    }

    pub(super) fn rooms_at_night(&self) -> RoomSet {
        self.night.rooms()
    }

    pub(super) const fn is_the_house_at_night(&self) -> bool {
        self.night.is_the_house_at_night()
    }

    pub(super) fn forgets_what_neighbours_lit(&mut self, lamps: &LampSet) {
        self.lit_lately = self.lit_lately.without(lamps);
    }

    pub(super) const fn is_the_house_left(&self) -> bool {
        self.night.is_the_house_left()
    }

    pub(super) const fn leave_the_house(&mut self, is_left: bool) {
        self.night.leave_the_house(is_left);
    }

    fn turn(&mut self, turned: ByHand, now: Now) {
        let ByHand { begins, scope, cause } = turned;
        if begins {
            self.night.begin(scope, cause, now);
        } else {
            self.night.end(scope, cause, now);
        }
    }

    fn keep_for_the_peers_answer(&mut self, turned: ByHand) {
        if self.turned_meanwhile.len() == TURNS_KEPT_FOR_THE_PEERS_ANSWER {
            self.turned_meanwhile.pop_front();
        }
        self.turned_meanwhile.push_back(turned);
    }

    fn unknown_now(&self) -> LampSet {
        self.unknown.iter().fold(LampSet::default(), |all, (_, lamps)| all.or(lamps))
    }

    fn unknown_in(&self, rooms: RoomSet) -> LampSet {
        let there = self.unknown.iter().filter(|(room, _)| rooms.contains(*room));
        there.fold(LampSet::default(), |all, (_, lamps)| all.or(lamps))
    }

    fn sees(&mut self, lights: &[(u8, RoomLight)], (sight, unread): (&Sight, &LampSet), now_ms: u64) {
        let lit: RoomSet = lights.iter().filter(|(_, light)| light.puts_the_night_off(sight)).map(|(room, _)| *room).collect();
        let of_the_night: Vec<(u8, LampSet)> = lights.iter().map(|(room, light)| (*room, light.lamps_of_the_night())).collect();
        let lit_before = std::mem::take(&mut self.lit_lately).without(&sight.lit).without(unread);
        let put_out = std::mem::take(&mut self.put_out_unseen).or(&lit_before);
        let went_out = of_the_night.iter().filter(|(_, lamps)| !lamps.and(&put_out).is_empty()).map(|(room, _)| *room).collect();
        if std::mem::take(&mut self.is_table_new) {
            self.night.only_these_were_lit(lit);
        }
        self.night.see((lit, went_out), now_ms);
        self.unknown_lately = self.unknown_now();
        self.unknown = of_the_night.iter().map(|(room, lamps)| (*room, lamps.and(unread))).collect();
    }

    fn went_out(&mut self, lamps: &LampSet) {
        let maybe_lit = self.unknown_now().or(&self.unknown_lately);
        self.put_out_unseen = self.put_out_unseen.or(&lamps.and(&maybe_lit));
    }

    fn rooms_night_is_near_in(&self, now: Now) -> (RoomSet, Option<u32>) {
        let view = self.night.view(now);
        let is_near = |scope: &ScopeView| {
            let left = scope.comes_at.zip(now.local_minute).map(|(at, local)| at.saturating_sub(local));
            left.is_some_and(|minutes| minutes <= ASKED_BEFORE_IT_COMES_MINUTES)
        };
        let is_near_everywhere = is_near(&view.house);
        let rooms = view.rooms.iter().filter(|(_, scope)| is_near_everywhere || is_near(scope)).map(|(room, _)| *room);
        (rooms.collect(), view.house.until)
    }
}

const fn scope_of_the_begun(begun: Begun) -> NightScope {
    if begun.house { NightScope::House } else { NightScope::Rooms(begun.rooms.mask()) }
}

impl Executor {
    pub(super) fn follow_the_rooms(&mut self) {
        let table = self.store.rooms_table();
        let now_ms = self.seams.clock.monotonic_ms();
        self.keeper.night.follow(NightPlan::of(&table.rooms), now_ms);
        self.keeper.is_table_new = true;
        self.see_the_house(now_ms);
        self.tell_the_night();
    }

    pub(crate) fn starts(&mut self) {
        let table = self.store.rooms_table();
        if table.rooms.held().is_empty() && table.trouble.is_none() {
            self.keeper.night.starts_without_rooms();
            self.follow_the_rooms();
        }
    }

    pub(super) fn column(&self, light: &RoomLight, room: u8, verb: RoomVerb) -> Column {
        light.column_in_force(verb != RoomVerb::UsualOn && self.keeper.night.rooms().contains(room))
    }

    pub(super) fn keep_the_night(&mut self, now_ms: u64) {
        if now_ms < self.keeper.tick_at_ms || self.has_no_night_to_keep() {
            return;
        }
        self.keeper.tick_at_ms = now_ms + TICK_MS;
        if self.keeper.is_moved || now_ms >= self.keeper.look_at_ms {
            (self.keeper.is_moved, self.keeper.look_at_ms) = (false, now_ms + LOOK_ANYWAY_MS);
            self.see_the_house(now_ms);
        }
        self.keep_the_presence(now_ms);
        if self.is_the_night_ours() {
            self.ask_the_unknown(now_ms);
            self.keeper.night.on_time(self.keeper.at(now_ms));
        }
        self.tell_the_night();
    }

    pub(super) fn next_look_at_ms(&self) -> Option<u64> {
        (!self.has_no_night_to_keep()).then_some(self.keeper.tick_at_ms)
    }

    fn has_no_night_to_keep(&self) -> bool {
        self.store.rooms_table().rooms.held().is_empty() && !self.keeper.night.is_everywhere() && self.keeper.untold.is_none()
    }

    fn is_the_night_ours(&self) -> bool {
        self.seams.sight.is_the_wire_ours() && !self.store.waits_for_the_peer()
    }

    fn see_the_house(&mut self, now_ms: u64) {
        let House { lights, as_read, sight } = self.look_everywhere(now_ms);
        self.keeper.sees(&lights, (&sight, &as_read.unknown), now_ms);
        self.watch_the_lights(&lights, &as_read, now_ms);
    }

    pub(super) fn look_everywhere(&mut self, now_ms: u64) -> House {
        let lights = self.shared.company.marked(RoomLight::of_every_room(&self.store.rooms_table().rooms, &self.lamps.room_lamps()));
        let mut channels: Vec<u8> = lights.iter().flat_map(|(_, light)| light.channels()).chain(self.shared.company.channels()).collect();
        channels.sort_unstable();
        channels.dedup();
        let mut sight = self.seams.sight.sight(&channels);
        let answered_lit = self.keeper.asks.answered_lit.and(&sight.unknown);
        (sight.lit, sight.silent) = (sight.lit.or(&answered_lit), sight.silent.without(&answered_lit));
        self.keeper.asks.answered_lit = answered_lit;
        House { lights, as_read: sight.clone(), sight: self.asked.seen_over(sight, now_ms) }
    }

    fn ask_the_unknown(&mut self, now_ms: u64) {
        if !self.store.rooms_table().rooms.night().asks_lamps {
            self.keeper.asks = Asks::default();
            return;
        }
        let (rooms, morning) = self.keeper.rooms_night_is_near_in(self.keeper.at(now_ms));
        let unknown = self.keeper.unknown_in(rooms);
        self.keeper.asks.ask(&unknown, morning);
    }

    pub(super) fn next_ask_at_ms(&self) -> Option<u64> {
        (!self.keeper.asks.left.is_empty()).then_some(self.keeper.asks.next_at_ms)
    }

    pub(super) fn ask_the_next_lamp(&mut self, now_ms: u64) -> Option<DaliLampPowerReadCommand> {
        if now_ms < self.keeper.asks.next_at_ms {
            return None;
        }
        let RoomLamp { adapter_id, id } = self.keeper.asks.left.pop_front()?;
        self.keeper.asks.next_at_ms = now_ms + ONE_ASKED_EVERY_MS;
        let scope = DaliTargetScope::VirtualLamp;
        Some(DaliLampPowerReadCommand { registry_adapter_id: adapter_id, scope, virtual_lamp_id: id, group_id: 0 })
    }

    pub(crate) fn a_lamp_answered(&mut self, answer: &DaliLampPowerReadEvent) {
        if answer.scope != DaliTargetScope::VirtualLamp {
            return;
        }
        let lamp = RoomLamp { adapter_id: answer.registry_adapter_id, id: answer.virtual_lamp_id };
        self.keeper.asks.answered(lamp, answer.lit);
        self.keeper.is_moved = true;
    }

    pub(super) fn the_light_moved(&mut self, event: &RuntimeStateChangedEvent) {
        self.keeper.is_moved = true;
        let lamps = LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask());
        match event.state_setpoint.power {
            PowerState::On => self.keeper.lit_lately = self.keeper.lit_lately.or(&lamps),
            PowerState::Off if !event.commit_source.reads_the_gear() => self.keeper.went_out(&lamps),
            PowerState::Off | PowerState::Unknown => {}
        }
    }

    pub(super) fn a_key_was_touched(&mut self, (device, instance): ((u8, u8), u8), keys: &[(KeyAddress, KeyRoom)], now_ms: u64) {
        let is_the_key = |key: &KeyAddress| key.device() == device && key.instance_number == instance;
        let table = self.store.rooms_table();
        let led = keys.iter().filter(|(key, _)| is_the_key(key)).map(|(_, led)| table.rooms.rooms_led_by(led.room_id));
        let rooms = led.fold(RoomSet::default(), RoomSet::or);
        self.keeper.night.touched(rooms, now_ms);
    }

    pub(super) fn a_key_moved_the_room(&mut self, key: &KeyAddress, seen: &Seen, way: Way) {
        if way != Way::On && self.is_its_night_key(key, seen.room) {
            let was_lit = seen.light.puts_the_night_off(&seen.sight);
            self.keeper.night.put_out_by_its_key((seen.room, was_lit), seen.now_ms);
        } else {
            self.the_room_moved_otherwise(seen.room);
        }
        self.keeper.is_moved = true;
    }

    pub(super) fn the_room_moved_otherwise(&mut self, room: u8) {
        self.keeper.night.moved_otherwise(room);
    }

    fn is_its_night_key(&self, key: &KeyAddress, room: u8) -> bool {
        let table = self.store.rooms_table();
        let own = table.rooms.room(room).and_then(|room| room.night.own());
        own.is_some_and(|own| own.key_in_force(room, &self.seams.keys.key_rooms()).is_none_or(|chosen| chosen == *key))
    }

    pub(super) fn turn_the_night_by(&mut self, (cause, correlation_id): (NightCause, u64), led: KeyRoom) {
        if !self.seams.sight.is_the_wire_ours() {
            return;
        }
        let scope = if led.room_id == WHOLE_HOUSE { NightScope::House } else { NightScope::RoomAndItsOwn(led.room_id) };
        if led.verb == RoomVerb::GoodNight {
            self.put_out_for_the_night(led.room_id);
        }
        self.turn_the_night(ByHand { begins: led.verb == RoomVerb::GoodNight, scope, cause }, correlation_id);
    }

    fn put_out_for_the_night(&mut self, led: u8) {
        let now_ms = self.seams.clock.monotonic_ms();
        let House { lights, sight, .. } = self.look_everywhere(now_ms);
        self.leave_the_rooms_to_the_night(led, &lights);
        for (room, light) in lights.iter().filter(|(room, _)| led == WHOLE_HOUSE || led == *room) {
            self.holds.put_aside(*room);
            self.passes.begin(*room, Walk::of(Way::OffInAnyCase, None), light.turned_off_for_the_night(&sight), now_ms);
        }
        self.a_good_night_moved(led, now_ms);
        self.the_company_goes_dark(led, now_ms);
    }

    pub(crate) fn turn_the_night(&mut self, turned: ByHand, correlation_id: u64) {
        if turned.begins {
            self.masters.leave_the_night_to_a_hand(self.keeper.night.rooms_that_begin(turned.scope), turned.scope == NightScope::House);
        }
        self.keeper.turn(turned, self.keeper.at(self.seams.clock.monotonic_ms()));
        self.is_turned_by_hand(turned, correlation_id);
    }

    pub(super) fn begin_the_night_of_a_master(&mut self, scope: NightScope, (cause, correlation_id): (NightCause, u64)) -> Begun {
        let now = self.keeper.at(self.seams.clock.monotonic_ms());
        let begun = self.keeper.night.begin_where_it_is_evening(scope, cause, now);
        if !begun.is_nothing() {
            self.is_turned_by_hand(ByHand { begins: true, scope: scope_of_the_begun(begun), cause }, correlation_id);
        }
        begun
    }

    pub(super) fn take_the_night_back(&mut self, begun: Begun, (cause, correlation_id): (NightCause, u64)) {
        if begun.is_nothing() {
            return;
        }
        let now = self.keeper.at(self.seams.clock.monotonic_ms());
        self.keeper.night.take_back(begun, cause, now);
        self.is_turned_by_hand(ByHand { begins: false, scope: scope_of_the_begun(begun), cause }, correlation_id);
    }

    fn is_turned_by_hand(&mut self, turned: ByHand, correlation_id: u64) {
        if self.store.waits_for_the_peer() {
            self.keeper.keep_for_the_peers_answer(turned);
        }
        let origin = if turned.cause == NightCause::HomeAssistant { Origin::Mqtt } else { Origin::Rooms };
        self.tell_the_night_turned_by((origin, mass_correlation(RuntimeSource::Rooms, correlation_id)));
    }

    pub(crate) fn takes_the_night(&self) -> bool {
        self.seams.sight.is_the_wire_ours()
    }

    pub(crate) fn hear_the_night(&mut self, told: &NightAdoptCommand) {
        let leads = self.seams.sight.is_the_wire_ours();
        if leads && !self.store.waits_for_the_peer() {
            return;
        }
        let now = self.keeper.at(self.seams.clock.monotonic_ms());
        let meanwhile = std::mem::take(&mut self.keeper.turned_meanwhile);
        if leads {
            self.keeper.night.find(told, now);
            meanwhile.into_iter().for_each(|turned| self.keeper.turn(turned, now));
            self.store.peer_was_asked();
        } else {
            self.keeper.night.hear(told, now);
        }
        self.tell_the_night();
    }

    pub(super) fn tell_the_night(&mut self) {
        let by = self.keeper.untold.unwrap_or((Origin::Rooms, CORRELATION_NONE));
        self.tell_the_night_turned_by(by);
    }

    fn tell_the_night_turned_by(&mut self, by: (Origin, u64)) {
        let report = self.keeper.night.report(self.keeper.at(self.seams.clock.monotonic_ms()));
        let before = self.store.night();
        let changed = report.news();
        let is_turned = !before.says_the_same(&report);
        if *before != report {
            self.store.replace_night(report);
        }
        if is_turned || self.keeper.untold.is_some() {
            self.keeper.untold = (!self.require_event(by, changed)).then_some(by);
        }
    }
}
