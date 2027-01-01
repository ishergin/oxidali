use std::sync::atomic::{AtomicU32, Ordering};

use crate::runtime::registry::physical_devices::ReplacementOutcome;
use crate::runtime::registry::publish::{
    publish_button_port_mode_changed, publish_group_matrix_changed, publish_input_device_changed, publish_key_actions_changed, publish_key_save_ending,
    publish_physical_device_changed,
    publish_scene_matrix_changed, publish_unbound_lamps, publish_virtual_lamp_changed,
};
use crate::runtime::registry::buttons::Relisted;
use crate::runtime::registry::key_actions::SAVE_DROPPED;
use crate::runtime::registry::{ForeignGroupWrite, ForeignReach, ForeignSceneWrite, RegistryStore};
use crate::runtime::registry_worker::RegistryEventsCounters;
use dali2rust_bus::{BusFrame, BusId, BusPublisher};
use dali2rust_contracts::msg::{BusEventPayload, Dali103KeySavedEvent, ErrorCode, LevelSource, LevelTransition, OperationWorkerSignal};
use dali2rust_domain::key_actions::KeyActionsReadPort;
use dali2rust_domain::registry::SCENE_COUNT;

fn apply_and_publish_pd(
    publisher: &BusPublisher,
    corr: u64,
    registry_adapter_id: u8,
    short_address: u8,
    counter: &AtomicU32,
    apply: impl FnOnce() -> bool,
) {
    if !apply() {
        return;
    }
    publish_physical_device_changed(publisher, corr, registry_adapter_id, short_address);
    counter.fetch_add(1, Ordering::Relaxed);
}

fn follow_button(
    store: &RegistryStore,
    publisher: &BusPublisher,
    corr: u64,
    key: (u8, u8),
    evidence: Relisted,
    apply: impl FnOnce() -> Vec<(u8, u8)>,
) {
    let before = store.input_device_button(key.0, key.1);
    let keys_before = store.key_actions_revision();
    let changed = apply();
    let relisted = before.is_some_and(|before| store.relist_button(key, &before, evidence));
    let keys_moved = store.key_actions_revision() != keys_before;
    for (adapter_id, short_address) in changed {
        publish_input_device_changed(publisher, corr, adapter_id, short_address);
        if keys_moved {
            publish_key_actions_changed(publisher, corr, (adapter_id, short_address));
        }
    }
    if relisted {
        publish_button_port_mode_changed(publisher, corr, key);
    }
}

fn settle_key_save(store: &RegistryStore, (publisher, bus_id): (&BusPublisher, BusId), corr: u64, saved: &Dali103KeySavedEvent) {
    let settled = store.settle_key_action(corr);
    if let Ok(Some(device)) = settled {
        publish_key_actions_changed(publisher, corr, device);
    }
    let unfinished = saved.error.as_ref().map(|error| (error.code, error.message.as_str()));
    let ending = settled.err().map(|_dropped| (ErrorCode::Conflict, SAVE_DROPPED)).or(unfinished);
    publish_key_save_ending(publisher, corr, bus_id, ending);
}

fn follow_scene_evidence(
    store: &RegistryStore,
    publisher: &BusPublisher,
    corr: u64,
    aid: u8,
    sa: u8,
    chunk: &dali2rust_contracts::msg::DaliAttributeReadChunk,
) {
    let changed_mask = match *chunk {
        dali2rust_contracts::msg::DaliAttributeReadChunk::Scenes { .. } => {
            store.seed_scene_matrix_from_levels_read(aid, sa)
        }
        dali2rust_contracts::msg::DaliAttributeReadChunk::SceneColour { scene, .. } => {
            let followed = u16::from(store.seed_scene_rows_from_evidence(aid, sa, scene));
            followed.checked_shl(u32::from(scene)).unwrap_or(0)
        }
        _ => 0,
    };
    for scene_id in 0..SCENE_COUNT {
        if changed_mask & (1u16 << scene_id) != 0 {
            publish_scene_matrix_changed(publisher, corr, aid, scene_id);
        }
    }
}

pub(crate) const fn only_observes(payload: &BusEventPayload) -> bool {
    match payload {
        BusEventPayload::Dali103InstanceConfiguredEvent(body) => named_by_a_scan(body),
        BusEventPayload::Dali103ManualConfigReadEvent(body) => body.written == 0,
        BusEventPayload::Dali103ButtonSettingsReadEvent(body) => !body.written_here,
        payload => matches!(
            payload,
            BusEventPayload::DaliObservedFrameEvent(_)
                | BusEventPayload::DaliAttributesReadEvent(_)
                | BusEventPayload::DaliMemoryBankReadEvent(_)
                | BusEventPayload::DaliDiscoveryProgressEvent(_)
                | BusEventPayload::Dali103DeviceConfiguredEvent(_)
                | BusEventPayload::Dali103ScanStartedEvent(_)
                | BusEventPayload::Dali103ScanProgressEvent(_)
                | BusEventPayload::Dali103ButtonReadEvent(_)
                | BusEventPayload::Dali103ButtonStatusReadEvent(_)
                | BusEventPayload::Dali103ButtonStatisticsReadEvent(_)
                | BusEventPayload::Dali103ControllersGroupAnsweredEvent(_)
                | BusEventPayload::DaliInputEventObservedEvent(_)
                | BusEventPayload::DaliInputDeviceLifecycleEvent(_)
                | BusEventPayload::DaliInputManualConfigEvent(_)
        ),
    }
}

const fn named_by_a_scan(body: &dali2rust_contracts::msg::Dali103InstanceConfiguredEvent) -> bool {
    body.instance_type.is_some()
}

pub(crate) fn apply_event_frame(
    frame: BusFrame,
    publisher: &BusPublisher,
    bus_id: BusId,
    store: &RegistryStore,
    counters: &RegistryEventsCounters,
) {
    let Some(ev) = frame.event_for(bus_id) else {
        return;
    };
    let corr = ev.meta.correlation_id;

    dispatch_registry_event(&ev.payload, publisher, bus_id, corr, store, counters);
}

dali2rust_contracts::dispatch_bus_events! {
    pub const REGISTRY_EVENTS_HANDLED_EVENTS;
    fn dispatch_registry_event(
        payload: &BusEventPayload,
        publisher: &BusPublisher,
        bus_id: BusId,
        corr: u64,
        store: &RegistryStore,
        counters: &RegistryEventsCounters,
    );
    payload = payload;
    ignored = { counters.ignored_events.fetch_add(1, Ordering::Relaxed); };
    DaliSceneRecalledEvent(body) => {
        if body.error.is_none() {
            store.note_scene_recalled(body.registry_adapter_id, body.scene_id, body.scope);
            counters.scene_recalls_noted.fetch_add(1, Ordering::Relaxed);
        }
    },
    DaliTargetStateAppliedEvent(body) => {
        note_mass_commanded(
            store,
            body.registry_adapter_id,
            body.scope,
            body.group_id,
            Some(&body.setpoint).filter(|_| body.level_source != LevelSource::OutsideTheRooms),
        );
    },
    DaliLevelTransitionAppliedEvent(body) => {
        if let Some(on) = transition_power(body.transition) {
            note_mass_power(store, body.registry_adapter_id, body.scope, body.group_id, on);
        }
    },
    DaliObservedFrameEvent(body) => {
        match body.observed_kind {
            dali2rust_contracts::msg::ObservedKind::TargetStateObserved => note_mass_commanded(
                store,
                body.registry_adapter_id,
                body.scope,
                body.group_id,
                body.setpoint.as_ref(),
            ),
            dali2rust_contracts::msg::ObservedKind::LevelTransitionObserved => {
                if let Some(on) = body.level_transition.and_then(transition_power) {
                    note_mass_power(store, body.registry_adapter_id, body.scope, body.group_id, on);
                }
            }
            dali2rust_contracts::msg::ObservedKind::SceneWriteObserved
            | dali2rust_contracts::msg::ObservedKind::SceneRemovalObserved => {
                commit_foreign_scene_write(publisher, corr, store, body);
            }
            dali2rust_contracts::msg::ObservedKind::GroupAddObserved
            | dali2rust_contracts::msg::ObservedKind::GroupRemovalObserved => {
                commit_foreign_group_write(publisher, corr, store, body);
            }
            _ => {}
        }
    },
    DaliAttributesWrittenEvent(body) => {
        let aid = body.registry_adapter_id;
        let sa = body.short_address;
        apply_and_publish_pd(
            publisher,
            corr,
            aid,
            sa,
            &counters.dali_attributes_committed,
            || {
                !body.confirms_nothing()
                    && store.apply_attributes_written(
                        aid,
                        sa,
                        body.fade_time_ms,
                        body.fade_rate,
                        body.power_on_level,
                        body.system_failure_level,
                        body.extended_fade_time_ms,
                        (body.tc_coolest_mirek, body.tc_warmest_mirek),
                        (body.min_level, body.max_level),
                        (body.dimming_curve, body.switching),
                    )
            },
        );
    },
    DaliAddressingCompletedEvent(body) => {
        commit_address_change(publisher, corr, store, counters, body);
    },
    DaliDeviceReplacedEvent(body) => {
        commit_device_replacement(publisher, corr, store, counters, body);
    },
    BusUnitQuiescenceObservedEvent(body) => {
        if store.apply_bus_unit_quiescence(body, std::time::Instant::now()) {
            log::info!(
                "registry: another controller {} quiescent mode (sequence {})",
                if body.remaining_ms.is_some() { "started" } else { "stopped" },
                body.sequence
            );
        }
    },
    BusUnitIdentificationObservedEvent(body) => {
        if store.apply_bus_unit_identification(body, std::time::Instant::now()) {
            log::info!(
                "registry: another controller {} identification (sequence {})",
                if body.remaining_ms.is_some() { "started" } else { "stopped" },
                body.sequence
            );
        }
    },
    BusUnitNvmObservedEvent(body) => {
        if let Some(applied) = store.apply_bus_unit_evidence(body) {
            counters.bus_unit_evidence_applied.fetch_add(1, Ordering::Relaxed);
            if applied.nvm_changed {
                log::info!("registry: the wire moved the bus-unit settings (wire sequence {})", body.wire_sequence);
                crate::runtime::registry::publish::publish_dali_settings_changed(
                    publisher,
                    corr,
                    0,
                    &applied.record,
                    if applied.application_active_moved {
                        dali2rust_contracts::msg::APPLICATION_ACTIVE_MOVED_BY_WIRE
                    } else {
                        dali2rust_contracts::msg::APPLICATION_ACTIVE_UNMOVED
                    },
                );
            }
        }
    },
    Dali103InstanceConfiguredEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        let readback = crate::runtime::registry::input_devices::InstanceReadback {
            instance_type: body.instance_type,
            instance_status: body.instance_status,
            instance_status_written: body.instance_status_written,
            resolution: body.resolution,
            event_scheme: body.event_scheme,
            event_filter: body.event_filter,
            event_priority: body.event_priority,
            instance_groups: body.instance_groups,
            timers: body.timers,
            feedback_opcode_map: body.feedback_opcode_map,
            feedback_capability: body.feedback_capability,
            feedback_colour_capability: body.feedback_colour_capability,
            feedback_timing: body.feedback_timing,
            feedback_active_brightness: body.feedback_active_brightness,
            feedback_active_colour: body.feedback_active_colour,
            feedback_inactive_brightness: body.feedback_inactive_brightness,
            feedback_inactive_colour: body.feedback_inactive_colour,
        };
        if store.apply_instance_readback(
            body.registry_adapter_id,
            body.short_address,
            body.instance_number,
            &readback,
            now_ms,
        ) {
            counters
                .input_instance_readbacks_applied
                .fetch_add(1, Ordering::Relaxed);
        }
    },
    Dali103DeviceConfiguredEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        let (adapter_id, short_address) = (body.registry_adapter_id, body.short_address);
        if store.apply_device_status_readback((adapter_id, short_address), body.device_status, body.written, now_ms) {
            publish_input_device_changed(publisher, corr, adapter_id, short_address);
        }
    },
    Dali103ManualConfigReadEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        let (adapter_id, short_address) = (body.registry_adapter_id, body.short_address);
        let read = crate::runtime::registry::input_devices::ManualConfigRead {
            part_103: body.part_103,
            part_3xx: body.part_3xx,
            feature: body.feature,
            read_at_ms: None,
        };
        let target = (adapter_id, short_address, body.instance_number);
        if store.apply_manual_config_read(target, &read, body.written, now_ms) {
            publish_input_device_changed(publisher, corr, adapter_id, short_address);
        }
    },
    Dali103ButtonReadEvent(body) => {
        let key = (body.registry_adapter_id, body.short_address);
        follow_button(store, publisher, corr, key, Relisted::ByTheScan, || store.apply_button_read(key, body.button));
    },
    Dali103ButtonStatusReadEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        if store.apply_button_status(body, now_ms) {
            publish_input_device_changed(publisher, corr, body.registry_adapter_id, body.short_address);
        }
    },
    Dali103ButtonStatisticsReadEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        if store.apply_button_statistics(body, now_ms) {
            publish_input_device_changed(publisher, corr, body.registry_adapter_id, body.short_address);
        }
    },
    Dali103ControllersGroupAnsweredEvent(body) => store.confirm_controllers_group(body.registry_adapter_id, body.group),
    Dali103ButtonSettingsChunkEvent(body) => {
        let key = (body.registry_adapter_id, body.short_address);
        store.stage_button_settings(corr, key, body.chunk_index, &body.bytes);
    },
    Dali103ButtonSettingsReadEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        let key = (body.registry_adapter_id, body.short_address);
        let learn = || store.apply_button_settings(corr, body, now_ms).then_some(key).into_iter().collect();
        follow_button(store, publisher, corr, key, Relisted::BySettings, learn);
    },
    Dali103ButtonReplacedEvent(body) => {
        let [home, left] = [body.short_address, body.left_short_address].map(|short| (body.registry_adapter_id, short));
        follow_button(store, publisher, corr, home, Relisted::ByTheScan, || store.replace_button(home, left, body.serial));
    },
    Dali103ButtonReplaceAbandonedEvent(body) => {
        let [home, left] = [body.short_address, body.new_short_address].map(|short| (body.registry_adapter_id, short));
        store.abandon_replacement(home, left);
    },
    Dali103ButtonResetEvent(body) => {
        let key = (body.registry_adapter_id, body.short_address);
        follow_button(store, publisher, corr, key, Relisted::ByTheScan, || store.reset_button(key));
    },
    Dali103KeySavedEvent(saved) => settle_key_save(store, (publisher, bus_id), corr, saved),
    OperationWorkerSignalEvent(body) => {
        if body.signal == OperationWorkerSignal::WorkerFailed {
            store.drop_key_save(body.workflow_correlation_id);
        }
    },
    ButtonWatchChangedEvent(body) => store.apply_button_watch(body.registry_adapter_id, body.paused_by),
    Dali103ScanStartedEvent(body) => {
        let cleared = store.clear_input_presence(body.registry_adapter_id);
        if cleared > 0 {
            counters
                .input_presence_cleared
                .fetch_add(cleared, Ordering::Relaxed);
        }
    },
    Dali103ScanProgressEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        if store.apply_input_scan_progress(body, now_ms) {
            counters
                .input_scan_progress_applied
                .fetch_add(1, Ordering::Relaxed);
        } else {
            counters
                .input_scan_progress_rejected
                .fetch_add(1, Ordering::Relaxed);
        }
    },
    DaliInputEventObservedEvent(body) => {
        if store.apply_input_event(body) {
            counters.input_events_applied.fetch_add(1, Ordering::Relaxed);
        } else {
            counters
                .input_events_unattributed
                .fetch_add(1, Ordering::Relaxed);
        }
    },
    DaliInputDeviceLifecycleEvent(body) => {
        let now_ms = dali2rust_bsp::unix_clock::unix_wall_clock_millis();
        if let Some(short_address) = body.short_address {
            store.note_input_device_power_cycle(body.registry_adapter_id, short_address, now_ms);
        }
        counters
            .input_power_cycles_seen
            .fetch_add(1, Ordering::Relaxed);
    },
    DaliInputManualConfigEvent(body) => {
        let adapter_id = body.registry_adapter_id;
        let [current, previous] = body.named_short_addresses();
        for (short_address, holds) in [(current, true), (previous, false)] {
            let Some(short_address) = short_address else { continue };
            let at_ms = body.observed_at_ms;
            if store.note_input_device_manual_config(adapter_id, short_address, at_ms, holds) {
                publish_input_device_changed(publisher, corr, adapter_id, short_address);
            }
        }
    },
    DaliDiscoveryProgressEvent(body) => {
        let applied = store.apply_discovery_progress(body);
        if applied {
            publish_physical_device_changed(
                publisher,
                corr,
                body.registry_adapter_id,
                body.short_address,
            );
            counters
                .discovery_progress_applied
                .fetch_add(1, Ordering::Relaxed);
        } else {
            counters
                .discovery_progress_rejected
                .fetch_add(1, Ordering::Relaxed);
        }
    },
    DaliDiscoveryScanReconciledEvent(body) => {
        let aid = body.registry_adapter_id;
        let eviction = store.reconcile_discovery_scan(aid, body.confirmed_mask);
        for short_address in eviction.evicted {
            publish_physical_device_changed(publisher, corr, aid, short_address);
        }
        publish_unbound_lamps(publisher, corr, aid, &eviction.unbound);
        counters
            .discovery_scan_reconciled_applied
            .fetch_add(1, Ordering::Relaxed);
    },
    DaliAttributesReadEvent(body) => {
        let aid = body.registry_adapter_id;
        let sa = body.short_address;
        apply_and_publish_pd(
            publisher,
            corr,
            aid,
            sa,
            &counters.attribute_read_evidence_applied,
            || store.apply_physical_device_attribute_chunk(aid, sa, &body.chunk),
        );
        if let dali2rust_contracts::msg::DaliAttributeReadChunk::Groups { membership } =
            body.chunk
        {
            let matrix_changed = match membership {
                Some(membership) => {
                    store.apply_group_membership_readback(aid, sa, membership)
                }
                None => store.seed_group_matrix_from_membership_read(aid, sa),
            };
            if matrix_changed {
                publish_group_matrix_changed(publisher, corr, aid);
            }
        }
        follow_scene_evidence(store, publisher, corr, aid, sa, &body.chunk);
    },
    DaliMemoryBankReadEvent(body) => {
        let data = body.data.as_slice();
        apply_and_publish_pd(
            publisher,
            corr,
            body.registry_adapter_id,
            body.short_address,
            &counters.memory_bank_read_committed,
            || {
                store.stage_memory_bank_chunk(
                    corr,
                    body.registry_adapter_id,
                    body.short_address,
                    body.bank,
                    body.start_offset,
                    body.chunk_index,
                    body.last_chunk,
                    body.indicator_unread,
                    data,
                )
            },
        );
    },
    DaliMemoryBankReadAbortedEvent(_) => store.abort_memory_bank_stage(corr),
    DaliGroupMembershipProgrammedEvent(body) => {
        if body.error.is_none() {
            if let (Some(short), Some(membership)) =
                (body.physical_short_address, body.membership)
            {
                if store.apply_group_membership_readback(
                    body.registry_adapter_id,
                    short,
                    membership,
                ) {
                    publish_group_matrix_changed(publisher, corr, body.registry_adapter_id);
                    counters
                        .group_membership_programmed_applied
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    },
    DaliSceneProgrammedEvent(body) => {
        if body.error.is_none() {
            if let Some(short) = body.physical_short_address {
                if store.apply_scene_programmed_readback(
                    body.registry_adapter_id,
                    short,
                    body.scene_id,
                    body.scene_level,
                    body.target_state.as_ref(),
                ) {
                    publish_scene_matrix_changed(
                        publisher,
                        corr,
                        body.registry_adapter_id,
                        body.scene_id,
                    );
                    counters
                        .scene_programmed_applied
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    },
}

fn commanded_power(sp: &dali2rust_contracts::msg::LightSetpoint) -> Option<bool> {
    sp.commanded_power()
}

fn note_mass_commanded(
    store: &RegistryStore,
    adapter_id: u8,
    scope: dali2rust_contracts::msg::DaliTargetScope,
    group_id: Option<u8>,
    setpoint: Option<&dali2rust_contracts::msg::LightSetpoint>,
) {
    if let Some(on) = setpoint.and_then(commanded_power) {
        note_mass_power(store, adapter_id, scope, group_id, on);
    }
}

// IEC 62386-102 §11.3.7, §11.3.8, §11.3.10
fn transition_power(transition: LevelTransition) -> Option<bool> {
    match transition {
        LevelTransition::RecallMaxLevel
        | LevelTransition::RecallMinLevel
        | LevelTransition::OnAndStepUp => Some(true),
        LevelTransition::StepUp
        | LevelTransition::StepDown
        | LevelTransition::StepDownAndOff
        | LevelTransition::GoToLastActiveLevel
        | LevelTransition::Up
        | LevelTransition::Down => None,
    }
}

fn note_mass_power(
    store: &RegistryStore,
    adapter_id: u8,
    scope: dali2rust_contracts::msg::DaliTargetScope,
    group_id: Option<u8>,
    on: bool,
) {
    match scope {
        dali2rust_contracts::msg::DaliTargetScope::Group => {
            if let Some(group_id) = group_id {
                store.note_group_commanded(adapter_id, group_id, on);
            }
        }
        dali2rust_contracts::msg::DaliTargetScope::Broadcast => {
            store.note_broadcast_commanded(adapter_id, on);
        }
        _ => {}
    }
}

#[inline(never)]
fn commit_address_change(
    publisher: &BusPublisher,
    corr: u64,
    store: &RegistryStore,
    counters: &RegistryEventsCounters,
    body: &dali2rust_contracts::msg::DaliAddressingCompletedEvent,
) {
    if body.error.is_some() {
        return;
    }
    let aid = body.registry_adapter_id;
    let (old, new) = (body.old_short_address, body.new_short_address);
    let Some(rebound) = store.apply_address_change(aid, old, new) else {
        return;
    };
    counters.dali_address_changes_committed.fetch_add(1, Ordering::Relaxed);
    publish_physical_device_changed(publisher, corr, aid, old);
    publish_physical_device_changed(publisher, corr, aid, new);
    for lamp_id in rebound {
        publish_virtual_lamp_changed(publisher, corr, aid, lamp_id);
    }
}

fn commit_foreign_scene_write(
    publisher: &BusPublisher,
    corr: u64,
    store: &RegistryStore,
    body: &dali2rust_contracts::msg::DaliObservedFrameEvent,
) {
    let Some(scene_id) = body.scene_id else {
        return;
    };
    let aid = body.registry_adapter_id;
    let write = ForeignSceneWrite {
        scope: body.scope,
        short_address: body.short_address,
        group_id: body.group_id,
        scene_id,
        removal: body.observed_kind == dali2rust_contracts::msg::ObservedKind::SceneRemovalObserved,
    };
    let changed = store.apply_foreign_scene_write(aid, write);
    for short in &changed {
        publish_physical_device_changed(publisher, corr, aid, *short);
    }
    if !changed.is_empty() {
        publish_scene_matrix_changed(publisher, corr, aid, scene_id);
    }
}

fn commit_foreign_group_write(
    publisher: &BusPublisher,
    corr: u64,
    store: &RegistryStore,
    body: &dali2rust_contracts::msg::DaliObservedFrameEvent,
) {
    let Some(group_id) = body.written_group else {
        return;
    };
    let aid = body.registry_adapter_id;
    let write = ForeignGroupWrite {
        reach: ForeignReach { scope: body.scope, short_address: body.short_address, group_id: body.group_id },
        group_id,
        removal: body.observed_kind == dali2rust_contracts::msg::ObservedKind::GroupRemovalObserved,
    };
    let changed = store.apply_foreign_group_write(aid, write);
    for short in &changed {
        publish_physical_device_changed(publisher, corr, aid, *short);
    }
    if !changed.is_empty() {
        publish_group_matrix_changed(publisher, corr, aid);
    }
}

#[inline(never)]
fn commit_device_replacement(
    publisher: &BusPublisher,
    corr: u64,
    store: &RegistryStore,
    counters: &RegistryEventsCounters,
    body: &dali2rust_contracts::msg::DaliDeviceReplacedEvent,
) {
    if body.error.is_some() {
        return;
    }
    let aid = body.registry_adapter_id;
    let pair = (body.failed_short_address, body.replacement_short_address);
    let restore = body.restored_metadata_and_overrides;
    let Some(outcome) = store.apply_device_replacement(aid, pair, restore) else {
        return;
    };
    counters.dali_device_replacements_committed.fetch_add(1, Ordering::Relaxed);
    publish_physical_device_changed(publisher, corr, aid, pair.0);
    publish_physical_device_changed(publisher, corr, aid, pair.1);
    publish_replacement_lamps(publisher, corr, aid, &outcome);
}

fn publish_replacement_lamps(
    publisher: &BusPublisher,
    corr: u64,
    aid: u8,
    outcome: &ReplacementOutcome,
) {
    let unbound = &outcome.unbound;
    let lamps = outcome.kept_lamps.iter().chain(&outcome.moved_lamps).chain(&unbound.unbound_lamps);
    for lamp_id in lamps {
        publish_virtual_lamp_changed(publisher, corr, aid, *lamp_id);
    }
    if outcome.kept_lamps.is_empty() {
        return;
    }
    publish_group_matrix_changed(publisher, corr, aid);
    for scene_id in 0..SCENE_COUNT {
        publish_scene_matrix_changed(publisher, corr, aid, scene_id);
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{
        Dali103ButtonSettingsReadEvent, Dali103InstanceConfiguredEvent, Dali103ManualConfigReadEvent,
    };

    use super::*;

    fn configured(instance_type: Option<u8>) -> BusEventPayload {
        Dali103InstanceConfiguredEvent {
            registry_adapter_id: 0,
            short_address: 5,
            instance_number: 0,
            event_scheme: Some(2),
            event_filter: None,
            event_priority: None,
            instance_groups: [None; 3],
            timers: [None; 4],
            feedback_opcode_map: None,
            feedback_capability: None,
            feedback_colour_capability: None,
            feedback_timing: None,
            feedback_active_brightness: None,
            feedback_active_colour: None,
            feedback_inactive_brightness: None,
            feedback_inactive_colour: None,
            instance_status: None,
            resolution: None,
            instance_status_written: false,
            instance_type,
        }
        .into()
    }

    fn manual(written: u8) -> BusEventPayload {
        let (part_103, part_3xx, feature) = (Some(1), None, None);
        let address = (0, 5, None);
        let (registry_adapter_id, short_address, instance_number) = address;
        Dali103ManualConfigReadEvent { registry_adapter_id, short_address, instance_number, part_103, part_3xx, feature, written }
            .into()
    }

    fn settings(written_here: bool) -> BusEventPayload {
        Dali103ButtonSettingsReadEvent {
            registry_adapter_id: 0,
            short_address: 5,
            generation: 1,
            checksum: 2,
            chunk_count: 0,
            written_here,
        }
        .into()
    }

    #[test]
    fn what_a_scan_or_a_read_reports_is_observed_and_what_was_written_for_a_user_is_not() {
        for observed in [configured(Some(1)), manual(0), settings(false)] {
            assert!(only_observes(&observed), "{observed:?}");
        }
        for written in [configured(None), manual(1), settings(true)] {
            assert!(!only_observes(&written), "{written:?}");
        }
    }
}
