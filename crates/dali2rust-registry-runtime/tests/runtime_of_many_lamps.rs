mod support;

use std::time::{Duration, Instant};

use dali2rust_bus::{BusFrame, BusId, BURST_BATCH, BURST_PAUSE};
use dali2rust_contracts::bus::{command_envelope, event_envelope};
use dali2rust_contracts::msg::{
    BusCommandPayload, BusEventPayload, DaliSceneRecalledEvent, DaliTargetScope, DeliveryStatus, DeviceType, IdSet, LastDapcSource, LevelTransition, LightSetpoint, Origin, RegistryLevelTransitionCommand,
    RegistryRuntimeUpdateCommand, RuntimeObservation, RuntimeRegistryUpdateEntry, RuntimeSource,
    RuntimeStateChangedEvent, VirtualLampBindCommand,
};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{HaPublishReadPort, VirtualLampReadPort};
use dali2rust_test_support::wait_until;
use support::{
    assert_exec_failed_msg, core_view_of, publish_cmd, publish_event, recv_confirm_for, recv_runtime_state_changed,
    seed_physical_via_discovery, spawn_registry_stack, RegistryTestStack,
};

const WAIT: Duration = Duration::from_secs(2);
const SILENCE: Duration = Duration::from_millis(200);
const LINE: u8 = 64;
const ROOM_FOR_EVERY_EVENT: usize = 256;
const FIRST_LAMP: u8 = 10;
const LAMPS: u8 = 4;
const SCENE: u8 = 5;
const FIRST_COMMAND: u64 = 1_000;
const OBSERVED_AT_MS: u64 = 12_345;

fn send(stack: &RegistryTestStack, correlation_id: u64, command: impl Into<BusCommandPayload>) {
    let envelope = command_envelope(SOURCE_ID_UNSPECIFIED, correlation_id, BusId::default().0, Some(Origin::Internal), command);
    publish_cmd(&stack.publisher, envelope);
}

fn bind(stack: &RegistryTestStack, lamp: u8, short: u8) {
    seed_physical_via_discovery(&stack.publisher, u64::from(short) + 1, short, DeviceType::Dt6Led, &stack.store);
    send(stack, 0, VirtualLampBindCommand { adapter_id: 0, virtual_lamp_id: lamp, physical_short_address: short });
    wait_until(|| stack.store.virtual_lamp_view(0, lamp).binding_short == Some(short), WAIT);
}

fn four_lamps_on_the_first_shorts() -> (RegistryTestStack, IdSet) {
    let stack = spawn_registry_stack(1, 64);
    for short in 0..LAMPS {
        bind(&stack, FIRST_LAMP + short, short);
    }
    (stack, (FIRST_LAMP..FIRST_LAMP + LAMPS).collect())
}

fn bind_a_line(stack: &RegistryTestStack) -> IdSet {
    (0..LINE).inspect(|lamp| {
        bind(stack, *lamp, *lamp);
        while stack.ev_rx.try_recv().is_ok() {}
    }).collect()
}

fn level_of(lamps: IdSet, level: u8) -> RegistryRuntimeUpdateCommand {
    let entry = RuntimeRegistryUpdateEntry::sniffer_level(0, level, OBSERVED_AT_MS);
    RegistryRuntimeUpdateCommand::internal(0, RuntimeRegistryUpdateEntry { virtual_lamps: lamps, ..entry })
}

fn absence_of(lamps: IdSet) -> RegistryRuntimeUpdateCommand {
    let entry = RuntimeRegistryUpdateEntry {
        virtual_lamps: lamps,
        setpoint: Some(LightSetpoint::default()),
        observation: Some(RuntimeObservation::device_absent(RuntimeSource::Readback)),
        source: RuntimeSource::Readback,
        ..RuntimeRegistryUpdateEntry::default()
    };
    RegistryRuntimeUpdateCommand::internal(0, entry)
}

fn last_active_level_of(lamps: IdSet) -> RegistryLevelTransitionCommand {
    RegistryLevelTransitionCommand {
        adapter_id: 0,
        virtual_lamps: lamps,
        short_address: None,
        transition: LevelTransition::GoToLastActiveLevel,
        observation: Some(RuntimeObservation::sniffer_timestamped(OBSERVED_AT_MS)),
        source: RuntimeSource::Sniffer,
        observed_at_mono_ms: None,
        hold_hcl: true,
    }
}

fn no_more_states(stack: &RegistryTestStack, correlation_id: u64) -> bool {
    let frames = std::iter::from_fn(|| stack.ev_rx.recv_timeout(SILENCE).ok());
    let mut told = frames.filter(|frame| matches!(frame, BusFrame::Event(event) if event.meta.correlation_id == correlation_id));
    told.next().is_none()
}

fn recv_state_of(stack: &RegistryTestStack, correlation_id: u64) -> RuntimeStateChangedEvent {
    let deadline = Instant::now() + WAIT;
    while let Ok(frame) = stack.ev_rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        let BusFrame::Event(event) = frame else { continue };
        if let (true, BusEventPayload::RuntimeStateChangedEvent(told)) = (event.meta.correlation_id == correlation_id, &event.payload) {
            return told.clone();
        }
    }
    panic!("no more states of {correlation_id}");
}

fn is_confirmed(stack: &RegistryTestStack, correlation_id: u64) -> bool {
    recv_confirm_for(&stack.conf_rx, correlation_id).status == DeliveryStatus::Ok
}

#[test]
fn lamps_that_ended_alike_are_told_in_one_event() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    send(&stack, FIRST_COMMAND, level_of(lamps, 120));

    let told = recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND);
    assert_eq!((told.virtual_lamps, told.short_addresses), (lamps, (0..LAMPS).collect()));
    assert_eq!(told.state_setpoint.level, Some(120));
    assert!(no_more_states(&stack, FIRST_COMMAND));
    assert!(is_confirmed(&stack, FIRST_COMMAND));
}

#[test]
fn a_full_line_is_one_event() {
    let stack = spawn_registry_stack(1, 64);
    let line = bind_a_line(&stack);
    send(&stack, FIRST_COMMAND, level_of(line, 120));

    let told = recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND);
    assert_eq!((told.virtual_lamps, told.short_addresses), (line, line));
    assert!(no_more_states(&stack, FIRST_COMMAND));
}

#[test]
fn lamps_that_ended_differently_are_told_apart_and_none_twice() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    send(&stack, FIRST_COMMAND, level_of([FIRST_LAMP, FIRST_LAMP + 1].into_iter().collect(), 137));
    send(&stack, FIRST_COMMAND + 1, level_of([FIRST_LAMP + 2, FIRST_LAMP + 3].into_iter().collect(), 90));
    send(&stack, FIRST_COMMAND + 2, level_of(lamps, 0));
    send(&stack, FIRST_COMMAND + 3, last_active_level_of(lamps));

    let first = recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND + 3);
    let second = recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND + 3);
    let named = |told: &RuntimeStateChangedEvent| (told.state_setpoint.level, told.virtual_lamps.iter().collect::<Vec<u8>>());
    assert_eq!(named(&first), (Some(137), vec![FIRST_LAMP, FIRST_LAMP + 1]));
    assert_eq!(named(&second), (Some(90), vec![FIRST_LAMP + 2, FIRST_LAMP + 3]));
    assert!(no_more_states(&stack, FIRST_COMMAND + 3));
}

#[test]
fn a_line_of_different_lamps_is_told_whole_and_in_paced_batches() {
    let stack = spawn_registry_stack(1, ROOM_FOR_EVERY_EVENT);
    let line = bind_a_line(&stack);
    for lamp in line.iter() {
        send(&stack, 0, level_of(IdSet::one(lamp), lamp + 1));
        wait_until(|| core_view_of(&stack.store, lamp).state.level == Some(lamp + 1), WAIT);
    }
    let started = Instant::now();
    send(&stack, FIRST_COMMAND, last_active_level_of(line));

    let told = line.iter().map(|_| recv_state_of(&stack, FIRST_COMMAND).virtual_lamps);
    assert_eq!(told.fold(IdSet::EMPTY, IdSet::union), line, "no lamp's event is lost in the burst");
    let pauses = u32::from(LINE) / BURST_BATCH - 1;
    assert!(started.elapsed() >= BURST_PAUSE * pauses, "{pauses} pauses in {:?}", started.elapsed());
}

#[test]
fn only_the_lamps_that_changed_are_told() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    send(&stack, FIRST_COMMAND, absence_of(IdSet::one(FIRST_LAMP)));
    recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND);
    send(&stack, FIRST_COMMAND + 1, absence_of(lamps));

    let told = recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND + 1);
    assert_eq!(told.virtual_lamps, (FIRST_LAMP + 1..FIRST_LAMP + LAMPS).collect());
    send(&stack, FIRST_COMMAND + 2, absence_of(lamps));
    assert!(is_confirmed(&stack, FIRST_COMMAND + 2), "nothing to change is not a failure");
    assert!(no_more_states(&stack, FIRST_COMMAND + 2));
}

#[test]
fn an_unbound_lamp_among_bound_ones_neither_stops_them_nor_is_named() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    send(&stack, FIRST_COMMAND, level_of(lamps.union(IdSet::one(40)), 120));

    assert_eq!(recv_runtime_state_changed(&stack.ev_rx, FIRST_COMMAND).virtual_lamps, lamps);
    assert!(is_confirmed(&stack, FIRST_COMMAND));
    send(&stack, FIRST_COMMAND + 1, level_of([40, 41].into_iter().collect(), 120));
    assert_exec_failed_msg(&recv_confirm_for(&stack.conf_rx, FIRST_COMMAND + 1), "vl_unbound");
}

#[test]
fn a_command_that_reached_no_lamp_leaves_the_scene_of_the_line_standing() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    let recalled = DaliSceneRecalledEvent {
        registry_adapter_id: 0,
        scope: DaliTargetScope::Broadcast,
        short_address: 0,
        group_id: 0,
        scene_id: SCENE,
        error: None,
        recalled_at_mono_ms: 1,
        source: RuntimeSource::Api,
        hold_hcl: true,
        virtual_lamp_id: None,
    };
    publish_event(&stack.publisher, event_envelope(SOURCE_ID_UNSPECIFIED, 0, BusId::default().0, Some(Origin::Internal), recalled));
    wait_until(|| stack.store.ha_active_scene(0) == Some(SCENE), WAIT);

    let commanded = |lamps: IdSet| {
        let mut command = level_of(lamps, 120);
        command.update.last_dapc_source = Some(LastDapcSource::Sniffer);
        command
    };
    send(&stack, FIRST_COMMAND, commanded([40, 41].into_iter().collect()));
    assert_exec_failed_msg(&recv_confirm_for(&stack.conf_rx, FIRST_COMMAND), "vl_unbound");
    assert_eq!(stack.store.ha_active_scene(0), Some(SCENE));
    send(&stack, FIRST_COMMAND + 1, commanded(lamps));
    assert!(is_confirmed(&stack, FIRST_COMMAND + 1));
    assert_eq!(stack.store.ha_active_scene(0), None);
}

#[test]
fn a_short_address_goes_only_with_its_own_lamp() {
    let (stack, lamps) = four_lamps_on_the_first_shorts();
    for (correlation_id, named) in [(FIRST_COMMAND, lamps), (FIRST_COMMAND + 1, IdSet::one(FIRST_LAMP + 1))] {
        let mut command = level_of(named, 120);
        command.update.short_address = Some(0);
        send(&stack, correlation_id, command);
        assert_exec_failed_msg(&recv_confirm_for(&stack.conf_rx, correlation_id), "runtime_binding_mismatch");
    }
    assert_eq!(core_view_of(&stack.store, 0).state.level, None, "a refused fact changed nothing");
}

#[test]
fn a_short_address_no_line_has_is_refused() {
    let (stack, _) = four_lamps_on_the_first_shorts();
    let mut command = level_of(IdSet::EMPTY, 120);
    command.update.short_address = Some(LINE);
    send(&stack, FIRST_COMMAND, command);
    assert_exec_failed_msg(&recv_confirm_for(&stack.conf_rx, FIRST_COMMAND), "runtime_not_applied");
}
