use dali2rust_contracts::msg::{
    ButtonReplacementIntentCommand,
    InputDeviceMetadataUpdateCommand, InputDeviceNotesUpdateCommand, KeyActionCommitCommand, KeyIndicatorCommitCommand, RoomKeysForgetCommand,
};

use super::command_ctx::{CommandCtx, ReloadPorts};

const PATCH_NAME: u8 = InputDeviceMetadataUpdateCommand::PATCH_NAME;
const PATCH_HA_EXPOSE: u8 = InputDeviceMetadataUpdateCommand::PATCH_HA_EXPOSE;
const PATCH_CLEAR_NAME: u8 = InputDeviceMetadataUpdateCommand::PATCH_CLEAR_NAME;
const PATCH_FORGET: u8 = InputDeviceMetadataUpdateCommand::PATCH_FORGET;

pub(super) fn handle_input_device_metadata(
    ctx: &CommandCtx<'_>,
    body: &InputDeviceMetadataUpdateCommand,
) {
    if body.patch_mask & PATCH_FORGET != 0 {
        let applied =
            ctx.store.forget_input_device(body.registry_adapter_id, body.short_address);
        finish(ctx, body.registry_adapter_id, body.short_address, applied);
        return;
    }
    let name = if body.patch_mask & PATCH_CLEAR_NAME != 0 {
        Some(None)
    } else if body.patch_mask & PATCH_NAME != 0 {
        Some(Some(body.name.as_str().to_string()))
    } else {
        None
    };
    let ha_expose = (body.patch_mask & PATCH_HA_EXPOSE != 0).then_some(body.ha_expose);

    let applied = ctx.store.patch_input_device_metadata(
        body.registry_adapter_id,
        body.short_address,
        name,
        None,
        ha_expose,
    );
    finish(ctx, body.registry_adapter_id, body.short_address, applied);
}

pub(super) fn handle_input_device_notes(
    ctx: &CommandCtx<'_>,
    body: &InputDeviceNotesUpdateCommand,
) {
    let notes = body.notes.as_str();
    let applied = ctx.store.patch_input_device_metadata(
        body.registry_adapter_id,
        body.short_address,
        None,
        Some((!notes.is_empty()).then(|| notes.to_string())),
        None,
    );
    finish(ctx, body.registry_adapter_id, body.short_address, applied);
}

pub(super) fn handle_key_action_commit(ctx: &CommandCtx<'_>, body: &KeyActionCommitCommand) {
    match ctx.store.hold_key_action(ctx.corr, body) {
        Ok(()) => confirm_held(ctx, body.awaits_the_button),
        Err((code, message)) => ctx.reject_with(code, message),
    }
}

pub(super) fn handle_key_indicator_commit(ctx: &CommandCtx<'_>, body: &KeyIndicatorCommitCommand) {
    match ctx.store.hold_key_indicator(ctx.corr, body) {
        Ok(()) => confirm_held(ctx, body.awaits_the_button),
        Err((code, message)) => ctx.reject_with(code, message),
    }
}

pub(super) fn handle_room_keys_forget(ctx: &CommandCtx<'_>, body: &RoomKeysForgetCommand) {
    for device in ctx.store.forget_room_keys(body.room_id) {
        crate::runtime::registry::publish::publish_key_actions_changed(ctx.publisher, ctx.corr, device);
    }
    ctx.confirm_ok();
}

fn confirm_held(ctx: &CommandCtx<'_>, awaits_the_button: bool) {
    if !awaits_the_button {
        if let Ok(Some(device)) = ctx.store.settle_key_action(ctx.corr) {
            crate::runtime::registry::publish::publish_key_actions_changed(ctx.publisher, ctx.corr, device);
        }
    }
    ctx.confirm_ok();
}

pub(super) fn handle_replacement_intent(
    ctx: &CommandCtx<'_>,
    ports: ReloadPorts<'_>,
    body: &ButtonReplacementIntentCommand,
) {
    let slices = ports.persistence.map(|persistence| persistence.slices.as_ref());
    match ctx.store.intend_replacement(body, slices) {
        Ok(()) => ctx.confirm_ok(),
        Err((code, message)) => ctx.reject_with(code, message),
    }
}

fn finish(ctx: &CommandCtx<'_>, adapter_id: u8, short_address: u8, applied: bool) {
    if applied {
        ctx.counters
            .input_device_metadata_applied
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        crate::runtime::registry::publish::publish_input_device_changed(
            ctx.publisher,
            ctx.corr,
            adapter_id,
            short_address,
        );
        ctx.confirm_ok();
    } else {
        ctx.counters
            .input_device_metadata_rejected
            .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        ctx.confirm_failed(dali2rust_contracts::msg::ErrorCode::NotFound, "input_device_not_found");
    }
}
