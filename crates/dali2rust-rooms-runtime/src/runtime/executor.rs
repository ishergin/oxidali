use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{publish_or_drop, publish_required, BusChannel, BusFrame, BusId, BusPublisher, CorrelationIdAllocator};
use dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS;
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    BusCommandPayload, ClusterAction, ClusterCommandCommand, ClusterLightVerb, ClusterSourceClass, ClusterTarget,
    DaliDimCommand, DaliInputEventObservedEvent, DaliSetTargetStateCommand, DaliTargetScope, DimDirection,
    InputEventKind, KeyAddress, KeyRoom, LevelTransition, LightSetpoint, Origin, PowerState, RoomLightCommand, RoomVerb,
    RuntimeSource, RuntimeStateChangedEvent,
};
use dali2rust_contracts::{rules_chain_depth, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::choice::HushedKeys;
use dali2rust_domain::key_actions::room::is_pressed_by;
use dali2rust_domain::key_actions::KeyRoomsReadPort;
use dali2rust_domain::rooms::{
    Column, LampSet, RoomLampsReadPort, RoomLight, RoomSightReadPort, RoomTarget, RoomsReadPort, Sight,
};
use dali2rust_platform::clock::Clock;

use super::asked::{Asked, Lights};
use super::passes::{Passes, Step, Way};
use super::store::RoomsStore;

const COLUMN: Column = Column::Usual;
const READ_LATER_MS: u64 = 2_000;
const STEPS_A_TURN: usize = 8;
const TURN_MS: u64 = 100;
const FRAME_MS: u64 = 30;
const MS_IN_A_SECOND: u64 = 1_000;
const PUBLISH_BUDGET_MS: u32 = 100;
const CHAIN_ROOT_DEPTH: u8 = 0;

pub struct RoomLightSeams {
    pub keys: Arc<dyn KeyRoomsReadPort>,
    pub sight: Arc<dyn RoomSightReadPort>,
    pub clock: Arc<dyn Clock>,
    pub correlation: Arc<CorrelationIdAllocator>,
    pub bus_id: BusId,
}

#[derive(Default)]
struct Turn {
    ends_at_ms: u64,
    steps_left: usize,
}

struct Hold {
    key: KeyAddress,
    direction: DimDirection,
    again_at_ms: u64,
}

pub(crate) struct Executor {
    publisher: BusPublisher,
    store: Arc<RoomsStore>,
    lamps: Arc<dyn RoomLampsReadPort>,
    seams: RoomLightSeams,
    passes: Passes,
    asked: Asked,
    holds: Vec<Hold>,
    turn: Turn,
    hushed: HushedKeys,
    choice_ends_at_ms: Option<u64>,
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
        let (passes, asked, turn) = (Passes::default(), Asked::default(), Turn::default());
        Self { publisher, store, lamps, seams, passes, asked, holds: Vec::new(), turn, hushed: HushedKeys::default(), choice_ends_at_ms: None }
    }

    pub(crate) fn on_input(&mut self, event: &DaliInputEventObservedEvent) {
        let made = ButtonEvent::from_info(event.typed_value).filter(|_| event.typed == InputEventKind::Button);
        let (Some(made), Some(short), Some(instance)) = (made, event.short_address, event.instance_number) else { return };
        if event.is_left_to_others() || self.hushed.takes(self.store.is_choosing_a_key(), event, self.seams.clock.monotonic_ms()) {
            return;
        }
        let device = (event.registry_adapter_id, short);
        for (key, room) in self.seams.keys.key_rooms() {
            if is_pressed_by((&key, &room), device, instance, made) {
                self.press(key, room, made);
            }
        }
    }

    pub(crate) fn on_state(&mut self, event: &RuntimeStateChangedEvent) {
        let ours = event.commit_source == RuntimeSource::Rooms || event.commit_source.reads_the_gear();
        if !ours && event.commit_dimensions.level {
            self.asked.forget(Lights::Lamps(LampSet::of_adapter(event.adapter_id, event.virtual_lamps.mask())));
        }
    }

    pub(crate) fn ask(&mut self, correlation_id: u64, asked: &RoomLightCommand) {
        let of_a_rule = rules_chain_depth(correlation_id).map(|_| correlation_id);
        if let Some(seen) = self.look(asked.room_id) {
            self.switch(asked.verb, &seen, of_a_rule);
            self.passes.hurry(asked.room_id);
        }
    }

    pub(crate) fn forget(&mut self, room: u8) {
        self.passes.stop(room);
    }

    pub(crate) fn choose_a_key(&mut self, seconds: u8) {
        self.choice_ends_at_ms = (seconds > 0).then(|| self.seams.clock.monotonic_ms() + u64::from(seconds) * MS_IN_A_SECOND);
        self.store.choose_a_key(self.choice_ends_at_ms.is_some());
    }

    pub(crate) fn on_time(&mut self) {
        let now_ms = self.seams.clock.monotonic_ms();
        if self.choice_ends_at_ms.is_some_and(|at_ms| at_ms <= now_ms) {
            self.choose_a_key(0);
        }
        self.send_what_is_due(now_ms);
    }

    pub(crate) fn wait(&self) -> Option<Duration> {
        let turn_ms = if self.turn.steps_left == 0 { self.turn.ends_at_ms } else { 0 };
        let step = self.passes.next_at_ms().map(|at_ms| at_ms.max(turn_ms));
        let at_ms = step.into_iter().chain(self.choice_ends_at_ms).min()?;
        Some(Duration::from_millis(at_ms.saturating_sub(self.seams.clock.monotonic_ms()).min(TURN_MS)))
    }

    fn send_what_is_due(&mut self, now_ms: u64) {
        if now_ms >= self.turn.ends_at_ms {
            self.turn = Turn { ends_at_ms: now_ms + TURN_MS, steps_left: STEPS_A_TURN };
        }
        while self.turn.steps_left > 0 {
            let Some(step) = self.passes.due(now_ms) else { return };
            self.turn.steps_left -= 1;
            self.send_step(&step, now_ms);
        }
    }

    fn look(&mut self, room: u8) -> Option<Seen> {
        let light = RoomLight::of(&self.store.rooms_table().rooms, room, &self.lamps.room_lamps())?;
        let now_ms = self.seams.clock.monotonic_ms();
        let sight = self.asked.seen_over(self.seams.sight.sight(&light.channels()), now_ms);
        Some(Seen { room, light, sight, now_ms })
    }

    fn press(&mut self, key: KeyAddress, room: KeyRoom, made: ButtonEvent) {
        let Some(seen) = self.look(room.room_id) else { return };
        match room.verb {
            RoomVerb::DimAlternate if made == ButtonEvent::LongPressRepeat => self.keep_dimming(&key, &seen),
            RoomVerb::DimAlternate => self.start_dimming(key, &seen),
            verb => self.switch(verb, &seen, None),
        }
    }

    fn switch(&mut self, verb: RoomVerb, seen: &Seen, cause: Option<u64>) {
        let running = self.passes.running(seen.room);
        let way = match verb {
            RoomVerb::Off => Way::Off,
            RoomVerb::Toggle if running.map_or_else(|| seen.is_lit(), |way| way == Way::On) => Way::Off,
            _ => Way::On,
        };
        if verb != RoomVerb::Toggle && running == Some(way) {
            return;
        }
        let commands = match (way, verb) {
            (Way::On, _) => seen.light.turned_on(COLUMN, &seen.sight),
            (Way::Off, RoomVerb::Off) => seen.light.turned_off_in_any_case(&seen.sight),
            (Way::Off, _) => seen.light.turned_off(&seen.sight),
        };
        self.passes.begin(seen.room, (way, cause), commands, seen.now_ms);
    }

    fn start_dimming(&mut self, key: KeyAddress, seen: &Seen) {
        let before = self.holds.iter().position(|hold| hold.key == key).map(|at| self.holds.swap_remove(at).direction);
        let direction = match before {
            Some(DimDirection::Up) if seen.is_lit() => DimDirection::Down,
            _ => DimDirection::Up,
        };
        self.holds.push(Hold { key, direction, again_at_ms: seen.now_ms });
        if !seen.is_lit() {
            self.passes.begin(seen.room, (Way::On, None), seen.light.turned_on(COLUMN, &seen.sight), seen.now_ms);
        }
        if self.passes.running(seen.room) == Some(Way::On) {
            self.passes.hurry(seen.room);
            return;
        }
        self.passes.stop(seen.room);
        self.keep_dimming(&key, seen);
    }

    fn keep_dimming(&mut self, key: &KeyAddress, seen: &Seen) {
        let Some(hold) = self.holds.iter_mut().find(|hold| hold.key == *key && hold.again_at_ms <= seen.now_ms) else { return };
        let (targets, direction) = (seen.light.lit_targets(&seen.sight), hold.direction);
        hold.again_at_ms = seen.now_ms + FRAME_MS * targets.len() as u64;
        for target in targets {
            let Some(command) = self.dimmed(target, direction) else { continue };
            publish_or_drop(&self.publisher, BusChannel::Commands, self.frame(None, command), "rooms-dim");
        }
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
        let target = ClusterTarget::Channel(self.seams.sight.channel(number)?);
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
