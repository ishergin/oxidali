use std::sync::{Arc, Mutex};
use std::time::Duration;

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
use dali2rust_contracts::msg::{ClusterRecordKind, ClusterRecordRef};
use dali2rust_domain::registry::{ChannelPartLit, ClusterFace, ClusterPartKeys, ClusterRecordNumbers};
use dali2rust_views::http::cluster_status_state::{
    ClusterIgnoredDto, ClusterNodeDto, ClusterOwnDto, ClusterStatusHttpState,
};
use dali2rust_views::http::diagnostics_state::{DiagnosticsDto, DiagnosticsHttpState};
use dali2rust_views::http::health_state::{HealthDto, HealthHttpState};
use dali2rust_views::http::stats_state::{StatsHttpState, StatsReportDto};
use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, PublishResult};
use dali2rust_platform::dali::SnifferTap;
use dali2rust_test_support::wait_until;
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

fn addressed_runtime_frame(
    virtual_lamp_id: Option<u8>,
    short_address: Option<u8>,
    level: u8,
) -> BusFrame {
    BusFrame::event(dali2rust_contracts::bus::event_envelope(
        0,
        u64::from(level),
        0,
        Some(dali2rust_contracts::msg::Origin::Internal),
        dali2rust_contracts::msg::RuntimeStateChangedEvent {
            adapter_id: 0,
            virtual_lamp_id,
            short_address,
            state_setpoint: dali2rust_contracts::msg::LightSetpoint::from_level(level, None),
            state_observation: dali2rust_contracts::msg::RuntimeObservation::default(),
            commit_source: dali2rust_contracts::msg::RuntimeSource::Api,
            commit_dimensions: dali2rust_contracts::msg::LightSetpoint::from_level(level, None)
                .dimensions(),
                commit_holds_hcl: true,
        },
    ))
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

fn runtime_frame(level: u8) -> BusFrame {
    addressed_runtime_frame(Some(1), Some(1), level)
}

struct Harness {
    _host: BusHost,
    _worker: std::thread::JoinHandle<()>,
    publisher: dali2rust_bus::BusPublisher,
    hub: Arc<WsHub>,
    counters: Arc<WsCounters>,
    frames: Arc<Mutex<Vec<String>>>,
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
        client_id,
    }
}

#[test]
fn a_same_lamp_burst_reaches_the_client_as_its_final_state() {
    let h = spawn_harness();
    let (publisher, counters, frames) = (&h.publisher, &h.counters, &h.frames);
    h.hub
        .handle_client_text(h.client_id, r#"{"op":"subscribe","channels":["virtual_lamps"]}"#);
    wait_until(
        || {
            frames
                .lock()
                .expect("frames")
                .iter()
                .any(|f| f.contains("\"op\":\"subscribed\""))
        },
        Duration::from_secs(2),
    );

    const BURST: u8 = 5;
    for level in 1..=BURST {
        assert_eq!(
            publisher.try_publish(BusChannel::Events, runtime_frame(level)),
            PublishResult::Queued
        );
    }

    let vl_frames = |frames: &Arc<Mutex<Vec<String>>>| -> Vec<String> {
        frames
            .lock()
            .expect("frames")
            .iter()
            .filter(|f| f.contains("RuntimeStateChangedEvent"))
            .cloned()
            .collect()
    };
    wait_until(
        || {
            let delivered = vl_frames(frames).len() as u32;
            delivered + WsCounters::load(&counters.events_coalesced_total) >= u32::from(BURST)
        },
        Duration::from_secs(3),
    );

    let delivered = vl_frames(frames);
    let coalesced = WsCounters::load(&counters.events_coalesced_total);
    assert_eq!(
        delivered.len() as u32 + coalesced,
        u32::from(BURST),
        "every envelope is either delivered or superseded — never lost"
    );
    assert!(
        delivered.last().expect("at least the survivor").contains("\"level\":5"),
        "the last frame must carry the burst's final state: {delivered:?}"
    );
    assert_eq!(WsCounters::load(&counters.events_dropped_total), 0);
    assert_eq!(WsCounters::load(&counters.inbox_overflow_total), 0);
}

#[test]
fn two_keys_landing_on_one_device_row_end_on_its_final_state() {
    let h = spawn_harness();
    let (publisher, counters, frames) = (&h.publisher, &h.counters, &h.frames);
    h.hub.handle_client_text(
        h.client_id,
        r#"{"op":"subscribe","channels":["physical_devices"]}"#,
    );
    wait_until(
        || {
            frames
                .lock()
                .expect("frames")
                .iter()
                .any(|f| f.contains("\"op\":\"subscribed\""))
        },
        Duration::from_secs(2),
    );

    for frame in [
        addressed_runtime_frame(Some(1), Some(5), 10),
        addressed_runtime_frame(None, Some(5), 20),
        addressed_runtime_frame(Some(1), Some(5), 30),
    ] {
        assert_eq!(
            publisher.try_publish(BusChannel::Events, frame),
            PublishResult::Queued
        );
    }

    let pd_frames = |frames: &Arc<Mutex<Vec<String>>>| -> Vec<String> {
        frames
            .lock()
            .expect("frames")
            .iter()
            .filter(|f| f.contains("RuntimeStateChangedEvent"))
            .cloned()
            .collect()
    };
    wait_until(
        || {
            let delivered = pd_frames(frames).len() as u32;
            delivered + WsCounters::load(&counters.events_coalesced_total) >= 3
        },
        Duration::from_secs(3),
    );

    let delivered = pd_frames(frames);
    let last = delivered.last().expect("at least the survivor");
    assert!(
        last.contains("\"level\":30"),
        "the row's last write on the wire must be the last frame delivered: {delivered:?}"
    );
}

#[test]
fn a_dual_channel_subscriber_still_gets_both_views_of_the_survivor() {
    let h = spawn_harness();
    let frames = &h.frames;
    h.hub.handle_client_text(
        h.client_id,
        r#"{"op":"subscribe","channels":["virtual_lamps","physical_devices"]}"#,
    );

    assert_eq!(
        h.publisher.try_publish(BusChannel::Events, runtime_frame(9)),
        PublishResult::Queued
    );
    let has = |needle: &str| {
        let frames = Arc::clone(frames);
        let needle = needle.to_string();
        move || {
            frames
                .lock()
                .expect("frames")
                .iter()
                .any(|f| f.contains(&needle) && f.contains("RuntimeStateChangedEvent"))
        }
    };
    wait_until(has("\"channel\":\"virtual_lamps\""), Duration::from_secs(3));
    wait_until(has("\"channel\":\"physical_devices\""), Duration::from_secs(3));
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
