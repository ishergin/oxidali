use std::sync::atomic::Ordering;

use dali2rust_contracts::msg::TimezoneUpdateCommand;

use super::command_ctx::{CommandCtx, ReloadPorts};

pub(super) fn handle_timezone_update(ctx: &CommandCtx<'_>, ports: ReloadPorts<'_>, body: &TimezoneUpdateCommand) {
    if ctx.check_primary_adapter().is_err() {
        return;
    }
    let slices = ports.persistence.map(|persistence| persistence.slices.as_ref());
    if let Err((code, message)) = ctx.store.change_timezone(slices, body.timezone.as_str()) {
        return ctx.reject_with(code, message);
    }
    ctx.counters.config_updates_applied.fetch_add(1, Ordering::Relaxed);
    ctx.confirm_ok();
}
