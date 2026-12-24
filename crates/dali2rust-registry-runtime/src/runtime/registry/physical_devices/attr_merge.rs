use super::*;

fn merge_attr<T: PartialEq>(
    slot: &mut Option<ObservedValue<T>>,
    value: T,
    source: dali2rust_domain::registry::AttributeSource,
    now_ms: u64,
) -> bool {
    let changed = slot
        .as_ref()
        .is_none_or(|prev| prev.value != value || prev.source != source);
    let (last_read_ms, last_write_confirmed_ms) = match source {
        AttributeSource::Readback => (
            Some(now_ms),
            slot.as_ref().and_then(|prev| prev.last_write_confirmed_ms),
        ),
        AttributeSource::WriteConfirmed => (
            slot.as_ref().and_then(|prev| prev.last_read_ms),
            Some(now_ms),
        ),
    };
    *slot = Some(ObservedValue {
        value,
        source,
        last_read_ms,
        last_write_confirmed_ms,
    });
    changed
}

fn merge_read_attr<T: PartialEq>(
    slot: &mut Option<ObservedValue<T>>,
    value: T,
    now_ms: u64,
) -> bool {
    merge_attr(
        slot,
        value,
        dali2rust_domain::registry::AttributeSource::Readback,
        now_ms,
    )
}

pub(crate) fn merge_read_attr_opt<T: PartialEq>(
    slot: &mut Option<ObservedValue<T>>,
    value: Option<T>,
    now_ms: u64,
) -> bool {
    value.is_some_and(|v| merge_read_attr(slot, v, now_ms))
}

fn merge_write_attr<T: Copy + PartialEq>(
    slot: &mut Option<ObservedValue<T>>,
    value: T,
    now_ms: u64,
) -> bool {
    merge_attr(
        slot,
        value,
        dali2rust_domain::registry::AttributeSource::WriteConfirmed,
        now_ms,
    )
}

pub(super) fn merge_write_attr_opt<T: Copy + PartialEq>(
    slot: &mut Option<ObservedValue<T>>,
    value: Option<T>,
    now_ms: u64,
) -> bool {
    value.is_some_and(|v| merge_write_attr(slot, v, now_ms))
}

pub(super) fn replace_changed<T: PartialEq>(slot: &mut T, next: T) -> bool {
    if *slot == next {
        false
    } else {
        *slot = next;
        true
    }
}

pub(super) fn merge_groups_membership_read(
    attrs: &mut PhysicalDeviceAttributesView,
    membership: u16,
    now_ms: u64,
) -> bool {
    merge_read_attr(&mut attrs.groups.membership, membership, now_ms)
}

pub(crate) fn write_groups_membership_read(
    attrs: &mut PhysicalDeviceAttributesView,
    membership: u16,
    now_ms: u64,
) -> bool {
    merge_groups_membership_read(attrs, membership, now_ms)
}

pub(crate) fn write_groups_membership_written(
    attrs: &mut PhysicalDeviceAttributesView,
    written: impl FnOnce(u16) -> u16,
    now_ms: u64,
) -> bool {
    let slot = &mut attrs.groups.membership;
    let Some(known) = slot.as_ref().map(|observed| observed.value) else {
        return false;
    };
    let next = written(known);
    next != known && merge_write_attr(slot, next, now_ms)
}

pub(crate) fn write_scene_level_read(
    attrs: &mut PhysicalDeviceAttributesView,
    scene_id: u8,
    level: u8,
    now_ms: u64,
) -> bool {
    attrs
        .scenes
        .levels
        .get_mut(scene_id as usize)
        .is_some_and(|slot| merge_read_attr(slot, level, now_ms))
}

pub(crate) fn write_scene_level_written(
    attrs: &mut PhysicalDeviceAttributesView,
    scene_id: u8,
    level: u8,
    now_ms: u64,
) -> bool {
    attrs
        .scenes
        .levels
        .get_mut(scene_id as usize)
        .is_some_and(|slot| merge_write_attr(slot, level, now_ms))
}

pub(crate) fn forget_scene_level(attrs: &mut PhysicalDeviceAttributesView, scene_id: u8) -> bool {
    attrs
        .scenes
        .levels
        .get_mut(scene_id as usize)
        .is_some_and(|slot| slot.take().is_some())
}

pub(super) fn merge_scene_levels_read(
    attrs: &mut PhysicalDeviceAttributesView,
    levels: &[u8],
    now_ms: u64,
) -> bool {
    let mut changed = false;
    for (scene, level) in levels.iter().copied().enumerate() {
        changed |= merge_read_attr(&mut attrs.scenes.levels[scene], level, now_ms);
    }
    changed
}

pub(super) fn merge_dt6_read_snapshot(
    attrs: &mut PhysicalDeviceAttributesView,
    dt6: &dali2rust_contracts::msg::Dt6ReadSnapshot,
    now_ms: u64,
) -> bool {
    let led = &mut attrs.dt6_led;
    let mut changed = merge_read_attr_opt(&mut led.gear_type, dt6.gear_type, now_ms);
    changed |= merge_read_attr_opt(&mut led.dimming_curve, dt6.dimming_curve, now_ms);
    changed |= merge_read_attr_opt(
        &mut led.possible_operating_mode,
        dt6.possible_operating_mode,
        now_ms,
    );
    changed |= merge_read_attr_opt(&mut led.features, dt6.features, now_ms);
    changed |= merge_dt6_failure_reads(attrs, dt6, now_ms);
    let led = &mut attrs.dt6_led;
    changed |= merge_read_attr_opt(
        &mut led.current_protector_enabled,
        dt6.current_protector_enabled,
        now_ms,
    );
    changed |= merge_read_attr_opt(&mut led.operating_mode, dt6.operating_mode, now_ms);
    changed |= merge_read_attr_opt(&mut led.fast_fade_time, dt6.fast_fade_time, now_ms);
    changed |= merge_read_attr_opt(&mut led.min_fast_fade_time, dt6.min_fast_fade_time, now_ms);
    changed |= merge_read_attr_opt(
        &mut led.extended_version_number,
        dt6.extended_version_number,
        now_ms,
    );
    changed
}

fn merge_dt6_failure_reads(
    attrs: &mut PhysicalDeviceAttributesView,
    dt6: &dali2rust_contracts::msg::Dt6ReadSnapshot,
    now_ms: u64,
) -> bool {
    let led = &mut attrs.dt6_led;
    let mut changed = merge_read_attr_opt(&mut led.failure_status, dt6.failure_status, now_ms);
    changed |= merge_read_attr_opt(&mut led.short_circuit, dt6.short_circuit, now_ms);
    changed |= merge_read_attr_opt(&mut led.open_circuit, dt6.open_circuit, now_ms);
    changed |= merge_read_attr_opt(&mut led.load_decrease, dt6.load_decrease, now_ms);
    changed |= merge_read_attr_opt(&mut led.load_increase, dt6.load_increase, now_ms);
    changed |= merge_read_attr_opt(
        &mut led.current_protector_active,
        dt6.current_protector_active,
        now_ms,
    );
    changed |= merge_read_attr_opt(&mut led.thermal_shutdown, dt6.thermal_shutdown, now_ms);
    changed |= merge_read_attr_opt(&mut led.thermal_overload, dt6.thermal_overload, now_ms);
    changed |= merge_read_attr_opt(&mut led.reference_running, dt6.reference_running, now_ms);
    changed |= merge_read_attr_opt(
        &mut led.reference_measurement_failed,
        dt6.reference_measurement_failed,
        now_ms,
    );
    changed
}

pub(super) fn merge_extended_read(
    attrs: &mut PhysicalDeviceAttributesView,
    fade_time_ms: Option<u32>,
    version_number: Option<u8>,
    now_ms: u64,
) -> bool {
    merge_read_attr_opt(&mut attrs.extended.fade_time_ms, fade_time_ms, now_ms)
        | merge_read_attr_opt(&mut attrs.extended.version_number, version_number, now_ms)
}

pub(super) fn merge_dt7_read_snapshot(
    switching: &mut Dt7SwitchingAttributesView,
    dt7: &dali2rust_contracts::msg::Dt7ReadSnapshot,
    now_ms: u64,
) {
    merge_read_attr_opt(&mut switching.features, dt7.features, now_ms);
    merge_read_attr_opt(&mut switching.switch_status, dt7.switch_status, now_ms);
    merge_read_attr_opt(&mut switching.up_switch_on_threshold, dt7.up_switch_on_threshold, now_ms);
    merge_read_attr_opt(&mut switching.up_switch_off_threshold, dt7.up_switch_off_threshold, now_ms);
    merge_read_attr_opt(&mut switching.down_switch_on_threshold, dt7.down_switch_on_threshold, now_ms);
    merge_read_attr_opt(&mut switching.down_switch_off_threshold, dt7.down_switch_off_threshold, now_ms);
    merge_read_attr_opt(&mut switching.error_hold_off, dt7.error_hold_off, now_ms);
    merge_read_attr_opt(&mut switching.gear_type, dt7.gear_type, now_ms);
}

pub(super) fn merge_dt7_write(switching: &mut Dt7SwitchingAttributesView, written: Dt7SwitchingWrite, now_ms: u64) {
    merge_write_attr_opt(&mut switching.up_switch_on_threshold, written.up_switch_on_threshold, now_ms);
    merge_write_attr_opt(&mut switching.up_switch_off_threshold, written.up_switch_off_threshold, now_ms);
    merge_write_attr_opt(&mut switching.down_switch_on_threshold, written.down_switch_on_threshold, now_ms);
    merge_write_attr_opt(&mut switching.down_switch_off_threshold, written.down_switch_off_threshold, now_ms);
    merge_write_attr_opt(&mut switching.error_hold_off, written.error_hold_off, now_ms);
}
