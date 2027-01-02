use std::sync::Arc;
use std::time::Duration;

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, PublishResult};
use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{
    IdSet, BusCommandPayload, BusEventPayload, ColorMode, Dali103InstanceAction, DaliInputEventObservedEvent,
    DaliLampPowerReadCommand, DaliLampPowerReadEvent, DaliTargetScope, DimDirection, InputEventKind, ManualConfigSource, OperationType, Origin,
    PowerState, RULE_SOURCE_CHUNK_BYTES, RuleCommitCommand, RuleEnableCommand, RuleStageCommand,
    RuntimeSource, StepKind,
};
use dali2rust_contracts::{CORRELATION_NONE, SOURCE_ID_UNSPECIFIED};
use dali2rust_domain::registry::LevelLimits;
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_platform::slice_store::SliceStore;
use dali2rust_test_support::{
    recv_event_matching, recv_matching_frame, FailingSliceWrite, HeldSliceWrite,
};
use dali2rust_rules_model::testing::StubResolver;
use dali2rust_rules_runtime::runtime::persistence::{fnv1a32, RULES_MANIFEST_KEY};
use dali2rust_rules_runtime::{spawn_rules_worker, RulesStore, RulesWorkerCounters};
use dali2rust_rules_model::action::ActionKind;

mod rules_worker_flow {
    mod announced;
    pub mod keys;
    mod night;
    pub mod knob;
    pub mod run;
}

use rules_worker_flow::keys::HeldKeys;

const EVENT_DEADLINE: Duration = Duration::from_secs(3);

struct EmptyWorld {
    started: std::time::Instant,
    skipped_ms: Arc<std::sync::atomic::AtomicU32>,
    lamps: Vec<dali2rust_rules_runtime::runtime::engine::LampState>,
    active: Arc<std::sync::atomic::AtomicBool>,
    lit_group: Arc<std::sync::atomic::AtomicBool>,
    overridden: Arc<std::sync::atomic::AtomicBool>,
    scheduled: Arc<std::sync::atomic::AtomicBool>,
    idle_second_schedule: bool,
    cluster: Option<dali2rust_rules_runtime::ClusterReader>,
    lamp_reads: Arc<std::sync::atomic::AtomicU32>,
    keys: Arc<HeldKeys>,
}

const OWN_NODE: u8 = 1;
const FAR_NODE: u8 = 2;
const CLUSTER_MARK: dali2rust_contracts::msg::ClusterBirthMark =
    dali2rust_contracts::msg::ClusterBirthMark { generation: 3, nonce: 4 };

struct KnownCluster;

impl dali2rust_rules_runtime::RulesClusterPort for KnownCluster {
    fn own_node(&self) -> u8 {
        OWN_NODE
    }

    fn refusal(&self) -> Option<dali2rust_rules_runtime::PartialReason> {
        None
    }

    fn lamp(
        &self,
        node: u8,
        _adapter: u8,
        _lamp: u8,
    ) -> dali2rust_rules_runtime::ClusterRead<Option<dali2rust_rules_runtime::ClusterLampReading>> {
        (node == FAR_NODE)
            .then_some(None)
            .ok_or(dali2rust_rules_runtime::PartialReason::ClusterNodeSilent)
    }

    fn lamp_shared(&self, _node: u8, _adapter: u8, _lamp: u8) -> Option<bool> {
        None
    }

    fn channels(
        &self,
        wanted: &[(u8, dali2rust_rules_model::ReadScope)],
        out: &mut [dali2rust_rules_runtime::ClusterRead<dali2rust_rules_runtime::ClusterChannelReading>],
    ) {
        for (slot, &(number, _)) in out.iter_mut().zip(wanted) {
            let record = dali2rust_contracts::msg::ClusterRecordRef { number, mark: CLUSTER_MARK };
            *slot = Ok(dali2rust_rules_runtime::ClusterChannelReading { record, on: None });
        }
    }

    fn scene(&self, number: u8) -> dali2rust_rules_runtime::ClusterRead<dali2rust_contracts::msg::ClusterRecordRef> {
        Ok(dali2rust_contracts::msg::ClusterRecordRef { number, mark: CLUSTER_MARK })
    }

    fn input(
        &self,
        _node: u8,
        _input: dali2rust_rules_model::InputRef,
    ) -> dali2rust_rules_runtime::ClusterRead<dali2rust_rules_runtime::ClusterInputReading> {
        Err(dali2rust_rules_runtime::PartialReason::ClusterTargetUnknown)
    }

    fn own_parts(
        &self,
        _kind: dali2rust_contracts::msg::ClusterRecordKind,
        _number: u8,
    ) -> dali2rust_rules_runtime::OwnParts {
        [None; dali2rust_rules_runtime::MAX_OWN_PARTS]
    }

    fn part_nodes(&self, _kind: dali2rust_contracts::msg::ClusterRecordKind, _number: u8) -> u8 {
        0
    }

    fn linked_groups(&self) -> dali2rust_rules_runtime::LinkedGroups {
        dali2rust_rules_runtime::LinkedGroups::default()
    }
}

fn known_cluster() -> Option<dali2rust_rules_runtime::ClusterReader> {
    Some(dali2rust_rules_runtime::ClusterReader(Arc::new(KnownCluster)))
}

const LIT_GROUP_ID: u16 = 2;

const FIXED_UNIX_MS: u64 = 1_790_000_000_000;

impl dali2rust_rules_runtime::RulesWorldPort for EmptyWorld {
    fn now_ms(&self) -> u64 {
        let skipped = u64::from(self.skipped_ms.load(std::sync::atomic::Ordering::Relaxed));
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX).saturating_add(skipped)
    }
    fn unix_ms(&self) -> u64 {
        FIXED_UNIX_MS
    }
    fn wall(&self) -> Option<dali2rust_rules_runtime::runtime::engine::WallTime> {
        None
    }
    fn sun(&self) -> Option<dali2rust_rules_runtime::runtime::engine::SunTimes> {
        None
    }
    fn controller_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Relaxed)
    }
    fn lamps(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::LampState> {
        self.lamp_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.lamps.clone()
    }
    fn groups(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::GroupState> {
        let any_on = self.lit_group.load(std::sync::atomic::Ordering::Relaxed);
        vec![dali2rust_rules_runtime::runtime::engine::GroupState {
            adapter_id: 0,
            id: LIT_GROUP_ID,
            any_on,
            all_off: !any_on,
            members: 1,
            power_known: true,
        }]
    }
    fn devices(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::DeviceState> {
        Vec::new()
    }
    fn inputs(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::InputState> {
        vec![
            input_state(OCCUPANCY_SENSOR.0, OCCUPANCY_SENSOR.1, instance_type::OCCUPANCY),
            input_state(PUSH_BUTTON.0, PUSH_BUTTON.1, instance_type::PUSH_BUTTON),
            dali2rust_rules_runtime::runtime::engine::InputState {
                counts_detents: true,
                ..input_state(KNOB.0, KNOB.1, instance_type::ABSOLUTE_INPUT)
            },
        ]
    }
    fn hcl(&self) -> Vec<dali2rust_rules_runtime::runtime::engine::HclTargetState> {
        let row = |overridden| dali2rust_rules_runtime::runtime::engine::HclTargetState {
            target: dali2rust_rules_model::LightTarget::Group(dali2rust_rules_model::GroupRef {
                adapter_id: 0,
                id: LIT_GROUP_ID,
            }),
            enabled: true,
            overridden,
        };
        if !self.scheduled.load(std::sync::atomic::Ordering::Relaxed) {
            return Vec::new();
        }
        let mut rows = vec![row(self.overridden.load(std::sync::atomic::Ordering::Relaxed))];
        if self.idle_second_schedule {
            rows.push(row(false));
        }
        rows
    }
    fn hcl_schedules(&self) -> Vec<String> {
        vec![KNOWN_SCHEDULE.to_string(), "s".repeat(SCHEDULE_ID_CAPACITY)]
    }
    fn input_instance_groups(&self, _a: u8, _s: u8, _i: u8) -> [Option<u8>; 3] {
        [None; 3]
    }
}

const KNOWN_SCHEDULE: &str = "evening";

const OCCUPANCY_SENSOR: (u8, u8) = (3, 0);
const PUSH_BUTTON: (u8, u8) = (3, 1);
const KNOB: (u8, u8) = (5, 0);

fn input_state(
    short_address: u8,
    instance_number: u8,
    instance_type: u8,
) -> dali2rust_rules_runtime::runtime::engine::InputState {
    dali2rust_rules_runtime::runtime::engine::InputState {
        adapter_id: 0,
        short_address,
        instance_number,
        instance_type: Some(instance_type),
        occupied: None,
        light: None,
        position: None,
        last_event_age_ms: None,
        counts_detents: false,
        has_push: false,
        is_absent: false,
        acts_itself: false,
    }
}

const DOC: &str = "rule \"ночь\" {\n  when at 23:00\n  do broadcast.off()\n}\n";

const EXECUTOR_OUTPUT: &[&str] = &[
    "DaliSetTargetStateCommand",
    "DaliRecallSceneCommand",
    "DaliStopFadeCommand",
    "DaliRecallLevelPresetCommand",
    "DaliDimCommand",
    "DaliStepCommand",
    "SceneApplyExecuteCommand",
    "OperationBeginCommand",
    "Dali103FeedbackDriveCommand",
    "MqttPublishCommand",
    "HclScheduleEnableCommand",
    "HclOverrideHoldCommand",
    "Dali103InstanceActionCommand",
    "Dali103KnobRecentreCommand",
    "HclOverrideResumeCommand",
    "ClusterCommandCommand",
    "DaliLampPowerReadCommand",
    "RoomLightCommand",
    "NightTurnCommand",
];

struct Harness {
    publisher: dali2rust_bus::BusPublisher,
    ev_rx: std::sync::mpsc::Receiver<BusFrame>,
    out_rx: std::sync::mpsc::Receiver<BusFrame>,
    store: Arc<RulesStore>,
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    cells: Arc<dali2rust_rules_runtime::RulesEngineCells>,
    counters: Arc<RulesWorkerCounters>,
    _host: BusHost,
    _worker: std::thread::JoinHandle<()>,
}

fn harness(label: &str) -> Harness {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store(label));
    harness_on(slices)
}

fn harness_on(slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>) -> Harness {
    harness_with_lamps(slices, Vec::new())
}

fn harness_with_lamps(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    lamps: Vec<dali2rust_rules_runtime::runtime::engine::LampState>,
) -> Harness {
    harness_with(slices, lamps, true)
}

fn harness_with(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    lamps: Vec<dali2rust_rules_runtime::runtime::engine::LampState>,
    active: bool,
) -> Harness {
    harness_full(slices, lamps, active, Arc::new(std::sync::atomic::AtomicBool::new(false)))
}

fn harness_full(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    lamps: Vec<dali2rust_rules_runtime::runtime::engine::LampState>,
    active: bool,
    lit_group: Arc<std::sync::atomic::AtomicBool>,
) -> Harness {
    harness_hcl(slices, lamps, active, lit_group, Arc::new(std::sync::atomic::AtomicBool::new(false)))
}

const EFFECT_LAMP: u16 = 6;

fn bound_lamp(id: u16) -> dali2rust_rules_runtime::runtime::engine::LampState {
    dali2rust_rules_runtime::runtime::engine::LampState {
        adapter_id: 0,
        id,
        is_on: false,
        level: None,
        cct_kelvin: None,
        last_level: None,
        bound: true,
        power_known: true,
        limits: LevelLimits::default(),
    }
}

fn harness_hcl(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    mut lamps: Vec<dali2rust_rules_runtime::runtime::engine::LampState>,
    active: bool,
    lit_group: Arc<std::sync::atomic::AtomicBool>,
    overridden: Arc<std::sync::atomic::AtomicBool>,
) -> Harness {
    if !lamps.iter().any(|lamp| lamp.id == EFFECT_LAMP) {
        lamps.push(bound_lamp(EFFECT_LAMP));
    }
    let active = Arc::new(std::sync::atomic::AtomicBool::new(active));
    let world = EmptyWorld { lamps, active, lit_group, overridden, ..empty_world() };
    world.keys.have_the_masters(&["House"]);
    harness_spawn(slices, world, Arc::new(StubResolver::permissive()))
}

fn harness_spawn(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    world: EmptyWorld,
    resolver: Arc<dyn dali2rust_rules_model::NameResolver>,
) -> Harness {
    let worker_slices: Arc<dyn SliceStore> = slices.clone();
    harness_spawn_through(slices, worker_slices, world, resolver)
}

fn harness_spawn_through(
    slices: Arc<dali2rust_bsp::slice_store_files::FileSliceStore>,
    worker_slices: Arc<dyn SliceStore>,
    world: EmptyWorld,
    resolver: Arc<dyn dali2rust_rules_model::NameResolver>,
) -> Harness {
    let (host, publisher, (worker_rx, ev_rx, out_rx, conf_rx)) = BusHost::spawn(BusConfig::default(), |reg| {
        (
            reg.subscribe_commands_and_events(
                128,
                dali2rust_rules_runtime::RULES_WORKER_HANDLED_COMMANDS,
                dali2rust_rules_runtime::RULES_WORKER_HANDLED_EVENTS,
            ),
            reg.subscribe_events(64, dali2rust_contracts::msg::EVENT_VARIANT_NAMES),
            reg.subscribe_commands(32, EXECUTOR_OUTPUT),
            reg.subscribe_confirmations(16),
        )
    });
    let (cluster, keys) = (world.cluster.clone(), world.keys.clone());
    let store = Arc::new(RulesStore::new());
    let cells = Arc::new(dali2rust_rules_runtime::RulesEngineCells::default());
    let counters = Arc::new(RulesWorkerCounters::default());
    let worker = spawn_rules_worker(
        worker_rx,
        publisher.clone(),
        BusId::default(),
        dali2rust_rules_runtime::RulesWorkerSeams {
            store: Arc::clone(&store),
            compiler: Arc::new(dali2rust_rules_lang::RulesLangV1),
            resolver,
            slices: Some(worker_slices),
            world: Arc::new(world),
            rooms: keys.clone(),
            night: Arc::clone(&keys.night) as _,
            keys,
            cluster,
            confirmations: Some(conf_rx),
            correlation: Arc::new(dali2rust_bus::CorrelationIdAllocator::new()),
        },
        Arc::clone(&counters),
        Arc::clone(&cells),
        std::sync::Arc::new(dali2rust_platform::liveness::LivenessBeat::new("test", 60_000)),
    );
    Harness {
        publisher,
        ev_rx,
        out_rx,
        store,
        slices,
        cells,
        counters,
        _host: host,
        _worker: worker,
    }
}

fn publish_document(h: &Harness, corr: u64, source: &str, base_revision: u32) {
    let bytes = source.as_bytes();
    let chunks: Vec<&[u8]> = bytes.chunks(RULE_SOURCE_CHUNK_BYTES).collect();
    for (index, chunk) in chunks.iter().enumerate() {
        let mut fixed = dali2rust_contracts::msg::FixedItems::new();
        for b in *chunk {
            fixed.push(*b).expect("chunk fits");
        }
        publish(
            h,
            corr,
            RuleStageCommand {
                chunk_index: u8::try_from(index).unwrap(),
                chunk_count: u8::try_from(chunks.len()).unwrap(),
                bytes: fixed,
            },
        );
    }
    publish(
        h,
        corr,
        RuleCommitCommand {
            chunk_count: u8::try_from(chunks.len()).unwrap(),
            total_len: u16::try_from(bytes.len()).unwrap(),
            source_hash: fnv1a32(bytes),
            base_revision,
            lang_id: 1,
        },
    );
}

fn publish<P>(h: &Harness, corr: u64, payload: P)
where
    dali2rust_contracts::msg::BusCommandPayload: From<P>,
{
    let env = command_envelope(
        SOURCE_ID_UNSPECIFIED,
        corr,
        BusId::default().0,
        Some(Origin::Api),
        payload,
    );
    assert_eq!(
        h.publisher
            .try_publish(BusChannel::Commands, BusFrame::command(env)),
        PublishResult::Queued
    );
}

fn disable_rule(h: &Harness, corr: u64, name: &str) {
    let toggle = RuleEnableCommand {
        name: dali2rust_contracts::msg::fixed_text_64(name),
        enabled: false,
    };
    publish(h, corr, toggle);
}

fn recv_signal(h: &Harness, corr: u64) -> dali2rust_contracts::msg::OperationWorkerSignalEvent {
    recv_matching_frame(&h.ev_rx, EVENT_DEADLINE, |frame| match frame {
        BusFrame::Event(ev) if ev.meta.correlation_id == corr => match &ev.payload {
            BusEventPayload::OperationWorkerSignalEvent(body) => Some(body.clone()),
            _ => None,
        },
        _ => None,
    })
}

fn recv_changed(h: &Harness, revision: u32) {
    recv_event_matching(&h.ev_rx, EVENT_DEADLINE, |payload| {
        matches!(payload, BusEventPayload::RulesChangedEvent(body) if body.revision == revision)
    });
}

fn wait_revision(store: &RulesStore, at_least: u32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while store.revision() < at_least && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
}

#[test]
fn a_staged_commit_lands_and_hydrates_byte_for_byte() {
    let h = harness("rules-commit");
    publish_document(&h, 11, DOC, 0);
    let signal = recv_signal(&h, 11);
    assert!(signal.error.is_none(), "commit must succeed: {signal:?}");
    let doc = h.store.document();
    assert_eq!(doc.source, DOC, "the operator's bytes are the canon");
    assert_eq!(doc.revision, 1);
    assert_eq!(doc.compiled.as_ref().map(|s| s.rules.len()), Some(1));

    let h2 = harness_on(h.slices.clone());
    wait_revision(&h2.store, 1);
    let doc2 = h2.store.document();
    assert_eq!(doc2.source, DOC);
    assert_eq!(doc2.revision, 1);
}

#[test]
fn a_document_that_shrinks_past_a_bank_boundary_still_hydrates() {
    let h = harness("rules-shrink");
    let long = format!("{DOC}# {}\n", "0123456789".repeat(450));
    assert!(long.len() > 4_080, "the first document must span two banks");
    publish_document(&h, 41, &long, 0);
    assert!(recv_signal(&h, 41).error.is_none());
    publish_document(&h, 42, DOC, 1);
    assert!(recv_signal(&h, 42).error.is_none());
    assert_eq!(h.store.document().source, DOC);

    let h2 = harness_on(h.slices.clone());
    wait_revision(&h2.store, 2);
    let hydrated = h2.store.document();
    assert_eq!(
        hydrated.source, DOC,
        "the shorter document must come back whole, not as a torn one"
    );
    assert_eq!(hydrated.revision, 2);
    assert_eq!(
        hydrated.compiled.as_ref().map(|s| s.rules.len()),
        Some(1),
        "and it must still compile: a rule set nobody can hydrate is lost"
    );
}

#[test]
fn a_lost_revision_race_fails_the_operation_by_name() {
    let h = harness("rules-race");
    publish_document(&h, 21, DOC, 0);
    assert!(recv_signal(&h, 21).error.is_none());
    publish_document(&h, 22, "rule \"x\" {\n  when every 5m\n  do log(\"y\")\n}\n", 0);
    let signal = recv_signal(&h, 22);
    let error = signal.error.expect("a lost race is refused, not merged");
    assert_eq!(error.message.as_str(), "rule_set_conflict");
    assert_eq!(h.store.document().source, DOC, "the standing document survives");
}

#[test]
fn an_enable_toggle_bumps_the_revision_and_survives_hydration() {
    let h = harness("rules-enable");
    publish_document(&h, 31, DOC, 0);
    assert!(recv_signal(&h, 31).error.is_none());
    disable_rule(&h, 32, "ночь");
    recv_changed(&h, 2);
    let doc = h.store.document();
    assert_eq!(doc.revision, 2);
    assert_eq!(
        doc.compiled.as_ref().and_then(|s| s.rule("ночь")).map(|r| r.enabled),
        Some(false)
    );

    let h2 = harness_on(h.slices.clone());
    wait_revision(&h2.store, 2);
    assert_eq!(
        h2.store
            .document()
            .compiled
            .as_ref()
            .and_then(|s| s.rule("ночь"))
            .map(|r| r.enabled),
        Some(false),
        "the manifest bit outlives the reboot"
    );
}

#[test]
fn a_commit_the_flash_refused_fails_and_leaves_the_standing_document_everywhere() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-store-refused"));
    let raw: Arc<dyn SliceStore> = slices.clone();
    let failing = Arc::new(FailingSliceWrite::over(raw));
    let store: Arc<dyn SliceStore> = failing.clone();
    let h = harness_spawn_through(slices.clone(), store, empty_world(), Arc::new(StubResolver::permissive()));
    publish_document(&h, 61, DOC, 0);
    assert!(recv_signal(&h, 61).error.is_none());
    failing.fail_next_write_of(RULES_MANIFEST_KEY);
    publish_document(&h, 62, "rule \"x\" {\n  when every 5m\n  do log(\"y\")\n}\n", 1);
    let error = recv_signal(&h, 62).error.expect("a commit the flash refused is not a success");
    assert_eq!(error.message.as_str(), "rule_store_failed");
    assert_eq!(h.store.document().source, DOC, "the running set stays the stored one");
    assert_eq!(h.store.revision(), 1);

    let h2 = harness_on(slices);
    wait_revision(&h2.store, 1);
    let hydrated = h2.store.document();
    assert_eq!(hydrated.source, DOC, "the next boot finds the standing document, not torn banks");
    assert_eq!(hydrated.compiled.as_ref().map(|s| s.rules.len()), Some(1));
}

#[test]
fn a_first_commit_the_flash_refused_leaves_a_clean_first_boot() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-first-refused"));
    let raw: Arc<dyn SliceStore> = slices.clone();
    let failing = Arc::new(FailingSliceWrite::over(raw));
    let store: Arc<dyn SliceStore> = failing.clone();
    let h = harness_spawn_through(slices.clone(), store, empty_world(), Arc::new(StubResolver::permissive()));
    failing.fail_next_write_of(RULES_MANIFEST_KEY);
    publish_document(&h, 81, DOC, 0);
    assert!(recv_signal(&h, 81).error.is_some());

    let h2 = harness_on(slices);
    publish_document(&h2, 82, DOC, 0);
    assert!(recv_signal(&h2, 82).error.is_none(), "the next boot starts from no document");
    assert_eq!(
        h2.counters.hydrate_failed.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "a refused first commit must not leave a manifest nobody can hydrate"
    );
}

#[test]
fn a_toggle_the_flash_refused_changes_nothing() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-toggle-refused"));
    let raw: Arc<dyn SliceStore> = slices.clone();
    let failing = Arc::new(FailingSliceWrite::over(raw));
    let store: Arc<dyn SliceStore> = failing.clone();
    let h = harness_spawn_through(slices, store, empty_world(), Arc::new(StubResolver::permissive()));
    publish_document(&h, 71, DOC, 0);
    assert!(recv_signal(&h, 71).error.is_none());
    failing.fail_next_write_of(RULES_MANIFEST_KEY);
    disable_rule(&h, 72, "ночь");
    dali2rust_test_support::await_counter_u32(&h.counters.persist_failed, |n| n > 0, Duration::from_secs(3));
    let doc = h.store.document();
    assert_eq!(doc.revision, 1, "a toggle the flash refused is not a new revision");
    assert_eq!(
        doc.compiled.as_ref().and_then(|s| s.rule("ночь")).map(|r| r.enabled),
        Some(true),
        "the running bit must match the stored one"
    );
}

const MANIFEST_HOLD: Duration = Duration::from_secs(1);

#[test]
fn an_enable_toggle_writes_only_its_manifest_and_before_it_is_announced() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-enable-held"));
    let raw: Arc<dyn SliceStore> = slices.clone();
    let held = Arc::new(HeldSliceWrite::over(raw, MANIFEST_HOLD));
    let through = |held: &Arc<HeldSliceWrite>| {
        let store: Arc<dyn SliceStore> = held.clone();
        harness_spawn_through(
            slices.clone(),
            store,
            empty_world(),
            Arc::new(StubResolver::permissive()),
        )
    };
    let h = through(&held);
    publish_document(&h, 51, DOC, 0);
    assert!(recv_signal(&h, 51).error.is_none());
    let committed = held.writes().len();
    held.hold_next_write_of(RULES_MANIFEST_KEY);
    disable_rule(&h, 52, "ночь");
    recv_changed(&h, 2);
    let h2 = through(&held);
    wait_revision(&h2.store, 2);
    assert_eq!(
        h2.store.revision(),
        2,
        "a toggle announced before its manifest is written is lost to the next boot"
    );
    assert_eq!(
        held.writes()[committed..],
        [RULES_MANIFEST_KEY],
        "a toggle leaves the rule text banks alone"
    );
}

#[test]
fn a_rule_publishes_its_effects_in_source_order_and_merges_per_target() {
    let h = harness("rules-order");
    publish_document(
        &h,
        41,
        "rule \"смесь\" {\n  when every 5m\n  do broadcast.level(50)\n     broadcast.cct(2700)\n     scene(3).recall(broadcast)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 41);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        42,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("смесь"),
            dry: false,
        },
    );

    let published: Vec<_> = std::iter::repeat_with(|| {
        dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true)
    })
    .take(2)
    .flatten()
    .collect();

    let kinds: Vec<&str> = published
        .iter()
        .map(|ce| match &ce.payload {
            dali2rust_contracts::msg::BusCommandPayload::DaliRecallSceneCommand(_) => "recall",
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_) => "setpoint",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["setpoint", "recall"],
        "the light verbs are written first and must go out first; hoisting \
         every light effect behind every other kind inverts what the lamp \
         ends at, because `DaliWorker` will not reorder two lamp-driving \
         frames and neither family supersedes the other"
    );

    let dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) =
        &published[0].payload
    else {
        panic!("first command must be the merged setpoint");
    };
    assert_eq!(ts.setpoint.level, Some(50), "the level verb must survive the merge");
    assert!(
        ts.setpoint.color.is_some(),
        "the colour verb must survive it too — two verbs on one lamp are ONE \
         command, or the later one displaces the earlier at the worker"
    );
}

#[test]
fn on_without_a_level_asks_the_gear_for_its_last_active_level() {
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-on-last-active")),
        vec![dali2rust_rules_runtime::runtime::engine::LampState {
            adapter_id: 0,
            id: 6,
            is_on: false,
            level: Some(0),
            cct_kelvin: None,
            last_level: Some(1),
            bound: true,
            power_known: true,
            limits: LevelLimits::default(),
        }],
    );
    publish_document(
        &h,
        51,
        "rule \"подсветка\" {\n  when http trigger\n  do lamp(6).on()\n}\n",
        0,
    );
    let sig = recv_signal(&h, 51);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        52,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("подсветка"),
            dry: false,
        },
    );

    let (power, level) = recv_setpoint(&h).expect("the rule must publish a setpoint");
    assert_eq!(power, dali2rust_contracts::msg::PowerState::On);
    assert_eq!(
        level, None,
        "no level means GO TO LAST ACTIVE LEVEL; a synthesized {:?} would be a \
         DAPC the operator never asked for",
        level
    );
}

fn publish_bus_event<P>(h: &Harness, corr: u64, payload: P)
where
    dali2rust_contracts::msg::BusEventPayload: From<P>,
{
    let env = dali2rust_contracts::bus::event_envelope(
        SOURCE_ID_UNSPECIFIED,
        corr,
        BusId::default().0,
        Some(Origin::Internal),
        payload,
    );
    assert_eq!(
        h.publisher
            .try_publish(BusChannel::Events, BusFrame::event(env)),
        PublishResult::Queued
    );
}

const COMMAND_WAIT: Duration = Duration::from_secs(2);

fn recv_setpoint(h: &Harness) -> Option<(dali2rust_contracts::msg::PowerState, Option<u8>)> {
    dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
        matches!(
            payload,
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_)
        )
    })
    .and_then(|ce| match ce.payload {
        dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) => {
            Some((ts.setpoint.power, ts.setpoint.level))
        }
        _ => None,
    })
}

const ROLE_RULE: &str = "rule \"роль\" {\n  when controller becomes active\n  if controller is active\n  do lamp(6).level(77)\n}\n";

fn harness_in_role(label: &str, is_active: bool) -> (Harness, Arc<std::sync::atomic::AtomicBool>) {
    let active = Arc::new(std::sync::atomic::AtomicBool::new(is_active));
    let world = EmptyWorld { lamps: vec![bound_lamp(EFFECT_LAMP)], active: Arc::clone(&active), ..empty_world() };
    let h = harness_spawn(Arc::new(dali2rust_test_support::fs::temp_slice_store(label)), world, Arc::new(StubResolver::permissive()));
    publish_document(&h, 61, ROLE_RULE, 0);
    assert!(recv_signal(&h, 61).error.is_none(), "the document must compile");
    (h, active)
}

fn the_registry_holds_the_role(application_active: bool) -> dali2rust_contracts::msg::DaliSettingsChangedEvent {
    dali2rust_contracts::msg::DaliSettingsChangedEvent {
        dt8_auto_activation_repair: false,
        dt8_rgbwaf_control_assert: false,
        application_active,
        application_active_moved_by: dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_COMMAND,
    }
}

#[test]
fn a_takeover_fires_the_controller_role_triggers_once_the_registry_holds_the_role() {
    let (h, active) = harness_in_role("rules-takeover", false);
    let taken = dali2rust_contracts::msg::RedundancyTransitionEvent {
        now_active: true,
        reason: 0,
        detected_at_ms: 1,
        completed_at_ms: 2,
        last_peer_answer_ms: 0,
        missed_probes: 3,
    };
    publish_bus_event(&h, 62, taken);
    run_rule(&h, 63, "nobody");
    recv_signal(&h, 63);
    active.store(true, std::sync::atomic::Ordering::Relaxed);
    publish_bus_event(&h, 64, the_registry_holds_the_role(true));

    let (power, level) = recv_setpoint(&h).expect("the takeover must fire the rule in the new role");
    assert_eq!((power, level), (dali2rust_contracts::msg::PowerState::On, Some(77)));
}

#[test]
fn a_role_nobody_announced_is_found_within_a_tick() {
    let (h, active) = harness_in_role("rules-role-unannounced", false);
    active.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(recv_setpoint(&h), Some((PowerState::On, Some(77))));
    assert_eq!(recv_setpoint(&h), None, "a tick in the same role fires nothing");
}

#[test]
fn the_role_that_did_not_change_fires_nothing() {
    let (h, _active) = harness_in_role("rules-role-repeat", true);
    publish_bus_event(&h, 72, the_registry_holds_the_role(true));
    assert!(recv_setpoint(&h).is_none(), "an active controller told it is active has not transitioned");
}

#[test]
fn a_group_edge_arrives_with_the_event_that_moved_it() {
    let lit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_full(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-group-edge")),
        Vec::new(),
        true,
        Arc::clone(&lit),
    );
    publish_document(
        &h,
        81,
        "rule \"подсветка\" {\n  when group(2) becomes any_on\n  do lamp(6).level(90)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 81);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish_bus_event(&h, 82, runtime_state_changed(1));
    assert!(recv_setpoint(&h).is_none(), "no transition yet");

    lit.store(true, std::sync::atomic::Ordering::Relaxed);
    let started = std::time::Instant::now();
    publish_bus_event(&h, 83, runtime_state_changed(2));

    let (_, level) = recv_setpoint(&h).expect("the group edge must fire the rule");
    assert_eq!(level, Some(90));
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "the edge came from the event, not from the next tick: {:?}",
        started.elapsed()
    );
}

#[test]
fn a_group_trigger_takes_its_baseline_when_the_rule_loads() {
    let lit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_full(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-group-baseline")),
        Vec::new(),
        true,
        Arc::clone(&lit),
    );
    publish_document(
        &h,
        84,
        "rule \"подсветка\" {\n  when group(2) becomes any_on\n  do lamp(6).level(90)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 84);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    lit.store(true, std::sync::atomic::Ordering::Relaxed);
    publish_bus_event(&h, 85, runtime_state_changed(2));

    let (_, level) = recv_setpoint(&h).expect("the first change after the load is an edge, not the baseline");
    assert_eq!(level, Some(90));
}

#[test]
fn a_group_trigger_that_returns_after_a_document_without_it_starts_from_a_new_baseline() {
    let lit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_full(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-group-rebaseline")),
        Vec::new(),
        true,
        Arc::clone(&lit),
    );
    let watching = "rule \"подсветка\" {\n  when group(2) becomes any_on\n  do lamp(6).level(90)\n}\n";
    publish_document(&h, 86, watching, 0);
    assert!(recv_signal(&h, 86).error.is_none());
    wait_revision(&h.store, 1);
    publish_document(&h, 87, "rule \"ручное\" {\n  when http trigger\n  do lamp(6).level(77)\n}\n", 1);
    assert!(recv_signal(&h, 87).error.is_none());
    wait_revision(&h.store, 2);

    lit.store(true, std::sync::atomic::Ordering::Relaxed);
    publish_document(&h, 88, watching, 2);
    assert!(recv_signal(&h, 88).error.is_none());
    assert!(recv_setpoint(&h).is_none(), "the group was lit before this load: no change after it, no edge");
}

fn runtime_state_changed(lamp_id: u8) -> dali2rust_contracts::msg::RuntimeStateChangedEvent {
    let state_setpoint = dali2rust_contracts::msg::LightSetpoint {
        power: dali2rust_contracts::msg::PowerState::On,
        level: Some(200),
        color: None,
    };
    dali2rust_contracts::msg::RuntimeStateChangedEvent {
        adapter_id: 0,
        virtual_lamps: IdSet::one(lamp_id),
        short_addresses: IdSet::one(lamp_id),
        state_setpoint: state_setpoint.clone(),
        state_observation: dali2rust_contracts::msg::RuntimeObservation::default(),
        commit_source: dali2rust_contracts::msg::RuntimeSource::Api,
        commit_dimensions: state_setpoint.dimensions(),
        commit_holds_hcl: true,
    }
}

fn scene_recalled_by(source: RuntimeSource) -> dali2rust_contracts::msg::DaliSceneRecalledEvent {
    dali2rust_contracts::msg::DaliSceneRecalledEvent { source, ..scene_recalled(3, false) }
}

#[test]
fn a_scene_a_person_recalls_is_answered_every_time_and_one_a_rule_recalled_until_the_depth() {
    let h = harness("rules-scene-origin");
    publish_document(&h, 91, "rule \"сцена\" cooldown 0ms {\n  when scene(3) recalled\n  do lamp(6).level(33)\n     scene(3).recall()\n}\n", 0);
    assert!(recv_signal(&h, 91).error.is_none());
    wait_revision(&h.store, 1);
    let answered = |source, corr| {
        publish_bus_event(&h, corr, scene_recalled_by(source));
        recv_setpoint(&h).is_some()
    };
    for turn in 0..12 {
        assert!(answered(RuntimeSource::Api, 92), "turn {turn}");
    }
    let depth = u8::try_from(dali2rust_rules_runtime::MAX_CHAIN_DEPTH).expect("a small depth");
    let told = |depth| dali2rust_contracts::rules_chain_correlation(depth, 1);
    assert!(answered(RuntimeSource::Rules, told(depth - 1)));
    assert!(!answered(RuntimeSource::Rules, told(depth)));
}

#[test]
fn a_scene_the_cluster_runs_again_is_answered_once() {
    let h = harness("rules-scene-repeat");
    publish_document(&h, 91, "rule \"сцена\" cooldown 0ms {\n  when scene(3) recalled\n  do lamp(6).level(33)\n}\n", 0);
    assert!(recv_signal(&h, 91).error.is_none());
    wait_revision(&h.store, 1);
    let recalled = |repeat| {
        let correlation = dali2rust_contracts::cluster_correlation(5, repeat);
        publish_bus_event(&h, correlation, scene_recalled_by(RuntimeSource::Cluster));
        recv_setpoint(&h).is_some()
    };
    assert_eq!([false, true, false].map(recalled), [true, false, true]);
}

fn siblings_answered(said: &str, answer: impl Fn(u8) -> String, correlation: impl Fn(u8) -> u64) -> usize {
    let h = harness(said);
    let rules: String = (0..8)
        .map(|n| format!("rule \"r{n}\" cooldown 0ms {{\n  when lamp({n}) turns on\n  do {}\n}}\n", answer(n)))
        .collect();
    publish_document(&h, 91, &rules, 0);
    assert!(recv_signal(&h, 91).error.is_none(), "{rules}");
    wait_revision(&h.store, 1);
    for (lamp, lit) in (0..8).flat_map(|lamp| [(lamp, false), (lamp, true)]) {
        publish_bus_event(&h, correlation(lamp), flipped(lamp, lit, RuntimeSource::Rules));
    }
    let light = ["DaliRecallSceneCommand", "DaliSetTargetStateCommand"];
    drain_commands(&h).iter().filter(|ce| light.contains(&ce.payload.variant_name())).count()
}

#[test]
fn eight_lamps_one_command_of_a_rule_lights_are_all_answered() {
    let scene = |n: u8| format!("scene({n}).recall()");
    let group = |n: u8| format!("group({n}).level(100)");
    let mixed = |n: u8| if n.is_multiple_of(2) { scene(n) } else { group(n) };
    let one_by_one = |lamp: u8| dali2rust_contracts::rules_chain_correlation(0, u32::from(lamp));
    let by_one_mass_command = |_| dali2rust_contracts::rules_echo_correlation(2);
    let run_by_a_request = |lamp: u8| 5_000 + u64::from(lamp);
    let answers: [&dyn Fn(u8) -> String; 3] = [&scene, &group, &mixed];
    for (kind, answer) in answers.into_iter().enumerate() {
        assert_eq!(siblings_answered("rules-siblings-one", answer, one_by_one), 8, "answer {kind}");
        assert_eq!(siblings_answered("rules-siblings-mass", answer, by_one_mass_command), 8, "answer {kind}");
        assert_eq!(siblings_answered("rules-siblings-run", answer, run_by_a_request), 8, "answer {kind}");
    }
}

fn member_flipped(lit: bool, source: RuntimeSource) -> dali2rust_contracts::msg::RuntimeStateChangedEvent {
    flipped(0, lit, source)
}

fn flipped(lamp_id: u8, lit: bool, source: RuntimeSource) -> dali2rust_contracts::msg::RuntimeStateChangedEvent {
    let state_setpoint = dali2rust_contracts::msg::LightSetpoint {
        power: dali2rust_contracts::msg::PowerState::for_level(if lit { 200 } else { 0 }),
        level: Some(if lit { 200 } else { 0 }),
        color: None,
    };
    dali2rust_contracts::msg::RuntimeStateChangedEvent { state_setpoint, commit_source: source, ..runtime_state_changed(lamp_id) }
}

#[test]
fn a_group_a_person_flips_is_answered_every_time_and_one_the_rules_flip_until_the_depth() {
    let lit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_full(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-group-origin")),
        Vec::new(),
        true,
        Arc::clone(&lit),
    );
    publish_document(
        &h,
        91,
        "rule \"горит\" cooldown 0ms {\n  when group(2) becomes any_on\n  do group(2).level(33)\n}\n\
         rule \"темно\" cooldown 0ms {\n  when group(2) becomes all_off\n  do group(2).level(44)\n}\n",
        0,
    );
    assert!(recv_signal(&h, 91).error.is_none());
    wait_revision(&h.store, 1);
    publish_bus_event(&h, 92, member_flipped(false, RuntimeSource::Api));
    let answer = |on: bool, source| {
        lit.store(on, std::sync::atomic::Ordering::Relaxed);
        publish_bus_event(&h, CORRELATION_NONE, member_flipped(on, source));
        recv_setpoint(&h).and_then(|(_, level)| level)
    };
    for turn in 0..12 {
        let on = turn % 2 == 0;
        assert_eq!(answer(on, RuntimeSource::Api), Some(if on { 33 } else { 44 }), "turn {turn}");
    }
    let depth = dali2rust_rules_runtime::MAX_CHAIN_DEPTH as usize;
    let answered = (0..depth + 1).filter(|turn| answer(turn % 2 == 0, RuntimeSource::Rules).is_some()).count();
    assert_eq!(answered, depth, "the first echo is one deep");
}

#[test]
fn a_lamp_and_the_group_it_flips_are_one_message_and_not_an_answer_to_each_other() {
    let lit = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-one-message"));
    let h = harness_full(slices, Vec::new(), true, Arc::clone(&lit));
    publish_document(
        &h,
        91,
        "rule \"лампа\" cooldown 0ms {\n  when lamp(0) turns on\n  do broadcast.level(33)\n}\n\
         rule \"группа\" cooldown 0ms {\n  when group(2) becomes any_on\n  do group(2).level(44)\n}\n",
        0,
    );
    assert!(recv_signal(&h, 91).error.is_none());
    wait_revision(&h.store, 1);
    publish_bus_event(&h, CORRELATION_NONE, member_flipped(false, RuntimeSource::Readback));
    drain_commands(&h);
    lit.store(true, std::sync::atomic::Ordering::Relaxed);
    publish_bus_event(&h, CORRELATION_NONE, member_flipped(true, RuntimeSource::Readback));
    let depths: Vec<_> =
        drain_commands(&h).iter().map(|ce| dali2rust_contracts::rules_chain_depth(ce.meta.correlation_id)).collect();
    assert_eq!(depths, [Some(0), Some(0)]);
}

#[test]
fn a_failed_activation_fires_the_rule_that_watches_it() {
    let h = harness("rules-failure");
    publish_document(
        &h,
        91,
        "rule \"падает\" {\n  when http trigger\n  do lamp(9).off()\n}\n\
         \nrule \"ловит\" {\n  when rule(\"падает\") fails\n  do lamp(6).level(55)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 91);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        92,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("падает"),
            dry: false,
        },
    );

    let (_, level) = recv_setpoint(&h).expect("the failure must fire the watching rule");
    assert_eq!(level, Some(55));
}

#[test]
fn a_rule_that_watches_its_own_failure_does_not_recurse() {
    let h = harness("rules-failure-self");
    publish_document(
        &h,
        101,
        "rule \"сам\" cooldown 0ms {\n  when http trigger\n  when rule(\"сам\") fails\n  do lamp(9).off()\n}\n",
        0,
    );
    let sig = recv_signal(&h, 101);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        102,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("сам"),
            dry: false,
        },
    );

    assert!(recv_setpoint(&h).is_none(), "an effect on a lamp the world does not know reaches no command");
    disable_rule(&h, 103, "сам");
    recv_changed(&h, 2);
    assert_eq!(
        h.counters.effects_unbound.load(std::sync::atomic::Ordering::Relaxed),
        2,
        "the run failed, its failure woke the rule once, and that failure woke nothing"
    );
}

#[test]
fn a_dry_run_reports_no_failure() {
    let h = harness("rules-failure-dry");
    publish_document(
        &h,
        111,
        "rule \"падает\" {\n  when http trigger\n  do lamp(9).off()\n}\n\
         \nrule \"ловит\" {\n  when rule(\"падает\") fails\n  do lamp(6).level(55)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 111);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        112,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("падает"),
            dry: true,
        },
    );

    assert!(
        recv_setpoint(&h).is_none(),
        "a preview of a failing rule must not run the rule that watches it"
    );
}

#[test]
fn an_override_edge_reaches_the_rule_that_watches_it() {
    let overridden = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_hcl(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-hcl-override")),
        Vec::new(),
        true,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        Arc::clone(&overridden),
    );
    publish_document(
        &h,
        121,
        "rule \"перехват\" {\n  when hcl override starts for group(2)\n  do lamp(6).level(44)\n}\n\
         \nrule \"часы\" {\n  when at 23:00\n  do log(\"тик\")\n}\n",
        0,
    );
    let sig = recv_signal(&h, 121);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    dali2rust_test_support::await_counter_u32(
        &h.cells.ticks_time_unsynced,
        |ticks| ticks >= 1,
        Duration::from_secs(3),
    );
    overridden.store(true, std::sync::atomic::Ordering::Relaxed);

    let (_, level) = recv_setpoint(&h).expect("the override edge must fire the rule");
    assert_eq!(level, Some(44));
}

const STEADY_EVENT_GAP: Duration = Duration::from_millis(100);


fn stream_events_until<T>(
    h: &Harness,
    corr: &mut u64,
    give_up_after: Duration,
    mut done_within: impl FnMut(&Harness, Duration) -> Option<T>,
) -> Option<T> {
    let deadline = std::time::Instant::now() + give_up_after;
    loop {
        publish_bus_event(h, *corr, runtime_state_changed(9));
        *corr += 1;
        if let Some(found) = done_within(h, STEADY_EVENT_GAP) {
            return Some(found);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
    }
}

#[test]
fn a_steady_event_stream_does_not_starve_the_tick() {
    let overridden = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_hcl(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-tick-busy-inbox")),
        Vec::new(),
        true,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        Arc::clone(&overridden),
    );
    publish_document(
        &h,
        131,
        "rule \"перехват\" {\n  when hcl override starts for group(2)\n  do lamp(6).level(44)\n}\n\
         \nrule \"часы\" {\n  when at 23:00\n  do log(\"тик\")\n}\n",
        0,
    );
    let sig = recv_signal(&h, 131);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);
    let mut corr = 132;

    let ticked = stream_events_until(&h, &mut corr, 3 * COMMAND_WAIT, |h, gap| {
        dali2rust_test_support::try_wait_until(
            || h.cells.ticks_time_unsynced.load(std::sync::atomic::Ordering::Relaxed) >= 1,
            gap,
        )
        .then_some(())
    });
    assert!(ticked.is_some(), "an event every {STEADY_EVENT_GAP:?} kept the worker from ever ticking");

    overridden.store(true, std::sync::atomic::Ordering::Relaxed);
    let fired = stream_events_until(&h, &mut corr, 3 * COMMAND_WAIT, |h, gap| {
        dali2rust_test_support::try_recv_command_matching(&h.out_rx, gap, |payload| {
            matches!(payload, dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_))
        })
    });
    assert!(fired.is_some(), "the override edge a tick finds must fire while events keep arriving");
}

const OVERRIDE_WATCH: Duration = Duration::from_secs(3);

const OVERRIDE_RULES: &str = "rule \"перехват\" {\n  when hcl override starts for group(2)\n  do lamp(6).level(44)\n}\n\
                              \nrule \"возврат\" {\n  when hcl override clears for group(2)\n  do lamp(6).level(10)\n}\n\
                              \nrule \"часы\" {\n  when at 23:00\n  do log(\"тик\")\n}\n";

#[test]
fn a_target_two_schedules_drive_fires_its_override_edge_once() {
    let overridden = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let h = harness_spawn(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-hcl-two-schedules")),
        EmptyWorld {
            lamps: vec![bound_lamp(EFFECT_LAMP)],
            overridden: Arc::clone(&overridden),
            idle_second_schedule: true,
            ..empty_world()
        },
        Arc::new(StubResolver::permissive()),
    );
    publish_document(&h, 141, OVERRIDE_RULES, 0);
    let sig = recv_signal(&h, 141);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);
    dali2rust_test_support::await_counter_u32(
        &h.cells.ticks_time_unsynced,
        |ticks| ticks >= 1,
        Duration::from_secs(3),
    );

    overridden.store(true, std::sync::atomic::Ordering::Relaxed);
    let deadline = std::time::Instant::now() + OVERRIDE_WATCH;
    let mut levels = Vec::new();
    while std::time::Instant::now() < deadline {
        if let Some((_, level)) = dali2rust_test_support::try_recv_command_matching(
            &h.out_rx,
            deadline.saturating_duration_since(std::time::Instant::now()),
            |payload| matches!(payload, dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_)),
        )
        .and_then(|ce| match ce.payload {
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) => {
                Some((ts.setpoint.power, ts.setpoint.level))
            }
            _ => None,
        }) {
            levels.push(level);
        }
    }
    assert_eq!(
        levels,
        vec![Some(44)],
        "one schedule overridden and one idle is one override, not an edge on every tick"
    );
}

#[test]
fn an_override_whose_schedule_is_gone_is_cleared() {
    let world = EmptyWorld { lamps: vec![bound_lamp(EFFECT_LAMP)], ..empty_world() };
    let (overridden, scheduled) = (Arc::clone(&world.overridden), Arc::clone(&world.scheduled));
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-hcl-schedule-gone"));
    let h = harness_spawn(slices, world, Arc::new(StubResolver::permissive()));
    publish_document(&h, 151, OVERRIDE_RULES, 0);
    assert!(recv_signal(&h, 151).error.is_none());
    let ticked = |ticks| ticks >= 1;
    dali2rust_test_support::await_counter_u32(&h.cells.ticks_time_unsynced, ticked, Duration::from_secs(3));

    overridden.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(recv_setpoint(&h).map(|(_, level)| level), Some(Some(44)));
    scheduled.store(false, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(recv_setpoint(&h).map(|(_, level)| level), Some(Some(10)), "no schedule holds the group back any more");
    overridden.store(false, std::sync::atomic::Ordering::Relaxed);
    scheduled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(recv_setpoint(&h), None, "a new schedule was never overridden, so nothing is cleared again");
}

#[test]
fn a_manual_configuration_event_fires_the_rule_of_each_address_it_names() {
    let h = harness("rules-manual-config");
    publish_document(
        &h,
        131,
        "rule \"локально\" {\n  when input device(dev=3) manual config changed\n  do lamp(6).level(33)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 131);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish_bus_event(&h, 132, manual_config_read(false));
    publish_bus_event(&h, 133, manual_config_read(true));
    let elsewhere = ManualConfigSource::Device { variable_bit: 1 };
    publish_bus_event(&h, 134, manual_config(Some(4), elsewhere));
    publish_bus_event(
        &h,
        135,
        manual_config(Some(9), ManualConfigSource::ShortAddress { previous: Some(3) }),
    );
    let (_, level) = recv_setpoint(&h).expect("the address the device left must fire its rule");
    assert_eq!(level, Some(33));
    assert!(
        recv_setpoint(&h).is_none(),
        "a scan reading the flag and another device's event fire nothing"
    );

    let changed = ManualConfigSource::Instance103 { instance_type: 1, variable_bit: 3 };
    publish_bus_event(&h, 136, manual_config(Some(3), changed));
    let (_, level) = recv_setpoint(&h).expect("the device's own event must fire its rule");
    assert_eq!(level, Some(33));
}

fn manual_config(
    short_address: Option<u8>,
    source: ManualConfigSource,
) -> dali2rust_contracts::msg::DaliInputManualConfigEvent {
    dali2rust_contracts::msg::DaliInputManualConfigEvent {
        registry_adapter_id: 0,
        short_address,
        source,
        observed_at_ms: 1,
        observed_at_mono_ms: 1,
    }
}

fn manual_config_read(manual: bool) -> dali2rust_contracts::msg::Dali103ManualConfigReadEvent {
    dali2rust_contracts::msg::Dali103ManualConfigReadEvent {
        registry_adapter_id: 0,
        short_address: 3,
        instance_number: Some(0),
        part_103: Some(u8::from(manual)),
        part_3xx: Some(0),
        feature: None,
        written: 0,
    }
}

fn scene_recalled(scene_id: u8, failed: bool) -> dali2rust_contracts::msg::DaliSceneRecalledEvent {
    dali2rust_contracts::msg::DaliSceneRecalledEvent {
        registry_adapter_id: 0,
        scope: dali2rust_contracts::msg::DaliTargetScope::Broadcast,
        short_address: 0,
        group_id: 0,
        scene_id,
        error: failed.then(|| {
            dali2rust_contracts::msg::CompactErrorPayload::new(
                dali2rust_contracts::msg::ErrorCode::ExecutionFailed,
                "execution_failed",
            )
        }),
        recalled_at_mono_ms: 0,
        source: dali2rust_contracts::msg::RuntimeSource::Api,
        hold_hcl: true,
        virtual_lamp_id: None,
    }
}

const SCENE_RULES_DOC: &str = "rule \"три\" cooldown 0ms {\n  when scene(3) recalled\n  do lamp(6).level(33)\n}\n\
rule \"четыре\" cooldown 0ms {\n  when scene(4) recalled\n  do lamp(6).level(44)\n}\n";

#[test]
fn a_recall_that_failed_wakes_no_scene_rule() {
    let h = harness("rules-scene-recall-failed");
    publish_document(&h, 141, SCENE_RULES_DOC, 0);
    let sig = recv_signal(&h, 141);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish_bus_event(&h, 142, scene_recalled(3, true));
    publish_bus_event(&h, 143, scene_recalled(4, false));
    let (_, level) = recv_setpoint(&h).expect("the recall that happened must fire its rule");
    assert_eq!(
        level,
        Some(44),
        "the failed recall of scene 3 reached the funnel first; had it woken its rule, 33 would lead"
    );

    publish_bus_event(&h, 144, scene_recalled(3, false));
    let (_, level) = recv_setpoint(&h).expect("a recall of scene 3 that happened fires its rule");
    assert_eq!(level, Some(33));
}


#[test]
fn stop_fade_publishes_its_own_command_for_a_group() {
    let h = harness("rules-stop-fade-group");
    publish_document(
        &h,
        1,
        "rule \"стоп\" {\n  when http trigger\n  do group(2).stop_fade()\n}\n",
        0,
    );
    let sig = recv_signal(&h, 1);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        2,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("стоп"),
            dry: false,
        },
    );

    let published = dali2rust_test_support::try_recv_command_matching(
        &h.out_rx,
        COMMAND_WAIT,
        |payload| {
            matches!(
                payload,
                dali2rust_contracts::msg::BusCommandPayload::DaliStopFadeCommand(_)
            )
        },
    )
    .expect("a group stop_fade must reach the bus");
    let dali2rust_contracts::msg::BusCommandPayload::DaliStopFadeCommand(cmd) = published.payload
    else {
        unreachable!("filtered above")
    };
    assert_eq!(cmd.scope, dali2rust_contracts::msg::DaliTargetScope::Group);
    assert_eq!(cmd.group_id, 2);
}

#[test]
fn a_recall_publishes_its_own_command_and_carries_the_rule_s_hold() {
    let h = harness("rules-recall-min-group");
    publish_document(
        &h,
        1,
        "rule \"минимум\" hold_hcl false {\n  when http trigger\n  do group(2).level(90)\n     group(2).recall_min()\n}\n",
        0,
    );
    let sig = recv_signal(&h, 1);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(
        &h,
        2,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("минимум"),
            dry: false,
        },
    );

    let published = dali2rust_test_support::try_recv_command_matching(
        &h.out_rx,
        COMMAND_WAIT,
        |payload| {
            matches!(
                payload,
                dali2rust_contracts::msg::BusCommandPayload::DaliRecallLevelPresetCommand(_)
            )
        },
    )
    .expect("a group recall_min must reach the bus");
    let dali2rust_contracts::msg::BusCommandPayload::DaliRecallLevelPresetCommand(cmd) = published.payload
    else {
        unreachable!("filtered above")
    };
    assert_eq!(cmd.scope, dali2rust_contracts::msg::DaliTargetScope::Group);
    assert_eq!(cmd.group_id, 2);
    assert_eq!(cmd.preset, dali2rust_contracts::msg::LevelPreset::MinLevel);
    assert!(!cmd.hold_hcl, "the rule said hold_hcl false, and the recall says so too");
}

fn published_dims(h: &Harness, count: usize) -> Vec<dali2rust_contracts::msg::DaliDimCommand> {
    (0..count)
        .map(|_| {
            let published = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
                matches!(payload, dali2rust_contracts::msg::BusCommandPayload::DaliDimCommand(_))
            })
            .expect("each dim verb must reach the bus as its own command");
            let dali2rust_contracts::msg::BusCommandPayload::DaliDimCommand(cmd) = published.payload else {
                unreachable!("filtered above")
            };
            cmd
        })
        .collect()
}

#[test]
fn a_dim_publishes_one_command_per_verb_on_its_scope_and_carries_the_rule_s_hold() {
    let h = harness("rules-dim-scopes");
    publish_document(
        &h,
        1,
        "rule \"вниз\" hold_hcl false {\n  when http trigger\n  do group(2).dim_down()\n     broadcast.dim_up()\n}\n",
        0,
    );
    let sig = recv_signal(&h, 1);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(&h, 2, dali2rust_contracts::msg::RuleRunCommand { name: dali2rust_contracts::msg::fixed_text_64("вниз"), dry: false });

    let dims = published_dims(&h, 2);
    let shape: Vec<_> = dims.iter().map(|cmd| (cmd.scope, cmd.group_id, cmd.direction)).collect();
    assert_eq!(
        shape,
        vec![(DaliTargetScope::Group, 2, DimDirection::Down), (DaliTargetScope::Broadcast, 0, DimDirection::Up)],
        "two verbs, two frames, in the order the rule wrote them"
    );
    assert!(dims.iter().all(|cmd| !cmd.hold_hcl), "the rule said hold_hcl false, and each dim says so too");
}

#[test]
fn the_old_dim_hold_spelling_dims_by_its_sign() {
    let h = harness("rules-dim-hold-sign");
    publish_document(
        &h,
        1,
        "rule \"старое\" {\n  when http trigger\n  do group(4).dim_hold(-60)\n     group(4).dim_hold(+5)\n}\n",
        0,
    );
    let sig = recv_signal(&h, 1);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish(&h, 2, dali2rust_contracts::msg::RuleRunCommand { name: dali2rust_contracts::msg::fixed_text_64("старое"), dry: false });

    let dims = published_dims(&h, 2);
    assert_eq!(
        dims.iter().map(|cmd| (cmd.scope, cmd.group_id, cmd.direction, cmd.hold_hcl)).collect::<Vec<_>>(),
        vec![(DaliTargetScope::Group, 4, DimDirection::Down, true), (DaliTargetScope::Group, 4, DimDirection::Up, true)]
    );
}

#[test]
fn a_step_publishes_its_own_kind_on_its_scope_and_carries_the_rule_s_hold() {
    let h = harness("rules-steps");
    publish_document(
        &h,
        1,
        "rule \"шаги\" hold_hcl false {\n  when http trigger\n  do group(2).step_up()\n     group(2).step_down()\n     \
         group(2).on_and_step_up()\n     broadcast.step_down_and_off()\n}\n",
        0,
    );
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    publish(&h, 2, dali2rust_contracts::msg::RuleRunCommand { name: dali2rust_contracts::msg::fixed_text_64("шаги"), dry: false });

    let mut published = Vec::new();
    while published.len() < 4 {
        let step = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
            matches!(payload, BusCommandPayload::DaliStepCommand(_))
        });
        let BusCommandPayload::DaliStepCommand(cmd) = step.expect("a step must reach the bus").payload else {
            unreachable!("filtered above")
        };
        published.push((cmd.scope, cmd.group_id, cmd.step, cmd.hold_hcl));
    }
    let group = DaliTargetScope::Group;
    let expected = [
        (group, 2, StepKind::Up, false),
        (group, 2, StepKind::Down, false),
        (group, 2, StepKind::OnAndUp, false),
        (DaliTargetScope::Broadcast, 0, StepKind::DownAndOff, false),
    ];
    assert_eq!(published, expected);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Landing {
    Bus(&'static str),
    Counted(&'static str),
    NoEffect,
}

const LANDINGS: &[(&str, &str, Landing)] = &[
    ("light_on", "broadcast.on()", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_off", "broadcast.off()", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_toggle", "broadcast.toggle()", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_level", "broadcast.level(100)", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_dim", "lamp(0).dim(+10)", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_dim_hold", "broadcast.dim_up()", Landing::Bus("DaliDimCommand")),
    ("light_cct", "broadcast.cct(3000)", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_xy", "broadcast.xy(0.3128, 0.3290)", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_rgb", "broadcast.rgb(254, 0, 0)", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_last_active", "broadcast.last_active()", Landing::Bus("DaliSetTargetStateCommand")),
    ("light_stop_fade", "broadcast.stop_fade()", Landing::Bus("DaliStopFadeCommand")),
    ("light_recall_max", "broadcast.recall_max()", Landing::Bus("DaliRecallLevelPresetCommand")),
    ("light_recall_min", "broadcast.recall_min()", Landing::Bus("DaliRecallLevelPresetCommand")),
    ("light_step_up", "broadcast.step_up()", Landing::Bus("DaliStepCommand")),
    ("light_step_down", "broadcast.step_down()", Landing::Bus("DaliStepCommand")),
    ("light_on_and_step_up", "broadcast.on_and_step_up()", Landing::Bus("DaliStepCommand")),
    ("light_step_down_and_off", "broadcast.step_down_and_off()", Landing::Bus("DaliStepCommand")),
    ("light_dim_alternate", "broadcast.dim_alternate()", Landing::Bus("DaliDimCommand")),
    ("scene_recall", "scene(3).recall(broadcast)", Landing::Bus("DaliRecallSceneCommand")),
    ("scene_apply", "scene(3).apply()", Landing::Bus("SceneApplyExecuteCommand")),
    ("scene_cycle", "scene.cycle(1, 3, 7)", Landing::Bus("DaliRecallSceneCommand")),
    ("hcl_resume", "hcl.resume(broadcast)", Landing::Bus("HclOverrideResumeCommand")),
    ("hcl_hold", "hcl.hold(broadcast)", Landing::Bus("HclOverrideHoldCommand")),
    ("hcl_enable", "hcl.enable(\"evening\")", Landing::Bus("HclScheduleEnableCommand")),
    ("hcl_disable", "hcl.disable(\"evening\")", Landing::Bus("HclScheduleEnableCommand")),
    ("input_feedback_on", "input(3,0).feedback.on()", Landing::Bus("Dali103FeedbackDriveCommand")),
    ("input_feedback_off", "input(3,0).feedback.off()", Landing::Bus("Dali103FeedbackDriveCommand")),
    ("panel_select", "panel_select(group=4, selected=1)", Landing::Bus("Dali103FeedbackDriveCommand")),
    ("input_cancel_hold", "input(3,0).cancel_hold()", Landing::Bus("Dali103InstanceActionCommand")),
    ("input_catch_movement", "input(3,0).catch_movement()", Landing::Bus("Dali103InstanceActionCommand")),
    ("wait", "wait 1s", Landing::NoEffect),
    ("after", "after 1m do { log(\"x\") }", Landing::NoEffect),
    ("timer_start", "timer(\"t\").start(1m)", Landing::NoEffect),
    ("timer_restart", "timer(\"t\").restart(1m)", Landing::NoEffect),
    ("timer_cancel", "timer(\"t\").cancel()", Landing::NoEffect),
    ("call", "call(\"блок\")", Landing::NoEffect),
    ("repeat", "repeat 2 { log(\"x\") }", Landing::NoEffect),
    ("conditional", "if var(\"режим\") == \"ночь\" { log(\"x\") }", Landing::NoEffect),
    ("var_set", "var(\"режим\").set(\"ночь\")", Landing::NoEffect),
    ("var_add", "var(\"счётчик\").add(1)", Landing::NoEffect),
    ("rule_enable", "rule(\"другое\").enable()", Landing::NoEffect),
    ("rule_disable", "rule(\"другое\").disable()", Landing::NoEffect),
    ("mqtt_publish", "mqtt.publish(\"t\", \"p\")", Landing::Bus("MqttPublishCommand")),
    ("log", "log(\"x\")", Landing::Counted("log_lines")),
    ("stat_count", "stat(\"имя\").count()", Landing::NoEffect),
    ("cluster_scene_recall", "cluster.scene(1).recall()", Landing::Bus("ClusterCommandCommand")),
    ("room_light", "room(1).toggle()", Landing::Bus("RoomLightCommand")),
    ("master_switch", "master(1).toggle()", Landing::Bus("RoomLightCommand")),
    ("night_turn", "night.start()", Landing::Bus("NightTurnCommand")),
];

#[test]
fn every_action_kind_declares_where_it_lands() {
    let declared: std::collections::BTreeSet<&str> =
        LANDINGS.iter().map(|(kind, _, _)| *kind).collect();
    assert_eq!(
        declared.len(),
        LANDINGS.len(),
        "a kind is declared twice in LANDINGS"
    );
    let known: std::collections::BTreeSet<&str> =
        ActionKind::ALL.into_iter().map(ActionKind::name).collect();
    assert_eq!(
        declared, known,
        "LANDINGS and ActionKind::ALL disagree — a verb with no landing, or a \
         landing for a verb that no longer exists"
    );
}

fn landing_document(snippet: &str) -> String {
    format!(
        "def \"блок\" {{\n  log(\"b\")\n}}\n\
         rule \"другое\" {{\n  when http trigger\n  do log(\"o\")\n}}\n\
         rule \"под тестом\" {{\n  when http trigger\n  do {snippet}\n}}\n"
    )
}

fn landing_lamp(level: Option<u8>) -> dali2rust_rules_runtime::runtime::engine::LampState {
    dali2rust_rules_runtime::runtime::engine::LampState {
        adapter_id: 0,
        id: 0,
        is_on: true,
        level,
        cct_kelvin: Some(3000),
        last_level: level,
        bound: true,
        power_known: true,
        limits: LevelLimits::default(),
    }
}

fn run_landing(kind: &str, snippet: &str) -> (Vec<String>, Arc<RulesWorkerCounters>) {
    run_landing_on(kind, snippet, landing_lamp(Some(120)))
}

fn run_landing_on(
    kind: &str,
    snippet: &str,
    lamp: dali2rust_rules_runtime::runtime::engine::LampState,
) -> (Vec<String>, Arc<RulesWorkerCounters>) {
    let lamps = vec![lamp];
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store(&format!(
            "landing-{kind}"
        ))),
        lamps,
    );
    publish_document(&h, 1, &landing_document(snippet), 0);
    let sig = recv_signal(&h, 1);
    assert!(
        sig.error.is_none(),
        "{kind}: the document must compile — {snippet:?} — {sig:?}"
    );
    wait_revision(&h.store, 1);

    publish(
        &h,
        2,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("под тестом"),
            dry: false,
        },
    );

    let mut seen = Vec::new();
    while let Some(ce) =
        dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true)
    {
        seen.push(ce.payload.variant_name().to_string());
    }
    (seen, Arc::clone(&h.counters))
}

#[test]
fn every_bus_landing_reaches_the_bus_as_declared() {
    for (kind, snippet, landing) in LANDINGS {
        let Landing::Bus(expected) = landing else {
            continue;
        };
        let (seen, _) = run_landing(kind, snippet);
        assert!(
            seen.iter().any(|name| name == expected),
            "{kind}: `{snippet}` was declared to land on {expected} and put \
             {seen:?} on the bus"
        );
    }
}

#[test]
fn a_cluster_action_leaves_as_a_rules_command_carrying_its_depth_and_is_counted() {
    let every_cluster_action = "cluster.lamp(2, 6).on()\n     cluster.channel(3).dim_up()\n     \
        cluster.scene(1).recall(cluster.channel(3))\n     log(\"local\")";
    let (seen, counters) = run_landing("cluster-targets", every_cluster_action);
    assert_eq!(seen, ["ClusterCommandCommand"; 3], "{seen:?}");
    assert_eq!(landing_counter(&counters, "cluster_commands_published"), 3);
    assert_eq!(landing_counter(&counters, "log_lines"), 1, "the local action beside them ran");
}

#[test]
fn the_own_node_number_drives_the_local_lamp_and_sends_no_cluster_command() {
    let (seen, counters) = run_landing("cluster-own", "cluster.lamp(1, 0).off()");
    assert_eq!(seen, ["DaliSetTargetStateCommand"], "{seen:?}");
    assert_eq!(landing_counter(&counters, "cluster_commands_published"), 0);
}

const CLUSTER_RULES_DOC: &str = "rule \"answer\" cooldown 0ms {\n  when cluster.scene(1) recalled\n  \
    do lamp(6).off()\n     cluster.channel(3).off()\n}\n";

fn rules_hint(depth: u8) -> dali2rust_contracts::msg::ClusterCommandHintEvent {
    dali2rust_contracts::msg::ClusterCommandHintEvent {
        node: FAR_NODE,
        outgoing: false,
        source: dali2rust_contracts::msg::ClusterSourceClass::Rules,
        chain_depth: depth,
        target: dali2rust_contracts::msg::ClusterHintTarget::Scene { scene: 1, channel: None },
    }
}

#[test]
fn a_received_rules_depth_tags_every_command_the_answering_rule_publishes() {
    let h = harness("cluster-depth");
    publish_document(&h, 1, CLUSTER_RULES_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    publish_bus_event(&h, 0, rules_hint(2));
    let published = drain_commands(&h);
    let depths: Vec<(String, Option<u8>)> = published
        .iter()
        .map(|ce| (ce.payload.variant_name().to_owned(), dali2rust_contracts::rules_chain_depth(ce.meta.correlation_id)))
        .collect();
    assert_eq!(
        depths,
        [("DaliSetTargetStateCommand".to_owned(), Some(3)), ("ClusterCommandCommand".to_owned(), Some(3))]
    );
    let Some(BusCommandPayload::ClusterCommandCommand(sent)) = published.last().map(|ce| &ce.payload) else {
        panic!("{published:?}");
    };
    assert_eq!((sent.source, sent.chain_depth), (dali2rust_contracts::msg::ClusterSourceClass::Rules, 3));
}

#[test]
fn a_cluster_refusal_that_arrives_later_reaches_the_rule_status_and_the_feed() {
    let h = harness("cluster-late");
    publish_document(&h, 1, &landing_document("cluster.channel(3).on()"), 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    publish(&h, 2, dali2rust_contracts::msg::RuleRunCommand { name: dali2rust_contracts::msg::fixed_text_64("под тестом"), dry: false });
    let sent = drain_commands(&h);
    let [command] = sent.as_slice() else { panic!("{sent:?}") };
    let refusal = dali2rust_contracts::bus::build_confirmation_envelope_with_product_error(
        command.meta.correlation_id,
        dali2rust_contracts::msg::DeliveryStatus::ExecutionFailed,
        0,
        SOURCE_ID_UNSPECIFIED,
        Some((dali2rust_contracts::msg::ErrorCode::Conflict, dali2rust_contracts::msg::CLUSTER_BUSY)),
    );
    assert_eq!(h.publisher.try_publish(BusChannel::Confirmations, BusFrame::confirmation(refusal)), PublishResult::Queued);
    let busy = dali2rust_contracts::msg::RulesPartialCause::ClusterBusy.code();
    let deadline = std::time::Instant::now() + COMMAND_WAIT;
    let feed = std::iter::from_fn(|| h.ev_rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).ok())
        .find_map(|frame| match frame {
            BusFrame::Event(ev) => match &ev.payload {
                BusEventPayload::RulesActivationEvent(activation) if activation.partial == busy => Some(activation.clone()),
                _ => None,
            },
            _ => None,
        });
    assert!(feed.is_some(), "the refusal reached the feed");
    let rows = h.store.rule_runtime();
    let row = rows.iter().find(|row| row.name == "под тестом").expect("a runtime row");
    assert_eq!((row.fire_count, row.last_error), (1, Some(dali2rust_contracts::msg::CLUSTER_BUSY)));
    assert_eq!(row.last_outcome, dali2rust_rules_runtime::RuleOutcome::Refused, "its only action was refused");
}

fn drain_commands(h: &Harness) -> Vec<dali2rust_contracts::msg::CommandEnvelope> {
    std::iter::from_fn(|| {
        dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true)
    })
    .collect()
}

fn opened_scene_apply(published: &[dali2rust_contracts::msg::CommandEnvelope]) -> (u64, String) {
    let [begin, execute] = published else {
        panic!("a scene apply is one begin and one execute, got {published:?}");
    };
    let BusCommandPayload::OperationBeginCommand(opened) = &begin.payload else {
        panic!("the operation must be opened before the run is asked for: {published:?}");
    };
    let BusCommandPayload::SceneApplyExecuteCommand(run) = &execute.payload else {
        panic!("the execute must follow the begin: {published:?}");
    };
    assert_eq!(opened.operation_type, OperationType::SceneApply);
    assert_eq!(opened.operation_key.as_str(), run.operation_key.as_str());
    assert_eq!(run.scene_id, 3);
    assert!(
        run.operation_key.as_str().starts_with("scn-apply-0-3-"),
        "the HTTP scene apply's 409 gate finds a running apply by this key prefix"
    );
    assert_eq!(
        begin.meta.correlation_id, execute.meta.correlation_id,
        "the orchestrator's terminal signal closes the operation the begin opened"
    );
    (execute.meta.correlation_id, run.operation_key.as_str().to_string())
}

#[test]
fn a_rule_scene_apply_opens_its_own_operation_before_the_run() {
    let h = landing_run("scene-apply-opens", &landing_document("scene(3).apply()"));
    let (first_workflow, first_key) = opened_scene_apply(&drain_commands(&h));
    run_rule(&h, 3, "под тестом");
    let (second_workflow, second_key) = opened_scene_apply(&drain_commands(&h));
    assert_ne!(first_workflow, second_workflow, "two firings share one tracker row");
    assert_ne!(first_key, second_key, "two firings share one operation key");
}

fn landing_counter(counters: &RulesWorkerCounters, name: &str) -> u32 {
    match name {
        "log_lines" => counters.log_lines.load(std::sync::atomic::Ordering::Relaxed),
        "cluster_commands_published" => counters.cluster_commands_published.load(std::sync::atomic::Ordering::Relaxed),
        other => panic!("LANDINGS names a counter this test cannot read: {other}"),
    }
}

#[test]
fn every_counted_landing_moves_its_counter() {
    for (kind, snippet, landing) in LANDINGS {
        let Landing::Counted(counter) = landing else {
            continue;
        };
        let (seen, counters) = run_landing(kind, snippet);
        assert!(seen.is_empty(), "{kind}: published {seen:?}");
        assert!(
            landing_counter(&counters, counter) > 0,
            "{kind}: `{counter}` did not move"
        );
    }
}

fn landing_setpoint(kind: &str, snippet: &str) -> dali2rust_contracts::msg::LightSetpoint {
    landing_command(kind, &landing_document(snippet)).setpoint
}

fn landing_command(kind: &str, document: &str) -> dali2rust_contracts::msg::DaliSetTargetStateCommand {
    let h = landing_run(kind, document);
    next_setpoint_command(&h).unwrap_or_else(|| panic!("{kind}: {document:?} published no setpoint"))
}

fn landing_run(kind: &str, document: &str) -> Harness {
    let lamps = vec![landing_lamp(Some(120))];
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store(&format!(
            "argument-{kind}"
        ))),
        lamps,
    );
    publish_document(&h, 1, document, 0);
    let sig = recv_signal(&h, 1);
    assert!(sig.error.is_none(), "{kind}: {document:?} — {sig:?}");
    wait_revision(&h.store, 1);
    run_rule(&h, 2, "под тестом");
    h
}

fn next_setpoint_command(h: &Harness) -> Option<dali2rust_contracts::msg::DaliSetTargetStateCommand> {
    let ce = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
        matches!(
            payload,
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(_)
        )
    })?;
    match ce.payload {
        dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) => Some(ts),
        _ => unreachable!("filtered above"),
    }
}

#[test]
fn every_light_argument_reaches_the_setpoint() {
    let sp = landing_setpoint("level-absolute", "lamp(0).on(level=200)");
    assert_eq!((sp.power, sp.level), (PowerState::On, Some(200)));

    let sp = landing_setpoint("level-relative", "lamp(0).level(+10)");
    assert_eq!(sp.level, Some(130), "a relative step must apply to the stored level");

    let sp = landing_setpoint("level-saturating", "lamp(0).level(+200)");
    assert_eq!(sp.level, Some(254), "a relative step saturates, it does not wrap");

    let sp = landing_setpoint("cct-absolute", "lamp(0).cct(2700)");
    let color = sp.color.expect("a cct verb states a colour");
    assert_eq!(color.mode, ColorMode::Cct);
    assert_eq!(color.color_temperature_kelvin, 2700);
    assert_eq!(
        sp.power,
        PowerState::Unknown,
        "a colour verb must not touch power — a slider cannot light a dark lamp"
    );

    let sp = landing_setpoint("cct-relative", "lamp(0).cct(+200)");
    let color = sp.color.expect("a cct verb states a colour");
    assert_eq!(color.color_temperature_kelvin, 3200);

    let sp = landing_setpoint("rgb", "lamp(0).rgb(254, 0, 12)");
    let color = sp.color.expect("an rgb verb states a colour");
    assert_eq!(color.mode, ColorMode::Rgb);
    assert_eq!((color.r, color.g, color.b), (254, 0, 12));

    let sp = landing_setpoint("xy", "lamp(0).xy(0.3128, 0.3290)");
    let color = sp.color.expect("an xy verb states a colour");
    assert_eq!(color.mode, ColorMode::Xy);
    assert_eq!((color.x, color.y), (20_499, 21_561), "in the units of the wire, as REST states them");

    let sp = landing_setpoint("xy-ends", "lamp(0).xy(1, 0)");
    let color = sp.color.expect("an xy verb states a colour");
    assert_eq!((color.x, color.y), (65_534, 0), "a whole one is not the MASK of IEC 62386-209");
}

#[test]
fn a_scene_recall_on_a_lamp_is_one_recall_scoped_to_that_lamp() {
    let h = harness("landing-scene-recall-lamp");
    publish_document(&h, 1, &landing_document("scene(3).recall(lamp(6))"), 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    run_rule(&h, 2, "под тестом");

    let ce = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
        matches!(payload, dali2rust_contracts::msg::BusCommandPayload::DaliRecallSceneCommand(_))
    })
    .expect("a lamp recall must reach the bus");
    let dali2rust_contracts::msg::BusCommandPayload::DaliRecallSceneCommand(cmd) = ce.payload else {
        unreachable!("filtered above")
    };
    assert_eq!(
        (cmd.scope, cmd.virtual_lamp_id, cmd.scene_id),
        (dali2rust_contracts::msg::DaliTargetScope::VirtualLamp, 6, 3),
        "the DALI worker resolves the lamp to its short address, as it does for target-state"
    );
}

#[test]
fn a_dim_from_an_unknown_level_is_skipped_and_counted() {
    let (seen, counters) = run_landing_on("dim-unknown", "lamp(0).dim(+10)", landing_lamp(None));
    let skipped = || counters.effects_skipped_dark.load(std::sync::atomic::Ordering::Relaxed);
    dali2rust_test_support::wait_until(|| skipped() >= 1, COMMAND_WAIT);
    assert_eq!(skipped(), 1);
    assert!(seen.is_empty(), "a step from an unknown level has no base to step from: {seen:?}");
}

#[test]
fn relative_steps_of_one_activation_count_from_its_snapshot_and_not_from_each_other() {
    let dark = dali2rust_rules_runtime::runtime::engine::LampState { is_on: false, ..landing_lamp(Some(0)) };
    let lit = || landing_lamp(Some(120));
    for (kind, snippet, lamp, stated, skipped) in [
        ("dim", "repeat 3 { lamp(0).dim(+10) }", lit(), (PowerState::On, Some(130), None), 0),
        ("level", "lamp(0).level(+10)\n     lamp(0).level(-20)", lit(), (PowerState::On, Some(100), None), 0),
        ("cct", "repeat 2 { lamp(0).cct(+200) }", lit(), (PowerState::Unknown, None, Some(3200)), 0),
        ("on-then-dim", "lamp(0).on(level=100)\n     lamp(0).dim(+10)", dark, (PowerState::On, Some(100), None), 1),
    ] {
        let h = harness_with_lamps(Arc::new(dali2rust_test_support::fs::temp_slice_store(&format!("relative-{kind}"))), vec![lamp]);
        publish_document(&h, 1, &landing_document(&format!("{snippet}\n     lamp(6).level(77)")), 0);
        assert!(recv_signal(&h, 1).error.is_none(), "{snippet}");
        run_rule(&h, 2, "под тестом");
        let sent: Vec<_> = commands_before_the_marker(&h, 6)
            .into_iter()
            .filter_map(|command| match command {
                dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) => Some(ts.setpoint),
                _ => None,
            })
            .map(|sp| (sp.power, sp.level, sp.color.map(|color| color.color_temperature_kelvin)))
            .collect();
        assert_eq!(sent, [stated], "{snippet}");
        assert_eq!(h.counters.effects_skipped_dark.load(std::sync::atomic::Ordering::Relaxed), skipped, "{snippet}");
    }
}

#[test]
fn a_computed_level_of_zero_goes_out_as_dapc_zero() {
    for (kind, snippet) in [
        ("level-zero", "lamp(0).level(0)"),
        ("level-down-to-zero", "lamp(0).level(-200)"),
        ("dim-down-to-zero", "lamp(0).dim(-200)"),
    ] {
        let sp = landing_setpoint(kind, snippet);
        assert_eq!(
            sp.dapc_level(),
            Some(0),
            "{snippet}: a level of 0 is DAPC 0, never GO TO LAST ACTIVE LEVEL"
        );
        assert_eq!(sp.power, dali2rust_contracts::msg::PowerState::Off, "{snippet}");
    }
}

const HOLD_FALSE_RULE_DOC: &str = "rule \"под тестом\" hold_hcl false {\n  when http trigger\n  do lamp(0).level(200)\n}\n";

#[test]
fn hold_hcl_true_changes_nothing_and_false_rides_on_the_command() {
    let plain = landing_command("hold-hcl-default", &landing_document("lamp(0).level(200)"));
    let explicit =
        landing_command("hold-hcl-true", &landing_document("lamp(0).level(200, hold_hcl=true)"));
    assert_eq!(
        plain, explicit,
        "`hold_hcl=true` is the default written out; it must not change the \
         published command"
    );
    assert!(plain.hold_hcl, "a rule's light write holds the schedule by default");

    let action =
        landing_command("hold-hcl-false", &landing_document("lamp(0).level(200, hold_hcl=false)"));
    assert!(!action.hold_hcl, "the action modifier must reach the command");
    let rule = landing_command("hold-hcl-rule-false", HOLD_FALSE_RULE_DOC);
    assert!(!rule.hold_hcl, "the rule modifier must reach the command");
    assert_eq!(action.setpoint, plain.setpoint, "the flag changes nothing else");
}

#[test]
fn effects_that_differ_in_hold_hcl_are_separate_commands_in_source_order() {
    let h = landing_run(
        "hold-hcl-merge-mixed",
        &landing_document("lamp(0).level(200, hold_hcl=false)\n     lamp(0).cct(2700)"),
    );
    let first = next_setpoint_command(&h).expect("the level");
    let second = next_setpoint_command(&h).expect("the colour");
    assert_eq!(
        (first.setpoint.level, first.setpoint.states_color(), first.hold_hcl),
        (Some(200), false, false)
    );
    assert_eq!(
        (second.setpoint.level, second.setpoint.states_color(), second.hold_hcl),
        (None, true, true),
        "merging would have put the level under the colour's claim on the schedule"
    );

    let h = landing_run(
        "hold-hcl-merge-order",
        &landing_document(
            "lamp(0).level(100, hold_hcl=false)\n     lamp(0).level(150)\n     lamp(0).level(200, hold_hcl=false)",
        ),
    );
    let levels: Vec<(Option<u8>, bool)> = std::iter::from_fn(|| next_setpoint_command(&h))
        .map(|ts| (ts.setpoint.level, ts.hold_hcl))
        .collect();
    assert_eq!(
        levels,
        vec![(Some(100), false), (Some(150), true), (Some(200), false)],
        "a later effect must not jump over an effect on the same lamp with the other claim"
    );
}

#[test]
fn effects_with_one_hold_hcl_still_merge_into_one_command() {
    let spared = landing_command(
        "hold-hcl-merge-spared",
        &landing_document("lamp(0).level(200, hold_hcl=false)\n     lamp(0).cct(2700, hold_hcl=false)"),
    );
    assert_eq!(spared.setpoint.level, Some(200), "both verbs are one command");
    assert!(spared.setpoint.states_color(), "both verbs are one command");
    assert!(!spared.hold_hcl);
}

#[test]
fn a_scene_recall_from_a_rule_that_does_not_hold_says_so() {
    let h = harness("landing-hold-hcl-recall");
    publish_document(
        &h,
        1,
        "rule \"под тестом\" hold_hcl false {\n  when http trigger\n  do scene(3).recall(lamp(6))\n}\n",
        0,
    );
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    run_rule(&h, 2, "под тестом");
    let ce = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |payload| {
        matches!(payload, dali2rust_contracts::msg::BusCommandPayload::DaliRecallSceneCommand(_))
    })
    .expect("the recall must reach the bus");
    let dali2rust_contracts::msg::BusCommandPayload::DaliRecallSceneCommand(cmd) = ce.payload else {
        unreachable!("filtered above")
    };
    assert!(!cmd.hold_hcl);
}

#[test]
fn fade_is_refused_at_the_document_boundary() {
    let h = harness("landing-fade-refused");
    publish_document(&h, 1, &landing_document("lamp(0).off(fade=3s)"), 0);
    let sig = recv_signal(&h, 1);
    assert!(
        sig.error.is_some(),
        "a document carrying `fade=` must be refused at the commit, not \
         accepted and silently dropped"
    );
}

#[test]
fn a_slice_reload_reaches_a_live_engine() {
    let files = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-reload"));
    let standby = harness_on(Arc::clone(&files));
    let active = harness_on(Arc::clone(&files));

    publish_document(&active, 71, DOC, 0);
    let signal = recv_signal(&active, 71);
    assert!(signal.error.is_none(), "the active must commit: {signal:?}");
    wait_revision(&active.store, 1);

    assert_eq!(
        standby.store.document().source,
        "",
        "the standby hydrated before the write and must still hold nothing"
    );

    publish_bus_event(
        &standby,
        dali2rust_contracts::CORRELATION_NONE,
        dali2rust_contracts::msg::RegistrySliceReloadedEvent {
            slice_name: dali2rust_contracts::msg::fixed_text_32("rules_b0"),
        },
    );

    wait_revision(&standby.store, 1);
    let doc = standby.store.document();
    assert_eq!(
        doc.source, DOC,
        "the standby must re-read the replicated document without a reboot"
    );
    assert_eq!(doc.revision, 1);
    assert_eq!(
        doc.compiled.as_ref().map(|s| s.rules.len()),
        Some(1),
        "a document that hydrated but did not compile would leave the engine \
         empty while REST reported a rule — the half `hydrate_failed` counts"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while standby.cells.rules_loaded.load(std::sync::atomic::Ordering::Relaxed) == 0
        && std::time::Instant::now() < deadline
    {
        std::thread::yield_now();
    }
    assert_eq!(
        standby.cells.rules_loaded.load(std::sync::atomic::Ordering::Relaxed),
        1,
        "the store moved and the engine did not: that is a standby that would \
         take the bus running the document it booted with"
    );
}

fn run_rule(h: &Harness, corr: u64, name: &str) {
    publish(
        h,
        corr,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64(name),
            dry: false,
        },
    );
}

fn wait_cell(cell: &std::sync::atomic::AtomicU32, at_least: u32, what: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while cell.load(std::sync::atomic::Ordering::Relaxed) < at_least {
        assert!(std::time::Instant::now() < deadline, "{what} never reached {at_least}");
        std::thread::yield_now();
    }
}

const NEIGHBOURS_DOC: &str = "rule \"долгий\" { when http trigger do wait 30s log(\"хвост\") }\n\
rule \"сосед\" { when http trigger do log(\"y\") }\n\
rule \"цель\" { when http trigger do log(\"z\") }\n\
rule \"выключатель\" { when http trigger do rule(\"цель\").disable() }\n";

#[test]
fn toggling_one_rule_leaves_the_other_rules_running() {
    let h = harness("rules-toggle-neighbours");
    publish_document(&h, 1, NEIGHBOURS_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    run_rule(&h, 2, "долгий");
    wait_cell(&h.cells.continuations_scheduled, 1, "the pending wait");
    run_rule(&h, 3, "выключатель");
    wait_cell(&h.cells.activations_total, 2, "the action that disables a rule");

    disable_rule(&h, 4, "сосед");
    recv_changed(&h, 2);
    run_rule(&h, 5, "цель");

    wait_cell(&h.cells.suppressed_disabled, 1, "the bit an action set");
    assert_eq!(
        h.cells.continuations_dropped.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "a PATCH of one rule cancelled another rule's pending wait"
    );
}

struct VanishingGroup {
    inner: StubResolver,
    gone: Arc<std::sync::atomic::AtomicBool>,
}

impl dali2rust_rules_model::NameResolver for VanishingGroup {
    fn primary_adapter(&self) -> u8 {
        self.inner.primary_adapter()
    }
    fn adapter_exists(&self, adapter_id: u8) -> bool {
        self.inner.adapter_exists(adapter_id)
    }
    fn resolve_lamp(&self, name: &str) -> Vec<dali2rust_rules_model::LampRef> {
        self.inner.resolve_lamp(name)
    }
    fn resolve_group(&self, name: &str) -> Vec<dali2rust_rules_model::GroupRef> {
        if self.gone.load(std::sync::atomic::Ordering::Relaxed) || name != "коридор" {
            return Vec::new();
        }
        vec![dali2rust_rules_model::GroupRef { adapter_id: 0, id: LIT_GROUP_ID }]
    }
    fn resolve_device(&self, name: &str) -> Vec<dali2rust_rules_model::DeviceRef> {
        self.inner.resolve_device(name)
    }
    fn resolve_input_device(&self, name: &str) -> Vec<dali2rust_rules_model::InputDeviceRef> {
        self.inner.resolve_input_device(name)
    }
    fn resolve_scene(&self, name: &str) -> Vec<dali2rust_rules_model::SceneRef> {
        self.inner.resolve_scene(name)
    }
}

const NAMED_GROUP_DOC: &str = "rule \"свет\" { when http trigger do group(\"коридор\").off() }\n\
rule \"лог\" { when http trigger do log(\"x\") }\n";

fn names_moved(h: &Harness) {
    publish_bus_event(
        h,
        dali2rust_contracts::CORRELATION_NONE,
        dali2rust_contracts::msg::VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: 0 },
    );
}

fn enabled_bit(h: &Harness, name: &str) -> Option<bool> {
    h.store.document().compiled.as_ref().and_then(|s| s.rule(name)).map(|r| r.enabled)
}

#[derive(Clone, Default)]
struct NameSwitches {
    others_gone: Arc<std::sync::atomic::AtomicBool>,
    lamps_gone: Arc<std::sync::atomic::AtomicBool>,
    lamp_lookups: Arc<std::sync::atomic::AtomicU32>,
}

struct VanishingNames {
    inner: StubResolver,
    switches: NameSwitches,
}

impl VanishingNames {
    fn new(switches: &NameSwitches) -> Self {
        VanishingNames { inner: StubResolver::permissive(), switches: switches.clone() }
    }

    fn present(&self) -> bool {
        !self.switches.others_gone.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl dali2rust_rules_model::NameResolver for VanishingNames {
    fn primary_adapter(&self) -> u8 {
        self.inner.primary_adapter()
    }
    fn adapter_exists(&self, adapter_id: u8) -> bool {
        self.inner.adapter_exists(adapter_id)
    }
    fn resolve_lamp(&self, name: &str) -> Vec<dali2rust_rules_model::LampRef> {
        self.switches.lamp_lookups.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let gone = self.switches.lamps_gone.load(std::sync::atomic::Ordering::Relaxed);
        self.inner.resolve_lamp(name).into_iter().filter(|_| !gone).collect()
    }
    fn resolve_group(&self, name: &str) -> Vec<dali2rust_rules_model::GroupRef> {
        self.inner.resolve_group(name).into_iter().filter(|_| self.present()).collect()
    }
    fn resolve_device(&self, name: &str) -> Vec<dali2rust_rules_model::DeviceRef> {
        self.inner.resolve_device(name)
    }
    fn resolve_input_device(&self, name: &str) -> Vec<dali2rust_rules_model::InputDeviceRef> {
        self.inner.resolve_input_device(name).into_iter().filter(|_| self.present()).collect()
    }
    fn resolve_scene(&self, name: &str) -> Vec<dali2rust_rules_model::SceneRef> {
        self.inner.resolve_scene(name).into_iter().filter(|_| self.present()).collect()
    }
}

#[test]
fn renaming_a_group_scene_or_input_device_recompiles_the_rules_that_name_it() {
    let renames: [(&str, dali2rust_contracts::msg::BusEventPayload); 3] = [
        (
            "rule \"г\" { when http trigger do group(\"коридор\").off() }\n",
            dali2rust_contracts::msg::GroupChangedEvent { adapter_id: 0, group_id: 2 }.into(),
        ),
        (
            "rule \"с\" { when http trigger do scene(\"вечер\").recall(broadcast) }\n",
            dali2rust_contracts::msg::SceneChangedEvent { adapter_id: 0, scene_id: 3 }.into(),
        ),
        (
            "rule \"у\" { when input(\"панель\", inst=0) is press do log(\"p\") }\n",
            dali2rust_contracts::msg::InputDeviceChangedEvent { adapter_id: 0, short_address: 4 }.into(),
        ),
    ];
    for (document, renamed) in renames {
        let switches = NameSwitches::default();
        let gone = Arc::clone(&switches.others_gone);
        let resolver = VanishingNames::new(&switches);
        let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-renamed"));
        let h = harness_spawn(slices, empty_world(), Arc::new(resolver));
        publish_document(&h, 1, document, 0);
        assert!(recv_signal(&h, 1).error.is_none(), "{document}");
        wait_revision(&h.store, 1);

        gone.store(true, std::sync::atomic::Ordering::Relaxed);
        let env = dali2rust_contracts::bus::event_envelope(
            SOURCE_ID_UNSPECIFIED,
            dali2rust_contracts::CORRELATION_NONE,
            BusId::default().0,
            Some(Origin::Api),
            renamed,
        );
        assert_eq!(
            h.publisher.try_publish(BusChannel::Events, BusFrame::event(env)),
            PublishResult::Queued
        );
        wait_revision(&h.store, 2);
        assert!(
            h.store.document().compiled.is_none(),
            "the name this document uses is gone, so it must have been recompiled: {document}"
        );
    }
}

const TWO_NAMES_DOC: &str = "rule \"л\" { when http trigger do lamp(\"кухня\").on() }\n\
rule \"г\" { when http trigger do group(\"зал\").off() }\n";

fn diagnostic_mentions(store: &RulesStore, part: &str) -> bool {
    store.document().diagnostic.is_some_and(|text| text.contains(part))
}

#[test]
fn the_diagnostic_names_the_latest_failure_without_moving_the_revision() {
    let switches = NameSwitches::default();
    let (lamp_gone, group_gone) = (&switches.lamps_gone, &switches.others_gone);
    let resolver = VanishingNames::new(&switches);
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-two-names"));
    let h = harness_spawn(slices, empty_world(), Arc::new(resolver));
    publish_document(&h, 1, TWO_NAMES_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);

    lamp_gone.store(true, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    let lamp_named = || diagnostic_mentions(&h.store, "unknown lamp");
    dali2rust_test_support::wait_until(lamp_named, COMMAND_WAIT);
    let stopped_at = h.store.revision();

    group_gone.store(true, std::sync::atomic::Ordering::Relaxed);
    lamp_gone.store(false, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    let group_named = || diagnostic_mentions(&h.store, "unknown group");
    dali2rust_test_support::wait_until(group_named, COMMAND_WAIT);
    assert_eq!(h.store.revision(), stopped_at, "the rule graph did not move, only its cause");
}

fn recompile_twice(h: &Harness, lookups: &std::sync::atomic::AtomicU32) {
    for _ in 0..2 {
        let before = lookups.load(std::sync::atomic::Ordering::Relaxed);
        names_moved(h);
        let looked_up = || lookups.load(std::sync::atomic::Ordering::Relaxed) > before;
        dali2rust_test_support::wait_until(looked_up, COMMAND_WAIT);
    }
}

#[test]
fn a_failure_found_at_boot_keeps_its_diagnostic_until_the_cause_changes() {
    let switches = NameSwitches::default();
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-boot-failure"));
    let resolver = || Arc::new(VanishingNames::new(&switches));
    let first = harness_spawn(Arc::clone(&slices), empty_world(), resolver());
    publish_document(&first, 1, TWO_NAMES_DOC, 0);
    assert!(recv_signal(&first, 1).error.is_none());
    wait_revision(&first.store, 1);
    drop(first);

    switches.lamps_gone.store(true, std::sync::atomic::Ordering::Relaxed);
    let h = harness_spawn(slices, empty_world(), resolver());
    let boot_failure = || diagnostic_mentions(&h.store, "rules_compile_failed: ");
    dali2rust_test_support::wait_until(boot_failure, COMMAND_WAIT);
    let at_boot = h.store.generation();
    recompile_twice(&h, &switches.lamp_lookups);
    assert_eq!(h.store.generation(), at_boot, "the same failure, found again, rewrites nothing");
    switches.others_gone.store(true, std::sync::atomic::Ordering::Relaxed);
    switches.lamps_gone.store(false, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    let group_named = || {
        diagnostic_mentions(&h.store, "rules_names_unresolved: ")
            && diagnostic_mentions(&h.store, "unknown group")
    };
    dali2rust_test_support::wait_until(group_named, COMMAND_WAIT);
}

#[test]
fn a_disabled_rule_stays_disabled_across_a_document_that_stopped_compiling() {
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let world = empty_world();
    let resolver = VanishingGroup { inner: StubResolver::permissive(), gone: Arc::clone(&gone) };
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-vanishing-name"));
    let h = harness_spawn(slices, world, Arc::new(resolver));
    publish_document(&h, 1, NAMED_GROUP_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    publish(
        &h,
        2,
        RuleEnableCommand { name: dali2rust_contracts::msg::fixed_text_64("лог"), enabled: false },
    );
    recv_changed(&h, 2);

    gone.store(true, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    wait_revision(&h.store, 3);
    assert!(h.store.document().compiled.is_none(), "the name vanished, the document must not compile");

    gone.store(false, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    wait_revision(&h.store, 4);
    assert_eq!(enabled_bit(&h, "свет"), Some(true));
    assert_eq!(
        enabled_bit(&h, "лог"),
        Some(false),
        "the operator's toggle was lost while the document did not compile"
    );
}

const KEYS_DOC: &str = "rule \"a key\" { when input(5,2) is press do log(\"k\") }\n\
rule \"another key\" { when input(5,3) is press do log(\"k\") }\n\
rule \"a group\" { when input(group=1) is press do log(\"k\") }\n\
rule \"its power\" { when input device(dev=5) power cycled do log(\"k\") }\n\
rule \"a neighbour\" { when input(6,2) is press do log(\"k\") }\n";

#[test]
fn a_button_whose_keys_were_listed_anew_loses_its_key_rules_until_the_operator_looks() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-port-mode"));
    let h = harness_on(Arc::clone(&slices));
    publish_document(&h, 1, KEYS_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    let moved = dali2rust_contracts::msg::ButtonPortModeChangedEvent { registry_adapter_id: 0, short_address: 5 };
    publish_bus_event(&h, 2, moved);
    recv_changed(&h, 3);
    let enabled = |h: &Harness| -> Vec<Option<bool>> {
        ["a key", "another key", "a group", "its power", "a neighbour"].iter().map(|name| enabled_bit(h, name)).collect()
    };
    let expected = [Some(false), Some(false), Some(true), Some(true), Some(true)];
    assert_eq!(enabled(&h), expected);
    drop(h);
    let rebooted = harness_on(slices);
    wait_revision(&rebooted.store, 1);
    assert_eq!(enabled(&rebooted), expected, "the switch is kept over a restart");
}

const KEYS_AND_A_NAMED_GROUP_DOC: &str = "rule \"a key\" { when input(5,2) is press do log(\"k\") }\n\
rule \"a neighbour\" { when input(6,2) is press do group(\"коридор\").off() }\n";

fn keys_moved_while_the_document_was_broken(label: &str) -> (Harness, Arc<std::sync::atomic::AtomicBool>) {
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let resolver = VanishingGroup { inner: StubResolver::permissive(), gone: Arc::clone(&gone) };
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store(label));
    let h = harness_spawn(slices, empty_world(), Arc::new(resolver));
    publish_document(&h, 1, KEYS_AND_A_NAMED_GROUP_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    gone.store(true, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    dali2rust_test_support::wait_until(|| h.store.document().compiled.is_none(), COMMAND_WAIT);
    publish_bus_event(&h, 2, dali2rust_contracts::msg::ButtonPortModeChangedEvent { registry_adapter_id: 0, short_address: 5 });
    gone.store(false, std::sync::atomic::Ordering::Relaxed);
    (h, gone)
}

#[test]
fn a_document_that_does_not_compile_when_the_keys_move_loses_their_rules_once_it_does() {
    let (h, gone) = keys_moved_while_the_document_was_broken("rules-keys-while-broken");
    names_moved(&h);
    dali2rust_test_support::wait_until(|| enabled_bit(&h, "a key") == Some(false), COMMAND_WAIT);
    assert_eq!(enabled_bit(&h, "a neighbour"), Some(true));
    names_moved(&h);
    publish(&h, 3, RuleEnableCommand { name: dali2rust_contracts::msg::fixed_text_64("a key"), enabled: true });
    dali2rust_test_support::wait_until(|| enabled_bit(&h, "a key") == Some(true), COMMAND_WAIT);
    gone.store(true, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    dali2rust_test_support::wait_until(|| h.store.document().compiled.is_none(), COMMAND_WAIT);
    gone.store(false, std::sync::atomic::Ordering::Relaxed);
    names_moved(&h);
    dali2rust_test_support::wait_until(|| h.store.document().compiled.is_some(), COMMAND_WAIT);
    assert_eq!(enabled_bit(&h, "a key"), Some(true), "the operator looked, and the switch-off is spent");
}

#[test]
fn a_document_that_compiles_again_off_the_slices_loses_the_rules_on_keys_that_moved() {
    let (h, _) = keys_moved_while_the_document_was_broken("rules-keys-reloaded");
    let slice_name = dali2rust_contracts::msg::fixed_text_32("rules");
    publish_bus_event(&h, 3, dali2rust_contracts::msg::RegistrySliceReloadedEvent { slice_name });
    dali2rust_test_support::wait_until(|| enabled_bit(&h, "a key") == Some(false), COMMAND_WAIT);
}

#[test]
fn keys_listed_anew_before_there_was_a_document_cost_the_first_one_nothing() {
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-keys-before-a-document"));
    let h = harness_on(Arc::clone(&slices));
    publish_bus_event(&h, 1, dali2rust_contracts::msg::ButtonPortModeChangedEvent { registry_adapter_id: 0, short_address: 5 });
    let writer = harness_on(slices);
    publish_document(&writer, 2, KEYS_DOC, 0);
    assert!(recv_signal(&writer, 2).error.is_none());
    let slice_name = dali2rust_contracts::msg::fixed_text_32("rules");
    publish_bus_event(&h, 3, dali2rust_contracts::msg::RegistrySliceReloadedEvent { slice_name });
    wait_revision(&h.store, 1);
    publish(&h, 4, RuleEnableCommand { name: dali2rust_contracts::msg::fixed_text_64("a neighbour"), enabled: true });
    wait_revision(&h.store, 2);
    assert!(h.store.document().compiled.expect("a compiled document").rules.iter().all(|rule| rule.enabled));
}

#[test]
fn a_wet_run_is_reported_per_rule_and_a_dry_run_is_not() {
    let h = harness("rules-runtime-block");
    publish_document(&h, 1, NEIGHBOURS_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);
    run_rule(&h, 2, "сосед");
    assert!(recv_signal(&h, 2).error.is_none());
    publish(
        &h,
        3,
        dali2rust_contracts::msg::RuleRunCommand {
            name: dali2rust_contracts::msg::fixed_text_64("цель"),
            dry: true,
        },
    );
    assert!(recv_signal(&h, 3).error.is_none());

    let runtime = h.store.rule_runtime();
    let fired = runtime.iter().find(|r| r.name == "сосед").expect("the wet run is reported");
    assert_eq!(fired.fire_count, 1);
    assert_eq!(fired.last_outcome, dali2rust_rules_runtime::RuleOutcome::Ok);
    assert_eq!(fired.last_fired_at_ms, FIXED_UNIX_MS);
    assert!(
        runtime.iter().all(|r| r.name != "цель"),
        "a dry run is a preview, not a firing: {runtime:?}"
    );
}

const UNBOUND_DOC: &str = "rule \"recall\" {\n  when http trigger\n  do scene(3).recall(lamp(8))\n}\n\
rule \"light\" {\n  when http trigger\n  do lamp(8).off()\n}\n\
rule \"stop\" {\n  when http trigger\n  do lamp(8).stop_fade()\n}\n\
rule \"dim\" {\n  when http trigger\n  do lamp(8).dim_up()\n}\n\
rule \"absent\" {\n  when http trigger\n  do lamp(9).level(10)\n}\n\
rule \"watch\" cooldown 0ms {\n  when rule(\"recall\") fails\n  when rule(\"light\") fails\n  when rule(\"stop\") fails\n  when rule(\"absent\") fails\n  do lamp(6).level(55)\n}\n\
rule \"watch dim\" cooldown 0ms {\n  when rule(\"dim\") fails\n  do lamp(6).level(55)\n}\n";

#[test]
fn an_effect_on_a_lamp_with_no_binding_fails_its_activation_and_reaches_no_bus() {
    let unbound = dali2rust_rules_runtime::runtime::engine::LampState {
        bound: false,
        power_known: false,
        ..bound_lamp(8)
    };
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-unbound-lamp")),
        vec![unbound],
    );
    publish_document(&h, 1, UNBOUND_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none());
    wait_revision(&h.store, 1);

    for (corr, rule) in [(2u64, "recall"), (3, "light"), (4, "stop"), (5, "dim"), (6, "absent")] {
        run_rule(&h, corr, rule);
        let ce = dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true)
            .unwrap_or_else(|| panic!("{rule}: the watching rule must fire"));
        let dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts) = ce.payload else {
            panic!("{rule}: published {:?} for a lamp nothing is bound to", ce.payload)
        };
        assert_eq!(
            (ts.virtual_lamp_id, ts.setpoint.level),
            (6, Some(55)),
            "{rule}: the first command out must be the watcher's"
        );
    }
    assert_eq!(h.counters.effects_unbound.load(std::sync::atomic::Ordering::Relaxed), 5);
    let runtime = h.store.rule_runtime();
    let recall = runtime.iter().find(|r| r.name == "recall").expect("the recall fired");
    assert_eq!(recall.last_outcome, dali2rust_rules_runtime::RuleOutcome::Failed);
}

const WIDER_THAN_ITS_BUS_FIELD: u16 = 300;

const WIDE_ID_DOC: &str = "rule \"лампа\" {\n  when http trigger\n  do lamp(\"за краем\").off()\n}\n\
                           rule \"группа\" {\n  when http trigger\n  do group(\"вне поля\").off()\n}\n\
                           rule \"стоп\" {\n  when http trigger\n  do group(\"вне поля\").stop_fade()\n}\n\
                           rule \"сцена\" {\n  when http trigger\n  do scene(3).recall(group(\"вне поля\"))\n}\n\
                           rule \"сцена лампы\" {\n  when http trigger\n  do scene(3).recall(lamp(\"за краем\"))\n}\n\
                           rule \"метка\" {\n  when http trigger\n  do lamp(6).level(55)\n}\n";

fn empty_world() -> EmptyWorld {
    EmptyWorld {
        started: std::time::Instant::now(),
        skipped_ms: Arc::default(),
        lamps: Vec::new(),
        active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        lit_group: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        overridden: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        scheduled: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        idle_second_schedule: false,
        cluster: known_cluster(),
        lamp_reads: Arc::new(std::sync::atomic::AtomicU32::new(0)),
        keys: Arc::new(HeldKeys::default()),
    }
}

fn commands_before_the_marker(
    h: &Harness,
    marker_lamp: u8,
) -> Vec<dali2rust_contracts::msg::BusCommandPayload> {
    let mut before = Vec::new();
    loop {
        let command =
            dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true)
                .expect("the marker rule's command must reach the bus");
        match command.payload {
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(ts)
                if ts.scope == dali2rust_contracts::msg::DaliTargetScope::VirtualLamp
                    && ts.virtual_lamp_id == marker_lamp =>
            {
                return before;
            }
            other => before.push(other),
        }
    }
}

#[test]
fn an_id_wider_than_its_bus_field_fails_its_effect_instead_of_narrowing() {
    let resolver = StubResolver::permissive()
        .with_lamp(
            "за краем",
            dali2rust_rules_model::LampRef { adapter_id: 0, id: WIDER_THAN_ITS_BUS_FIELD },
        )
        .with_group(
            "вне поля",
            dali2rust_rules_model::GroupRef { adapter_id: 0, id: WIDER_THAN_ITS_BUS_FIELD },
        );
    let h = harness_spawn(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-wide-id")),
        EmptyWorld {
            lamps: vec![bound_lamp(EFFECT_LAMP), bound_lamp(WIDER_THAN_ITS_BUS_FIELD)],
            ..empty_world()
        },
        Arc::new(resolver),
    );
    publish_document(&h, 121, WIDE_ID_DOC, 0);
    let sig = recv_signal(&h, 121);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    let effects = ["лампа", "группа", "стоп", "сцена", "сцена лампы"];
    for (corr, name) in (122..).zip(effects.iter().chain(["метка"].iter())) {
        run_rule(&h, corr, name);
        recv_signal(&h, corr);
    }

    let runtime = h.store.rule_runtime();
    for name in effects {
        let row = runtime.iter().find(|r| r.name == name).expect("every rule fired once");
        assert_eq!(
            row.last_outcome,
            dali2rust_rules_runtime::RuleOutcome::Failed,
            "{name}: an effect whose id does not fit its bus field must fail"
        );
    }
    let narrowed = commands_before_the_marker(&h, 6);
    assert!(
        narrowed.is_empty(),
        "no effect may reach the bus with its id taken mod 256: {narrowed:?}"
    );
}

const MQTT_DOC: &str = "rule \"вечер\" {\n  when mqtt \"home/scene\" is \"evening\"\n  do lamp(6).level(33)\n}\nrule \"утро\" {\n  when mqtt \"home/scene\" is \"morning\"\n  do lamp(6).level(66)\n}\n";

fn rule_message(topic: &str, payload: &[u8]) -> dali2rust_contracts::msg::MqttRuleMessageEvent {
    let mut bytes = dali2rust_contracts::msg::FixedItems::new();
    for byte in payload {
        bytes.push(*byte).expect("the fixture payload fits the frame");
    }
    dali2rust_contracts::msg::MqttRuleMessageEvent {
        topic: dali2rust_contracts::msg::fixed_text_48(topic),
        payload: bytes,
        truncated: false,
    }
}

#[test]
fn a_broker_message_event_fires_the_rule_its_payload_names() {
    let h = harness("rules-mqtt-message");
    publish_document(&h, 81, MQTT_DOC, 0);
    let sig = recv_signal(&h, 81);
    assert!(sig.error.is_none(), "the document must compile: {sig:?}");
    wait_revision(&h.store, 1);

    publish_bus_event(&h, 82, rule_message("home/scene", b"morning"));
    let (_, level) = recv_setpoint(&h).expect("the morning message must fire its rule");
    assert_eq!(level, Some(66), "only the rule naming this payload fires");
    publish_bus_event(&h, 83, rule_message("home/scene", b"evening"));
    let (_, level) = recv_setpoint(&h).expect("the evening message must fire its rule");
    assert_eq!(level, Some(33));
}

#[test]
fn a_slice_reload_moves_the_topic_generation_even_at_the_same_revision() {
    let h = harness("rules-mqtt-generation");
    let hydrated = h.store.generation();
    publish_document(&h, 91, MQTT_DOC, 0);
    assert!(recv_signal(&h, 91).error.is_none());
    wait_revision(&h.store, 1);
    let committed = h.store.generation();
    assert_ne!(committed, hydrated, "a commit replaces the document the bridge reads");

    publish_bus_event(
        &h,
        92,
        dali2rust_contracts::msg::RegistrySliceReloadedEvent {
            slice_name: dali2rust_contracts::msg::fixed_text_32("rules"),
        },
    );
    let store = Arc::clone(&h.store);
    dali2rust_test_support::wait_until(move || store.generation() != committed, COMMAND_WAIT);
    assert_eq!(h.store.revision(), 1, "the reloaded document keeps its revision");
    assert_eq!(h.store.mqtt_topics(), ["home/scene"]);
}

const SCHEDULE_ID_CAPACITY: usize = 32;

fn schedule_switch_document(fitting: &str) -> String {
    format!(
        "rule \"fits\" {{\n  when http trigger\n  do hcl.disable(\"{fitting}\")\n}}\n\
         rule \"unknown\" {{\n  when http trigger\n  do hcl.enable(\"nowhere\")\n}}\n\
         rule \"marker\" {{\n  when http trigger\n  do lamp(6).level(55)\n}}\n"
    )
}

#[test]
fn a_schedule_switch_names_a_schedule_the_world_knows_whole_or_fails() {
    let fitting = "s".repeat(SCHEDULE_ID_CAPACITY);
    let h = harness("rules-schedule-switch");
    publish_document(&h, 131, &schedule_switch_document(&fitting), 0);
    assert!(recv_signal(&h, 131).error.is_none());
    wait_revision(&h.store, 1);

    for (corr, name) in [(132u64, "fits"), (133, "unknown"), (134, "marker")] {
        run_rule(&h, corr, name);
        recv_signal(&h, corr);
    }

    let published = commands_before_the_marker(&h, 6);
    let switches: Vec<(String, bool)> = published
        .iter()
        .filter_map(|payload| match payload {
            dali2rust_contracts::msg::BusCommandPayload::HclScheduleEnableCommand(cmd) => {
                Some((cmd.schedule_id.as_str().to_owned(), cmd.enabled))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        switches,
        vec![(fitting, false)],
        "a known id goes out whole with its bit; an id the world does not hold goes nowhere"
    );
    let runtime = h.store.rule_runtime();
    let outcome = |name: &str| runtime.iter().find(|r| r.name == name).map(|r| r.last_outcome);
    assert_eq!(outcome("fits"), Some(dali2rust_rules_runtime::RuleOutcome::Ok));
    assert_eq!(outcome("unknown"), Some(dali2rust_rules_runtime::RuleOutcome::Failed));
}

const HOLD_DOC: &str = "rule \"group\" {\n  when http trigger\n  do hcl.hold(group(2))\n}\n\
rule \"lamp\" {\n  when http trigger\n  do hcl.hold(lamp(6))\n}\n\
rule \"unbound\" {\n  when http trigger\n  do hcl.hold(lamp(8))\n}\n\
rule \"marker\" {\n  when http trigger\n  do lamp(6).level(55)\n}\n";

#[test]
fn a_hold_names_its_target_and_a_lamp_with_no_binding_holds_nothing() {
    let unbound = dali2rust_rules_runtime::runtime::engine::LampState {
        bound: false,
        power_known: false,
        ..bound_lamp(8)
    };
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-hold-targets")),
        vec![unbound],
    );
    publish_document(&h, 141, HOLD_DOC, 0);
    assert!(recv_signal(&h, 141).error.is_none());
    wait_revision(&h.store, 1);

    for (corr, name) in [(142u64, "group"), (143, "lamp"), (144, "unbound"), (145, "marker")] {
        run_rule(&h, corr, name);
        recv_signal(&h, corr);
    }

    let holds: Vec<(u8, dali2rust_contracts::msg::HclOverrideTarget)> = commands_before_the_marker(&h, 6)
        .iter()
        .filter_map(|payload| match payload {
            dali2rust_contracts::msg::BusCommandPayload::HclOverrideHoldCommand(cmd) => {
                Some((cmd.registry_adapter_id, cmd.target))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        holds,
        vec![
            (0, dali2rust_contracts::msg::HclOverrideTarget::Group { group_id: 2 }),
            (0, dali2rust_contracts::msg::HclOverrideTarget::VirtualLamp { virtual_lamp_id: 6 }),
        ],
        "a group and a bound lamp are held; the scheduler resolves the lamp to its groups"
    );
    assert_eq!(h.counters.effects_unbound.load(std::sync::atomic::Ordering::Relaxed), 1);
    let runtime = h.store.rule_runtime();
    let outcome = |name: &str| runtime.iter().find(|r| r.name == name).map(|r| r.last_outcome);
    assert_eq!(outcome("lamp"), Some(dali2rust_rules_runtime::RuleOutcome::Ok));
    assert_eq!(outcome("unbound"), Some(dali2rust_rules_runtime::RuleOutcome::Failed));
}

const RESUME_DOC: &str = "rule \"unbound\" {\n  when http trigger\n  do hcl.resume(lamp(8))\n}\n\
rule \"bound\" {\n  when http trigger\n  do hcl.resume(lamp(6))\n}\n\
rule \"group\" {\n  when http trigger\n  do hcl.resume(group(2))\n}\n\
rule \"marker\" {\n  when http trigger\n  do lamp(6).level(55)\n}\n";

#[test]
fn a_resume_names_its_target_and_a_lamp_with_no_binding_lifts_nothing() {
    let unbound = dali2rust_rules_runtime::runtime::engine::LampState {
        bound: false,
        power_known: false,
        ..bound_lamp(8)
    };
    let h = harness_with_lamps(
        Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-resume-targets")),
        vec![unbound],
    );
    publish_document(&h, 151, RESUME_DOC, 0);
    assert!(recv_signal(&h, 151).error.is_none());
    wait_revision(&h.store, 1);

    for (corr, name) in [(152u64, "unbound"), (153, "bound"), (154, "group"), (155, "marker")] {
        run_rule(&h, corr, name);
        recv_signal(&h, corr);
    }

    let resumes: Vec<(u8, dali2rust_contracts::msg::HclOverrideTarget)> = commands_before_the_marker(&h, 6)
        .iter()
        .filter_map(|payload| match payload {
            dali2rust_contracts::msg::BusCommandPayload::HclOverrideResumeCommand(cmd) => {
                Some((cmd.registry_adapter_id, cmd.target))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        resumes,
        vec![
            (0, dali2rust_contracts::msg::HclOverrideTarget::VirtualLamp { virtual_lamp_id: 6 }),
            (0, dali2rust_contracts::msg::HclOverrideTarget::Group { group_id: 2 }),
        ],
        "a resume names its target; the scheduler lifts what the target covers"
    );
    assert_eq!(h.counters.effects_unbound.load(std::sync::atomic::Ordering::Relaxed), 1);
    let runtime = h.store.rule_runtime();
    let outcome = |name: &str| runtime.iter().find(|r| r.name == name).map(|r| r.last_outcome);
    assert_eq!(outcome("unbound"), Some(dali2rust_rules_runtime::RuleOutcome::Failed));
    assert_eq!(outcome("bound"), Some(dali2rust_rules_runtime::RuleOutcome::Ok));
}

const INSTANCE_ACTION_DOC: &str = "rule \"sensor\" {\n  when http trigger\n  do input(3,0).cancel_hold()\n     input(3,0).catch_movement()\n}\n\
rule \"button\" {\n  when http trigger\n  do input(3,1).cancel_hold()\n}\n\
rule \"unknown\" {\n  when http trigger\n  do input(4,0).catch_movement()\n}\n\
rule \"marker\" {\n  when http trigger\n  do lamp(6).level(55)\n}\n";

#[test]
fn an_instance_action_goes_to_an_occupancy_sensor_and_fails_on_any_other_instance() {
    let h = harness("rules-instance-action");
    publish_document(&h, 161, INSTANCE_ACTION_DOC, 0);
    assert!(recv_signal(&h, 161).error.is_none());
    wait_revision(&h.store, 1);

    for (corr, name) in [(162u64, "button"), (163, "unknown"), (164, "sensor"), (165, "marker")] {
        run_rule(&h, corr, name);
        recv_signal(&h, corr);
    }

    let actions: Vec<(u8, u8, u8, Dali103InstanceAction)> = commands_before_the_marker(&h, 6)
        .iter()
        .filter_map(|payload| match payload {
            dali2rust_contracts::msg::BusCommandPayload::Dali103InstanceActionCommand(cmd) => Some((
                cmd.registry_adapter_id,
                cmd.short_address,
                cmd.instance_number,
                cmd.action,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions,
        vec![
            (0, 3, 0, Dali103InstanceAction::CancelHoldTimer),
            (0, 3, 0, Dali103InstanceAction::CatchMovement),
        ],
        "only the occupancy sensor is told, in the rule's order"
    );
    let runtime = h.store.rule_runtime();
    let outcome = |name: &str| runtime.iter().find(|r| r.name == name).map(|r| r.last_outcome);
    assert_eq!(outcome("sensor"), Some(dali2rust_rules_runtime::RuleOutcome::Ok));
    assert_eq!(outcome("button"), Some(dali2rust_rules_runtime::RuleOutcome::Failed));
    assert_eq!(outcome("unknown"), Some(dali2rust_rules_runtime::RuleOutcome::Failed));
}

#[test]
fn a_named_count_reaches_the_cells_the_stats_are_read_from() {
    let h = harness("rules-named-stats");
    publish_document(&h, 171, "rule \"a\" {\n  when http trigger\n  do stat(\"x\").count()\n}\n", 0);
    assert!(recv_signal(&h, 171).error.is_none());
    wait_revision(&h.store, 1);
    let x = |count| vec![dali2rust_rules_runtime::RuleStatCount { name: "x".into(), count }];
    dali2rust_test_support::wait_until(|| h.cells.stat_counts() == x(0), COMMAND_WAIT);
    assert_eq!(h.cells.stat_counts(), x(0), "the loaded document's names are listed before any run");

    run_rule(&h, 172, "a");
    recv_signal(&h, 172);
    dali2rust_test_support::wait_until(|| h.cells.stat_counts() == x(1), COMMAND_WAIT);
    assert_eq!(h.cells.stat_counts(), x(1));
}

const DEVICE_INSTANCE_SCHEME: u8 = 2;
const BUTTON_PRESS: u16 = 0x001;
const OCCUPIED_MOVING: u16 = 0b011;
const STILL_OCCUPIED_MOVING: u16 = 0b111;
const STILL_OCCUPIED: u16 = 0b110;
const OCCUPANCY_RULES_DOC: &str = "rule \"присутствие\" cooldown 0ms { when input(dev=3, inst=0) becomes occupied do log(\"o\") }\n\
rule \"движение\" cooldown 0ms { when input(dev=3, inst=0) is movement do log(\"m\") }\n\
rule \"покой\" cooldown 0ms { when input(dev=3, inst=0) is no_movement do log(\"n\") }\n\
rule \"любое\" cooldown 0ms { when input(dev=3, inst=0) is any_event do log(\"a\") }\n\
rule \"конец\" cooldown 0ms { when input(dev=3, inst=1) is press do log(\"e\") }\n";

fn input_observed(
    (short_address, instance_number): (u8, u8),
    typed: dali2rust_contracts::msg::InputEventKind,
    instance: u8,
    typed_value: u16,
) -> dali2rust_contracts::msg::DaliInputEventObservedEvent {
    dali2rust_contracts::msg::DaliInputEventObservedEvent {
        registry_adapter_id: 0,
        scheme: DEVICE_INSTANCE_SCHEME,
        short_address: Some(short_address),
        device_group: None,
        instance_group: None,
        instance_number: Some(instance_number),
        instance_type: Some(instance),
        event_info: typed_value,
        typed,
        typed_value,
        observed_at_ms: 1,
        observed_at_mono_ms: 1,
        heard_passive: false,
    }
}

fn activations_until(h: &Harness, last: &str) -> std::collections::HashMap<String, u32> {
    let deadline = std::time::Instant::now() + COMMAND_WAIT;
    let mut fired = std::collections::HashMap::new();
    while !fired.contains_key(last) {
        let remaining = deadline.checked_duration_since(std::time::Instant::now()).expect("the closing rule fires in time");
        if let Ok(BusFrame::Event(ev)) = h.ev_rx.recv_timeout(remaining) {
            if let BusEventPayload::RulesActivationEvent(activation) = &ev.payload {
                *fired.entry(activation.rule_name.as_str().to_owned()).or_insert(0) += 1;
            }
        }
    }
    fired
}

// IEC 62386-303 Table 2
#[test]
fn an_occupancy_sensor_s_still_repeats_wake_only_any_event_and_its_first_report_is_an_edge() {
    let h = harness("rules-occupancy-repeats");
    publish_document(&h, 1, OCCUPANCY_RULES_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none(), "the document must compile");
    wait_revision(&h.store, 1);
    let occupancy = dali2rust_contracts::msg::InputEventKind::Occupancy;
    for (corr, report) in [(2, OCCUPIED_MOVING), (3, STILL_OCCUPIED_MOVING), (4, STILL_OCCUPIED)] {
        publish_bus_event(&h, corr, input_observed(OCCUPANCY_SENSOR, occupancy, instance_type::OCCUPANCY, report));
    }
    let press = input_observed(PUSH_BUTTON, dali2rust_contracts::msg::InputEventKind::Button, instance_type::PUSH_BUTTON, BUTTON_PRESS);
    publish_bus_event(&h, 5, press);
    let fired = activations_until(&h, "конец");
    let count = |name: &str| fired.get(name).copied().unwrap_or(0);
    assert_eq!(count("любое"), 3, "every report, repeats included, is one event: {fired:?}");
    assert_eq!(count("присутствие"), 1, "the first report after start is the edge: {fired:?}");
    assert_eq!((count("движение"), count("покой")), (1, 0), "a still repeat is neither movement nor no_movement: {fired:?}");
}

const VIEW_RULES_DOC: &str = "rule \"горит\" cooldown 0ms { when input(dev=3, inst=1) is press if lamp(6) is on do log(\"1\") }\n\
rule \"темно\" cooldown 0ms { when input(dev=3, inst=1) is press if lamp(6) is off do log(\"0\") }\n";

#[test]
fn the_world_view_is_read_once_for_an_input_that_wakes_a_rule_and_never_for_one_that_wakes_none() {
    let lit = dali2rust_rules_runtime::runtime::engine::LampState { is_on: true, ..bound_lamp(EFFECT_LAMP) };
    let world = EmptyWorld { lamps: vec![lit], ..empty_world() };
    let reads = Arc::clone(&world.lamp_reads);
    let slices = Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-lazy-view"));
    let h = harness_spawn(slices, world, Arc::new(StubResolver::permissive()));
    publish_document(&h, 1, VIEW_RULES_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none(), "the document must compile");
    wait_revision(&h.store, 1);
    let loaded = reads.load(std::sync::atomic::Ordering::Relaxed);
    let occupancy = dali2rust_contracts::msg::InputEventKind::Occupancy;
    publish_bus_event(&h, 2, input_observed(OCCUPANCY_SENSOR, occupancy, instance_type::OCCUPANCY, 0b011));
    let press = input_observed(PUSH_BUTTON, dali2rust_contracts::msg::InputEventKind::Button, instance_type::PUSH_BUTTON, BUTTON_PRESS);
    publish_bus_event(&h, 3, press);
    let fired = activations_until(&h, "горит");
    assert!(!fired.contains_key("темно"), "a condition reads the lamp the port holds: {fired:?}");
    let read = reads.load(std::sync::atomic::Ordering::Relaxed) - loaded;
    assert_eq!(read, 1, "one read for the press that woke two rules, none for the report nobody hears");
}

const PRESS_AND_PRESENCE_DOC: &str = "rule \"key\" cooldown 0ms { when input(dev=3, inst=1) is press do lamp(6).on(level=50) wait 300ms lamp(6).off() }\n\
rule \"presence\" cooldown 0ms { when input(dev=3, inst=0) is any_event do lamp(6).on(level=70) }\n";

fn setpoints(h: &Harness) -> Vec<Option<u8>> {
    let commands = drain_commands(h);
    commands
        .iter()
        .filter_map(|command| match &command.payload {
            dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(cmd) => Some(cmd.setpoint.level),
            _ => None,
        })
        .collect()
}

const UNREAD_TOGGLE_DOC: &str = "rule \"key\" cooldown 0ms { when input(dev=3, inst=1) is press do lamp(8).toggle() }\n\
rule \"group\" cooldown 0ms { when input(dev=3, inst=2) is press do group(2).toggle() }\n";

fn next_command(h: &Harness) -> dali2rust_contracts::msg::BusCommandPayload {
    dali2rust_test_support::try_recv_command_matching(&h.out_rx, COMMAND_WAIT, |_| true).expect("a command in time").payload
}

fn setpoint_power(payload: dali2rust_contracts::msg::BusCommandPayload) -> dali2rust_contracts::msg::PowerState {
    match payload {
        dali2rust_contracts::msg::BusCommandPayload::DaliSetTargetStateCommand(cmd) => cmd.setpoint.power,
        other => panic!("a setpoint, not {other:?}"),
    }
}

#[test]
fn a_toggle_of_an_unread_lamp_reads_it_first_and_does_what_the_lamp_said() {
    let unread = dali2rust_rules_runtime::runtime::engine::LampState { is_on: false, level: None, power_known: false, ..bound_lamp(8) };
    let h = harness_with_lamps(Arc::new(dali2rust_test_support::fs::temp_slice_store("rules-unread-toggle")), vec![unread]);
    publish_document(&h, 1, UNREAD_TOGGLE_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none(), "the document must compile");
    wait_revision(&h.store, 1);
    let press = input_observed(PUSH_BUTTON, dali2rust_contracts::msg::InputEventKind::Button, instance_type::PUSH_BUTTON, BUTTON_PRESS);
    let asked = DaliLampPowerReadCommand { registry_adapter_id: 0, scope: DaliTargetScope::VirtualLamp, virtual_lamp_id: 8, group_id: 0 };
    for (corr, lit, power) in [(2, Some(true), PowerState::Off), (4, Some(false), PowerState::On)] {
        publish_bus_event(&h, corr, press.clone());
        assert_eq!(next_command(&h), BusCommandPayload::DaliLampPowerReadCommand(asked.clone()), "the question goes out alone");
        let DaliLampPowerReadCommand { registry_adapter_id, scope, virtual_lamp_id, group_id } = asked.clone();
        publish_bus_event(&h, corr + 1, DaliLampPowerReadEvent { registry_adapter_id, scope, virtual_lamp_id, group_id, lit });
        assert_eq!(setpoint_power(next_command(&h)), power, "{lit:?}");
    }
    publish_bus_event(&h, 6, press);
    assert_eq!(next_command(&h), BusCommandPayload::DaliLampPowerReadCommand(asked));
    assert_eq!(setpoint_power(next_command(&h)), PowerState::On, "nobody answers: the lamp is turned on");
}

#[test]
fn a_press_heard_while_passive_lights_nothing_and_its_later_steps_still_run() {
    let h = harness("rules-press-left-to-others");
    publish_document(&h, 1, PRESS_AND_PRESENCE_DOC, 0);
    assert!(recv_signal(&h, 1).error.is_none(), "the document must compile");
    wait_revision(&h.store, 1);
    let press = input_observed(PUSH_BUTTON, InputEventKind::Button, instance_type::PUSH_BUTTON, BUTTON_PRESS);
    publish_bus_event(&h, 2, DaliInputEventObservedEvent { heard_passive: true, ..press });
    assert_eq!(setpoints(&h), [None], "the button acted itself; only the step that follows is ours");
    publish_bus_event(&h, 3, press);
    assert_eq!(setpoints(&h), [Some(50), None]);
    let presence = input_observed(OCCUPANCY_SENSOR, InputEventKind::Occupancy, instance_type::OCCUPANCY, OCCUPIED_MOVING);
    publish_bus_event(&h, 4, DaliInputEventObservedEvent { heard_passive: true, ..presence });
    assert_eq!(setpoints(&h), [Some(70)], "a sensor never acts itself");
}
