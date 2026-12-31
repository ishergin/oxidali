use std::sync::atomic::Ordering;
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_bsp::slice_store_files::InMemorySliceStore;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusPublisher, BusSubscriberRx};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, ClusterAction, ClusterLightVerb, ClusterTarget, CompactErrorPayload, DaliInputEventObservedEvent,
    DaliTargetScope, DaliTargetStateFailedEvent, DimDirection, ErrorCode, IdSet, InputEventKind, KeyAddress, KeyRoom, LevelTransition, LightSetpoint, Origin, PowerState,
    fixed_text_32, RegistrySliceReloadedEvent, RoomCommitCommand, RoomDeleteCommand, RoomKeyChoiceCommand, RoomLightCommand, RoomStageCommand, RoomVerb, RuntimeObservation, RuntimeSource, RuntimeStateChangedEvent,
    SetpointDimensions,
};
use dali2rust_contracts::{rules_chain_correlation, rules_chain_depth, CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::dali::dev103::ButtonEvent;
use dali2rust_domain::key_actions::KeyGesture;
use dali2rust_domain::rooms::{
    room_bytes, room_chunks, AdapterLamps, LampSet, Room, RoomLamps, RoomLampsReadPort, RoomRow, RoomTarget, RoomsReadPort, Sight,
};
use dali2rust_platform::slice_store::{SliceKey, SliceStore};
use dali2rust_rooms_runtime::{
    spawn_rooms_worker, RoomsStore, RoomsWorkerSeams, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS,
};
use dali2rust_test_support::{publish_queued, recv_command_matching, recv_confirmation_for, write_slice, SettableClock};
use support::{RoomKeys, SeenLight};

mod support;

const DEADLINE: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(250);
const INBOX: usize = 256;
const HALL: u8 = 1;
const BATH: u8 = 2;
const PAUSE: u16 = 1_000;
const START: u64 = 10_000;
const LEVEL: u8 = 200;
const GROUP: u8 = 3;
const CHANNEL: u8 = 7;
const IDLE_LAMP: u8 = 63;
const LIGHT_COMMANDS: &[&str] = &["DaliSetTargetStateCommand", "DaliDimCommand", "ClusterCommandCommand"];

const TOGGLE: u8 = 1;
const ONLY_ON: u8 = 2;
const ONLY_OFF: u8 = 3;
const HOLD: u8 = 4;

struct Lamps;

impl RoomLampsReadPort for Lamps {
    fn room_lamps(&self) -> RoomLamps {
        let mut lamps = AdapterLamps { known: u64::MAX, ..AdapterLamps::default() };
        lamps.groups[usize::from(GROUP)] = 0b1111 << 20;
        lamps.in_effect = lamps.groups;
        RoomLamps { adapters: vec![lamps; 2] }
    }
}

struct Bench {
    _host: BusHost,
    publisher: BusPublisher,
    store: Arc<RoomsStore>,
    seen: Arc<SeenLight>,
    keys: Arc<RoomKeys>,
    clock: Arc<SettableClock>,
    slices: Arc<InMemorySliceStore>,
    commands: BusSubscriberRx,
    confirmations: BusSubscriberRx,
    next: u64,
}

const fn lamp(id: u8) -> RoomTarget {
    RoomTarget::Lamp { adapter_id: 0, id }
}

fn row(target: RoomTarget) -> RoomRow {
    RoomRow { target, usual: Some(LEVEL), night: None, pause_ms: None }
}

fn room_of(name: &str, pause_ms: u16, targets: &[RoomTarget]) -> Room {
    Room { pause_ms, rows: targets.iter().copied().map(row).collect(), ..Room::named(name) }
}

fn lamps(ids: &[u8]) -> LampSet {
    LampSet::of_adapter(0, ids.iter().fold(0, |mask, id| mask | 1 << id))
}

fn told(command: &BusCommandPayload) -> String {
    let at = |adapter_id: u8, scope, lamp: u8, group: u8| {
        let light = if scope == DaliTargetScope::Group { format!("group {group}") } else { lamp.to_string() };
        if adapter_id == 0 { light } else { format!("{light} of adapter {adapter_id}") }
    };
    let level = |setpoint: &LightSetpoint| match (setpoint.power, setpoint.level) {
        (PowerState::On, Some(level)) => format!("on {level}"),
        (PowerState::Off, None) => "off".to_owned(),
        other => panic!("a room says how bright it lights: {other:?}"),
    };
    match command {
        BusCommandPayload::DaliSetTargetStateCommand(set) => {
            assert!(set.hold_hcl, "a schedule does not take the brightness back");
            format!("{} {}", at(set.registry_adapter_id, set.scope, set.virtual_lamp_id, set.group_id), level(&set.setpoint))
        }
        BusCommandPayload::DaliDimCommand(dim) => {
            assert!(dim.hold_hcl, "a schedule does not take the brightness back");
            let way = if dim.direction == DimDirection::Up { "up" } else { "down" };
            format!("{} {way}", at(dim.registry_adapter_id, dim.scope, dim.virtual_lamp_id, dim.group_id))
        }
        BusCommandPayload::ClusterCommandCommand(sent) => {
            assert!(sent.hold_hcl, "a schedule does not take the brightness back");
            let ClusterAction::Light { target: ClusterTarget::Channel(channel), verb } = &sent.action else { panic!("{sent:?}") };
            let verb = match verb {
                ClusterLightVerb::Setpoint(setpoint) => level(setpoint),
                ClusterLightVerb::Transition(LevelTransition::Up) => "up".to_owned(),
                ClusterLightVerb::Transition(LevelTransition::Down) => "down".to_owned(),
                other => panic!("{other:?}"),
            };
            format!("channel {} {verb}", channel.number)
        }
        other => panic!("not a light command: {other:?}"),
    }
}

impl Bench {
    fn with(rooms: &[(u8, Room)]) -> Self {
        let (host, publisher, (rx, commands, confirmations)) = BusHost::spawn(BusConfig::default(), |reg| {
            let worker = reg.subscribe_commands_and_events(INBOX, ROOMS_WORKER_HANDLED_COMMANDS, ROOMS_WORKER_HANDLED_EVENTS);
            (worker, reg.subscribe_commands(INBOX, LIGHT_COMMANDS), reg.subscribe_confirmations(INBOX))
        });
        let (store, seen, clock) = (Arc::new(RoomsStore::new()), Arc::new(SeenLight::default()), Arc::new(SettableClock::at(START)));
        let keys = Arc::new(RoomKeys::default());
        let light = support::light_of(Arc::clone(&keys), Arc::clone(&seen), Arc::clone(&clock) as _);
        let slices = Arc::new(InMemorySliceStore::new());
        let seams = RoomsWorkerSeams { store: Arc::clone(&store), lamps: Arc::new(Lamps), slices: Some(Arc::clone(&slices) as _), light };
        let _worker = spawn_rooms_worker(rx, publisher.clone(), seams);
        let mut bench = Self { _host: host, publisher, store, seen, keys, clock, slices, commands, confirmations, next: 1 };
        for (id, room) in rooms {
            bench.save(*id, room);
        }
        for (instance, verb) in [(TOGGLE, RoomVerb::Toggle), (ONLY_ON, RoomVerb::On), (ONLY_OFF, RoomVerb::Off), (HOLD, RoomVerb::DimAlternate)] {
            bench.bind(instance, HALL, verb);
        }
        bench
    }

    fn hall(pause_ms: u16, targets: &[RoomTarget]) -> Self {
        Self::with(&[(HALL, room_of("Hall", pause_ms, targets))])
    }

    fn send(&self, command: impl Into<BusCommandPayload>) {
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, self.next, 0, None, command);
        publish_queued(&self.publisher, BusChannel::Commands, BusFrame::command(envelope));
    }

    fn done(&mut self) {
        let answer = recv_confirmation_for(&self.confirmations, self.next, DEADLINE);
        assert_eq!(answer.confirmation.error, None);
        self.next += 1;
    }

    fn save(&mut self, room_id: u8, room: &Room) {
        let bytes = room_bytes(room);
        for (chunk_index, bytes) in room_chunks(&bytes) {
            self.send(RoomStageCommand { chunk_index, bytes });
        }
        let seen_revision = self.store.rooms_table().rooms.room(room_id).map(Room::revision);
        let total_len = u16::try_from(bytes.len()).expect("a room within its limit");
        self.send(RoomCommitCommand { room_id, total_len, revision: room.revision(), seen_revision });
        self.done();
    }

    fn bind(&self, instance_number: u8, room_id: u8, verb: RoomVerb) {
        let event = if verb == RoomVerb::DimAlternate { ButtonEvent::LongPressStart } else { ButtonEvent::ShortPress };
        let gesture = KeyGesture::Button(event).code();
        let key = KeyAddress { registry_adapter_id: 0, short_address: 5, instance_number, gesture };
        let mut keys = self.keys.0.lock().expect("keys lock");
        keys.retain(|(held, _)| *held != key);
        keys.push((key, KeyRoom { room_id, verb }));
    }

    fn event(&self, event: impl Into<BusEventPayload>) {
        let envelope = event_envelope(SOURCE_ID_UNSPECIFIED, CORRELATION_NONE, 0, None, event);
        publish_queued(&self.publisher, BusChannel::Events, BusFrame::event(envelope));
    }

    fn heard(&self, instance_number: u8, event: ButtonEvent, heard_passive: bool) {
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

    fn press(&self, instance_number: u8) {
        self.heard(instance_number, ButtonEvent::ShortPress, false);
    }

    fn hold(&self, event: ButtonEvent) {
        self.heard(HOLD, event, false);
    }

    fn at(&self, after_ms: u64) {
        self.clock.set(START + after_ms);
        self.changed(IDLE_LAMP, RuntimeSource::Rooms, SetpointDimensions::default());
    }

    fn holds_the_wire(&self, is_ours: bool) {
        self.seen.is_passive.store(!is_ours, Ordering::Relaxed);
    }

    fn failed(&self, scope: DaliTargetScope, number: u8) {
        self.event(DaliTargetStateFailedEvent {
            adapter_id: 0,
            short_address: 0,
            error: CompactErrorPayload::new(ErrorCode::ExecutionFailed, "execution_failed"),
            scope,
            group_id: (scope == DaliTargetScope::Group).then_some(number),
            virtual_lamp_id: (scope == DaliTargetScope::VirtualLamp).then_some(number),
        });
    }

    fn sees(&self, lit: &[u8], unknown: &[u8]) {
        *self.seen.sight.lock().expect("sight lock") = Sight { lit: lamps(lit), unknown: lamps(unknown), ..Sight::default() };
    }

    fn changed(&self, lamp: u8, commit_source: RuntimeSource, commit_dimensions: SetpointDimensions) {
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

    fn next(&self) -> Option<String> {
        match self.commands.recv_timeout(DEADLINE) {
            Ok(BusFrame::Command(command)) => {
                assert_eq!(command.meta.origin, Origin::Rooms);
                Some(told(&command.payload))
            }
            _ => None,
        }
    }

    fn sent(&self, expected: &[&str]) {
        let sent: Vec<String> = expected.iter().map_while(|_| self.next()).collect();
        assert_eq!(sent, expected);
    }

    fn sent_no_more(&self) {
        let next = self.commands.recv_timeout(QUIET);
        assert!(matches!(next, Err(RecvTimeoutError::Timeout)), "one command more: {next:?}");
    }
}

#[test]
fn a_press_lights_the_room_lamp_after_lamp_and_the_next_one_puts_it_out_backwards() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(999);
    bench.sent_no_more();
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.at(2_000);
    bench.sent(&["3 on 200"]);
    bench.sees(&[1, 2, 3], &[]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(4_000);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_press_on_the_way_turns_the_room_back() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3), lamp(4), lamp(5)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.at(2_000);
    bench.sent(&["1 off"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_press_on_the_way_down_lights_the_room_again() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.sees(&[1, 2], &[]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_rule_changes_the_room_in_one_step_and_every_command_carries_the_depth_of_its_chain() {
    const DEPTH: u8 = 3;
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), RoomTarget::Channel(CHANNEL)]);
    let chain = rules_chain_correlation(DEPTH, 9);
    let asks = |correlation_id, verb| {
        let asked = RoomLightCommand { room_id: HALL, verb };
        let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, 0, None, asked);
        publish_queued(&bench.publisher, BusChannel::Commands, BusFrame::command(envelope));
    };
    asks(chain, RoomVerb::On);
    let first = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!((told(&first.payload).as_str(), first.meta.correlation_id), ("1 on 200", chain));
    let second = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!((told(&second.payload).as_str(), second.meta.correlation_id), ("2 on 200", chain));
    let far = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_ne!(far.meta.correlation_id, chain, "the answer of another node is awaited by its own number");
    assert!(matches!(far.payload, BusCommandPayload::ClusterCommandCommand(sent) if sent.chain_depth == DEPTH));
    bench.press(TOGGLE);
    let pressed = recv_command_matching(&bench.commands, DEADLINE, |_| true);
    assert_eq!(rules_chain_depth(pressed.meta.correlation_id), None, "a key begins no chain");
}

#[test]
fn five_quick_presses_leave_the_state_of_the_last() {
    let bench = Bench::hall(0, &[lamp(1)]);
    for press in 0..5 {
        bench.press(TOGGLE);
        bench.sent(&[if press % 2 == 0 { "1 on 200" } else { "1 off" }]);
    }
    bench.sent_no_more();
}

#[test]
fn a_lamp_still_fading_is_believed_by_the_command_until_somebody_else_moves_it() {
    let bench = Bench::hall(0, &[lamp(1)]);
    *bench.seen.fade_ms.lock().expect("fade lock") = 8_000;
    let level = SetpointDimensions { level: true, color: false };
    bench.sees(&[1], &[]);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    bench.changed(1, RuntimeSource::Rooms, level);
    bench.changed(1, RuntimeSource::Readback, level);
    bench.changed(1, RuntimeSource::Poller, level);
    bench.changed(1, RuntimeSource::Hcl, SetpointDimensions { level: false, color: true });
    bench.at(7_000);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.sees(&[], &[]);
    bench.changed(1, RuntimeSource::Sniffer, level);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.at(17_001);
    bench.sent_no_more();
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
}

#[test]
fn keys_that_only_light_and_only_put_out_do_not_turn_back() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
    bench.press(ONLY_ON);
    bench.sent_no_more();
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.press(ONLY_OFF);
    bench.sent(&["2 off"]);
    bench.press(ONLY_OFF);
    bench.sent_no_more();
    bench.at(2_000);
    bench.sent(&["1 off"]);
    bench.press(ONLY_OFF);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_key_that_only_puts_out_tells_the_lamps_believed_dark_even_when_the_room_is_going_out() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.sees(&[1, 2], &[]);
    bench.press(TOGGLE);
    bench.sent(&["2 off"]);
    bench.press(ONLY_OFF);
    bench.sent(&["1 off", "3 off", "2 off"]);
    bench.sent_no_more();
}

#[test]
fn an_unknown_lamp_is_dark_for_the_direction_and_goes_out_with_the_rest() {
    let bench = Bench::hall(0, &[lamp(1), lamp(2)]);
    bench.sees(&[], &[1, 2]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["2 off", "1 off"]);
}

#[test]
fn a_hold_in_the_dark_lights_first_and_then_dims_what_is_lit() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.sent_no_more();
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 down", "2 down"]);
    bench.at(600);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.at(800);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 up", "2 up"]);
}

#[test]
fn a_hold_on_the_way_up_lights_the_rest_and_on_the_way_down_stops() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2), lamp(3)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["2 on 200", "3 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up", "3 up"]);
    bench.press(TOGGLE);
    bench.sent(&["3 off"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 down", "2 down"]);
    bench.at(60_000);
    bench.sent_no_more();
}

#[test]
fn a_hold_sends_no_more_than_the_line_carries() {
    let many: Vec<RoomTarget> = (1..=10).map(lamp).collect();
    let bench = Bench::hall(0, &many);
    bench.sees(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], &[]);
    bench.hold(ButtonEvent::LongPressStart);
    let dimmed: Vec<String> = (1..=10).map(|id| format!("{id} up")).collect();
    let dimmed: Vec<&str> = dimmed.iter().map(String::as_str).collect();
    bench.sent(&dimmed[..8]);
    bench.sent_no_more();
    bench.at(100);
    bench.sent(&dimmed[8..]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent_no_more();
    bench.at(400);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&dimmed[..8]);
    bench.press(ONLY_OFF);
    bench.at(500);
    bench.sent(&["10 off", "9 off", "8 off", "7 off", "6 off", "5 off", "4 off", "3 off"]);
    bench.at(600);
    bench.sent(&["2 off", "1 off"]);
    bench.sent_no_more();
}

#[test]
fn a_hold_whose_beginning_was_lost_begins_with_its_first_repeat() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.hold(ButtonEvent::LongPressStop);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 down", "2 down"]);
    bench.sees(&[1, 2], &[]);
    bench.at(4_000);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 up", "2 up"]);
}

#[test]
fn a_lamp_the_line_never_told_is_seen_as_it_is_and_the_next_press_tries_again() {
    let bench = Bench::hall(0, &[lamp(1)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.failed(DaliTargetScope::VirtualLamp, 1);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.failed(DaliTargetScope::VirtualLamp, 2);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
}

#[test]
fn a_group_the_line_never_told_is_tried_again_too() {
    let bench = Bench::hall(0, &[RoomTarget::Group { adapter_id: 0, id: GROUP }]);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200"]);
    bench.failed(DaliTargetScope::Group, GROUP);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200"]);
}

#[test]
fn a_controller_that_lost_the_wire_leaves_the_room_where_it_is() {
    let bench = Bench::hall(PAUSE, &[lamp(1), lamp(2)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.holds_the_wire(false);
    bench.at(500);
    bench.press(ONLY_ON);
    bench.hold(ButtonEvent::LongPressStart);
    bench.at(2_500);
    bench.sent_no_more();
    bench.holds_the_wire(true);
    bench.hold(ButtonEvent::LongPressRepeat);
    bench.sent(&["1 on 200", "2 on 200"]);
    bench.at(60_000);
    bench.sent_no_more();
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_large_room_is_sent_in_turns() {
    let many: Vec<RoomTarget> = (1..=20).map(lamp).collect();
    let bench = Bench::hall(0, &many);
    let lit: Vec<String> = (1..=20).map(|id| format!("{id} on 200")).collect();
    let lit: Vec<&str> = lit.iter().map(String::as_str).collect();
    bench.press(TOGGLE);
    bench.sent(&lit[..8]);
    bench.sent_no_more();
    bench.at(100);
    bench.sent(&lit[8..16]);
    bench.sent_no_more();
    bench.at(200);
    bench.sent(&lit[16..]);
    bench.sent_no_more();
}

#[test]
fn a_group_and_a_channel_take_one_command_each() {
    let targets = [RoomTarget::Group { adapter_id: 0, id: GROUP }, RoomTarget::Channel(CHANNEL)];
    let bench = Bench::hall(0, &targets);
    bench.press(TOGGLE);
    bench.sent(&["group 3 on 200", "channel 7 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["group 3 up", "channel 7 up"]);
    bench.at(400);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["group 3 down", "channel 7 down"]);
    bench.press(TOGGLE);
    bench.sent(&["channel 7 off", "group 3 off"]);
}

#[test]
fn a_lamp_of_another_adapter_is_told_at_its_own() {
    let far = [RoomTarget::Lamp { adapter_id: 1, id: 1 }, RoomTarget::Group { adapter_id: 1, id: GROUP }];
    let bench = Bench::hall(0, &[lamp(1), far[0], far[1]]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200", "1 of adapter 1 on 200", "group 3 of adapter 1 on 200"]);
    bench.at(200);
    bench.hold(ButtonEvent::LongPressStart);
    bench.sent(&["1 up", "1 of adapter 1 up", "group 3 of adapter 1 up"]);
}

#[test]
fn a_key_pressed_while_a_page_waits_for_it_does_nothing_until_the_wait_is_over() {
    let mut bench = Bench::hall(0, &[lamp(1)]);
    bench.send(RoomKeyChoiceCommand { seconds: 5 });
    bench.done();
    bench.press(TOGGLE);
    bench.at(4_999);
    bench.press(TOGGLE);
    bench.sent_no_more();
    bench.at(5_000);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
}

#[test]
fn a_press_left_to_the_other_controller_does_nothing() {
    let bench = Bench::hall(0, &[lamp(1)]);
    bench.heard(TOGGLE, ButtonEvent::ShortPress, true);
    bench.heard(TOGGLE, ButtonEvent::DoublePress, false);
    bench.press(TOGGLE + 10);
    bench.sent_no_more();
}

#[test]
fn a_room_an_import_took_away_stops_where_it_is() {
    let mut bench = Bench::with(&[(BATH, room_of("Bath", 0, &[lamp(8)]))]);
    let imported = bench.slices.load(SliceKey::Rooms).expect("stored");
    bench.save(HALL, &room_of("Hall", PAUSE, &[lamp(1), lamp(2)]));
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    write_slice(bench.slices.as_ref(), SliceKey::Rooms, &imported);
    bench.event(RegistrySliceReloadedEvent { slice_name: fixed_text_32("rooms") });
    bench.at(1_000);
    bench.sent_no_more();
}

#[test]
fn a_table_saved_between_two_presses_is_the_one_that_acts() {
    let mut bench = Bench::hall(0, &[lamp(1)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.press(TOGGLE);
    bench.sent(&["1 off"]);
    let mut dimmer = room_of("Hall", 0, &[lamp(1)]);
    dimmer.rows[0].usual = Some(40);
    bench.save(HALL, &dimmer);
    bench.press(TOGGLE);
    bench.sent(&["1 on 40"]);
}

#[test]
fn a_room_whose_light_is_edited_on_the_way_stops_there() {
    let (hall, bath) = (room_of("Hall", PAUSE, &[lamp(1), lamp(2), lamp(3)]), room_of("Bath", 0, &[lamp(8)]));
    let mut bench = Bench::with(&[(HALL, hall.clone()), (BATH, bath)]);
    bench.press(TOGGLE);
    bench.sent(&["1 on 200"]);
    bench.save(HALL, &Room { name: "Corridor".into(), ..hall.clone() });
    bench.save(BATH, &room_of("Bath", 0, &[lamp(9)]));
    bench.at(1_000);
    bench.sent(&["2 on 200"]);
    bench.save(HALL, &room_of("Hall", PAUSE, &[lamp(1), lamp(2)]));
    bench.at(2_000);
    bench.sent_no_more();
    bench.press(ONLY_ON);
    bench.sent(&["2 on 200", "1 on 200"]);
}

#[test]
fn the_steps_of_a_hold_wait_for_no_room_that_was_edited() {
    let many: Vec<RoomTarget> = (1..=10).map(lamp).collect();
    let mut bench = Bench::hall(0, &many);
    bench.sees(&(1..=10).collect::<Vec<u8>>(), &[]);
    bench.hold(ButtonEvent::LongPressStart);
    for id in 1..=8 {
        bench.sent(&[&format!("{id} up")]);
    }
    bench.save(HALL, &room_of("Hall", 0, &many[..9]));
    bench.at(500);
    bench.sent_no_more();
}

#[test]
fn a_room_deleted_on_the_way_stops_there_and_its_keys_do_nothing() {
    let rooms = [(HALL, room_of("Hall", PAUSE, &[lamp(1), lamp(2)])), (BATH, room_of("Bath", PAUSE, &[lamp(8), lamp(9)]))];
    let mut bench = Bench::with(&rooms);
    bench.bind(ONLY_ON, BATH, RoomVerb::On);
    bench.press(TOGGLE);
    bench.press(ONLY_ON);
    bench.sent(&["1 on 200", "8 on 200"]);
    let seen_revision = rooms[0].1.revision();
    bench.send(RoomDeleteCommand { room_id: HALL, seen_revision });
    bench.done();
    bench.at(1_000);
    bench.sent(&["9 on 200"]);
    bench.press(TOGGLE);
    bench.sent_no_more();
}
