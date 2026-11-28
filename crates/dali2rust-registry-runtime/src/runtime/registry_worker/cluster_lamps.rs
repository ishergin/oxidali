use dali2rust_bus::{BusChannel, BusFrame};
use dali2rust_contracts::bus::event_envelope;
use dali2rust_contracts::msg::{fixed_text_32, ClusterLampsCommittedEvent, ClusterLampsUpdateCommand, Origin};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::{ClusterSettingsReadPort, GROUP_COUNT, MAX_ADAPTERS};

use crate::runtime::registry::cluster_channel_lamps::{LampsCommitted, LampsRefusal};
use crate::runtime::registry::cluster_settings::ClusterSettingsRecord;
use crate::runtime::registry::publish::{publish_cluster_settings_changed, publish_group_changed, publish_group_matrix_changed};

use super::command_ctx::CommandCtx;

pub(super) fn handle_cluster_lamps_update(ctx: &CommandCtx<'_>, body: &ClusterLampsUpdateCommand) {
    if ctx.check_primary_adapter().is_err() {
        return;
    }
    if let Err(refusal) = ctx.store.stage_cluster_lamps(body) {
        ctx.reject_with(refusal.refusal.code(), refusal.refusal.message());
        return announce(ctx, body.series, Err(refusal));
    }
    ctx.confirm_ok();
    if usize::from(body.index) + 1 < usize::from(body.frames) {
        return;
    }
    let committed = ctx.store.commit_cluster_lamps(body.series, body.frames);
    if let Ok(committed) = &committed {
        publish_changes(ctx, committed);
    }
    announce(ctx, body.series, committed.map(drop));
}

fn publish_changes(ctx: &CommandCtx<'_>, committed: &LampsCommitted) {
    for adapter in (0..MAX_ADAPTERS).filter(|adapter| committed.adapters & (1 << adapter) != 0) {
        let groups = committed.groups[usize::from(adapter)];
        for group in (0..GROUP_COUNT).filter(|group| groups & (1 << group) != 0) {
            let _ = publish_group_changed(ctx.publisher, ctx.corr, adapter, group);
        }
        let _ = publish_group_matrix_changed(ctx.publisher, ctx.corr, adapter);
    }
    let settings = ClusterSettingsRecord(ctx.store.cluster_settings_view());
    let _ = publish_cluster_settings_changed(ctx.publisher, ctx.corr, ctx.tid, &settings);
}

fn announce(ctx: &CommandCtx<'_>, series: u64, outcome: Result<(), LampsRefusal>) {
    let (refusal, subject) = match outcome {
        Ok(()) => (None, None),
        Err(refusal) => (Some(fixed_text_32(refusal.refusal.message())), refusal.subject),
    };
    let payload = ClusterLampsCommittedEvent { series, refusal, subject };
    let ev = event_envelope(SOURCE_ID_UNSPECIFIED, ctx.corr, ctx.tid, Some(Origin::Registry), payload);
    dali2rust_bus::publish_required(
        ctx.publisher,
        BusChannel::Events,
        BusFrame::event(ev),
        &dali2rust_bus::REQUIRED_PUBLISH_BACKOFF_MS,
        dali2rust_bus::REQUIRED_PUBLISH_UNCAPPED,
        "registry-cluster-lamps-committed",
    );
}
