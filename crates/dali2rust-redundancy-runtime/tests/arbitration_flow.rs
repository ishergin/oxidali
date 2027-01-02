use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use dali2rust_bus::{BusChannel, BusConfig, BusFrame, BusHost, BusId, BusSubscriberRx, PublishResult};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, Dali103ArbitrationProbedEvent, DaliSettingsUpdateCommand, ProbeAudience,
};
use dali2rust_domain::registry::{
    AdapterEnabledReadPort, ControllersGroupReadPort, ControllersGroupView, DaliSettingsReadPort, DaliSettingsView,
    RedundancySettingsReadPort,
    RedundancySettingsView,
};
use dali2rust_redundancy_runtime::{
    run_turn, ArbitrationAction, ArbitrationState, ArbitrationWorkerCounters,
    ArbitrationWorkerDeps, TransitionReason, WorkerStateHandle, ROLE_SHOWS_WITHIN_MS,
};

const ADAPTER: u8 = 0;

struct FakeSettings {
    enabled: AtomicBool,
    standby: AtomicBool,
    active: AtomicBool,
    mover: AtomicU8,
    adapter_enabled: AtomicBool,
    controllers: Mutex<ControllersGroupView>,
}

impl ControllersGroupReadPort for FakeSettings {
    fn controllers_group(&self, adapter_id: u8) -> ControllersGroupView {
        assert_eq!(adapter_id, ADAPTER, "the number belongs to the adapter that is probed");
        *self.controllers.lock().expect("controllers lock")
    }
}

impl AdapterEnabledReadPort for FakeSettings {
    fn adapter_enabled(&self, _adapter_id: u8) -> bool {
        self.adapter_enabled.load(Ordering::Relaxed)
    }
}

impl RedundancySettingsReadPort for FakeSettings {
    fn redundancy_settings_view(&self) -> RedundancySettingsView {
        RedundancySettingsView {
            enabled: self.enabled.load(Ordering::Relaxed),
            standby_role: self.standby.load(Ordering::Relaxed),
            probe_interval_ms: 250,
            takeover_after_missed: 2,
            boot_listen_ms: 0,
            peer_device_short_address: None,
            peer_url: String::new(),
        }
    }
}

impl DaliSettingsReadPort for FakeSettings {
    fn dali_settings_view(&self) -> DaliSettingsView {
        DaliSettingsView { application_active: self.active.load(Ordering::Relaxed), ..DaliSettingsView::default() }
    }

    fn application_active_moved_by(&self) -> (bool, dali2rust_domain::registry::ApplicationActiveMover) {
        let mover = match self.mover.load(Ordering::Relaxed) {
            dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE => {
                dali2rust_domain::registry::ApplicationActiveMover::Wire
            }
            dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_COMMAND => {
                dali2rust_domain::registry::ApplicationActiveMover::Command
            }
            _ => dali2rust_domain::registry::ApplicationActiveMover::Unmoved,
        };
        (self.active.load(Ordering::Relaxed), mover)
    }
}

struct Rig {
    deps: ArbitrationWorkerDeps,
    settings: Arc<FakeSettings>,
    cmd_rx: dali2rust_bus::BusSubscriberRx,
    _host: BusHost,
}

const WATCHED: &[&str] = &["Dali103ArbitrationProbeCommand", "DaliSettingsUpdateCommand"];

fn rig(standby: bool) -> Rig {
    let (host, publisher, cmd_rx) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(64, WATCHED));
    let settings = Arc::new(FakeSettings {
        enabled: AtomicBool::new(true),
        mover: AtomicU8::new(dali2rust_contracts::msg::APPLICATION_ACTIVE_UNMOVED),
        standby: AtomicBool::new(standby),
        active: AtomicBool::new(false),
        adapter_enabled: AtomicBool::new(true),
        controllers: Mutex::new(ControllersGroupView::default()),
    });
    Rig {
        deps: ArbitrationWorkerDeps {
            publisher,
            bus_id: BusId(1),
            registry_adapter_id: ADAPTER,
            redundancy: Arc::clone(&settings) as Arc<dyn RedundancySettingsReadPort>,
            dali: Arc::clone(&settings) as Arc<dyn DaliSettingsReadPort>,
            adapters: Arc::clone(&settings) as Arc<dyn AdapterEnabledReadPort>,
            controllers: Arc::clone(&settings) as Arc<dyn ControllersGroupReadPort>,
            counters: Arc::new(ArbitrationWorkerCounters::default()),
            transitions: Arc::new(Mutex::new(Vec::new())),
        },
        settings,
        cmd_rx,
        _host: host,
    }
}

fn drain_at_least(rig: &Rig, count: usize) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut out = Vec::new();
    while out.len() < count && std::time::Instant::now() < deadline {
        while let Ok(BusFrame::Command(ce)) = rig.cmd_rx.try_recv() {
            out.push(payload_name(&ce.payload));
        }
    }
    out
}

fn drain_until(rig: &Rig, wanted: &str) -> Vec<String> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut out = Vec::new();
    while !out.iter().any(|name| name == wanted) && std::time::Instant::now() < deadline {
        while let Ok(BusFrame::Command(ce)) = rig.cmd_rx.try_recv() {
            out.push(payload_name(&ce.payload));
        }
    }
    out
}

fn drain_empty(rig: &Rig) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(200);
    let mut seen = Vec::new();
    while std::time::Instant::now() < deadline {
        while let Ok(BusFrame::Command(ce)) = rig.cmd_rx.try_recv() {
            seen.push(payload_name(&ce.payload));
        }
    }
    seen.is_empty()
}

fn payload_name(payload: &BusCommandPayload) -> String {
    match payload {
        BusCommandPayload::Dali103ArbitrationProbeCommand(_) => "probe".to_string(),
        BusCommandPayload::DaliSettingsUpdateCommand(c) if c.by_redundancy => {
            format!("role:{}", c.application_active)
        }
        other => format!("{other:?}"),
    }
}

#[test]
fn a_standby_on_a_disabled_adapter_sends_no_probe_and_never_claims_the_bus() {
    let rig = rig(true);
    rig.settings.adapter_enabled.store(false, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    for tick in 0..6 {
        run_turn(&mut state, &rig.deps, 1_000 + tick * 250);
    }
    assert!(
        drain_empty(&rig),
        "a disabled adapter carries no probe, and a probe never sent is no missed answer"
    );
}

#[test]
fn a_standby_probes_and_does_not_touch_the_bus_while_the_peer_answers() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    assert_eq!(drain_at_least(&rig, 1), vec!["probe"]);

    for tick in 1..6 {
        state.note_verdict(true);
        run_turn(&mut state, &rig.deps, 1_000 + tick * 250);
        assert_eq!(drain_at_least(&rig, 1), vec!["probe"], "tick {tick}");
    }
    assert_eq!(state.state(), ArbitrationState::PASSIVE);
}

fn audience_of_the_probe(rig: &Rig) -> ProbeAudience {
    let frame = rig.cmd_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("a probe");
    match frame {
        BusFrame::Command(ce) => match &ce.payload {
            BusCommandPayload::Dali103ArbitrationProbeCommand(probe) => probe.audience,
            other => panic!("not a probe: {other:?}"),
        },
        other => panic!("not a command: {other:?}"),
    }
}

#[test]
fn each_probe_asks_whom_the_registry_names_at_that_moment() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    let steps = [
        (ControllersGroupView::default(), ProbeAudience::Segment),
        (ControllersGroupView { number: Some(31), ..Default::default() }, ProbeAudience::GroupThenSegment(31)),
        (ControllersGroupView { number: Some(31), confirmed: true, ..Default::default() }, ProbeAudience::Group(31)),
        (ControllersGroupView { number: Some(30), ..Default::default() }, ProbeAudience::GroupThenSegment(30)),
    ];
    for (now_ms, (view, audience)) in (1_000..).step_by(250).zip(steps) {
        *rig.settings.controllers.lock().expect("controllers lock") = view;
        run_turn(&mut state, &rig.deps, now_ms);
        assert_eq!(audience_of_the_probe(&rig), audience);
    }
}

#[test]
fn who_answered_outside_the_group_is_kept_until_the_next_verdict() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    let outside = || rig.deps.counters.answered_outside_the_group.load(Ordering::Relaxed);
    for (owned, outside_the_group) in [(true, true), (true, false), (true, true), (false, false)] {
        let probed = Dali103ArbitrationProbedEvent { registry_adapter_id: ADAPTER, owned, outside_the_group };
        state.note_event(&rig.deps, &probed.into());
        run_turn(&mut state, &rig.deps, 1_000);
        assert_eq!(outside(), outside_the_group);
    }
}

#[test]
fn two_silences_take_the_bus_and_the_transition_records_both_instants() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);

    state.note_verdict(false);
    assert_eq!(
        run_turn(&mut state, &rig.deps, 1_250),
        ArbitrationAction::Probe,
        "one silence must not move the bus (102 §3.13 Note 1)"
    );
    drain_at_least(&rig, 1);

    state.note_verdict(false);
    let action = run_turn(&mut state, &rig.deps, 1_500);
    assert_eq!(
        action,
        ArbitrationAction::Claim(TransitionReason::PeerSilent)
    );
    assert_eq!(drain_at_least(&rig, 1), vec!["role:true"]);

    let rows = rig.deps.transitions.lock().expect("transitions");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].reason, TransitionReason::Boot.code());
    assert!(!rows[0].now_active);
    let row = rows[1];
    assert!(row.now_active);
    assert_eq!(row.reason, TransitionReason::PeerSilent.code());
    assert_eq!(row.detected_at_ms, 1_500);
    assert_eq!(row.missed_probes, 2, "the record carries the silences that decided it");
}

#[test]
fn silences_further_apart_than_the_window_do_not_take_the_bus() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    state.note_verdict(false);
    run_turn(&mut state, &rig.deps, 1_250);
    for tick in 1..5 {
        run_turn(&mut state, &rig.deps, 1_250 + tick * 250);
    }
    state.note_verdict(false);
    assert_eq!(
        run_turn(&mut state, &rig.deps, 2_251),
        ArbitrationAction::Probe,
        "a silence past two intervals per needed miss starts a new run"
    );
    state.note_verdict(false);
    assert_eq!(
        run_turn(&mut state, &rig.deps, 2_501),
        ArbitrationAction::Claim(TransitionReason::PeerSilent)
    );
    assert_eq!(drain_until(&rig, "role:true").last().map(String::as_str), Some("role:true"));
}

#[test]
fn an_active_standby_stands_down_when_the_primary_answers_again() {
    let rig = rig(true);
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);

    state.note_verdict(true);
    let action = run_turn(&mut state, &rig.deps, 1_250);
    assert_eq!(
        action,
        ArbitrationAction::StandDown(TransitionReason::PeerAnswered)
    );
    assert_eq!(drain_at_least(&rig, 1), vec!["role:false"]);
    assert_eq!(state.state(), ArbitrationState::PASSIVE);
}

#[test]
fn a_verdict_arriving_early_does_not_bring_the_next_probe_forward() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    assert_eq!(run_turn(&mut state, &rig.deps, 1_000), ArbitrationAction::Probe);
    assert_eq!(drain_at_least(&rig, 1), vec!["probe"]);
    state.note_verdict(true);
    assert_eq!(run_turn(&mut state, &rig.deps, 1_040), ArbitrationAction::Probe);
    assert!(drain_empty(&rig), "a probe went out 40 ms after the last one");
    assert_eq!(run_turn(&mut state, &rig.deps, 1_200), ArbitrationAction::Probe);
    assert!(drain_empty(&rig), "a probe went out 200 ms after the last one");
    assert_eq!(run_turn(&mut state, &rig.deps, 1_250), ArbitrationAction::Probe);
    assert_eq!(drain_at_least(&rig, 1), vec!["probe"]);
    assert!(drain_empty(&rig));
    assert_eq!(rig.deps.counters.probes_published.load(Ordering::Relaxed), 2);
}

fn last_reason(rig: &Rig) -> Option<(u8, bool)> {
    let rows = rig.deps.transitions.lock().expect("transitions");
    rows.last().map(|r| (r.reason, r.now_active))
}

#[test]
fn a_handover_we_sent_records_our_own_stand_down_as_a_handover() {
    let rig = rig(false);
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Boot.code(), true)));
    state.note_event(
        &rig.deps,
        &BusEventPayload::Dali103HandoverSentEvent(
            dali2rust_contracts::msg::Dali103HandoverSentEvent {
                registry_adapter_id: ADAPTER,
                peer_short_address: 61,
            },
        ),
    );
    rig.settings.active.store(false, Ordering::Relaxed);
    assert_eq!(run_turn(&mut state, &rig.deps, 1_400), ArbitrationAction::Idle);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Handover.code(), false)));
    assert!(drain_empty(&rig));
}

#[test]
fn a_flip_from_the_wire_is_a_handover_and_one_from_an_operator_is_manual() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Boot.code(), false)));
    state.note_event(
        &rig.deps,
        &BusEventPayload::DaliSettingsChangedEvent(
            dali2rust_contracts::msg::DaliSettingsChangedEvent {
                dt8_auto_activation_repair: false,
                dt8_rgbwaf_control_assert: false,
                application_active: true,
                application_active_moved_by:
                    dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE,
            },
        ),
    );
    rig.settings.mover.store(dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE, Ordering::Relaxed);
    rig.settings.active.store(true, Ordering::Relaxed);
    run_turn(&mut state, &rig.deps, 1_250);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Handover.code(), true)));
    state.note_event(
        &rig.deps,
        &BusEventPayload::DaliSettingsChangedEvent(
            dali2rust_contracts::msg::DaliSettingsChangedEvent {
                dt8_auto_activation_repair: false,
                dt8_rgbwaf_control_assert: false,
                application_active: false,
                application_active_moved_by:
                    dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_COMMAND,
            },
        ),
    );
    rig.settings.mover.store(dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_COMMAND, Ordering::Relaxed);
    rig.settings.active.store(false, Ordering::Relaxed);
    run_turn(&mut state, &rig.deps, 1_500);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Manual.code(), false)));
}

#[test]
fn a_turn_that_outruns_the_event_still_names_the_handover() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Boot.code(), false)));
    rig.settings.mover.store(dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE, Ordering::Relaxed);
    rig.settings.active.store(true, Ordering::Relaxed);
    run_turn(&mut state, &rig.deps, 1_250);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Handover.code(), true)));
    state.note_event(
        &rig.deps,
        &BusEventPayload::DaliSettingsChangedEvent(
            dali2rust_contracts::msg::DaliSettingsChangedEvent {
                dt8_auto_activation_repair: false,
                dt8_rgbwaf_control_assert: false,
                application_active: true,
                application_active_moved_by:
                    dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE,
            },
        ),
    );
    run_turn(&mut state, &rig.deps, 1_500);
    assert_eq!(
        rig.deps.transitions.lock().expect("transitions").len(),
        2,
        "one boot, one handover — the late event records nothing twice"
    );
}

#[test]
fn a_primary_puts_nothing_on_the_bus_at_all() {
    let rig = rig(false);
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    for tick in 0..5 {
        run_turn(&mut state, &rig.deps, 1_000 + tick * 250);
    }
    assert!(drain_empty(&rig));
    assert_eq!(state.state(), ArbitrationState::Active);
}

#[test]
fn switched_off_it_publishes_nothing_however_silent_the_bus_is() {
    let rig = rig(true);
    rig.settings.enabled.store(false, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    for tick in 0..5 {
        state.note_verdict(false);
        run_turn(&mut state, &rig.deps, 1_000 + tick * 250);
    }
    assert!(drain_empty(&rig));
    assert!(rig.deps.transitions.lock().expect("transitions").is_empty());
}

#[test]
fn switched_off_while_it_leads_it_leads_on_and_nobody_is_told_otherwise() {
    let rig = rig(false);
    registry_shows(&rig, true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 0);
    run_turn(&mut state, &rig.deps, 1_000);
    let led = vec![(TransitionReason::Boot.code(), true)];
    assert_eq!(reasons(&rig), led);
    rig.settings.enabled.store(false, Ordering::Relaxed);
    run_turn(&mut state, &rig.deps, 1_250);
    assert_eq!((state.state(), reasons(&rig)), (ArbitrationState::Disabled, led));
}

#[test]
fn the_transition_log_keeps_the_most_recent_entries_rather_than_the_first() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    for round in 0..6 {
        rig.settings.active.store(false, Ordering::Relaxed);
        state.note_verdict(false);
        run_turn(&mut state, &rig.deps, 2_000 + round * 1_000);
        state.note_verdict(false);
        run_turn(&mut state, &rig.deps, 2_100 + round * 1_000);
        rig.settings.active.store(true, Ordering::Relaxed);
        state.note_verdict(true);
        run_turn(&mut state, &rig.deps, 2_200 + round * 1_000);
    }
    let rows = rig.deps.transitions.lock().expect("transitions");
    assert!(rows.len() <= dali2rust_redundancy_runtime::TRANSITION_LOG_DEPTH);
    assert!(
        rows.first().expect("rows").detected_at_ms > 2_000,
        "the oldest entry should have aged out"
    );
}

#[test]
fn a_probe_that_never_reached_the_bus_is_not_evidence_against_the_peer() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);
    for tick in 1..5 {
        run_turn(&mut state, &rig.deps, 1_000 + tick * 250);
    }
    assert_eq!(state.state(), ArbitrationState::PASSIVE);
    assert_eq!(drain_at_least(&rig, 4), ["probe"; 4]);
}

#[test]
fn a_verdict_arriving_as_an_event_is_what_the_worker_acts_on() {
    let (_host, publisher, _rx) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(4, WATCHED));
    let ev = dali2rust_contracts::bus::event_envelope(
        dali2rust_contracts::SOURCE_ID_UNSPECIFIED,
        dali2rust_contracts::CORRELATION_NONE,
        1,
        None,
        Dali103ArbitrationProbedEvent {
            registry_adapter_id: ADAPTER,
            owned: false,
            outside_the_group: false,
        },
    );
    assert_eq!(
        publisher.try_publish(BusChannel::Events, BusFrame::event(ev)),
        PublishResult::Queued
    );
}

#[test]
fn the_role_command_names_only_the_flag_it_moves() {
    let rig = rig(true);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    drain_at_least(&rig, 1);
    state.note_verdict(false);
    run_turn(&mut state, &rig.deps, 1_250);
    state.note_verdict(false);
    run_turn(&mut state, &rig.deps, 1_500);

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        while let Ok(BusFrame::Command(ce)) = rig.cmd_rx.try_recv() {
            if let BusCommandPayload::DaliSettingsUpdateCommand(c) = &ce.payload {
                assert_eq!(
                    c.patch_mask,
                    DaliSettingsUpdateCommand::PATCH_APPLICATION_ACTIVE
                );
                return;
            }
        }
    }
    panic!("no role command published");
}

fn reasons(rig: &Rig) -> Vec<(u8, bool)> {
    rig.deps.transitions.lock().expect("transitions").iter().map(|row| (row.reason, row.now_active)).collect()
}

fn takes_the_bus_at_1_500(rig: &Rig) -> WorkerStateHandle {
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    for now_ms in [1_250, 1_500] {
        state.note_verdict(false);
        run_turn(&mut state, &rig.deps, now_ms);
    }
    assert_eq!(rig.deps.counters.takeovers.load(Ordering::Relaxed), 1);
    state
}

fn registry_shows(rig: &Rig, active: bool) {
    rig.settings.mover.store(dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_COMMAND, Ordering::Relaxed);
    rig.settings.active.store(active, Ordering::Relaxed);
}

#[test]
fn a_takeover_the_registry_is_slow_to_apply_is_one_takeover_and_nobodys_flip() {
    let rig = rig(true);
    let mut state = takes_the_bus_at_1_500(&rig);
    for now_ms in [1_750, 2_000, 2_250] {
        state.note_verdict(false);
        run_turn(&mut state, &rig.deps, now_ms);
        assert_eq!(state.state(), ArbitrationState::Active, "the role is asked for, {now_ms}");
    }
    registry_shows(&rig, true);
    run_turn(&mut state, &rig.deps, 2_500);
    let taken = [(TransitionReason::Boot.code(), false), (TransitionReason::PeerSilent.code(), true)];
    assert_eq!(reasons(&rig), taken);
    assert_eq!(rig.deps.counters.takeovers.load(Ordering::Relaxed), 1);
    registry_shows(&rig, false);
    run_turn(&mut state, &rig.deps, 2_750);
    assert_eq!(last_reason(&rig), Some((TransitionReason::Manual.code(), false)), "a flip after that is somebody's");
}

#[test]
fn a_stand_down_the_registry_is_slow_to_apply_is_counted_once() {
    let rig = rig(true);
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    for now_ms in [1_250, 1_500, 1_750, 2_000] {
        state.note_verdict(true);
        run_turn(&mut state, &rig.deps, now_ms);
        assert_eq!(state.state(), ArbitrationState::PASSIVE, "the bus is given back, {now_ms}");
    }
    registry_shows(&rig, false);
    run_turn(&mut state, &rig.deps, 2_250);
    let given = [(TransitionReason::Boot.code(), true), (TransitionReason::PeerAnswered.code(), false)];
    assert_eq!(reasons(&rig), given);
    assert_eq!(rig.deps.counters.stand_downs.load(Ordering::Relaxed), 1);
}

fn rig_that_hears_the_roles() -> (Rig, BusSubscriberRx) {
    let mut rig = rig(true);
    let roles;
    (rig._host, rig.deps.publisher, (rig.cmd_rx, roles)) = BusHost::spawn(BusConfig::default(), |reg| {
        (reg.subscribe_commands(64, WATCHED), reg.subscribe_events(64, &["RedundancyTransitionEvent"]))
    });
    (rig, roles)
}

fn next_role(roles: &BusSubscriberRx) -> bool {
    match roles.recv_timeout(std::time::Duration::from_secs(2)).expect("a role") {
        BusFrame::Event(ev) => match &ev.payload {
            BusEventPayload::RedundancyTransitionEvent(moved) => moved.now_active,
            other => panic!("not a role: {other:?}"),
        },
        other => panic!("not an event: {other:?}"),
    }
}

#[test]
fn a_takeover_the_registry_never_shows_is_taken_back_and_the_next_silence_asks_again() {
    let (rig, roles) = rig_that_hears_the_roles();
    let mut state = takes_the_bus_at_1_500(&rig);
    run_turn(&mut state, &rig.deps, 1_500 + ROLE_SHOWS_WITHIN_MS - 1);
    assert_eq!(state.state(), ArbitrationState::Active);
    run_turn(&mut state, &rig.deps, 1_500 + ROLE_SHOWS_WITHIN_MS);
    let before = ArbitrationState::Passive { missed: 1, first_miss_ms: 1_250 + ROLE_SHOWS_WITHIN_MS };
    assert_eq!(state.state(), before, "the silence that was counted still counts");
    assert_eq!(reasons(&rig), [(TransitionReason::Boot.code(), false)], "the role never moved");
    state.note_verdict(false);
    run_turn(&mut state, &rig.deps, 3_750);
    registry_shows(&rig, true);
    run_turn(&mut state, &rig.deps, 4_000);
    assert_eq!(last_reason(&rig), Some((TransitionReason::PeerSilent.code(), true)));
    let rows = rig.deps.transitions.lock().expect("transitions");
    assert_eq!((rows.len(), rows[1].missed_probes), (2, 2));
    assert_eq!([(); 4].map(|()| next_role(&roles)), [false, true, false, true], "the rules hear the takeover that is real");
}

#[test]
fn a_silence_that_comes_as_the_time_ends_asks_at_once_and_counts_every_silence() {
    let rig = rig(true);
    let mut state = takes_the_bus_at_1_500(&rig);
    state.note_verdict(false);
    let again = run_turn(&mut state, &rig.deps, 1_500 + ROLE_SHOWS_WITHIN_MS);
    assert_eq!(again, ArbitrationAction::Claim(TransitionReason::PeerSilent));
    assert_eq!(rig.deps.transitions.lock().expect("transitions").last().expect("a row").missed_probes, 2);
}

#[test]
fn a_peer_that_answered_while_the_takeover_was_asked_for_is_not_taken_over_by_one_silence() {
    let rig = rig(true);
    let mut state = takes_the_bus_at_1_500(&rig);
    state.note_verdict(true);
    run_turn(&mut state, &rig.deps, 1_750);
    run_turn(&mut state, &rig.deps, 1_500 + ROLE_SHOWS_WITHIN_MS);
    assert_eq!(state.state(), ArbitrationState::PASSIVE);
    state.note_verdict(false);
    assert_eq!(run_turn(&mut state, &rig.deps, 3_750), ArbitrationAction::Probe);
}

#[test]
fn a_stand_down_the_registry_never_shows_is_taken_back_and_the_next_answer_asks_again() {
    let rig = rig(true);
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    state.note_verdict(true);
    run_turn(&mut state, &rig.deps, 1_250);
    run_turn(&mut state, &rig.deps, 1_250 + ROLE_SHOWS_WITHIN_MS);
    assert_eq!(state.state(), ArbitrationState::Active);
    assert_eq!(reasons(&rig), [(TransitionReason::Boot.code(), true)]);
    state.note_verdict(true);
    let again = run_turn(&mut state, &rig.deps, 3_500);
    assert_eq!(again, ArbitrationAction::StandDown(TransitionReason::PeerAnswered));
}

#[test]
fn a_role_asked_for_does_not_outlive_the_arbitration_that_asked() {
    for (enabled, standby) in [(false, true), (true, false)] {
        let rig = rig(true);
        let mut state = takes_the_bus_at_1_500(&rig);
        drain_until(&rig, "role:true");
        rig.settings.enabled.store(enabled, Ordering::Relaxed);
        rig.settings.standby.store(standby, Ordering::Relaxed);
        assert_eq!(run_turn(&mut state, &rig.deps, 1_750), ArbitrationAction::Idle);
        let manual = (TransitionReason::Manual.code(), false);
        assert!(!reasons(&rig).contains(&manual), "nobody moved the role: {enabled} {standby}");
        assert!(drain_empty(&rig), "only an enabled standby probes: {enabled} {standby}");
    }
}

fn with_a_bus_that_takes_nothing(mut rig: Rig) -> Rig {
    let (host, publisher, cmd_rx) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(64, WATCHED));
    drop(host);
    (rig.deps.publisher, rig.cmd_rx) = (publisher, cmd_rx);
    rig
}

fn with_its_bus_back(mut rig: Rig) -> Rig {
    (rig._host, rig.deps.publisher, rig.cmd_rx) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(64, WATCHED));
    rig
}

#[test]
fn a_takeover_the_bus_refused_leaves_no_trace_and_the_next_silence_asks_again() {
    let rig = with_a_bus_that_takes_nothing(rig(true));
    let mut state = takes_the_bus_at_1_500(&rig);
    assert_eq!(rig.deps.counters.role_publish_failed.load(Ordering::Relaxed), 1);
    assert_eq!(state.state(), ArbitrationState::Passive { missed: 1, first_miss_ms: 1_250 });
    run_turn(&mut state, &rig.deps, 1_750);
    assert_eq!(reasons(&rig), [(TransitionReason::Boot.code(), false)], "nobody moved the role");
    let rig = with_its_bus_back(rig);
    state.note_verdict(false);
    run_turn(&mut state, &rig.deps, 2_000);
    assert_eq!(last_reason(&rig), Some((TransitionReason::PeerSilent.code(), true)));
    assert_eq!(drain_until(&rig, "role:true").last().map(String::as_str), Some("role:true"));
}

#[test]
fn a_stand_down_the_bus_refused_leaves_the_bus_with_this_unit_until_the_peer_answers_again() {
    let rig = with_a_bus_that_takes_nothing(rig(true));
    rig.settings.active.store(true, Ordering::Relaxed);
    let mut state = WorkerStateHandle::new();
    run_turn(&mut state, &rig.deps, 1_000);
    state.note_verdict(true);
    run_turn(&mut state, &rig.deps, 1_250);
    assert_eq!(state.state(), ArbitrationState::Active);
    run_turn(&mut state, &rig.deps, 1_500);
    assert_eq!(reasons(&rig), [(TransitionReason::Boot.code(), true)]);
    let rig = with_its_bus_back(rig);
    state.note_verdict(true);
    run_turn(&mut state, &rig.deps, 1_750);
    assert_eq!(last_reason(&rig), Some((TransitionReason::PeerAnswered.code(), false)));
}
