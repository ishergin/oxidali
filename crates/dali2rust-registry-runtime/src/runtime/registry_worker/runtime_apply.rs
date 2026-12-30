use std::sync::atomic::Ordering;

use dali2rust_bus::BurstPace;
use dali2rust_contracts::msg::{
    ErrorCode, IdSet, LastDapcSource, LightSetpoint, RegistryLevelTransitionCommand,
    RegistryRuntimeUpdateCommand, RuntimeObservation, RuntimeRegistryUpdateEntry, SetpointDimensions,
};
use dali2rust_domain::registry::RuntimeStatesReadPort;

use crate::runtime::registry::physical_devices::{
    LevelTransitionCommit, PhysicalRuntimeCommit, RuntimeCommitOutcome,
};
use crate::runtime::registry::publish::{publish_runtime_state_changed, RuntimeCommitMeta};

use super::command_ctx::CommandCtx;

const RUNTIME_NOT_APPLIED: &str = "runtime_not_applied";

#[derive(Default)]
struct Committed {
    changed: IdSet,
    unchanged: u32,
    superseded: u32,
    without_a_record: u32,
}

impl Committed {
    fn add(&mut self, short_address: u8, outcome: RuntimeCommitOutcome) {
        match outcome {
            RuntimeCommitOutcome::Committed => self.changed.insert(short_address),
            RuntimeCommitOutcome::Unchanged => self.unchanged += 1,
            RuntimeCommitOutcome::Superseded => self.superseded += 1,
            RuntimeCommitOutcome::NoRecord => self.without_a_record += 1,
        }
    }

    fn refusal(&self) -> Option<(ErrorCode, &'static str)> {
        if !self.changed.is_empty() || self.unchanged + self.superseded > 0 {
            None
        } else if self.without_a_record > 0 {
            Some((ErrorCode::OperationFailed, RUNTIME_NOT_APPLIED))
        } else {
            Some((ErrorCode::VlUnbound, "vl_unbound"))
        }
    }

    fn answer(&self, ctx: &CommandCtx<'_>) {
        let counters = &ctx.counters;
        counters.runtime_updates_applied.fetch_add(self.changed.len() + self.unchanged, Ordering::Relaxed);
        counters.runtime_updates_superseded.fetch_add(self.superseded, Ordering::Relaxed);
        counters.physical_device_runtime_applied.fetch_add(self.changed.len(), Ordering::Relaxed);
        match self.refusal() {
            Some((code, reason)) => ctx.confirm_failed(code, reason),
            None => ctx.confirm_ok(),
        }
    }
}

fn targets_of(ctx: &CommandCtx<'_>, adapter_id: u8, lamps: IdSet, short_address: Option<u8>) -> Result<IdSet, ()> {
    match short_address {
        Some(short_address) if lamps.is_empty() => check_short_exists(ctx, short_address),
        Some(short_address) => {
            check_runtime_binding_match(ctx, adapter_id, lamps, short_address)?;
            Ok(IdSet::one(short_address))
        }
        None if lamps.is_empty() => {
            fail_runtime_invalid(ctx, "runtime_missing_target");
            Err(())
        }
        None => Ok(ctx.store.internal_bound_short_addresses(adapter_id, lamps)),
    }
}

fn commit_each(short_addresses: IdSet, commit: impl Fn(u8) -> RuntimeCommitOutcome) -> Committed {
    short_addresses.iter().fold(Committed::default(), |mut committed, short_address| {
        committed.add(short_address, commit(short_address));
        committed
    })
}

fn check_short_exists(ctx: &CommandCtx<'_>, short_address: u8) -> Result<IdSet, ()> {
    let target = IdSet::one(short_address);
    if target.is_empty() {
        ctx.confirm_failed(ErrorCode::OperationFailed, RUNTIME_NOT_APPLIED);
        return Err(());
    }
    Ok(target)
}

fn check_runtime_binding_match(
    ctx: &CommandCtx<'_>,
    adapter_id: u8,
    lamps: IdSet,
    short_address: u8,
) -> Result<(), ()> {
    let bound = lamps.only().and_then(|lamp| ctx.store.internal_virtual_lamp_binding_short(adapter_id, lamp));
    if bound == Some(short_address) {
        return Ok(());
    }
    ctx.confirm_failed(ErrorCode::Conflict, "runtime_binding_mismatch");
    Err(())
}

fn fail_runtime_invalid(ctx: &CommandCtx<'_>, reason: &'static str) {
    ctx.confirm_failed(ErrorCode::InvalidValue, reason);
}

pub(super) fn handle_runtime_update(ctx: &CommandCtx<'_>, reg: &RegistryRuntimeUpdateCommand) {
    if ctx.check_adapter_target(reg.adapter_id).is_err() {
        return;
    }
    let entry = &reg.update;
    let Some(setpoint) = entry.setpoint.as_ref() else {
        return fail_runtime_invalid(ctx, "runtime_missing_setpoint");
    };
    let Some(observation) = entry.observation.as_ref() else {
        return fail_runtime_invalid(ctx, "runtime_missing_observation");
    };
    let Ok(targets) = targets_of(ctx, reg.adapter_id, entry.virtual_lamps, entry.short_address) else {
        return;
    };
    if !targets.is_empty() {
        ctx.store.clear_active_scene_unless_from_scene(reg.adapter_id, entry.last_dapc_source);
    }
    let committed = commit_each(targets, |short_address| {
        ctx.store.apply_physical_runtime_short(reg.adapter_id, &physical_commit(entry, short_address, setpoint, observation))
    });
    announce(ctx, reg.adapter_id, committed.changed, RuntimeCommitMeta {
        source: entry.source,
        dimensions: setpoint.dimensions(),
        holds_hcl: entry.hold_hcl,
    });
    committed.answer(ctx);
}

fn physical_commit<'a>(
    entry: &RuntimeRegistryUpdateEntry,
    short_address: u8,
    setpoint: &'a LightSetpoint,
    observation: &'a RuntimeObservation,
) -> PhysicalRuntimeCommit<'a> {
    PhysicalRuntimeCommit {
        short_address,
        setpoint,
        observation,
        observed_at_mono_ms: entry.observed_at_mono_ms,
        entry_last_dapc_source: entry.last_dapc_source,
        entry_source: entry.source,
        clears_power_cycle_seen: issues_a_level_command(entry, setpoint),
    }
}

// IEC 62386-102 §9.16.9
fn issues_a_level_command(entry: &RuntimeRegistryUpdateEntry, setpoint: &LightSetpoint) -> bool {
    !entry.source.reads_the_gear()
        && (setpoint.commanded_power().is_some()
            || entry.last_dapc_source == Some(LastDapcSource::Scene))
}

pub(super) fn handle_level_transition(ctx: &CommandCtx<'_>, cmd: &RegistryLevelTransitionCommand) {
    if ctx.check_adapter_target(cmd.adapter_id).is_err() {
        return;
    }
    let Some(observation) = cmd.observation.as_ref() else {
        return fail_runtime_invalid(ctx, "transition_missing_observation");
    };
    let Ok(targets) = targets_of(ctx, cmd.adapter_id, cmd.virtual_lamps, cmd.short_address) else {
        return;
    };
    let committed = commit_each(targets, |short_address| {
        ctx.store.apply_level_transition_short(cmd.adapter_id, &LevelTransitionCommit {
            short_address,
            transition: cmd.transition,
            observation,
            source: cmd.source,
            observed_at_mono_ms: cmd.observed_at_mono_ms,
        })
    });
    announce(ctx, cmd.adapter_id, committed.changed, RuntimeCommitMeta {
        source: cmd.source,
        dimensions: SetpointDimensions { level: true, color: false },
        holds_hcl: cmd.hold_hcl,
    });
    committed.answer(ctx);
}

fn announce(ctx: &CommandCtx<'_>, adapter_id: u8, changed: IdSet, commit: RuntimeCommitMeta) {
    let mut pace = BurstPace::default();
    for state in ctx.store.runtime_states(adapter_id, changed) {
        pace.before_one_more();
        ctx.counters.virtual_lamp_runtime_applied.fetch_add(state.virtual_lamps.len(), Ordering::Relaxed);
        ctx.counters.runtime_events_published.fetch_add(1, Ordering::Relaxed);
        publish_runtime_state_changed(ctx.publisher, ctx.corr, adapter_id, state, commit);
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{ColorMode, ColorValue, PowerState, RuntimeSource};

    use super::*;

    const DRIVEN_LEVEL: u8 = 100;
    const WARM_WHITE_KELVIN: u16 = 3000;

    fn entry(source: RuntimeSource, last_dapc_source: Option<LastDapcSource>) -> RuntimeRegistryUpdateEntry {
        RuntimeRegistryUpdateEntry {
            source,
            last_dapc_source,
            ..RuntimeRegistryUpdateEntry::default()
        }
    }

    fn colour_only() -> LightSetpoint {
        LightSetpoint {
            power: PowerState::Unknown,
            level: None,
            color: Some(ColorValue {
                mode: ColorMode::Cct,
                color_temperature_kelvin: WARM_WHITE_KELVIN,
                ..ColorValue::default()
            }),
        }
    }

    #[test]
    fn a_drive_that_commands_power_clears_the_bit_and_a_read_never_does() {
        let level = LightSetpoint::from_level(DRIVEN_LEVEL, None);
        assert!(issues_a_level_command(&entry(RuntimeSource::Api, None), &level));
        assert!(issues_a_level_command(&entry(RuntimeSource::Sniffer, None), &level));
        assert!(!issues_a_level_command(&entry(RuntimeSource::Readback, None), &level));
        assert!(!issues_a_level_command(&entry(RuntimeSource::Poller, None), &level));
    }

    #[test]
    fn a_scene_recall_clears_the_bit_even_when_its_entry_states_no_level() {
        let scene = Some(LastDapcSource::Scene);
        assert!(issues_a_level_command(&entry(RuntimeSource::Api, scene), &colour_only()));
        assert!(
            !issues_a_level_command(&entry(RuntimeSource::Hcl, None), &colour_only()),
            "a colour change goes out as ACTIVATE, which leaves the bit alone"
        );
    }
}
