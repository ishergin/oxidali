use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{publish_or_drop, publish_required, BusChannel, BusFrame, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS;
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterAction, ClusterCommandCommand, ClusterLightVerb, ClusterSourceClass, ClusterTarget,
    DaliDimCommand, DaliInputEventObservedEvent, DaliSetTargetStateCommand, DaliTargetScope, DaliTargetStateFailedEvent,
    DimDirection, InputEventKind, KeyAddress, KeyRoom, LevelTransition, LightSetpoint, Origin, PowerState, RoomLightCommand,
    RoomVerb, RuntimeSource, RuntimeStateChangedEvent, CHAIN_ROOT_DEPTH,
};
use dali2rust_contracts::{rules_chain_depth, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::choice::HushedKeys;
use dali2rust_domain::key_actions::room::is_pressed_by;
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::night::NightCause;
use dali2rust_domain::rooms::{
    LampSet, RoomLampsReadPort, RoomLight, RoomSightReadPort, RoomTarget, Rooms, RoomsReadPort, Sight, TimedCommand,
};
use dali2rust_platform::clock::Clock;
use dali2rust_platform::wall_clock::WallClock;

use super::asked::{Asked, Lights};
use super::holds::{Dim, Holds};
use super::passes::{Passes, Step, Way};
use super::store::RoomsStore;
use night::Keeper;
pub(crate) use night::ByHand;

mod night;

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
    choice_ends_at_ms: Option<u64>,
    keeper: Keeper,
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
        let (turn, hushed) = (Turn::default(), HushedKeys::default());
        let keeper = Keeper::new(Arc::clone(&seams.wall));
        Self { publisher, store, lamps, seams, passes, asked, holds, turn, hushed, choice_ends_at_ms: None, keeper }
    }

    pub(crate) fn on_input(&mut self, event: &DaliInputEventObservedEvent) {
        let made = ButtonEvent::from_info(event.typed_value).filter(|_| event.typed == InputEventKind::Button);
        let (Some(made), Some(short), Some(instance)) = (made, event.short_address, event.instance_number) else { return };
        let now_ms = self.seams.clock.monotonic_ms();
        let (device, keys) = ((event.registry_adapter_id, short), self.seams.keys.key_rooms());
        self.a_key_was_touched((device, instance), &keys, now_ms);
        self.end_the_choice_in_time(now_ms);
        if event.is_left_to_others() || self.hushed.takes(self.store.is_choosing_a_key(), event, now_ms) {
            return;
        }
        for (key, room) in keys {
            if is_pressed_by((&key, &room), device, instance, made) {
                self.press(key, room, made);
            }
        }
    }

    pub(crate) fn on_state(&mut self, event: &RuntimeStateChangedEvent) {
        if event.commit_dimensions.level {
            self.the_light_moved(event);
        }
        let ours = event.commit_source == RuntimeSource::Rooms || event.commit_source.reads_the_gear();
        if !ours && event.commit_dimensions.level {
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
            self.asked.forget(Lights::Lamps(self.lamps.room_lamps().lit_by(target)));
        }
    }

    pub(crate) fn ask(&mut self, correlation_id: u64, asked: &RoomLightCommand) {
        let (room_id, verb) = (asked.room_id, asked.verb);
        if verb.is_of_the_night() {
            return self.turn_the_night_by((NightCause::Rule, correlation_id), KeyRoom { room_id, verb });
        }
        let of_a_rule = rules_chain_depth(correlation_id).map(|_| correlation_id);
        if let Some(seen) = self.look(room_id) {
            self.switch(verb, &seen, of_a_rule);
            self.passes.hurry(room_id);
            self.a_rule_moved_the_room(room_id);
        }
    }

    pub(crate) fn follow_the_table(&mut self, before: &Rooms) {
        self.stop_changed_rooms(before);
        self.follow_the_rooms();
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
        }
        self.keep_the_night(now_ms);
        self.send_what_is_due(now_ms);
    }

    fn is_moving_the_light(&self) -> bool {
        !self.holds.is_idle() || self.passes.next_at_ms().is_some()
    }

    pub(crate) fn wait(&self) -> Option<Duration> {
        let turn_ms = if self.turn.steps_left == 0 { self.turn.ends_at_ms } else { 0 };
        let dim = (!self.holds.is_idle()).then_some(turn_ms);
        let step = self.passes.next_at_ms().map(|at_ms| at_ms.max(turn_ms));
        let of_the_night = self.next_look_at_ms().into_iter().chain(self.next_ask_at_ms());
        let at_ms = step.into_iter().chain(dim).chain(self.choice_ends_at_ms).chain(of_the_night).min()?;
        Some(Duration::from_millis(at_ms.saturating_sub(self.seams.clock.monotonic_ms()).min(LONGEST_WAIT_MS)))
    }

    fn send_what_is_due(&mut self, now_ms: u64) {
        if now_ms >= self.turn.ends_at_ms {
            self.turn = Turn { ends_at_ms: now_ms + TURN_MS, steps_left: STEPS_A_TURN };
        }
        while self.turn.steps_left > 0 && self.send_next(now_ms) {
            self.turn.steps_left -= 1;
        }
    }

    fn send_next(&mut self, now_ms: u64) -> bool {
        if let Some(step) = self.passes.due(now_ms) {
            self.send_step(&step, now_ms);
        } else if let Some(dim) = self.holds.next() {
            self.send_dim(&dim);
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
        let light = RoomLight::of(&self.store.rooms_table().rooms, room, &self.lamps.room_lamps())?;
        let now_ms = self.seams.clock.monotonic_ms();
        let sight = self.asked.seen_over(self.seams.sight.sight(&light.channels()), now_ms);
        Some(Seen { room, light, sight, now_ms })
    }

    fn press(&mut self, key: KeyAddress, room: KeyRoom, made: ButtonEvent) {
        if room.verb.is_of_the_night() {
            return self.turn_the_night_by((NightCause::Key(key), CORRELATION_NONE), room);
        }
        let Some(seen) = self.look(room.room_id) else { return };
        match (room.verb, made) {
            (RoomVerb::DimAlternate, ButtonEvent::LongPressStop) => self.holds.let_go(&key),
            (RoomVerb::DimAlternate, ButtonEvent::LongPressRepeat) if self.holds.is_held(&key, seen.now_ms) => self.keep_dimming(&key, &seen),
            (RoomVerb::DimAlternate, _) => self.start_dimming(key, &seen),
            (verb, _) => {
                let way = self.switch(verb, &seen, None);
                self.a_key_moved_the_room(&key, &seen, way);
            }
        }
    }

    fn switch(&mut self, verb: RoomVerb, seen: &Seen, cause: Option<u64>) -> Way {
        let running = self.passes.running(seen.room);
        let way = match verb {
            RoomVerb::Off => Way::OffInAnyCase,
            RoomVerb::Toggle if running.map_or_else(|| seen.is_lit(), |way| way == Way::On) => Way::Off,
            _ => Way::On,
        };
        if verb != RoomVerb::Toggle && running == Some(way) {
            return way;
        }
        let commands = match way {
            Way::On => self.lit_up(verb, seen),
            Way::OffInAnyCase => seen.light.turned_off_in_any_case(&seen.sight),
            Way::Off => seen.light.turned_off(&seen.sight),
        };
        self.holds.stop(seen.room);
        self.passes.begin(seen.room, (way, cause), commands, seen.now_ms);
        way
    }

    fn lit_up(&self, verb: RoomVerb, seen: &Seen) -> Vec<TimedCommand> {
        seen.light.turned_on(self.column(&seen.light, seen.room, verb), &seen.sight)
    }

    fn start_dimming(&mut self, key: KeyAddress, seen: &Seen) {
        self.holds.begin(key, seen.is_lit(), seen.now_ms);
        if !seen.is_lit() {
            self.passes.begin(seen.room, (Way::On, None), self.lit_up(RoomVerb::DimAlternate, seen), seen.now_ms);
        }
        if self.passes.running(seen.room) == Some(Way::On) {
            self.passes.hurry(seen.room);
            return;
        }
        self.passes.stop(seen.room);
        self.keep_dimming(&key, seen);
    }

    fn keep_dimming(&mut self, key: &KeyAddress, seen: &Seen) {
        self.holds.dim(key, seen.room, &seen.light.lit_targets(&seen.sight), seen.now_ms);
    }

    fn send_dim(&self, dim: &Dim) {
        let Some(command) = self.dimmed(dim.target, dim.direction) else { return };
        publish_or_drop(&self.publisher, BusChannel::Commands, self.frame(None, command), "rooms-dim");
    }

    fn send_step(&mut self, step: &Step, now_ms: u64) {
        let Some(command) = self.moved_to(step) else { return };
        let told_as = step.cause.filter(|_| !matches!(step.target, RoomTarget::Channel(_)));
        if self.require_as(told_as, command) {
            let (lights, fade_ms) = self.lights_of(step.target);
            self.asked.note(lights, step.level.is_some(), now_ms + u64::from(fade_ms) + READ_LATER_MS);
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

    fn moved_to(&self, step: &Step) -> Option<BusCommandPayload> {
        let Step { target, level, .. } = *step;
        let power = if level.is_some() { PowerState::On } else { PowerState::Off };
        let setpoint = LightSetpoint { power, level, ..LightSetpoint::default() };
        let Some((registry_adapter_id, scope, virtual_lamp_id, group_id)) = scope_of(target) else {
            return self.told_to_a_channel(target, ClusterLightVerb::Setpoint(setpoint), step.cause);
        };
        let command = DaliSetTargetStateCommand {
            registry_adapter_id,
            scope,
            virtual_lamp_id,
            short_address: 0,
            group_id,
            setpoint,
            hold_hcl: true,
        };
        Some(command.into())
    }

    fn dimmed(&self, target: RoomTarget, direction: DimDirection) -> Option<BusCommandPayload> {
        let Some((registry_adapter_id, scope, virtual_lamp_id, group_id)) = scope_of(target) else {
            let transition = if direction == DimDirection::Up { LevelTransition::Up } else { LevelTransition::Down };
            return self.told_to_a_channel(target, ClusterLightVerb::Transition(transition), None);
        };
        let command = DaliDimCommand {
            registry_adapter_id,
            scope,
            virtual_lamp_id,
            short_address: 0,
            group_id,
            direction,
            hold_hcl: true,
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
        let correlation_id = correlation_id.unwrap_or_else(|| self.seams.correlation.next_id());
        BusFrame::command(command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, self.seams.bus_id.0, Some(Origin::Rooms), command))
    }
}

impl Seen {
    fn is_lit(&self) -> bool {
        self.light.is_lit(&self.sight)
    }
}

const fn scope_of(target: RoomTarget) -> Option<(u8, DaliTargetScope, u8, u8)> {
    match target {
        RoomTarget::Lamp { adapter_id, id } => Some((adapter_id, DaliTargetScope::VirtualLamp, id, 0)),
        RoomTarget::Group { adapter_id, id } => Some((adapter_id, DaliTargetScope::Group, 0, id)),
        RoomTarget::Channel(_) => None,
    }
}
