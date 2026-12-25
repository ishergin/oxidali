use dali2rust_contracts::msg::{
    ButtonLink, ButtonPause, ButtonPortMode, ButtonPresence, ButtonReadout, InputEventKind,
};
use dali2rust_domain::dali::dev103::event::{type_event, ButtonEvent, OccupancyEvent};
use dali2rust_domain::dali::dev103::FeedbackOpcodeMap;
use serde::Serialize;

use super::button_settings::ButtonSettingsDto;
use super::button_statistics::ButtonStatisticsDto;
use dali2rust_domain::dali::db4b::Settings;

#[derive(Clone, Debug, Serialize)]
pub struct InputDeviceSummaryDto {
    pub adapter_id: u8,
    pub short_address: u8,
    pub product: Option<&'static str>,
    pub link: Option<&'static str>,
    pub name: Option<String>,
    pub present: bool,
    pub instance_count: u8,
    pub first_instance_type: Option<u8>,
    pub ha_expose: bool,
    pub ha_device: &'static str,
    pub last_seen_ms: Option<u64>,
    pub last_event_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReadValueDto<T> {
    pub value: Option<T>,
    pub read_at_ms: Option<u64>,
}

impl<T> ReadValueDto<T> {
    pub fn new(value: Option<T>, read_at_ms: Option<u64>) -> Self {
        Self { value, read_at_ms }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct InstanceDto {
    pub instance_number: u8,
    pub instance_type: Option<u8>,
    pub instance_type_name: Option<&'static str>,
    pub instance_status: Option<u8>,
    pub resolution: Option<u8>,
    pub event_scheme: ReadValueDto<u8>,
    pub event_scheme_confirmed: bool,
    pub event_filter: ReadValueDto<Vec<u8>>,
    pub event_priority: ReadValueDto<u8>,
    pub instance_groups: Vec<ReadValueDto<Option<u8>>>,
    pub timers: Vec<ReadValueDto<u8>>,
    pub manual_config_active: Option<bool>,
    pub manual_config: InstanceManualConfigDto,
    pub feedback: FeedbackDto,
    pub runtime: InstanceRuntimeDto,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct InstanceManualConfigDto {
    pub instance_103: Option<u8>,
    pub instance_3xx: Option<u8>,
    pub feature: Option<u8>,
    pub read_at_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct DeviceManualConfigDto {
    pub device: Option<u8>,
    pub feature: Option<u8>,
    pub read_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FeedbackDto {
    pub probed: bool,
    pub present: bool,
    pub opcode_map: Option<&'static str>,
    pub capability: Option<u8>,
    pub colour_capability: Option<u8>,
    pub timing: Option<u8>,
    pub active_brightness: Option<u8>,
    pub active_colour: Option<u8>,
    pub inactive_brightness: Option<u8>,
    pub inactive_colour: Option<u8>,
}

#[derive(Clone, Debug, Serialize)]
pub struct InstanceRuntimeDto {
    pub last_event: Option<&'static str>,
    pub last_event_info: Option<u16>,
    pub last_event_at_ms: Option<u64>,
    pub event_count: u32,
    pub input_value: Option<u16>,
}

impl InstanceRuntimeDto {
    #[must_use]
    pub fn new(
        instance_type: Option<u8>,
        last_event_info: Option<u16>,
        last_event_at_ms: Option<u64>,
        event_count: u32,
        input_value: Option<u16>,
    ) -> Self {
        let last_event = last_event_info.and_then(|info| instance_event_name(instance_type, info));
        Self { last_event, last_event_info, last_event_at_ms, event_count, input_value }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct InputDeviceDto {
    #[serde(flatten)]
    pub summary: InputDeviceSummaryDto,
    pub notes: Option<String>,
    pub device_capabilities: Option<u8>,
    pub device_status: Option<u8>,
    pub version_number: Option<u8>,
    pub now_ms: u64,
    pub nvm_settling_until_ms: Option<u64>,
    pub manual_config_changed_at_ms: Option<u64>,
    pub manual_config: DeviceManualConfigDto,
    pub redundancy_peer: bool,
    pub instances: Vec<InstanceDto>,
}

pub const PRODUCT_DB4B: &str = "db4b";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InputButtonDto {
    pub identity: InputButtonIdentityDto,
    pub port_mode: Option<&'static str>,
    pub generation: u16,
    pub changed_elsewhere: bool,
    pub presence: ButtonPresenceDto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonPresenceDto {
    pub link: Option<&'static str>,
    pub paused_by: Option<&'static str>,
    pub fallback_armed: Option<bool>,
    pub controllers_group: Option<u8>,
}

impl From<ButtonPresence> for ButtonPresenceDto {
    fn from(presence: ButtonPresence) -> Self {
        Self {
            link: presence.link.map(button_link_name),
            paused_by: presence.paused_by.map(button_pause_name),
            fallback_armed: presence.fallback_armed,
            controllers_group: presence.controllers_group,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InputButtonIdentityDto {
    pub gtin: Option<String>,
    pub firmware: Option<String>,
    pub serial: String,
    pub hardware: Option<String>,
}

impl InputButtonDto {
    #[must_use]
    pub fn new(button: &ButtonReadout, presence: ButtonPresence) -> Self {
        let identity = &button.identity;
        Self {
            identity: InputButtonIdentityDto {
                gtin: identity.gtin.map(gtin_text),
                firmware: identity.firmware.map(version_text),
                serial: serial_text(identity.serial),
                hardware: identity.hardware.map(version_text),
            },
            port_mode: button.port_mode.map(port_mode_name),
            generation: button.generation,
            changed_elsewhere: false,
            presence: presence.into(),
        }
    }
}

fn gtin_text(gtin: [u8; 6]) -> String {
    gtin.iter().fold(0u64, |number, byte| (number << u8::BITS) | u64::from(*byte)).to_string()
}

fn version_text([major, minor]: [u8; 2]) -> String {
    format!("{major}.{minor}")
}

fn serial_text(serial: [u8; 8]) -> String {
    serial.iter().map(|byte| format!("{byte:02X}")).collect()
}

#[must_use]
pub const fn button_link_name(link: ButtonLink) -> &'static str {
    match link {
        ButtonLink::Present => "present",
        ButtonLink::NotAnswering => "not_answering",
        ButtonLink::Paused => "paused",
        ButtonLink::Unknown => "unknown",
    }
}

const fn button_pause_name(pause: ButtonPause) -> &'static str {
    match pause {
        ButtonPause::Standby => "standby",
        ButtonPause::QuiescentMode => "quiescent_mode",
        ButtonPause::AdapterDisabled => "adapter_disabled",
        ButtonPause::BusJob => "bus_job",
    }
}

pub(super) const fn port_mode_name(mode: ButtonPortMode) -> &'static str {
    match mode {
        ButtonPortMode::FourKeys => "four_keys",
        ButtonPortMode::EncoderAndTwoKeys => "encoder_and_two_keys",
        ButtonPortMode::EncoderWithPushAndKey => "encoder_with_push_and_key",
    }
}

#[must_use]
pub fn instance_type_name(instance_type: u8) -> Option<&'static str> {
    match instance_type {
        0 => Some("generic"),
        1 => Some("push_button"),
        2 => Some("absolute_input"),
        3 => Some("occupancy"),
        4 => Some("light_sensor"),
        _ => None,
    }
}

#[must_use]
pub fn typed_event_name(typed: InputEventKind, event_info: u16) -> Option<&'static str> {
    match typed {
        InputEventKind::Button => ButtonEvent::from_info(event_info).map(ButtonEvent::name),
        InputEventKind::Occupancy => OccupancyEvent::from_info(event_info).map(|o| {
            match (o.occupied, o.still) {
                (true, false) => "becomes occupied",
                (true, true) => "still occupied",
                (false, false) => "becomes vacant",
                (false, true) => "still vacant",
            }
        }),
        InputEventKind::Position => Some("position"),
        InputEventKind::Illuminance => Some("illuminance"),
        InputEventKind::Generic => None,
    }
}

#[must_use]
pub fn instance_event_name(instance_type: Option<u8>, event_info: u16) -> Option<&'static str> {
    typed_event_name(type_event(instance_type, event_info).kind(), event_info)
}

#[must_use]
pub fn opcode_map_name(map: FeedbackOpcodeMap) -> &'static str {
    match map {
        FeedbackOpcodeMap::DiiaCorrected => "diia_corrected",
        FeedbackOpcodeMap::Ed1 => "ed1",
    }
}

pub trait InputDeviceHttpState: Send + Sync {
    fn adapter_count(&self) -> u8;
    fn list(&self, adapter_id: u8) -> Vec<InputDeviceSummaryDto>;
    fn detail(&self, adapter_id: u8, short_address: u8) -> Option<InputDeviceDto>;
    fn button(&self, adapter_id: u8, short_address: u8) -> Option<InputButtonDto>;
    fn button_settings(&self, adapter_id: u8, short_address: u8) -> Option<ButtonSettingsDto>;
    fn button_record(&self, adapter_id: u8, short_address: u8) -> Option<Settings>;
    fn button_statistics(&self, adapter_id: u8, short_address: u8) -> Option<ButtonStatisticsDto>;
    fn revision(&self) -> u32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_contracts::msg::ButtonIdentity;

    const SERIAL: [u8; 8] = [0xDB, 0x4B, 0x00, 0x0A, 0x90, 0x13, 0x5C, 0xE8];
    const HERE: ButtonPresence =
        ButtonPresence { link: Some(ButtonLink::Present), paused_by: None, fallback_armed: Some(true), controllers_group: Some(31) };
    const UNREAD: ButtonIdentity = ButtonIdentity { gtin: None, firmware: None, serial: SERIAL, hardware: None };

    #[test]
    fn a_button_writes_its_numbers_the_way_its_label_does() {
        let identity = ButtonIdentity {
            gtin: Some([0x04, 0x65, 0x2A, 0x10, 0x20, 0x30]),
            firmware: Some([1, 2]),
            serial: SERIAL,
            hardware: Some([4, 10]),
        };
        let button = ButtonReadout { identity, port_mode: Some(ButtonPortMode::FourKeys), generation: 7 };
        let dto = serde_json::to_value(InputButtonDto::new(&button, HERE)).expect("json");
        assert_eq!(dto, serde_json::json!({
            "identity": {
                "gtin": "4832543907888",
                "firmware": "1.2",
                "serial": "DB4B000A90135CE8",
                "hardware": "4.10",
            },
            "port_mode": "four_keys",
            "generation": 7,
            "changed_elsewhere": false,
            "presence": {"link": "present", "paused_by": null, "fallback_armed": true, "controllers_group": 31},
        }));
    }

    #[test]
    fn what_the_button_did_not_say_is_null() {
        let button = ButtonReadout { identity: UNREAD, port_mode: None, generation: 0 };
        let dto = serde_json::to_value(InputButtonDto::new(&button, HERE)).expect("json");
        assert_eq!(dto["port_mode"], serde_json::Value::Null);
        for field in ["gtin", "firmware", "hardware"] {
            assert_eq!(dto["identity"][field], serde_json::Value::Null, "{field}");
        }
    }

    #[test]
    fn every_state_of_the_link_and_every_pause_has_a_name_of_its_own() {
        let links = [ButtonLink::Present, ButtonLink::NotAnswering, ButtonLink::Paused, ButtonLink::Unknown];
        assert_eq!(links.map(button_link_name), ["present", "not_answering", "paused", "unknown"]);
        let pauses =
            [ButtonPause::Standby, ButtonPause::QuiescentMode, ButtonPause::AdapterDisabled, ButtonPause::BusJob];
        assert_eq!(pauses.map(button_pause_name), ["standby", "quiescent_mode", "adapter_disabled", "bus_job"]);
    }

    #[test]
    fn every_port_mode_has_a_name_of_its_own() {
        let names = [ButtonPortMode::FourKeys, ButtonPortMode::EncoderAndTwoKeys, ButtonPortMode::EncoderWithPushAndKey]
            .map(port_mode_name);
        assert_eq!(names, ["four_keys", "encoder_and_two_keys", "encoder_with_push_and_key"]);
    }
}
