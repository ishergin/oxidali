use dali2rust_contracts::msg::{
    BusEventPayload, ButtonPresenceChangedEvent, ClusterInputEventObservedEvent, ColorValue, DaliInputEventObservedEvent, EventEnvelope, FailureStatus,
    KeyIndicatorChangedEvent, LightSetpoint, NightChangedEvent, OperationStatusChangedEvent, RulesActivationEvent,
    RulesChangedEvent, RulesPartialCause, RuntimeObservation, StatusFlags,
};
use dali2rust_domain::registry::RuntimeStateGroup;
use dali2rust_domain::rooms::night::RoomSet;
use serde::Serialize;
use serde_json::{json, Value};

use crate::bus_codec::product_error_code_snake;
use crate::http::physical_device_state::{
    FailureStatusDto, PhysicalDeviceStateDto, RgbDto, RuntimeErrorDto, StatusFlagsDto, WafDto,
    XyDto,
};
use crate::ws::protocol::{event_frame_with_payload, Channel};
use crate::http::input_device_state::{typed_event_name, ButtonPresenceDto};

pub const RUNTIME_STATE_CHANNELS: &[Channel] = &[Channel::VirtualLamps, Channel::PhysicalDevices];

struct Projection<'a> {
    event_type: &'static str,
    channels: &'static [Channel],
    body: ProjectionBody<'a>,
}

enum ProjectionBody<'a> {
    Operation(&'a OperationStatusChangedEvent),
    RulesChanged(&'a RulesChangedEvent),
    RulesActivation(&'a RulesActivationEvent),
    InputEvent(&'a DaliInputEventObservedEvent),
    ClusterInputEvent(&'a ClusterInputEventObservedEvent),
    ButtonPresence(&'a ButtonPresenceChangedEvent),
    KeyIndicator(&'a KeyIndicatorChangedEvent),
    Night(&'a NightChangedEvent),
    Identity(IdentityIds),
}

impl ProjectionBody<'_> {
    fn to_payload(&self) -> Value {
        match self {
            Self::Operation(ev) => operation_payload(ev),
            Self::RulesChanged(ev) => json!({
                "revision": ev.revision,
                "rule_count": ev.rule_count,
                "lang_id": ev.lang_id,
            }),
            Self::RulesActivation(ev) => json!({
                "rule_name": ev.rule_name.as_str(),
                "dry": ev.dry,
                "effects": ev.effects,
                "partial": ev.partial,
                "cause": RulesPartialCause::from_code(ev.partial).map(RulesPartialCause::name),
                "trigger_to_publish_ms": ev.trigger_to_publish_ms,
            }),
            Self::InputEvent(ev) => input_event_payload(ev),
            Self::ClusterInputEvent(ev) => cluster_input_event_payload(ev),
            Self::ButtonPresence(ev) => button_presence_payload(ev),
            Self::KeyIndicator(ev) => json!({
                "adapter_id": ev.registry_adapter_id,
                "short_address": ev.short_address,
                "instance": ev.instance_number,
                "lit": ev.lit,
            }),
            Self::Night(ev) => json!({
                "everywhere": ev.everywhere,
                "rooms": RoomSet::from_mask(ev.rooms).iter().collect::<Vec<u8>>(),
            }),
            Self::Identity(ids) => json!(ids),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct IdentityIds {
    adapter_id: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    virtual_lamp_id: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    short_address: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    group_id: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scene_id: Option<u8>,
}

impl IdentityIds {
    const fn adapter(adapter_id: u8) -> Self {
        Self {
            adapter_id,
            virtual_lamp_id: None,
            short_address: None,
            group_id: None,
            scene_id: None,
        }
    }
}

type IdentityRow = (&'static str, &'static [Channel], IdentityIds);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoalesceKey {
    kind: u16,
    detail: KeyDetail,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum KeyDetail {
    Operation {
        key: dali2rust_contracts::msg::FixedText32,
    },
    KeyIndicator {
        adapter_id: u8,
        short_address: u8,
        instance_number: u8,
    },
    Identity(IdentityIds),
}

pub fn coalesce_key(envelope: &EventEnvelope) -> Option<CoalesceKey> {
    let p = projection(&envelope.payload)?;
    let detail = match p.body {
        ProjectionBody::Operation(ev) => KeyDetail::Operation {
            key: ev.operation_key.clone(),
        },
        ProjectionBody::RulesActivation(_) | ProjectionBody::InputEvent(_) | ProjectionBody::ClusterInputEvent(_) => {
            return None
        }
        ProjectionBody::RulesChanged(_) | ProjectionBody::Night(_) => KeyDetail::Identity(IdentityIds::adapter(0)),
        ProjectionBody::ButtonPresence(ev) => KeyDetail::Identity(IdentityIds {
            short_address: Some(ev.short_address),
            ..IdentityIds::adapter(ev.adapter_id)
        }),
        ProjectionBody::KeyIndicator(ev) => KeyDetail::KeyIndicator {
            adapter_id: ev.registry_adapter_id,
            short_address: ev.short_address,
            instance_number: ev.instance_number,
        },
        ProjectionBody::Identity(ids) => KeyDetail::Identity(ids),
    };
    Some(CoalesceKey {
        kind: envelope.payload.variant_index() as u16,
        detail,
    })
}

pub const WS_PROJECTED_EVENTS: &[&str] = &[
    "OperationStatusChangedEvent",
    "AdapterSettingsChangedEvent",
    "PhysicalDeviceChangedEvent",
    "VirtualLampChangedEvent",
    "GroupChangedEvent",
    "GroupMatrixChangedEvent",
    "SceneChangedEvent",
    "SceneMatrixChangedEvent",
    "InputDeviceChangedEvent",
    "KeyActionsChangedEvent",
    "KeyIndicatorChangedEvent",
    "DaliInputEventObservedEvent",
    "DaliInputDeviceLifecycleEvent",
    "RulesChangedEvent",
    "RulesActivationEvent",
    "ClusterInputEventObservedEvent",
    "ButtonPresenceChangedEvent",
    "NightChangedEvent",
];

fn projection(payload: &BusEventPayload) -> Option<Projection<'_>> {
    let (event_type, channels, body): (&'static str, &'static [Channel], ProjectionBody<'_>) =
        match payload {
            BusEventPayload::OperationStatusChangedEvent(ev) => (
                "OperationStatusChangedEvent",
                &[Channel::Operations],
                ProjectionBody::Operation(ev),
            ),
            BusEventPayload::RulesChangedEvent(ev) => (
                "RulesChangedEvent",
                &[Channel::Rules],
                ProjectionBody::RulesChanged(ev),
            ),
            BusEventPayload::RulesActivationEvent(ev) => (
                "RulesActivationEvent",
                &[Channel::Rules],
                ProjectionBody::RulesActivation(ev),
            ),
            BusEventPayload::NightChangedEvent(ev) => ("NightChangedEvent", &[Channel::Rooms], ProjectionBody::Night(ev)),
            other => return input_projection(other).or_else(|| identity_projection(other)),
        };
    Some(Projection {
        event_type,
        channels,
        body,
    })
}

fn input_projection(payload: &BusEventPayload) -> Option<Projection<'_>> {
    let (event_type, body) = match payload {
        BusEventPayload::DaliInputEventObservedEvent(ev) => ("DaliInputEventObservedEvent", ProjectionBody::InputEvent(ev)),
        BusEventPayload::ClusterInputEventObservedEvent(ev) => {
            ("ClusterInputEventObservedEvent", ProjectionBody::ClusterInputEvent(ev))
        }
        BusEventPayload::ButtonPresenceChangedEvent(ev) => ("ButtonPresenceChangedEvent", ProjectionBody::ButtonPresence(ev)),
        BusEventPayload::KeyIndicatorChangedEvent(ev) => ("KeyIndicatorChangedEvent", ProjectionBody::KeyIndicator(ev)),
        _ => return None,
    };
    Some(Projection { event_type, channels: &[Channel::Input], body })
}

fn identity_projection(payload: &BusEventPayload) -> Option<Projection<'_>> {
    let (event_type, channels, ids) =
        device_identity(payload).or_else(|| collection_identity(payload))?;
    Some(Projection {
        event_type,
        channels,
        body: ProjectionBody::Identity(ids),
    })
}

fn device_identity(payload: &BusEventPayload) -> Option<IdentityRow> {
    if let Some(row) = input_device_identity(payload) {
        return Some(row);
    }
    Some(match payload {
        BusEventPayload::AdapterSettingsChangedEvent(ev) => (
            "AdapterSettingsChangedEvent",
            &[Channel::Adapters][..],
            IdentityIds::adapter(ev.adapter_id),
        ),
        BusEventPayload::PhysicalDeviceChangedEvent(ev) => (
            "PhysicalDeviceChangedEvent",
            &[Channel::PhysicalDevices][..],
            IdentityIds {
                short_address: Some(ev.short_address),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        BusEventPayload::VirtualLampChangedEvent(ev) => (
            "VirtualLampChangedEvent",
            &[Channel::VirtualLamps][..],
            IdentityIds {
                virtual_lamp_id: Some(ev.virtual_lamp_id),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        _ => return None,
    })
}

fn input_device_identity(payload: &BusEventPayload) -> Option<IdentityRow> {
    Some(match payload {
        BusEventPayload::InputDeviceChangedEvent(ev) => (
            "InputDeviceChangedEvent",
            &[Channel::Input][..],
            IdentityIds {
                short_address: Some(ev.short_address),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        BusEventPayload::KeyActionsChangedEvent(ev) => (
            "KeyActionsChangedEvent",
            &[Channel::Input][..],
            IdentityIds {
                short_address: Some(ev.short_address),
                ..IdentityIds::adapter(ev.registry_adapter_id)
            },
        ),
        BusEventPayload::DaliInputDeviceLifecycleEvent(ev) => (
            "DaliInputDeviceLifecycleEvent",
            &[Channel::Input][..],
            IdentityIds {
                short_address: ev.short_address,
                ..IdentityIds::adapter(ev.registry_adapter_id)
            },
        ),
        _ => return None,
    })
}

fn collection_identity(payload: &BusEventPayload) -> Option<IdentityRow> {
    Some(match payload {
        BusEventPayload::GroupChangedEvent(ev) => (
            "GroupChangedEvent",
            &[Channel::Groups][..],
            IdentityIds {
                group_id: Some(ev.group_id),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        BusEventPayload::GroupMatrixChangedEvent(ev) => (
            "GroupMatrixChangedEvent",
            &[Channel::Groups][..],
            IdentityIds::adapter(ev.adapter_id),
        ),
        BusEventPayload::SceneChangedEvent(ev) => (
            "SceneChangedEvent",
            &[Channel::Scenes][..],
            IdentityIds {
                scene_id: Some(ev.scene_id),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        BusEventPayload::SceneMatrixChangedEvent(ev) => (
            "SceneMatrixChangedEvent",
            &[Channel::Scenes][..],
            IdentityIds {
                scene_id: Some(ev.scene_id),
                ..IdentityIds::adapter(ev.adapter_id)
            },
        ),
        _ => return None,
    })
}

pub fn event_channels(envelope: &EventEnvelope) -> &'static [Channel] {
    let p = projection(&envelope.payload);
    debug_assert_eq!(
        p.is_some(),
        WS_PROJECTED_EVENTS.contains(&envelope.payload.variant_name()),
        "WS_PROJECTED_EVENTS and the projection match disagree for {}",
        envelope.payload.variant_name()
    );
    p.map_or(&[], |p| p.channels)
}

pub fn project_event(envelope: &EventEnvelope, now_ms: u64) -> Vec<(Channel, String)> {
    project_event_where(envelope, &|_| true, now_ms)
}

pub fn project_event_where(
    envelope: &EventEnvelope,
    wanted: &dyn Fn(Channel) -> bool,
    now_ms: u64,
) -> Vec<(Channel, String)> {
    let Some(projection) = projection(&envelope.payload) else {
        return Vec::new();
    };
    frames_for(projection.event_type, projection.channels, wanted, now_ms, &|| projection.body.to_payload())
}

pub fn runtime_state_frames(
    adapter_id: u8,
    group: &RuntimeStateGroup,
    wanted: &dyn Fn(Channel) -> bool,
    now_ms: u64,
) -> Vec<(Channel, String)> {
    frames_for("RuntimeStateChangedEvent", RUNTIME_STATE_CHANNELS, wanted, now_ms, &|| {
        runtime_state_payload(adapter_id, group)
    })
}

fn frames_for(
    event_type: &str,
    channels: &[Channel],
    wanted: &dyn Fn(Channel) -> bool,
    now_ms: u64,
    payload: &dyn Fn() -> Value,
) -> Vec<(Channel, String)> {
    let channels: Vec<Channel> = channels.iter().copied().filter(|channel| wanted(*channel)).collect();
    if channels.is_empty() {
        return Vec::new();
    }
    let payload = serde_json::to_string(&payload()).unwrap_or_else(|_| "null".into());
    channels
        .into_iter()
        .map(|channel| (channel, event_frame_with_payload(event_type, channel, now_ms, &payload)))
        .collect()
}

fn input_event_payload(ev: &DaliInputEventObservedEvent) -> Value {
    json!({
        "adapter_id": ev.registry_adapter_id,
        "scheme": ev.scheme,
        "short_address": ev.short_address,
        "device_group": ev.device_group,
        "instance_group": ev.instance_group,
        "instance_number": ev.instance_number,
        "instance_type": ev.instance_type,
        "event": input_event_name(ev),
        "event_info": ev.event_info,
        "value": ev.typed_value,
    })
}

fn cluster_input_event_payload(ev: &ClusterInputEventObservedEvent) -> Value {
    json!({
        "node": ev.node,
        "adapter_id": ev.registry_adapter_id,
        "scheme": ev.scheme,
        "short_address": ev.short_address,
        "device_group": None::<u8>,
        "instance_group": ev.instance_groups.first().copied().flatten(),
        "instance_groups": ev.instance_groups,
        "instance_number": ev.instance_number,
        "instance_type": ev.instance_type,
        "event": typed_event_name(ev.typed, ev.event_info),
        "event_info": ev.event_info,
        "value": ev.typed_value,
    })
}

fn button_presence_payload(ev: &ButtonPresenceChangedEvent) -> Value {
    let presence = ButtonPresenceDto::from(ev.presence);
    json!({
        "adapter_id": ev.adapter_id,
        "short_address": ev.short_address,
        "link": presence.link,
        "paused_by": presence.paused_by,
        "fallback_armed": presence.fallback_armed,
        "controllers_group": presence.controllers_group,
    })
}

fn input_event_name(ev: &DaliInputEventObservedEvent) -> Option<&'static str> {
    typed_event_name(ev.typed, ev.event_info)
}

fn runtime_state_payload(adapter_id: u8, group: &RuntimeStateGroup) -> Value {
    json!({
        "adapter_id": adapter_id,
        "virtual_lamp_ids": group.virtual_lamps.iter().collect::<Vec<u8>>(),
        "short_addresses": group.short_addresses.iter().collect::<Vec<u8>>(),
        "state": runtime_state_contract(&group.setpoint, &group.observation),
    })
}

#[inline(never)]
fn runtime_state_contract(
    setpoint: &LightSetpoint,
    obs: &RuntimeObservation,
) -> Box<PhysicalDeviceStateDto> {
    let color = setpoint.color.as_ref();
    Box::new(PhysicalDeviceStateDto {
        power: setpoint.power.rest_name().to_string(),
        level: setpoint.level,
        color_mode: color.map_or("unknown", |c| c.mode.rest_name()).to_string(),
        color_temperature_kelvin: color.and_then(ColorValue::cct),
        xy: color
            .and_then(ColorValue::xy_wire)
            .map(|(x, y)| XyDto::from_wire(x, y)),
        rgb: color
            .and_then(ColorValue::rgb_channels)
            .map(|(r, g, b)| RgbDto { r, g, b }),
        waf: color
            .and_then(ColorValue::waf_channels)
            .map(|(w, a, f)| WafDto { w, a, f }),
        status: obs.status_flags.as_ref().map(status_dto),
        failure_status: obs.failure_status.as_ref().map(failure_dto),
        value_source: obs.value_source.map(|s| s.rest_name().to_string()),
        last_seen_ms: obs.last_seen_ms,
        last_dapc_source: obs.last_dapc_source.rest_name().map(str::to_string),
        error: obs.error.map(|code| RuntimeErrorDto {
            code: product_error_code_snake(code),
        }),
    })
}

fn status_dto(flags: &StatusFlags) -> StatusFlagsDto {
    StatusFlagsDto {
        raw: flags.raw,
        lamp_failure: flags.lamp_failure,
        gear_failure: flags.gear_failure,
        lamp_on: flags.lamp_on,
        limit_error: flags.limit_error,
        fade_running: flags.fade_running,
        reset_state: flags.reset_state,
        missing_short_address: flags.missing_short_address,
        power_cycle_seen: flags.power_cycle_seen,
    }
}

fn failure_dto(status: &FailureStatus) -> FailureStatusDto {
    FailureStatusDto {
        raw: status.raw,
        lamp_failure: status.lamp_failure,
        gear_failure: status.gear_failure,
        communication_failure: status.communication_failure,
        source: status.source.rest_name().to_string(),
    }
}

fn operation_payload(ev: &OperationStatusChangedEvent) -> Value {
    let mut payload = json!({
        "operation_id": ev.operation_key.as_str(),
        "type": ev.operation_type.rest_name(),
        "status": ev.status.rest_name(),
    });
    if let Some(error) = ev.error.as_ref() {
        payload["error"] = json!({
            "code": product_error_code_snake(error.code),
            "message": error.message.as_str(),
        });
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::cluster_inputs_state::ClusterInputRuntimeDto;
    use crate::http::input_device_state::InstanceRuntimeDto;
    use dali2rust_domain::dali::dev103::event::type_event;
    use dali2rust_contracts::msg::{
        AdapterSettingsChangedEvent, ButtonLink, ButtonPause, ButtonPresence, ColorValue, InputEventKind, GroupChangedEvent, GroupMatrixChangedEvent,
        PhysicalDeviceChangedEvent, SceneChangedEvent, SceneMatrixChangedEvent,
        VirtualLampChangedEvent,
    };

    const EVENT_TS_MS: u64 = 1_790_000_000_123;

    #[test]
    fn a_projected_frame_carries_the_time_it_was_projected_not_the_unstamped_envelope() {
        let renamed = envelope(VirtualLampChangedEvent { adapter_id: 0, virtual_lamp_id: 12 });
        for (_, frame) in project_event(&renamed, EVENT_TS_MS).into_iter().chain(runtime_frames(observation())) {
            let v: Value = serde_json::from_str(&frame).unwrap();
            assert_eq!(v["ts_ms"], EVENT_TS_MS);
        }
    }
    use dali2rust_contracts::bus::event_envelope;
    use dali2rust_contracts::msg::{
        fixed_text_32, ColorMode, CompactErrorPayload, ErrorCode, FailureStatus, LastDapcSource,
        OperationStatus, OperationType, Origin, PowerState, RuntimeSource, StatusFlags,
    };

    const BUS_ID: u16 = 0;
    const CORR: u64 = 42;

    fn envelope(payload: impl Into<BusEventPayload>) -> EventEnvelope {
        event_envelope(0, CORR, BUS_ID, Some(Origin::Api), payload)
    }

    fn input_event(
        scheme: u8,
        short_address: Option<u8>,
        event_info: u16,
        typed: InputEventKind,
        mono_ms: u32,
    ) -> DaliInputEventObservedEvent {
        DaliInputEventObservedEvent {
            registry_adapter_id: 0,
            scheme,
            short_address,
            device_group: None,
            instance_group: None,
            instance_number: Some(0),
            instance_type: Some(1),
            event_info,
            typed,
            typed_value: event_info,
            observed_at_ms: 1,
            observed_at_mono_ms: mono_ms,
            heard_passive: false,
        }
    }

    fn input_payload(ev: DaliInputEventObservedEvent) -> Value {
        let frames = project_event(&envelope(ev), EVENT_TS_MS);
        assert_eq!(frames.len(), 1, "one channel");
        let frame: Value = serde_json::from_str(&frames[0].1).expect("frame is json");
        frame["payload"].clone()
    }

    #[test]
    fn an_observed_press_carries_its_product_name_and_its_scheme() {
        let p = input_payload(input_event(2, Some(3), 0x002, InputEventKind::Button, 100));
        assert_eq!(p["event"], "short_press");
        assert_eq!(p["scheme"], 2);
        assert_eq!(p["short_address"], 3);
        assert_eq!(p["instance_number"], 0);
        assert_eq!(p["event_info"], 0x002);
    }

    #[test]
    fn an_unattributable_event_still_reports_the_scheme_that_made_it_so() {
        let p = input_payload(input_event(0, None, 0x002, InputEventKind::Button, 100));
        assert_eq!(p["scheme"], 0);
        assert!(p["short_address"].is_null(), "scheme 0 names no device");
        assert_eq!(p["event"], "short_press", "the event is still known");
    }

    #[test]
    fn an_untyped_event_names_nothing_and_keeps_its_bits() {
        let p = input_payload(input_event(2, Some(3), 0x1A4, InputEventKind::Generic, 100));
        assert!(p["event"].is_null());
        assert_eq!(p["event_info"], 0x1A4);
    }

    #[test]
    fn an_occurrence_carries_no_key_so_two_presses_or_two_firings_stay_two() {
        let press = envelope(input_event(2, Some(3), 0x002, InputEventKind::Button, 100));
        assert!(coalesce_key(&press).is_none(), "a press supersedes nothing");
        let firing = envelope(dali2rust_contracts::msg::RulesActivationEvent {
            rule_name: dali2rust_contracts::msg::fixed_text_64("night"),
            dry: false,
            effects: 1,
            partial: 0,
            trigger_to_publish_ms: 5,
        });
        assert!(coalesce_key(&firing).is_none(), "a firing supersedes nothing");
    }

    #[test]
    fn a_firing_names_the_cause_its_partial_code_stands_for() {
        let firing = |partial| {
            ProjectionBody::RulesActivation(&dali2rust_contracts::msg::RulesActivationEvent {
                rule_name: dali2rust_contracts::msg::fixed_text_64("far"),
                dry: false,
                effects: 0,
                partial,
                trigger_to_publish_ms: 0,
            })
            .to_payload()
        };
        assert_eq!(firing(RulesPartialCause::ClusterNodeSilent.code())["cause"], "cluster_node_silent");
        assert!(firing(0)["cause"].is_null(), "a whole firing names no cause");
    }

    fn cct_setpoint() -> LightSetpoint {
        LightSetpoint {
            power: PowerState::On,
            level: Some(180),
            color: Some(ColorValue {
                mode: ColorMode::Cct,
                color_temperature_kelvin: 3000,
                ..ColorValue::default()
            }),
        }
    }

    fn observation() -> RuntimeObservation {
        RuntimeObservation {
            status_flags: Some(StatusFlags {
                raw: 0,
                lamp_failure: false,
                gear_failure: false,
                lamp_on: false,
                limit_error: false,
                fade_running: false,
                reset_state: false,
                missing_short_address: false,
                power_cycle_seen: false,
            }),
            failure_status: Some(FailureStatus::default()),
            value_source: Some(RuntimeSource::Poller),
            last_seen_ms: Some(123_456),
            last_dapc_source: LastDapcSource::Unknown,
            error: None,
        }
    }

    fn runtime_group(observation: RuntimeObservation) -> RuntimeStateGroup {
        RuntimeStateGroup {
            virtual_lamps: [12, 13].into_iter().collect(),
            short_addresses: [17, 18, 19].into_iter().collect(),
            setpoint: cct_setpoint(),
            observation,
        }
    }

    fn runtime_frames(observation: RuntimeObservation) -> Vec<(Channel, String)> {
        runtime_state_frames(0, &runtime_group(observation), &|_| true, EVENT_TS_MS)
    }

    #[test]
    fn runtime_state_matches_the_canonical_fixture() {
        let frames = runtime_frames(observation());
        let (_, frame) = frames
            .iter()
            .find(|(c, _)| *c == Channel::VirtualLamps)
            .expect("virtual_lamps frame");
        let v: Value = serde_json::from_str(frame).unwrap();
        assert_eq!(v["type"], "RuntimeStateChangedEvent");
        assert_eq!(v["channel"], "virtual_lamps");
        let p = &v["payload"];
        assert_eq!(p["adapter_id"], 0);
        assert_eq!(p["virtual_lamp_ids"], json!([12, 13]), "one frame names every lamp in that state");
        assert_eq!(p["short_addresses"], json!([17, 18, 19]), "gear without a lamp is named too");
        let s = &p["state"];
        assert_eq!(s["power"], "on");
        assert_eq!(s["level"], 180);
        assert_eq!(s["color_mode"], "cct");
        assert_eq!(s["color_temperature_kelvin"], 3000);
        assert!(s["xy"].is_null());
        assert!(s["rgb"].is_null());
        assert_eq!(s["value_source"], "poller");
        assert_eq!(s["last_seen_ms"], 123_456);
        assert!(s["last_dapc_source"].is_null());
        assert!(s["error"].is_null());
        assert_eq!(s["status"]["raw"], 0);
        assert_eq!(s["failure_status"]["source"], "poller");
    }

    #[test]
    fn an_operator_read_names_the_asker_as_rest_does() {
        let read = RuntimeObservation {
            value_source: Some(RuntimeSource::Readback),
            ..observation()
        };
        let frames = runtime_frames(read);
        let (_, frame) = frames.first().expect("a runtime frame");
        let v: Value = serde_json::from_str(frame).unwrap();
        assert_eq!(v["payload"]["state"]["value_source"], "api");
    }

    #[test]
    fn a_runtime_commit_reaches_both_views_of_the_same_gear() {
        let channels: Vec<Channel> = runtime_frames(observation())
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        assert_eq!(
            channels,
            vec![Channel::VirtualLamps, Channel::PhysicalDevices]
        );
    }

    #[test]
    fn an_operation_frame_carries_the_string_key_and_no_correlation() {
        let ev = envelope(OperationStatusChangedEvent {
            operation_type: OperationType::AttributeRead,
            status: OperationStatus::Running,
            error: None,
            started_at_ms: 1,
            finished_at_ms: None,
            ttl_remaining_ms: 60_000,
            operation_key: fixed_text_32("pd-attr-0-17-42"),
        });
        let (channel, frame) = project_event(&ev, EVENT_TS_MS).into_iter().next().unwrap();
        assert_eq!(channel, Channel::Operations);
        let v: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["payload"]["operation_id"], "pd-attr-0-17-42");
        assert_eq!(v["payload"]["type"], "attribute_read");
        assert_eq!(v["payload"]["status"], "running");
        assert!(v["payload"].get("correlation_id").is_none());
        assert!(v["payload"].get("error").is_none());
    }

    #[test]
    fn a_terminal_operation_carries_its_error() {
        let ev = envelope(OperationStatusChangedEvent {
            operation_type: OperationType::CommissioningAddressChange,
            status: OperationStatus::Failed,
            error: Some(CompactErrorPayload::new(
                ErrorCode::VerifyFailed,
                "readback mismatch",
            )),
            started_at_ms: 1,
            finished_at_ms: Some(2),
            ttl_remaining_ms: 0,
            operation_key: fixed_text_32("comm-addr-0-17"),
        });
        let (_, frame) = project_event(&ev, EVENT_TS_MS).into_iter().next().unwrap();
        let v: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["payload"]["error"]["code"], "verify_failed");
        assert_eq!(v["payload"]["error"]["message"], "readback mismatch");
    }

    #[test]
    fn identity_events_are_thin_triggers_not_dtos() {
        let ev = envelope(dali2rust_contracts::msg::VirtualLampChangedEvent {
            adapter_id: 0,
            virtual_lamp_id: 12,
        });
        let (channel, frame) = project_event(&ev, EVENT_TS_MS).into_iter().next().unwrap();
        assert_eq!(channel, Channel::VirtualLamps);
        let v: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["payload"]["virtual_lamp_id"], 12);
        assert!(v["payload"].get("name").is_none());
    }

    fn one_of_every_projected_event() -> Vec<EventEnvelope> {
        vec![
            envelope(dali2rust_contracts::msg::OperationStatusChangedEvent {
                operation_type: dali2rust_contracts::msg::OperationType::GroupApply,
                status: dali2rust_contracts::msg::OperationStatus::Running,
                error: None,
                started_at_ms: 1,
                finished_at_ms: None,
                ttl_remaining_ms: 1_000,
                operation_key: dali2rust_contracts::msg::fixed_text_32("grp-apply-0-1"),
            }),
            envelope(AdapterSettingsChangedEvent {
                adapter_id: 0,
                name: dali2rust_contracts::msg::fixed_text_64("bus a"),
                enabled: true,
            }),
            envelope(PhysicalDeviceChangedEvent {
                adapter_id: 0,
                short_address: 17,
            }),
            envelope(dali2rust_contracts::msg::InputDeviceChangedEvent {
                adapter_id: 0,
                short_address: 3,
            }),
            envelope(dali2rust_contracts::msg::KeyActionsChangedEvent {
                registry_adapter_id: 0,
                short_address: 3,
            }),
            envelope(dali2rust_contracts::msg::DaliInputEventObservedEvent {
                registry_adapter_id: 0,
                scheme: 2,
                short_address: Some(3),
                device_group: None,
                instance_group: None,
                instance_number: Some(0),
                instance_type: None,
                event_info: 0x002,
                typed: dali2rust_contracts::msg::InputEventKind::Generic,
                typed_value: 0,
                observed_at_ms: 1,
                observed_at_mono_ms: 1,
                heard_passive: false,
            }),
            envelope(dali2rust_contracts::msg::DaliInputDeviceLifecycleEvent {
                registry_adapter_id: 0,
                kind: dali2rust_contracts::msg::InputDeviceLifecycleKind::PowerCycle,
                short_address: Some(3),
                device_group: None,
                observed_at_ms: 1,
                observed_at_mono_ms: 1,
            }),
            envelope(VirtualLampChangedEvent {
                adapter_id: 0,
                virtual_lamp_id: 12,
            }),
            envelope(GroupChangedEvent {
                adapter_id: 0,
                group_id: 3,
            }),
            envelope(GroupMatrixChangedEvent { adapter_id: 0 }),
            envelope(SceneChangedEvent {
                adapter_id: 0,
                scene_id: 4,
            }),
            envelope(SceneMatrixChangedEvent {
                adapter_id: 0,
                scene_id: 4,
            }),
            envelope(NightChangedEvent { rooms: 0b101, everywhere: false, awake: 0b010, found: 0b001 }),
            envelope(dali2rust_contracts::msg::RulesChangedEvent {
                revision: 1,
                rule_count: 1,
                lang_id: 1,
            }),
            envelope(dali2rust_contracts::msg::RulesActivationEvent {
                rule_name: dali2rust_contracts::msg::fixed_text_64("night"),
                dry: false,
                effects: 1,
                partial: 0,
                trigger_to_publish_ms: 5,
            }),
            envelope(neighbour_press()),
            envelope(button_gone_quiet(3)),
            envelope(indicator_of(0, Some(true))),
        ]
    }

    const fn indicator_of(instance_number: u8, lit: Option<bool>) -> KeyIndicatorChangedEvent {
        KeyIndicatorChangedEvent { registry_adapter_id: 1, short_address: 3, instance_number, lit }
    }

    #[test]
    fn an_indicator_travels_as_its_row_in_the_list_and_only_the_newest_of_one_key_stands() {
        let frames = project_event(&envelope(indicator_of(2, Some(true))), EVENT_TS_MS);
        let frame: Value = serde_json::from_str(&frames.first().expect("one frame").1).expect("json");
        assert_eq!(frame["payload"], json!({ "adapter_id": 1, "short_address": 3, "instance": 2, "lit": true }));
        let key = |instance, lit| coalesce_key(&envelope(indicator_of(instance, lit)));
        assert_eq!(key(2, Some(true)), key(2, None));
        assert_ne!(key(2, None), key(3, None), "two keys of one button are two states");
    }

    fn button_gone_quiet(short_address: u8) -> ButtonPresenceChangedEvent {
        let presence = ButtonPresence {
            link: Some(ButtonLink::Paused),
            paused_by: Some(ButtonPause::QuiescentMode),
            fallback_armed: Some(false),
            controllers_group: Some(31),
        };
        ButtonPresenceChangedEvent { adapter_id: 1, short_address, presence }
    }

    #[test]
    fn a_button_s_presence_travels_whole_and_the_newest_of_one_button_stands_for_the_older() {
        let frames = project_event(&envelope(button_gone_quiet(3)), EVENT_TS_MS);
        let (channel, frame) = frames.first().expect("one frame");
        let frame: Value = serde_json::from_str(frame).expect("json");
        assert_eq!((*channel, &frame["type"]), (Channel::Input, &json!("ButtonPresenceChangedEvent")));
        assert_eq!(frame["payload"], json!({
            "adapter_id": 1,
            "short_address": 3,
            "link": "paused",
            "paused_by": "quiescent_mode",
            "fallback_armed": false,
            "controllers_group": 31,
        }));
        let key = |short| coalesce_key(&envelope(button_gone_quiet(short)));
        assert_eq!(key(3), key(3));
        assert_ne!(key(3), key(4), "two buttons are two states");
    }

    fn neighbour_press() -> ClusterInputEventObservedEvent {
        ClusterInputEventObservedEvent {
            node: 2,
            registry_adapter_id: 0,
            short_address: 7,
            instance_number: Some(1),
            instance_type: Some(1),
            instance_groups: [Some(4), None, Some(9)],
            scheme: 1,
            event_info: 1,
            typed: InputEventKind::Button,
            typed_value: 0,
            received_at_mono_ms: 1,
        }
    }

    #[test]
    fn a_rest_input_row_names_its_last_event_as_the_websocket_event_does() {
        const INFO_CODES: u16 = 0x400;
        let mut named = 0_u32;
        for instance_type in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(9)] {
            for event_info in 0..INFO_CODES {
                let typed = type_event(instance_type, event_info).kind();
                let ev = ClusterInputEventObservedEvent { instance_type, event_info, typed, ..neighbour_press() };
                let ws = cluster_input_event_payload(&ev)["event"].as_str().map(str::to_owned);
                let rest = ClusterInputRuntimeDto::new(instance_type, Some(event_info), None, None);
                assert_eq!(rest.last_event.map(str::to_owned), ws, "type {instance_type:?} info {event_info:#x}");
                let detail = InstanceRuntimeDto::new(instance_type, Some(event_info), None, 0, None);
                assert_eq!(detail.last_event.map(str::to_owned), ws, "detail type {instance_type:?} info {event_info:#x}");
                named += u32::from(ws.is_some());
            }
        }
        assert!(named > 0, "the comparison saw named events");
    }

    #[test]
    fn a_neighbour_s_press_has_the_local_shape_plus_its_node_and_is_never_coalesced() {
        let ev = envelope(neighbour_press());
        assert_eq!(coalesce_key(&ev), None);
        let (channel, text) = project_event(&ev, EVENT_TS_MS).pop().expect("one frame");
        assert_eq!(channel, Channel::Input);
        let frame: Value = serde_json::from_str(&text).expect("one JSON frame");
        let payload = &frame["payload"];
        assert_eq!(frame["type"], "ClusterInputEventObservedEvent");
        assert_eq!((payload["node"].as_u64(), payload["adapter_id"].as_u64(), payload["short_address"].as_u64()), (Some(2), Some(0), Some(7)));
        assert_eq!((payload["instance_number"].as_u64(), payload["instance_group"].as_u64()), (Some(1), Some(4)));
        assert_eq!(payload["instance_groups"], json!([4, null, 9]));
        assert_eq!(payload["event"], "press");
        assert_eq!(payload["device_group"], Value::Null);
    }

    #[test]
    fn a_change_of_the_night_names_the_rooms_it_is_night_in() {
        let (channel, frame) = project_event(&envelope(NightChangedEvent { rooms: 0b101, everywhere: false, awake: 0b010, found: 0b001 }), EVENT_TS_MS).remove(0);
        let frame: Value = serde_json::from_str(&frame).expect("one JSON frame");
        assert_eq!((channel, &frame["type"]), (Channel::Rooms, &json!("NightChangedEvent")));
        assert_eq!(frame["payload"], json!({ "everywhere": false, "rooms": [1, 3] }));
    }

    #[test]
    fn event_channels_names_exactly_the_channels_the_projection_produces() {
        for ev in one_of_every_projected_event() {
            let produced: Vec<Channel> = project_event(&ev, EVENT_TS_MS).into_iter().map(|(c, _)| c).collect();
            assert_eq!(
                produced,
                event_channels(&ev).to_vec(),
                "projection and routing disagree for {:?}",
                ev.payload
            );
            assert!(!produced.is_empty(), "{:?} projects to nothing", ev.payload);
        }
    }

    #[test]
    fn ws_projected_events_matches_the_projection_table_exactly() {
        let mut sampled: Vec<&str> = one_of_every_projected_event()
            .iter()
            .map(|ev| ev.payload.variant_name())
            .collect();
        sampled.sort_unstable();
        let mut declared: Vec<&str> = WS_PROJECTED_EVENTS.to_vec();
        declared.sort_unstable();
        assert_eq!(
            sampled, declared,
            "WS_PROJECTED_EVENTS and the projected-sample inventory disagree"
        );
    }

    #[test]
    fn an_unprojected_event_reaches_no_channel_either() {
        let ev = envelope(dali2rust_contracts::msg::DaliDiscoveryFailedEvent {});
        assert!(event_channels(&ev).is_empty());
        assert!(project_event(&ev, EVENT_TS_MS).is_empty());
    }

    #[test]
    fn every_projected_state_has_a_coalesce_key_and_occurrences_and_unprojected_have_none() {
        for ev in one_of_every_projected_event() {
            let occurrence = matches!(
                ev.payload,
                BusEventPayload::DaliInputEventObservedEvent(_)
                    | BusEventPayload::ClusterInputEventObservedEvent(_)
                    | BusEventPayload::RulesActivationEvent(_)
            );
            assert_eq!(
                coalesce_key(&ev).is_none(),
                occurrence,
                "a state is keyed and an occurrence is not: {:?}",
                ev.payload
            );
        }
        let unprojected = envelope(dali2rust_contracts::msg::DaliDiscoveryFailedEvent {});
        assert!(coalesce_key(&unprojected).is_none());
    }

    #[test]
    fn coalesce_keys_merge_same_identity_and_separate_kinds() {
        let lamp_a = envelope(VirtualLampChangedEvent {
            adapter_id: 0,
            virtual_lamp_id: 1,
        });
        let lamp_b = envelope(VirtualLampChangedEvent {
            adapter_id: 0,
            virtual_lamp_id: 2,
        });
        assert_eq!(coalesce_key(&lamp_a), coalesce_key(&lamp_a.clone()), "same lamp, same kind: one client-side row");
        assert_ne!(coalesce_key(&lamp_a), coalesce_key(&lamp_b));
        let matrix = envelope(GroupMatrixChangedEvent { adapter_id: 0 });
        let settings = envelope(AdapterSettingsChangedEvent {
            adapter_id: 0,
            name: dali2rust_contracts::msg::fixed_text_64("bus a"),
            enabled: true,
        });
        assert_ne!(coalesce_key(&matrix), coalesce_key(&settings));
    }

    #[test]
    fn a_channel_nobody_watches_is_not_serialized() {
        let group = runtime_group(observation());
        let frames = runtime_state_frames(0, &group, &|c| c == Channel::PhysicalDevices, EVENT_TS_MS);
        let channels: Vec<Channel> = frames.iter().map(|(c, _)| *c).collect();
        assert_eq!(channels, vec![Channel::PhysicalDevices]);
        assert!(runtime_state_frames(0, &group, &|_| false, EVENT_TS_MS).is_empty());
    }

    #[test]
    fn the_state_block_is_the_same_shape_the_rest_surface_serializes() {
        let (_, frame) = runtime_frames(observation()).into_iter().next().unwrap();
        let ws: Value = serde_json::from_str(&frame).unwrap();
        let ws_keys: Vec<&String> = ws["payload"]["state"].as_object().unwrap().keys().collect();
        let rest = serde_json::to_value(crate::http::physical_device_state::state_view_to_dto(
            dali2rust_domain::registry::PhysicalDeviceStateView::default(),
        ))
        .unwrap();
        let rest_keys: Vec<&String> = rest.as_object().unwrap().keys().collect();
        assert_eq!(ws_keys, rest_keys);
    }

    #[test]
    fn a_runtime_error_is_the_product_code_not_a_discriminant() {
        let mut observation = observation();
        observation.error = Some(ErrorCode::VlUnbound);
        let (_, frame) = runtime_frames(observation).into_iter().next().unwrap();
        let v: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(v["payload"]["state"]["error"]["code"], "vl_unbound");
    }

    #[test]
    fn a_zeroed_colour_is_null_rather_than_zero_kelvin() {
        let setpoint = LightSetpoint { power: PowerState::On, level: Some(100), color: Some(ColorValue::default()) };
        let group = RuntimeStateGroup { setpoint, ..runtime_group(RuntimeObservation::default()) };
        let (_, frame) = runtime_state_frames(0, &group, &|_| true, EVENT_TS_MS).into_iter().next().unwrap();
        let v: Value = serde_json::from_str(&frame).unwrap();
        assert!(v["payload"]["state"]["color_temperature_kelvin"].is_null());
        assert_eq!(v["payload"]["state"]["color_mode"], "unknown");
    }
}
