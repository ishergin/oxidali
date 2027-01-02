use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterAction, ClusterLightVerb, ClusterTarget, CompactErrorPayload,
    DaliInputEventObservedEvent, DaliTargetScope, DaliTargetStateFailedEvent, DimDirection, ErrorCode, IdSet, InputEventKind,
    KeyAddress, KeyRoom, LevelTransition, LightSetpoint, Origin, PowerState, RoomCommitCommand, RoomStageCommand, RoomVerb,
    RuntimeObservation, RuntimeSource, RuntimeStateChangedEvent, SetpointDimensions, StepKind,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::KeyGesture;
use dali2rust_domain::rooms::masters::{master_bytes, Master};
use dali2rust_domain::rooms::together::ComesOnWith;
use dali2rust_domain::rooms::{room_bytes, room_chunks, AdapterLamps, LampSet, Room, RoomLamp, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, RoomsReadPort, Sight};
use dali2rust_platform::wall_clock::WallClock;
use dali2rust_rooms_runtime::{spawn_rooms_worker, RoomLightSeams, RoomsStore, RoomsWorkerSeams, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS};
use dali2rust_test_support::{publish_queued, recv_confirmation_for, try_wait_until, SettableClock};

use crate::support::{self, RoomKeys, Said, SeenLight, Sun};

pub mod by_hcl;
pub mod masters;
pub mod sensing;

pub const DEADLINE: Duration = Duration::from_secs(5);
pub const QUIET: Duration = Duration::from_millis(250);
pub const INBOX: usize = 256;
pub const HALL: u8 = 1;
pub const BATH: u8 = 2;
pub const PAUSE: u16 = 1_000;
pub const START: u64 = 10_000;
pub const A_TURN: u64 = 100;
pub const LEVEL: u8 = 200;
pub const GROUP: u8 = 3;
pub const CHANNEL: u8 = 7;
pub const IDLE_LAMP: u8 = 63;
pub const LIGHT_COMMANDS: &[&str] = &["DaliSetTargetStateCommand", "DaliDimCommand", "DaliStepCommand", "ClusterCommandCommand", "DaliLampPowerReadCommand"];

pub const TOGGLE: u8 = 1;
pub const ONLY_ON: u8 = 2;
pub const ONLY_OFF: u8 = 3;
pub const HOLD: u8 = 4;
pub const BRIGHTER: u8 = 5;
pub const DIMMER: u8 = 6;
const KEYS_OF_THE_HALL: [(u8, RoomVerb); 6] = [
    (TOGGLE, RoomVerb::Toggle),
    (ONLY_ON, RoomVerb::On),
    (ONLY_OFF, RoomVerb::Off),
    (HOLD, RoomVerb::DimAlternate),
    (BRIGHTER, RoomVerb::DimUp),
    (DIMMER, RoomVerb::DimDown),
];
const NO_KEY: u8 = 31;

#[derive(Default)]
struct Lamps {
    reads: AtomicUsize,
}

impl RoomLampsReadPort for Lamps {
    fn room_lamps(&self) -> RoomLamps {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut lamps = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        lamps.groups[usize::from(GROUP)] = 0b1111 << 20;
        lamps.in_effect = lamps.groups;
        RoomLamps { adapters: vec![lamps; 2] }
    }
}

pub struct Bench {
    _host: BusHost,
    pub publisher: BusPublisher,
    pub store: Arc<RoomsStore>,
    pub seen: Arc<SeenLight>,
    keys: Arc<RoomKeys>,
    pub sun: Arc<Sun>,
    said: Arc<Said>,
    clock: Arc<SettableClock>,
    pub wall: Arc<dyn WallClock>,
    lamps: Arc<Lamps>,
    pub slices: Arc<InMemorySliceStore>,
    pub commands: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    pub news: BusSubscriberRx,
    next: u64,
    told: AtomicUsize,
}

pub const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

pub fn row(target: RoomTarget) -> RoomRow {
    RoomRow { target, usual: Some(LEVEL), night: None, pause_ms: None, is_nightlight: false, is_by_hcl: false, with: ComesOnWith::default() }
}

pub fn room_of(name: &str, pause_ms: u16, targets: &[RoomTarget]) -> Room {
    Room { pause_ms, rows: targets.iter().copied().map(row).collect(), ..Room::named(name) }
}

pub fn lamps(ids: &[u8]) -> LampSet {
    LampSet::of_adapter(0, ids.iter().fold(0, |mask, id| mask | 1 << id))
}

pub fn told(command: &BusCommandPayload) -> String {
    let at = |adapter_id: u8, scope, lamp: u8, group: u8| {
        let light = if scope == DaliTargetScope::Group { format!("group {group}") } else { lamp.to_string() };
        if adapter_id == 0 { light } else { format!("{light} of adapter {adapter_id}") }
    };
    let level = |setpoint: &LightSetpoint| match (setpoint.power, setpoint.level) {
        (PowerState::On, Some(level)) => format!("on {level}"),
        (PowerState::On, None) => "on".to_owned(),
        (PowerState::Off, None) => "off".to_owned(),
        other => panic!("a room says how bright it lights: {other:?}"),
    };
    match command {
        BusCommandPayload::DaliSetTargetStateCommand(set) => {
            assert!(set.hold_hcl, "a schedule does not take the brightness back");
            assert_eq!(set.over_level, None, "a room asks no lamp where it stands");
            format!("{} {}", at(set.registry_adapter_id, set.scope, set.virtual_lamp_id, set.group_id), level(&set.setpoint))
        }
        BusCommandPayload::DaliDimCommand(dim) => {
            assert!(dim.hold_hcl, "a schedule does not take the brightness back");
            let way = if dim.direction == DimDirection::Up { "up" } else { "down" };
            format!("{} {way}", at(dim.registry_adapter_id, dim.scope, dim.virtual_lamp_id, dim.group_id))
        }
        BusCommandPayload::DaliStepCommand(step) => {
            assert!(step.hold_hcl, "a schedule does not take the brightness back");
            assert_eq!(step.step, StepKind::OnAndUp);
            format!("{} at its minimum", at(step.registry_adapter_id, step.scope, step.virtual_lamp_id, step.group_id))
        }
        BusCommandPayload::ClusterCommandCommand(sent) => {
            assert!(sent.hold_hcl, "a schedule does not take the brightness back");
            let ClusterAction::Light { target: ClusterTarget::Channel(channel), verb } = &sent.action else { panic!("{sent:?}") };
            let verb = match verb {
                ClusterLightVerb::Setpoint(setpoint) => level(setpoint),
                ClusterLightVerb::Transition(LevelTransition::Up) => "up".to_owned(),
                ClusterLightVerb::Transition(LevelTransition::Down) => "down".to_owned(),
                ClusterLightVerb::Transition(LevelTransition::OnAndStepUp) => "at its minimum".to_owned(),
                other => panic!("{other:?}"),
            };
            format!("channel {} {verb}", channel.number)
        }
        BusCommandPayload::DaliLampPowerReadCommand(read) => {
            format!("{} read", at(read.registry_adapter_id, read.scope, read.virtual_lamp_id, read.group_id))
        }
        other => panic!("not a light command: {other:?}"),
    }
}

impl Bench {
    pub fn with(rooms: &[(u8, Room)]) -> Self {
        Self::on(RoomsStore::new(), rooms)
    }

    pub fn on(store: RoomsStore, rooms: &[(u8, Room)]) -> Self {
        let (host, publisher, (rx, commands, confirmations, news)) = BusHost::spawn(BusConfig::default(), |reg| {
            let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
            (worker, reg.subscribe_commands(INBOX, LIGHT_COMMANDS), reg.subscribe_confirmations(INBOX), reg.subscribe_events(INBOX, &["NightChangedEvent"]))
        });
        let (store, seen, clock) = (Arc::new(store), Arc::new(SeenLight::default()), Arc::new(SettableClock::at(START)));
        let (keys, sun) = (Arc::new(RoomKeys::default()), Arc::new(Sun::default()));
        let said = Arc::new(Said::default());
        let light = support::light_of(Arc::clone(&keys), (Arc::clone(&seen), Arc::clone(&sun)), Arc::clone(&clock) as _);
        let light = RoomLightSeams { says: Arc::clone(&said) as _, ..light };
        let slices = Arc::new(InMemorySliceStore::new());
        let (wall, lamps) = (Arc::clone(&light.wall), Arc::new(Lamps::default()));
        let seams = RoomsWorkerSeams { store: Arc::clone(&store), lamps: Arc::clone(&lamps) as _, slices: Some(Arc::clone(&slices) as _), light };
        let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
        let mut bench = Self { _host: host, publisher, store, seen, keys, sun, said, clock, wall, lamps, slices, commands, confirmations, news, next: 1, told: AtomicUsize::default() };
        for (id, room) in rooms {
            bench.save(*id, room);
        }
        for (instance, verb) in KEYS_OF_THE_HALL {
            bench.bind(instance, HALL, verb);
        }
        bench
    }

    pub fn hall(pause_ms: u16, targets: &[RoomTarget]) -> Self {
        Self::with(&[(HALL, room_of("Hall", pause_ms, targets))])
    }

    pub fn send(&self, command: impl Into<BusCommandPayload>) {
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, self.next, 0, None, command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    pub fn done(&mut self) {
        let answer = recv_confirmation_for(&self.confirmations, self.next, DEADLINE);
        assert_eq!(answer.confirmation.error, None);
        self.next += 1;
    }

    pub fn save(&mut self, room_id: u8, room: &Room) {
        let bytes = room_bytes(room);
        for (chunk_index, bytes) in room_chunks(&bytes) {
            self.send(RoomStageCommand { chunk_index, bytes });
        }
        let seen_revision = self.store.rooms_table().rooms.room(room_id).map(Room::revision);
        let total_len = u16::try_from(bytes.len()).expect("a room within its limit");
        self.send(RoomCommitCommand { room_id, total_len, revision: room.revision(), seen_revision });
        self.done();
    }

    pub fn save_master(&mut self, id: u8, master: &Master) {
        self.commit_master(id, master);
        self.done();
    }

    pub fn commit_master(&self, room_id: u8, master: &Master) {
        let bytes = master_bytes(master);
        for (chunk_index, bytes) in room_chunks(&bytes) {
            self.send(RoomStageCommand { chunk_index, bytes });
        }
        let seen_revision = self.store.rooms_table().rooms.master(room_id).map(Master::revision);
        let total_len = u16::try_from(bytes.len()).expect("a master within its limit");
        self.send(RoomCommitCommand { room_id, total_len, revision: master.revision(), seen_revision });
    }

    pub fn is_refused(&mut self, reason: &str) {
        let answer = recv_confirmation_for(&self.confirmations, self.next, DEADLINE);
        assert_eq!(answer.confirmation.error.as_ref().expect("an error").message.as_str(), reason);
        self.next += 1;
    }

    pub fn bind(&self, instance_number: u8, room_id: u8, verb: RoomVerb) {
        let event = if verb.dims() { ButtonEvent::LongPressStart } else { ButtonEvent::ShortPress };
        let gesture = KeyGesture::Button(event).code();
        let key = KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number, gesture };
        let mut keys = self.keys.held.lock().expect("keys lock");
        keys.retain(|(held, _)| *held != key);
        keys.push((key, KeyRoom { room_id, verb }));
    }

    pub fn leaves_by(&self, instance_number: u8) {
        let gesture = KeyGesture::Button(ButtonEvent::ShortPress).code();
        let key = KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number, gesture };
        self.keys.leaving.lock().expect("keys lock").push(key);
    }

    pub fn event(&self, event: impl Into<BusEventPayload>) {
        let event = event.into();
        if matches!(&event, BusEventPayload::DaliInputEventObservedEvent(told) if told.typed == InputEventKind::Button) {
            self.told.fetch_add(1, Ordering::Relaxed);
        }
        let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, 0, None, event);
        publish_queued(&self.publisher, BusChannel::Events, BusFrame::event(envelope));
    }

    pub fn heard(&self, instance_number: u8, event: ButtonEvent, heard_passive: bool) {
        self.event(DaliInputEventObservedEvent {
            registry_adapter_id: 0,
            scheme: 1,
            short_address: Some(5),
            device_group: None,
            instance_group: None,
            instance_number: Some(instance_number),
            instance_type: Some(1),
            event_info: event.code(),
            typed: InputEventKind::Button,
            typed_value: event.code(),
            observed_at_ms: 0,
            observed_at_mono_ms: 0,
            heard_passive,
        });
    }

    pub fn press(&self, instance_number: u8) {
        self.heard(instance_number, ButtonEvent::ShortPress, false);
    }

    pub fn hold(&self, event: ButtonEvent) {
        self.heard(HOLD, event, false);
    }

    pub fn at(&self, after_ms: u64) {
        self.clock.set(START + after_ms);
        self.changed(IDLE_LAMP, RuntimeSource::Rooms, SetpointDimensions::default());
    }

    pub fn runs_on(&self, ms_a_reading: u64) {
        self.clock.runs_on(ms_a_reading);
    }

    pub fn goes_on_unheard(&self, after_ms: u64) {
        self.clock.set(START + after_ms);
    }

    pub fn has_heard_everything(&self) {
        self.press(NO_KEY);
        let told = self.told.load(Ordering::Relaxed);
        assert!(try_wait_until(|| self.keys.heard.load(Ordering::Acquire) >= told, DEADLINE), "the worker hears no more");
    }

    pub fn reads_of_the_groups(&self) -> usize {
        self.has_heard_everything();
        self.lamps.reads.load(Ordering::Relaxed)
    }

    pub fn looks_at(&self, after_ms: u64) {
        self.has_heard_everything();
        let before = self.seen.looks.load(Ordering::Relaxed);
        self.at(after_ms);
        assert!(try_wait_until(|| self.seen.looks.load(Ordering::Relaxed) > before, DEADLINE), "nobody looked at the lamps");
    }

    pub fn holds_the_wire(&self, is_ours: bool) {
        self.seen.is_passive.store(!is_ours, Ordering::Relaxed);
    }

    pub fn failed(&self, scope: DaliTargetScope, number: u8) {
        self.event(DaliTargetStateFailedEvent {
            adapter_id: 0,
            short_address: 0,
            error: CompactErrorPayload::new(ErrorCode::ExecutionFailed, "execution_failed"),
            scope,
            group_id: (scope == DaliTargetScope::Group).then_some(number),
            virtual_lamp_id: (scope == DaliTargetScope::VirtualLamp).then_some(number),
        });
    }

    pub fn sees(&self, lit: &[u8], unknown: &[u8]) {
        *self.seen.sight.lock().expect("sight lock") = Sight { lit: lamps(lit), unknown: lamps(unknown), ..Sight::default() };
    }

    pub fn burn_at(&self, levels: &[(u8, u8)]) {
        *self.seen.levels.lock().expect("levels lock") = levels.iter().map(|(id, level)| (RoomLamp { adapter_id: 0, id: *id }, *level)).collect();
    }

    pub fn changed(&self, lamp: u8, commit_source: RuntimeSource, commit_dimensions: SetpointDimensions) {
        self.event(RuntimeStateChangedEvent {
            adapter_id: 0,
            virtual_lamps: IdSet::one(lamp),
            short_addresses: IdSet::one(lamp),
            state_setpoint: LightSetpoint::default(),
            state_observation: RuntimeObservation::default(),
            commit_source,
            commit_dimensions,
            commit_holds_hcl: false,
        });
    }

    pub fn next(&self) -> Option<String> {
        match self.commands.recv_timeout(DEADLINE) {
            Ok(BusFrame::Command(command)) => {
                assert_eq!(command.meta.origin, Origin::Rooms);
                Some(told(&command.payload))
            }
            _ => None,
        }
    }

    pub fn next_soon(&self) -> Option<String> {
        match self.commands.recv_timeout(QUIET) {
            Ok(BusFrame::Command(command)) => Some(told(&command.payload)),
            _ => None,
        }
    }

    pub fn sent(&self, expected: &[&str]) {
        let sent: Vec<String> = expected.iter().map_while(|_| self.next()).collect();
        assert_eq!(sent, expected);
    }

    pub fn sent_no_more(&self) {
        let next = self.commands.recv_timeout(QUIET);
        assert!(matches!(next, Err(RecvTimeoutError::Timeout)), "one command more: {next:?}");
    }
}
