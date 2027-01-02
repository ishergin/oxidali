use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{publish_or_drop, publish_required, BusChannel, BusFrame, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS;
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterAction, ClusterCommandCommand, ClusterLightVerb, ClusterSourceClass, ClusterTarget,
    DaliInputEventObservedEvent, DaliSetTargetStateCommand, DaliTargetScope, DaliTargetStateFailedEvent,
    InputEventKind, KeyAddress, KeyRoom, LightSetpoint, Origin, PowerState, RoomLightCommand,
    RoomVerb, RuntimeSource, RuntimeStateChangedEvent, CHAIN_ROOT_DEPTH,
};
use dali2rust_contracts::{rules_chain_depth, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::choice::HushedKeys;
use dali2rust_domain::key_actions::room::{is_made_by, is_pressed_by};
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::masters::is_a_master_id;
use dali2rust_domain::rooms::night::NightCause;
use dali2rust_domain::rooms::sensors::SunReadPort;
use dali2rust_domain::rooms::{
    Column, LampSet, RoomLampsReadPort, RoomLight, RoomSightReadPort, RoomTarget, Rooms, RoomsReadPort, SchedulesSayReadPort, Sight, TimedCommand,
};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::wall_clock::WallClock;

use super::asked::{Asked, Lights};
use super::holds::Holds;
use super::passes::{Passes, Walk, Way};
use super::store::RoomsStore;
use by_hcl::{ByHcl, Told};
use company::Shared;
use masters::Masters;
use night::Keeper;
pub(crate) use night::ByHand;
use presence::Watch;

mod by_hcl;
mod company;
mod dimming;
mod masters;
mod night;
mod presence;

const READ_LATER_MS: u64 = 2_000;
const STEPS_A_TURN: usize = 8;
const TURN_MS: u64 = 100;
const LONGEST_WAIT_MS: u64 = 1_000;
const MS_IN_A_SECOND: u64 = 1_000;
const PUBLISH_BUDGET_MS: u32 = 100;

pub struct RoomLightSeams {
    pub keys: Arc<dyn KeyRoomsReadPort>,
    pub sight: Arc<dyn RoomSightReadPort>,
    pub clock: Arc<dyn Clock>,
    pub wall: Arc<dyn WallClock>,
    pub sun: Arc<dyn SunReadPort>,
    pub says: Arc<dyn SchedulesSayReadPort>,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub bus_id: BusId,
}

#[derive(Default)]
struct Turn {
    ends_at_ms: u64,
    steps_left: usize,
}

pub(crate) struct Executor {
    publisher: BusPublisher,
    store: Arc<RoomsStore>,
    lamps: Arc<dyn RoomLampsReadPort>,
    seams: RoomLightSeams,
    passes: Passes,
    asked: Asked,
    holds: Holds,
    turn: Turn,
    hushed: HushedKeys,
    leaving: HushedKeys,
    choice_ends_at_ms: Option<u64>,
    keeper: Keeper,
    watch: Watch,
    shared: Shared,
    masters: Masters,
    by_hcl: ByHcl,
}

struct Seen {
    room: u8,
    light: RoomLight,
    sight: Sight,
    now_ms: u64,
}

impl Executor {
    pub(crate) fn new(
        publisher: BusPublisher,
        (store, lamps): (Arc<RoomsStore>, Arc<dyn RoomLampsReadPort>),
        seams: RoomLightSeams,
    ) -> Self {
        let (passes, asked, holds) = (Passes::default(), Asked::default(), Holds::default());
        let (turn, hushed, leaving) = (Turn::default(), HushedKeys::default(), HushedKeys::default());
        let (keeper, watch) = (Keeper::new(Arc::clone(&seams.wall)), Watch::default());
        let (shared, masters, by_hcl, choice_ends_at_ms) = (Shared::default(), Masters::default(), ByHcl::default(), None);
        Self { publisher, store, lamps, seams, passes, asked, holds, turn, hushed, leaving, choice_ends_at_ms, keeper, watch, shared, masters, by_hcl }
    }

    pub(crate) fn on_input(&mut self, event: &DaliInputEventObservedEvent) {
        if event.typed == InputEventKind::Occupancy {
            return self.an_occupancy_sensor_tells(event);
        }
        let made = ButtonEvent::from_info(event.typed_value).filter(|_| event.typed == InputEventKind::Button);
        let (Some(made), Some(short), Some(instance)) = (made, event.short_address, event.instance_number) else { return };
        let now_ms = self.seams.clock.monotonic_ms();
        let (device, keys) = ((event.registry_adapter_id, short), self.seams.keys.key_rooms());
        self.a_key_was_touched((device, instance), &keys, now_ms);
        self.end_the_choice_in_time(now_ms);
        let is_of_others = event.is_left_to_others();
        let is_hushed = !is_of_others && self.hushed.takes(self.store.is_choosing_a_key(), event, now_ms);
        let leaves = self.seams.keys.all_off_keys().iter().any(|key| is_made_by(key, device, instance, made)) && !is_hushed;
        self.the_house_is_left_or_not(event, leaves, now_ms);
        if is_of_others || is_hushed {
            return;
        }
        for (key, room) in keys {
            if is_pressed_by((&key, &room), device, instance, made) {
                self.press(key, room, made);
            }
        }
    }

    fn the_passes_see_a_hand(&mut self, event: &RuntimeStateChangedEvent) {
        if !event.commit_source.is_hcl() && self.passes.next_at_ms().is_some() {
            let (touched, lamps) = (LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask()), self.lamps.room_lamps());
            self.passes.leave_to_a_hand(&touched, |target| lamps.lit_by(target));
        }
    }

    pub(crate) fn on_state(&mut self, event: &RuntimeStateChangedEvent) {
        if event.commit_dimensions.level {
            self.the_light_moved(event);
            self.the_masters_see_a_light(event);
            self.the_company_hears(event);
            self.the_schedules_see_a_light(event);
        }
        let ours = event.commit_source == RuntimeSource::Rooms || event.commit_source.reads_the_gear();
        if !ours && event.commit_dimensions.level {
            self.somebody_moved_the_lamps(event);
            self.the_masters_see_a_hand(event);
            self.the_passes_see_a_hand(event);
            self.asked.forget(Lights::Lamps(LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask())));
        }
    }

    pub(crate) fn on_failure(&mut self, failed: &DaliTargetStateFailedEvent) {
        let adapter_id = failed.adapter_id;
        let target = match failed.scope {
            DaliTargetScope::VirtualLamp => failed.virtual_lamp_id.map(|id| RoomTarget::Lamp { adapter_id, id }),
            DaliTargetScope::Group => failed.group_id.map(|id| RoomTarget::Group { adapter_id, id }),
            _ => None,
        };
        if let Some(target) = target {
            let lamps = self.lamps.room_lamps().lit_by(target);
            self.asked.forget(Lights::Lamps(lamps));
            self.the_company_was_not_told(&lamps);
        }
    }

    pub(crate) fn ask(&mut self, correlation_id: u64, asked: &RoomLightCommand) {
        let (room_id, verb) = (asked.room_id, asked.verb);
        if verb.is_of_the_night() {
            return self.turn_the_night_by((NightCause::Rule, correlation_id), KeyRoom { room_id, verb });
        }
        let of_a_rule = rules_chain_depth(correlation_id).map(|_| correlation_id);
        if let Some(seen) = self.look(room_id) {
            self.the_masters_leave(&seen);
            self.switch(verb, &seen, of_a_rule);
            self.passes.hurry(room_id);
            self.the_room_moved_otherwise(room_id);
        }
    }

    pub(crate) fn follow_the_table(&mut self, before: &Rooms) {
        self.stop_changed_rooms(before);
        self.follow_the_company();
        self.follow_the_sensors(before);
        self.follow_the_rooms();
        self.follow_no_other_lamps();
    }

    fn stop_changed_rooms(&mut self, before: &Rooms) {
        let (table, lamps) = (self.store.rooms_table(), self.lamps.room_lamps());
        let is_as_before = |room| RoomLight::of(&table.rooms, room, &lamps) == RoomLight::of(before, room, &lamps);
        self.passes.keep(is_as_before);
        self.holds.keep(is_as_before);
    }

    pub(crate) fn choose_a_key(&mut self, seconds: u8) {
        self.choice_ends_at_ms = (seconds > 0).then(|| self.seams.clock.monotonic_ms() + u64::from(seconds) * MS_IN_A_SECOND);
        self.store.choose_a_key(self.choice_ends_at_ms.is_some());
    }

    fn end_the_choice_in_time(&mut self, now_ms: u64) {
        if self.choice_ends_at_ms.is_some_and(|at_ms| at_ms <= now_ms) {
            self.choose_a_key(0);
        }
    }

    pub(crate) fn on_time(&mut self) {
        let now_ms = self.seams.clock.monotonic_ms();
        self.end_the_choice_in_time(now_ms);
        if self.is_moving_the_light() && !self.seams.sight.is_the_wire_ours() {
            self.passes.stop_all();
            self.holds.stop_all();
            self.masters.stop();
            self.by_hcl.stops();
        }
        self.keep_the_night(now_ms);
        self.keep_the_masters();
        self.keep_the_company(now_ms);
        self.keep_to_the_schedules();
        self.send_what_is_due(now_ms);
    }

    fn is_moving_the_light(&self) -> bool {
        !self.holds.is_idle() || self.passes.next_at_ms().is_some() || self.by_hcl.has_steps() || self.masters.are_at_work()
    }

    pub(crate) fn wait(&self) -> Option<Duration> {
        let turn_ms = if self.turn.steps_left == 0 { self.turn.ends_at_ms } else { 0 };
        let steps = self.steps_due_at_ms().into_iter().flatten().map(|at_ms| at_ms.max(turn_ms));
        let at_ms = steps.chain(self.looks_due_at_ms().into_iter().flatten()).min()?;
        Some(Duration::from_millis(at_ms.saturating_sub(self.seams.clock.monotonic_ms()).min(LONGEST_WAIT_MS)))
    }

    fn steps_due_at_ms(&self) -> [Option<u64>; 6] {
        let at_once = |is_waiting: bool| is_waiting.then_some(0);
        [
            self.passes.next_at_ms(),
            at_once(self.masters.has_steps()),
            self.masters.next_at_ms(),
            at_once(!self.holds.is_idle()),
            self.by_hcl.next_move_at_ms(),
            self.next_ask_at_ms(),
        ]
    }

    fn looks_due_at_ms(&self) -> [Option<u64>; 4] {
        [self.next_look_at_ms(), self.shared.next_look_at_ms(), self.next_minute_at_ms(), self.choice_ends_at_ms]
    }

    fn send_what_is_due(&mut self, now_ms: u64) {
        if now_ms >= self.turn.ends_at_ms {
            self.turn = Turn { ends_at_ms: now_ms + TURN_MS, steps_left: STEPS_A_TURN };
        }
        while self.turn.steps_left > 0 && self.send_next(now_ms) {
            self.turn.steps_left -= 1;
        }
    }

    fn has_a_step_due(&self, now_ms: u64) -> bool {
        self.masters.has_steps() || self.passes.next_at_ms().is_some_and(|at_ms| at_ms <= now_ms)
    }

    fn send_next(&mut self, now_ms: u64) -> bool {
        while !self.has_a_step_due(now_ms) && self.a_master_takes_its_turn(now_ms) {}
        if let Some(step) = self.passes.first_due(now_ms) {
            let light = (step.target, step.level.map_or(Told::Off, Told::At));
            let lamp_by_lamp = self.send_light_or_name_its_lamps(light, step.cause, now_ms);
            self.passes.the_first_is_told(now_ms, &lamp_by_lamp);
        } else if let Some((light, cause)) = self.masters.first_step() {
            let lamp_by_lamp = self.send_light_or_name_its_lamps(light, cause, now_ms);
            self.masters.the_first_is_told(&lamp_by_lamp);
        } else if let Some(dim) = self.holds.next() {
            self.send_dim(&dim, now_ms);
        } else if let Some(told) = self.by_hcl.next_move(now_ms) {
            self.send_the_new_number(told);
        } else if let Some(read) = self.ask_the_next_lamp(now_ms) {
            publish_or_drop(&self.publisher, BusChannel::Commands, self.frame(None, read), "rooms-ask");
        } else {
            return false;
        }
        true
    }

    fn look(&mut self, room: u8) -> Option<Seen> {
        if !self.seams.sight.is_the_wire_ours() {
            return None;
        }
        let light = self.light_its_room_leads(room)?;
        let now_ms = self.seams.clock.monotonic_ms();
        let sight = self.asked.seen_over(self.seams.sight.sight(&light.channels()), now_ms);
        Some(Seen { room, light, sight, now_ms })
    }

    fn press(&mut self, key: KeyAddress, room: KeyRoom, made: ButtonEvent) {
        if room.verb.is_of_the_night() {
            return self.turn_the_night_by((NightCause::Key(key), CORRELATION_NONE), room);
        }
        if is_a_master_id(room.room_id) {
            return self.turn_a_master(room, (NightCause::Key(key), CORRELATION_NONE));
        }
        if room.verb.dims() && made == ButtonEvent::LongPressStop {
            return self.holds.let_go(&key);
        }
        let Some(seen) = self.look(room.room_id) else { return };
        self.the_masters_leave(&seen);
        if room.verb.dims() {
            return self.hold(key, room.verb, made, &seen);
        }
        let way = self.switch(room.verb, &seen, None);
        self.a_key_moved_the_room(&key, &seen, way);
    }

    fn switch(&mut self, verb: RoomVerb, seen: &Seen, cause: Option<u64>) -> Way {
        let is_half_lit = self.is_half_lit(seen.room);
        let way = match verb {
            RoomVerb::Off => Way::OffInAnyCase,
            RoomVerb::Toggle if !is_half_lit && self.is_on(seen) => Way::Off,
            _ => Way::On,
        };
        if verb == RoomVerb::Toggle && way == Way::Off && self.guards_the_light(seen) {
            return self.leave_the_light(seen);
        }
        let (column, commands) = self.commands_of((verb, way), seen);
        self.a_hand_moved(seen.room, way, seen.now_ms);
        self.the_company_sees_a_hand(way, &targets_lit_by(&commands), seen);
        let walk = Walk { way, column, cause };
        if verb != RoomVerb::Toggle && !is_half_lit && self.passes.goes_on(seen.room, walk) {
            return way;
        }
        self.holds.put_aside(seen.room);
        self.passes.begin(seen.room, walk, commands, seen.now_ms);
        way
    }

    fn is_on(&self, seen: &Seen) -> bool {
        let is_lit = || seen.light.is_on(self.column(&seen.light, seen.room, RoomVerb::Toggle), &seen.sight);
        self.passes.running(seen.room).map_or_else(is_lit, |way| way == Way::On)
    }

    fn leave_the_light(&mut self, seen: &Seen) -> Way {
        self.a_hand_moved(seen.room, Way::On, seen.now_ms);
        self.the_company_sees_a_hand(Way::On, &seen.light.lit_targets(&seen.sight), seen);
        Way::On
    }

    fn commands_of(&mut self, (verb, way): (RoomVerb, Way), seen: &Seen) -> (Option<Column>, Vec<TimedCommand>) {
        let half_light = if verb == RoomVerb::Toggle { self.the_light_before_the_half(seen) } else { None };
        match way {
            Way::On => half_light.map_or_else(|| self.lit_up(verb, seen), |levels| (None, levels)),
            Way::OffInAnyCase => (None, seen.light.turned_off_in_any_case(&seen.sight)),
            Way::Off => (None, seen.light.turned_off(&seen.sight)),
        }
    }

    fn lit_up(&self, verb: RoomVerb, seen: &Seen) -> (Option<Column>, Vec<TimedCommand>) {
        let column = self.column(&seen.light, seen.room, verb);
        (Some(column), seen.light.turned_on(column, &seen.sight))
    }

    fn send_told(&mut self, (target, setpoint): (RoomTarget, LightSetpoint), cause: Option<u64>, now_ms: u64) {
        let is_lit = setpoint.power == PowerState::On;
        let Some(command) = self.moved_to((target, setpoint), cause) else { return };
        let told_as = cause.filter(|_| !matches!(target, RoomTarget::Channel(_)));
        if self.require_as(told_as, command) {
            let (lights, fade_ms) = self.lights_of(target);
            self.asked.note(lights, is_lit, now_ms + u64::from(fade_ms) + READ_LATER_MS);
            self.the_company_sees_a_step(lights, is_lit);
            self.masters.sees_a_step(lights, is_lit);
            if let Lights::Lamps(lamps) = lights {
                self.by_hcl.leaves(&lamps);
            }
        }
    }

    pub(crate) fn require(&self, command: impl Into<BusCommandPayload>) -> bool {
        self.require_as(None, command)
    }

    fn require_as(&self, correlation_id: Option<u64>, command: impl Into<BusCommandPayload>) -> bool {
        let sent = publish_required(
            &self.publisher,
            BusChannel::Commands,
            self.frame(correlation_id, command),
            &REQUIRED_PUBLISH_BACKOFF_MS,
            PUBLISH_BUDGET_MS,
            "rooms",
        );
        sent.queued
    }

    fn require_event(&self, (origin, correlation_id): (Origin, u64), event: impl Into<BusEventPayload>) -> bool {
        let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.seams.bus_id.0, Some(origin), event);
        let (frame, waits) = (BusFrame::event(envelope), &REQUIRED_PUBLISH_BACKOFF_MS);
        publish_required(&self.publisher, BusChannel::Events, frame, waits, PUBLISH_BUDGET_MS, "rooms-event").queued
    }

    fn lights_of(&self, target: RoomTarget) -> (Lights, u32) {
        if let RoomTarget::Channel(number) = target {
            return (Lights::Channel(number), 0);
        }
        let lamps = self.lamps.room_lamps().lit_by(target);
        (Lights::Lamps(lamps), self.seams.sight.slowest_fade_ms(&lamps))
    }

    fn moved_to(&self, (target, setpoint): (RoomTarget, LightSetpoint), cause: Option<u64>) -> Option<BusCommandPayload> {
        let Some((registry_adapter_id, scope, virtual_lamp_id, group_id)) = scope_of(target) else {
            return self.told_to_a_channel(target, ClusterLightVerb::Setpoint(setpoint), cause);
        };
        let command = DaliSetTargetStateCommand {
            registry_adapter_id,
            scope,
            virtual_lamp_id,
            short_address: 0,
            group_id,
            setpoint,
            hold_hcl: true,
            over_level: None,
        };
        Some(command.into())
    }

    fn told_to_a_channel(&self, target: RoomTarget, verb: ClusterLightVerb, cause: Option<u64>) -> Option<BusCommandPayload> {
        let RoomTarget::Channel(number) = target else { return None };
        let Some(channel) = self.seams.sight.channel(number) else {
            log::warn!("rooms: channel {number} is not known to this node");
            return None;
        };
        let target = ClusterTarget::Channel(channel);
        let action = ClusterAction::Light { target, verb };
        let command = ClusterCommandCommand {
            action,
            source: ClusterSourceClass::Rules,
            hold_hcl: true,
            chain_depth: cause.and_then(rules_chain_depth).unwrap_or(CHAIN_ROOT_DEPTH),
        };
        Some(command.into())
    }

    fn frame(&self, correlation_id: Option<u64>, command: impl Into<BusCommandPayload>) -> BusFrame {
        self.frame_of(Origin::Rooms, correlation_id, command)
    }

    fn frame_of(&self, origin: Origin, correlation_id: Option<u64>, command: impl Into<BusCommandPayload>) -> BusFrame {
        let correlation_id = correlation_id.unwrap_or_else(|| self.seams.correlation.next_id());
        BusFrame::command(command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.seams.bus_id.0, Some(origin), command))
    }
}

impl Seen {
    fn is_lit(&self) -> bool {
        self.light.is_lit(&self.sight)
    }
}

fn targets_lit_by(commands: &[TimedCommand]) -> Vec<RoomTarget> {
    commands.iter().filter(|command| command.level.is_some()).map(|command| command.target).collect()
}

const fn scope_of(target: RoomTarget) -> Option<(u8, DaliTargetScope, u8, u8)> {
    match target {
        RoomTarget::Lamp { adapter_id, id } => Some((adapter_id, DaliTargetScope::VirtualLamp, id, 0)),
        RoomTarget::Group { adapter_id, id } => Some((adapter_id, DaliTargetScope::Group, 0, id)),
        RoomTarget::Channel(_) => None,
    }
}
