use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dali2rust_views::http::button_firmware_state::{
    ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonUpdateOrder, UploadRefusal,
};
use dali2rust_views::http::cluster_info_state::{ClusterInfoHttpState, ClusterInfoNodeDto};
use dali2rust_views::http::cluster_lamps_state::{ClusterLampDto, ClusterLampsHttpState, ClusterLampsNodeDto};
use dali2rust_views::http::cluster_inputs_state::{
    ClusterInputDeviceDto, ClusterInputInstanceDto, ClusterInputOwnerDto, ClusterInputsHttpState, ClusterInputsNodeDto,
};
use dali2rust_views::http::cluster_parts_state::ClusterPartDto;
use dali2rust_views::http::cluster_records_state::ClusterRecordDto;
use dali2rust_contracts::msg::{
    ClusterRecordKind, ClusterRecordRef, IdSet, LightSetpoint, Origin, RuntimeObservation, RuntimeSource, RuntimeStateChangedEvent,
};
use dali2rust_domain::registry::{
    ChannelPartLit, ClusterFace, ClusterPartKeys, ClusterRecordNumbers, RuntimeStateGroup, RuntimeStatesReadPort,
};
use dali2rust_views::http::cluster_status_state::{
    ClusterIgnoredDto, ClusterNodeDto, ClusterOwnDto, ClusterStatusHttpState,
};
use dali2rust_views::http::diagnostics_state::{DiagnosticsDto, DiagnosticsHttpState};
use dali2rust_views::http::health_state::{HealthDto, HealthHttpState};
use dali2rust_views::http::stats_state::{StatsHttpState, StatsReportDto};
use dali2rust_views::owed_states::LONGEST_PAUSE;
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, PublishResult};
use dali2rust_platform::dali::SnifferTap;
use dali2rust_test_support::{remains_false_for, wait_until};
use dali2rust_ws_runtime::{
    spawn_ws_worker, ClientId, WsCounters, WsHub, WsHubConfig, WsSink, WsSinkError, WsWorkerPorts,
};

struct RecordingSink {
    frames: Arc<Mutex<Vec<String>>>,
}

impl WsSink for RecordingSink {
    fn send_batch(&self, frames: &[Arc<str>]) -> Result<(), WsSinkError> {
        let mut seen = self.frames.lock().expect("frames");
        seen.extend(frames.iter().map(|frame| frame.to_string()));
        Ok(())
    }
    fn close(&self) {}
}

struct NullStats;
impl StatsHttpState for NullStats {
    fn stats_dto(&self) -> StatsReportDto {
        StatsReportDto::default()
    }
}
struct NullDiagnostics;
impl DiagnosticsHttpState for NullDiagnostics {
    fn diagnostics_dto(&self) -> DiagnosticsDto {
        DiagnosticsDto::default()
    }
}
struct NullHealth;
impl HealthHttpState for NullHealth {
    fn health_dto(&self) -> HealthDto {
        HealthDto {
            status: "ok",
            uptime_seconds: 0,
            version: "test",
            role: None,
            quiescent: None,
        }
    }
}

struct NullCluster;

impl ClusterInfoHttpState for NullCluster {
    fn node_info(&self, _node: u8) -> Option<ClusterInfoNodeDto> {
        None
    }

    fn record(&self, _node: u8, _kind: ClusterRecordKind, _number: u8) -> Option<ClusterRecordDto> {
        None
    }

    fn record_numbers(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterRecordNumbers {
        ClusterRecordNumbers::default()
    }

    fn part(&self, _node: u8, _kind: ClusterRecordKind, _adapter: u8, _local: u8) -> Option<ClusterPartDto> {
        None
    }

    fn part_keys(&self, _node: u8, _kind: ClusterRecordKind) -> ClusterPartKeys {
        ClusterPartKeys::default()
    }

    fn record_write_block(&self) -> Result<u8, &'static str> {
        Ok(0)
    }

    fn own_number(&self) -> u8 {
        0
    }

    fn relay_home(&self) -> Option<u8> {
        None
    }
}

impl ClusterLampsHttpState for NullCluster {
    fn lamps_node(&self, _node: u8) -> Option<ClusterLampsNodeDto> {
        None
    }

    fn lamp_ids(&self, _node: u8) -> u64 {
        0
    }

    fn lamp(&self, _node: u8, _lamp: u8) -> Option<ClusterLampDto> {
        None
    }

    fn part_lit(&self, _node: u8, _adapter: u8, _group: u8, _channel: ClusterRecordRef) -> ChannelPartLit {
        ChannelPartLit::UNHEARD
    }

    fn own_node(&self) -> u8 {
        0
    }

    fn command_refusal(&self) -> Option<&'static str> {
        None
    }
}

impl ClusterInputsHttpState for NullCluster {
    fn inputs_node(&self, _node: u8) -> Option<ClusterInputsNodeDto> {
        None
    }

    fn input_owner(&self, _node: u8) -> Option<ClusterInputOwnerDto> {
        None
    }

    fn input_device(&self, _node: u8, _index: usize) -> Option<ClusterInputDeviceDto> {
        None
    }

    fn input_instance(&self, _node: u8, _device_index: usize, _index: usize) -> Option<ClusterInputInstanceDto> {
        None
    }
}

struct NoButtonFirmware;

impl ButtonFirmwareHttpState for NoButtonFirmware {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto { package: None, update: None }
    }

    fn is_updating(&self) -> bool {
        false
    }

    fn candidates(&self) -> Vec<ButtonCandidateDto> {
        Vec::new()
    }

    fn place_order(&self, _order: ButtonUpdateOrder) {}

    fn put_part(&self, _part: usize, _bytes: &[u8]) -> Result<(), UploadRefusal> {
        Err(UploadRefusal::Damaged("no_such_part"))
    }

    fn check_upload(&self, _size_bytes: usize, _crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        Err(UploadRefusal::Unfinished("parts_missing"))
    }
}

impl ClusterStatusHttpState for NullCluster {
    fn own(&self) -> ClusterOwnDto {
        ClusterOwnDto {
            state: "off",
            node_number: 0,
            wire: 0,
            board: None,
            boot_epoch: None,
            wire_owner: None,
            split_pair: false,
            wire_chain: false,
            unprotected_wire: false,
            number_held_by: None,
            yields_number: false,
            block: "off",
            home_assistant_face: ClusterFace::Off.into(),
        }
    }

    fn node(&self, _node: u8) -> Option<ClusterNodeDto> {
        None
    }

    fn ignored(&self, _index: usize) -> Option<ClusterIgnoredDto> {
        None
    }

    fn neighbour_names_wire(&self, _node: u8, _wire: u8) -> bool {
        false
    }
}

#[derive(Default)]
struct HeldStates(Mutex<Vec<(u8, u8)>>);

impl HeldStates {
    fn commit(&self, short_addresses: &[u8], level: u8) -> BusFrame {
        let mut held = self.0.lock().expect("states");
        held.retain(|(short, _)| !short_addresses.contains(short));
        held.extend(short_addresses.iter().map(|short| (*short, level)));
        held.sort_unstable();
        runtime_frame(short_addresses.iter().copied().collect(), level)
    }
}

impl RuntimeStatesReadPort for HeldStates {
    fn runtime_states(&self, _adapter_id: u8, short_addresses: IdSet) -> Vec<RuntimeStateGroup> {
        let held = self.0.lock().expect("states");
        let mut groups: Vec<RuntimeStateGroup> = Vec::new();
        for (short, level) in held.iter().filter(|(short, _)| short_addresses.contains(*short)) {
            let setpoint = LightSetpoint::from_level(*level, None);
            match groups.iter_mut().find(|group| group.setpoint == setpoint) {
                Some(group) => {
                    group.short_addresses.insert(*short);
                    group.virtual_lamps.insert(*short);
                }
                None => groups.push(state_group(IdSet::one(*short), setpoint)),
            }
        }
        groups
    }
}

fn state_group(shorts: IdSet, setpoint: LightSetpoint) -> RuntimeStateGroup {
    RuntimeStateGroup { virtual_lamps: shorts, short_addresses: shorts, setpoint, observation: RuntimeObservation::default() }
}

fn runtime_frame(shorts: IdSet, level: u8) -> BusFrame {
    let state_setpoint = LightSetpoint::from_level(level, None);
    let event = RuntimeStateChangedEvent {
        adapter_id: 0,
        virtual_lamps: shorts,
        short_addresses: shorts,
        commit_dimensions: state_setpoint.dimensions(),
        state_setpoint,
        state_observation: RuntimeObservation::default(),
        commit_source: RuntimeSource::Api,
        commit_holds_hcl: true,
    };
    BusFrame::event(dali2rust_contracts::bus::event_envelope(0, u64::from(level), 0, Some(Origin::Internal), event))
}

fn neighbour_press_frame(event_info: u16) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        0,
        0,
        0,
        Some(dali2rust_contracts::msg::Origin::Cluster),
        dali2rust_contracts::msg::ClusterInputEventObservedEvent {
            node: 1,
            registry_adapter_id: 0,
            short_address: 4,
            instance_number: Some(0),
            instance_type: Some(1),
            instance_groups: [Some(2), None, None],
            scheme: 1,
            event_info,
            typed: dali2rust_contracts::msg::InputEventKind::Button,
            typed_value: 0,
            received_at_mono_ms: 0,
        },
    ))
}

struct Harness {
    _host: BusHost,
    _worker: std::thread::JoinHandle<()>,
    publisher: dali2rust_bus::BusPublisher,
    hub: Arc<WsHub>,
    counters: Arc<WsCounters>,
    frames: Arc<Mutex<Vec<String>>>,
    states: Arc<HeldStates>,
    client_id: ClientId,
}

fn spawn_harness() -> Harness {
    spawn_harness_with(WsHubConfig::default(), |frames| Box::new(RecordingSink { frames }))
}

fn spawn_harness_with(config: WsHubConfig, sink: impl FnOnce(Arc<Mutex<Vec<String>>>) -> Box<dyn WsSink>) -> Harness {
    let (_host, publisher, (ev_rx, index)) = BusHost::spawn(BusConfig::default(), |reg| {
        reg.subscribe_events_indexed(128, dali2rust_views::ws::WS_SUBSCRIBED_EVENTS)
    });
    let (tap, tap_rx) = SnifferTap::new(8);
    let counters = Arc::new(WsCounters::default());
    let hub = WsHub::new(config, Arc::clone(&counters), tap.clone(), dali2rust_bsp::log_ring::global());
    let states = Arc::new(HeldStates::default());
    let _worker = spawn_ws_worker(
        ev_rx,
        publisher.event_inbox_probe(index),
        tap_rx,
        tap,
        Arc::clone(&hub),
        WsWorkerPorts {
            stats: Arc::new(NullStats),
            diagnostics: Arc::new(NullDiagnostics),
            health: Arc::new(NullHealth),
            cluster: Arc::new(NullCluster),
            cluster_info: Arc::new(NullCluster),
            cluster_lamps: Arc::new(NullCluster),
            cluster_inputs: Arc::new(NullCluster),
            button_firmware: Arc::new(NoButtonFirmware),
            runtime_states: Arc::clone(&states) as _,
        },
        Arc::new(|| 0),
    );

    let frames = Arc::new(Mutex::new(Vec::new()));
    let client_id = hub.register(sink(Arc::clone(&frames))).expect("register");
    Harness {
        _host,
        _worker,
        publisher,
        hub,
        counters,
        frames,
        states,
        client_id,
    }
}

impl Harness {
    fn subscribe(&self, channels: &str) {
        self.hub.handle_client_text(self.client_id, &format!(r#"{{"op":"subscribe","channels":[{channels}]}}"#));
        wait_until(|| self.frames_with("\"op\":\"subscribed\"").len() == 1, Duration::from_secs(2));
    }

    fn frames_with(&self, needle: &str) -> Vec<String> {
        self.frames.lock().expect("frames").iter().filter(|f| f.contains(needle)).cloned().collect()
    }

    fn states_told(&self) -> Vec<String> {
        self.frames_with("RuntimeStateChangedEvent")
    }

    fn commit(&self, short_addresses: &[u8], level: u8) {
        let frame = self.states.commit(short_addresses, level);
        assert_eq!(self.publisher.try_publish(BusChannel::Events, frame), PublishResult::Queued);
    }
}

const BURST: u8 = 5;
const A_LINE: u8 = 64;
const TOLD_WITHIN: Duration = Duration::from_secs(3);
const NOTHING_MORE: Duration = Duration::from_millis(300);

#[test]
fn a_same_lamp_burst_reaches_the_client_as_its_final_state() {
    let h = spawn_harness();
    h.subscribe(r#""virtual_lamps""#);
    for level in 1..=BURST {
        h.commit(&[1], level);
    }
    let accounted = || h.states_told().len() as u32 + WsCounters::load(&h.counters.events_coalesced_total);
    wait_until(|| accounted() >= u32::from(BURST), TOLD_WITHIN);

    assert_eq!(accounted(), u32::from(BURST), "every commit is either told or superseded by a later one");
    let told = h.states_told();
    assert!(told.last().expect("the final state").contains("\"level\":5"), "the last frame carries the final state: {told:?}");
    assert_eq!(WsCounters::load(&h.counters.events_dropped_total), 0);
    assert_eq!(WsCounters::load(&h.counters.inbox_overflow_total), 0);
}

#[test]
fn the_lamps_of_a_line_that_ended_alike_are_one_frame() {
    let h = spawn_harness();
    h.subscribe(r#""virtual_lamps""#);
    let line: Vec<u8> = (0..A_LINE).collect();
    h.commit(&line, 90);
    wait_until(|| !h.states_told().is_empty(), TOLD_WITHIN);
    assert!(remains_false_for(|| h.states_told().len() > 1, NOTHING_MORE), "one state, one frame");
    let ids: Vec<String> = line.iter().map(u8::to_string).collect();
    let told = h.states_told();
    assert!(told[0].contains(&format!("\"virtual_lamp_ids\":[{}]", ids.join(","))), "{told:?}");
    assert!(told[0].contains("\"level\":90"), "{told:?}");
}

#[test]
fn a_lamp_that_ended_differently_has_its_own_frame() {
    let h = spawn_harness();
    h.subscribe(r#""physical_devices""#);
    let _unsent = h.states.commit(&[4], 30);
    let _unsent = h.states.commit(&[2, 3], 90);
    let both = runtime_frame([2, 3, 4].into_iter().collect(), 90);
    assert_eq!(h.publisher.try_publish(BusChannel::Events, both), PublishResult::Queued);
    wait_until(|| h.states_told().len() == 2, TOLD_WITHIN);
    let told_of = |shorts: &str, level: &str| {
        h.states_told().iter().any(|f| f.contains(&format!("\"short_addresses\":[{shorts}]")) && f.contains(&format!("\"level\":{level}")))
    };
    assert!(told_of("2,3", "90") && told_of("4", "30"), "{:?}", h.states_told());
}

#[test]
fn a_dual_channel_subscriber_gets_both_views_of_the_state() {
    let h = spawn_harness();
    h.subscribe(r#""virtual_lamps","physical_devices""#);
    h.commit(&[1], 9);
    wait_until(|| h.states_told().iter().any(|f| f.contains("\"channel\":\"virtual_lamps\"")), TOLD_WITHIN);
    wait_until(|| h.states_told().iter().any(|f| f.contains("\"channel\":\"physical_devices\"")), TOLD_WITHIN);
}

const BUTTON_PRESSED: u16 = 1;
const BUTTON_RELEASED: u16 = 0;
const PRESS_PAIRS: usize = 3;

#[test]
fn a_change_of_the_button_firmware_mirrors_the_resource_to_the_operations_channel() {
    let h = spawn_harness();
    h.hub.handle_client_text(h.client_id, r#"{"op":"subscribe","channels":["operations"]}"#);
    let changed = dali2rust_contracts::msg::ButtonFirmwareChangedEvent { registry_adapter_id: 0 };
    let event = dali2rust_contracts::bus::event_envelope(0, 1, 0, None, changed);
    assert_eq!(h.publisher.try_publish(BusChannel::Events, BusFrame::event(event)), PublishResult::Queued);
    let mirrored = || h.frames.lock().expect("frames").iter().find(|frame| frame.contains("\"ButtonFirmware\"")).cloned();
    wait_until(|| mirrored().is_some(), Duration::from_secs(3));
    let frame = mirrored().expect("mirrored");
    assert!(frame.contains(r#""payload":{"package":null,"update":null}"#), "{frame}");
}

#[test]
fn a_neighbour_s_presses_reach_the_client_one_frame_each_in_order() {
    let h = spawn_harness();
    let (publisher, counters, frames) = (&h.publisher, &h.counters, &h.frames);
    h.hub.handle_client_text(h.client_id, r#"{"op":"subscribe","channels":["input"]}"#);
    wait_until(
        || frames.lock().expect("frames").iter().any(|f| f.contains("\"op\":\"subscribed\"")),
        Duration::from_secs(2),
    );
    let sent: Vec<u16> = (0..PRESS_PAIRS).flat_map(|_| [BUTTON_PRESSED, BUTTON_RELEASED]).collect();
    for event_info in &sent {
        assert_eq!(publisher.try_publish(BusChannel::Events, neighbour_press_frame(*event_info)), PublishResult::Queued);
    }
    let neighbour_frames = || -> Vec<String> {
        let seen = frames.lock().expect("frames");
        seen.iter().filter(|f| f.contains("ClusterInputEventObservedEvent")).cloned().collect()
    };
    wait_until(|| neighbour_frames().len() >= sent.len(), Duration::from_secs(3));
    let delivered = neighbour_frames();
    let infos: Vec<Option<u16>> = delivered.iter().map(|frame| number_after(frame, "\"event_info\":")).collect();
    assert_eq!(infos, sent.iter().copied().map(Some).collect::<Vec<_>>(), "no press is folded or reordered");
    assert!(delivered.iter().all(|frame| number_after(frame, "\"node\":") == Some(1)));
    assert_eq!(WsCounters::load(&counters.events_coalesced_total), 0);
}

fn number_after(frame: &str, key: &str) -> Option<u16> {
    let rest = &frame[frame.find(key)? + key.len()..];
    rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

struct HeldSink {
    frames: Arc<Mutex<Vec<String>>>,
    held: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl WsSink for HeldSink {
    fn send_batch(&self, frames: &[Arc<str>]) -> Result<(), WsSinkError> {
        let (lock, released) = &*self.held;
        let mut held = lock.lock().expect("hold");
        while *held {
            held = released.wait(held).expect("hold");
        }
        drop(held);
        self.frames.lock().expect("frames").extend(frames.iter().map(|frame| frame.to_string()));
        Ok(())
    }
    fn close(&self) {}
}

const QUIET_QUEUE_DEPTH: usize = 2;
const QUIET_OVERFILL: usize = 16;

#[test]
fn the_worker_announces_a_loss_on_a_channel_that_then_falls_quiet() {
    let held = Arc::new((Mutex::new(true), std::sync::Condvar::new()));
    let config = WsHubConfig { queue_depth: QUIET_QUEUE_DEPTH, ..WsHubConfig::default() };
    let sink_hold = Arc::clone(&held);
    let h = spawn_harness_with(config, move |frames| Box::new(HeldSink { frames, held: sink_hold }));
    h.hub.handle_client_text(h.client_id, r#"{"op":"subscribe","channels":["groups"]}"#);
    for _ in 0..QUIET_OVERFILL {
        h.hub.broadcast(dali2rust_views::ws::protocol::Channel::Groups, "EVENT");
    }
    assert!(WsCounters::load(&h.counters.events_dropped_total) > 0, "precondition: a groups frame was lost");

    *held.0.lock().expect("hold") = false;
    held.1.notify_all();
    wait_until(
        || h.frames.lock().expect("frames").iter().any(|f| f.contains("DropNotice") && f.contains("\"channel\":\"groups\"")),
        Duration::from_secs(3),
    );
}

fn spawn_held_harness() -> (Harness, impl Fn(bool)) {
    let held = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let sink_hold = Arc::clone(&held);
    let h = spawn_harness_with(WsHubConfig::default(), move |frames| Box::new(HeldSink { frames, held: sink_hold }));
    let hold = move |is_held: bool| {
        *held.0.lock().expect("hold") = is_held;
        held.1.notify_all();
    };
    (h, hold)
}

fn level_told(frame: &str) -> Option<u16> {
    frame.contains("RuntimeStateChangedEvent").then(|| number_after(frame, "\"level\":")).flatten()
}

const SLIDER_STEPS: u8 = 20;
const SLIDER_STEP: Duration = Duration::from_millis(15);
const READS_NOTHING_FOR: Duration = Duration::from_millis(100);
const FIRST_AND_LAST: u128 = 2;
const STILL_OWED: u32 = 1;

#[test]
fn a_page_that_is_still_reading_is_told_the_last_state_and_not_the_way_to_it() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps""#);
    hold(true);
    let started = Instant::now();
    let sent = || WsCounters::load(&h.counters.events_sent_total);
    h.commit(&[1], 1);
    wait_until(|| sent() == 1, TOLD_WITHIN);
    for level in 2..=SLIDER_STEPS {
        assert!(remains_false_for(|| false, SLIDER_STEP));
        h.commit(&[1], level);
    }
    let merged = || WsCounters::load(&h.counters.events_coalesced_total);
    wait_until(|| sent() + merged() + STILL_OWED >= u32::from(SLIDER_STEPS), TOLD_WITHIN);
    hold(false);

    wait_until(|| h.states_told().last().and_then(|frame| level_told(frame)) == Some(u16::from(SLIDER_STEPS)), TOLD_WITHIN);
    let allowed = started.elapsed().as_nanos() / LONGEST_PAUSE.as_nanos() + FIRST_AND_LAST;
    let told = h.states_told();
    assert!(told.len() as u128 <= allowed, "{} frames: {told:?}", told.len());
    assert_eq!(WsCounters::load(&h.counters.events_dropped_total), 0);
}

#[test]
fn a_line_of_different_lamps_reaches_a_page_on_both_channels_without_a_lost_frame() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps","physical_devices""#);
    hold(true);
    let line: IdSet = (0..A_LINE).collect();
    for lamp in line.iter() {
        let _unsent = h.states.commit(&[lamp], lamp + 1);
    }
    assert_eq!(h.publisher.try_publish(BusChannel::Events, runtime_frame(line, 90)), PublishResult::Queued);
    let is_lossless = || remains_false_for(|| WsCounters::load(&h.counters.events_dropped_total) > 0, READS_NOTHING_FOR);
    assert!(is_lossless(), "a page that reads slowly is not sent more than its queue holds");
    hold(false);
    let frames_of_both = usize::from(A_LINE) * 2;
    wait_until(|| h.states_told().len() == frames_of_both, TOLD_WITHIN);
    let levels: std::collections::BTreeSet<u16> = h.states_told().iter().filter_map(|frame| level_told(frame)).collect();
    assert_eq!(levels, (1..=u16::from(A_LINE)).collect());
    assert_eq!(WsCounters::load(&h.counters.events_dropped_total), 0, "a page that reads loses nothing");
}

const TWO_PORTIONS: u8 = 16;
const A_PORTION: u8 = TWO_PORTIONS / 2;
const CHANGED_AGAIN: u8 = 100;

fn commit_each(h: &Harness, lamps: std::ops::Range<u8>, from_level: u8) {
    for lamp in lamps.clone() {
        let _unsent = h.states.commit(&[lamp], from_level + lamp);
    }
    assert_eq!(h.publisher.try_publish(BusChannel::Events, runtime_frame(lamps.collect(), from_level)), PublishResult::Queued);
}

#[test]
fn a_lamp_that_did_not_fit_goes_before_the_lamps_that_changed_again_meanwhile() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps","input""#);
    hold(true);
    let sent = || WsCounters::load(&h.counters.events_sent_total);
    commit_each(&h, 0..TWO_PORTIONS, 1);
    wait_until(|| sent() == u32::from(A_PORTION), TOLD_WITHIN);
    commit_each(&h, 0..A_PORTION, CHANGED_AGAIN);
    assert_eq!(h.publisher.try_publish(BusChannel::Events, neighbour_press_frame(BUTTON_PRESSED)), PublishResult::Queued);
    wait_until(|| sent() > u32::from(A_PORTION), TOLD_WITHIN);
    hold(false);
    let all_three = usize::from(TWO_PORTIONS + A_PORTION);
    wait_until(|| h.states_told().len() == all_three, TOLD_WITHIN);
    let told: Vec<u16> = h.states_told().iter().filter_map(|frame| level_told(frame)).collect();
    let again = (0..A_PORTION).map(|lamp| CHANGED_AGAIN + lamp);
    assert_eq!(told, (1..=TWO_PORTIONS).chain(again).map(u16::from).collect::<Vec<_>>());
}

struct SteppedSink {
    frames: Arc<Mutex<Vec<String>>>,
    steps: Mutex<Receiver<()>>,
}

impl WsSink for SteppedSink {
    fn send_batch(&self, frames: &[Arc<str>]) -> Result<(), WsSinkError> {
        let tells_states = frames.iter().any(|frame| frame.contains("RuntimeStateChangedEvent"));
        if tells_states && self.steps.lock().expect("steps").recv().is_err() {
            return Ok(());
        }
        self.frames.lock().expect("frames").extend(frames.iter().map(|frame| frame.to_string()));
        Ok(())
    }
    fn close(&self) {}
}

const READS_A_PORTION_FOR: Duration = Duration::from_millis(250);
const A_LINE_READ_SLOWLY: Duration = Duration::from_secs(8);

#[test]
fn a_page_that_reads_slowly_is_waited_for_before_every_portion_of_a_long_line() {
    let (read_on, steps) = sync_channel(1);
    let h = spawn_harness_with(WsHubConfig::default(), |frames| Box::new(SteppedSink { frames, steps: Mutex::new(steps) }));
    h.subscribe(r#""virtual_lamps","physical_devices""#);
    commit_each(&h, 0..A_LINE, 1);
    let is_dropped = || WsCounters::load(&h.counters.events_dropped_total) > 0;
    let given_up_at = Instant::now() + A_LINE_READ_SLOWLY;
    while h.states_told().len() < usize::from(A_LINE) * 2 {
        assert!(remains_false_for(is_dropped, READS_A_PORTION_FOR), "the line takes longer than the longest pause");
        assert!(Instant::now() < given_up_at, "{} states were read", h.states_told().len());
        let _is_still_reading = read_on.try_send(());
    }
}

#[test]
fn a_page_that_reads_nothing_holds_a_neighbour_back_only_once() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps""#);
    hold(true);
    let read = Arc::new(Mutex::new(Vec::new()));
    let reader = h.hub.register(Box::new(RecordingSink { frames: Arc::clone(&read) })).expect("register");
    h.hub.handle_client_text(reader, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
    commit_each(&h, 0..A_LINE, 1);
    let told = || read.lock().expect("frames").iter().filter(|frame: &&String| frame.contains("RuntimeStateChangedEvent")).count();
    wait_until(|| told() == usize::from(A_LINE), TOLD_WITHIN);
    hold(false);
}

#[test]
fn a_page_that_reads_nothing_is_told_a_new_state_no_oftener_than_the_longest_pause() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps""#);
    hold(true);
    let sent = || WsCounters::load(&h.counters.events_sent_total);
    for level in 1..=2 {
        h.commit(&[1], level);
        wait_until(|| sent() == u32::from(level), TOLD_WITHIN);
    }
    h.commit(&[1], 3);
    assert!(remains_false_for(|| sent() > 2, NOTHING_MORE), "its queue is not filled with the way of a slider");
    hold(false);
    wait_until(|| h.states_told().last().and_then(|frame| level_told(frame)) == Some(3), TOLD_WITHIN);
}

#[test]
fn a_press_goes_while_a_state_waits_for_the_page_to_catch_up() {
    let (h, hold) = spawn_held_harness();
    h.subscribe(r#""virtual_lamps","input""#);
    hold(true);
    let sent = || WsCounters::load(&h.counters.events_sent_total);
    h.commit(&[1], 1);
    wait_until(|| sent() == 1, TOLD_WITHIN);
    h.commit(&[1], 2);
    assert_eq!(h.publisher.try_publish(BusChannel::Events, neighbour_press_frame(BUTTON_PRESSED)), PublishResult::Queued);
    wait_until(|| sent() >= 2, TOLD_WITHIN);
    hold(false);
    wait_until(|| h.states_told().len() == 2, TOLD_WITHIN);
    let told: Vec<String> = h.frames.lock().expect("frames").iter().filter(|f| f.contains("ChangedEvent") || f.contains("ObservedEvent")).cloned().collect();
    let order: Vec<Option<u16>> = told.iter().map(|frame| level_told(frame)).collect();
    assert_eq!(order, [Some(1), None, Some(2)], "{told:?}");
}
