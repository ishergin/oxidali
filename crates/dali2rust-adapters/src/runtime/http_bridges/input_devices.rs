use std::sync::Arc;

use dali2rust_domain::dali::db4b::Settings;
use dali2rust_domain::registry::AdapterReadPort;
use dali2rust_registry_runtime::{InputDeviceSummary, RegistryStore};
use dali2rust_views::http::button_settings::ButtonSettingsDto;
use dali2rust_views::http::button_statistics::ButtonStatisticsDto;
use dali2rust_views::http::ha_device::ha_device_name;
use dali2rust_views::http::input_device_state::{
    DeviceManualConfigDto, FeedbackDto, InputButtonDto, InputDeviceDto, InputDeviceHttpState, InputDeviceSummaryDto,
    InstanceDto, InstanceManualConfigDto, InstanceRuntimeDto, PRODUCT_DB4B, ReadValueDto, button_link_name,
    instance_type_name, opcode_map_name,
};

pub(crate) struct InputDeviceHttpStateBridge {
    store: Arc<RegistryStore>,
}

impl InputDeviceHttpStateBridge {
    pub(crate) fn new(store: Arc<RegistryStore>) -> Self {
        Self { store }
    }

    fn is_redundancy_peer(&self, adapter_id: u8, short_address: u8) -> bool {
        let peer = dali2rust_domain::registry::RedundancySettingsReadPort::redundancy_settings_view(
            self.store.as_ref(),
        )
        .peer_device_short_address;
        adapter_id == crate::runtime::app_router::REDUNDANCY_REGISTRY_ADAPTER_ID && peer == Some(short_address)
    }
}

impl InputDeviceHttpState for InputDeviceHttpStateBridge {
    fn adapter_count(&self) -> u8 {
        AdapterReadPort::adapter_count(self.store.as_ref())
    }

    fn list(&self, adapter_id: u8) -> Vec<InputDeviceSummaryDto> {
        self.store
            .input_device_summaries(adapter_id)
            .into_iter()
            .map(summary_dto)
            .collect()
    }

    fn detail(&self, adapter_id: u8, short_address: u8) -> Option<InputDeviceDto> {
        let detail = self.store.input_device_detail(adapter_id, short_address)?;
        let s = detail.summary;
        let (device_capabilities, device_status, version_number) =
            (s.device_capabilities, s.device_status, s.version_number);
        Some(InputDeviceDto {
            summary: summary_dto(s),
            notes: detail.notes,
            device_capabilities,
            device_status,
            version_number,
            now_ms: 0,
            nvm_settling_until_ms: detail.nvm_settling_until_ms,
            manual_config_changed_at_ms: detail.manual_config_changed_at_ms,
            manual_config: DeviceManualConfigDto {
                device: detail.manual_config.part_103,
                feature: detail.manual_config.feature,
                read_at_ms: detail.manual_config.read_at_ms,
            },
            redundancy_peer: self.is_redundancy_peer(adapter_id, short_address),
            instances: detail.instances.iter().map(instance_dto).collect(),
        })
    }

    fn button(&self, adapter_id: u8, short_address: u8) -> Option<InputButtonDto> {
        let presence = self.store.button_presence(adapter_id, short_address)?;
        let button = self.store.input_device_button(adapter_id, short_address)?;
        let changed_elsewhere = self.store.button_changed_elsewhere(adapter_id, short_address);
        Some(InputButtonDto { changed_elsewhere, ..InputButtonDto::new(&button, presence) })
    }

    fn button_settings(&self, adapter_id: u8, short_address: u8) -> Option<ButtonSettingsDto> {
        let acts = self.store.button_presence(adapter_id, short_address)?.fallback_armed;
        Some(ButtonSettingsDto::new(self.store.input_device_button_settings(adapter_id, short_address), acts))
    }

    fn button_record(&self, adapter_id: u8, short_address: u8) -> Option<Settings> {
        self.store.input_device_button_settings(adapter_id, short_address).map(|copy| copy.settings)
    }

    fn button_statistics(&self, adapter_id: u8, short_address: u8) -> Option<ButtonStatisticsDto> {
        self.store.input_device_button(adapter_id, short_address)?;
        Some(ButtonStatisticsDto::new(self.store.button_statistics(adapter_id, short_address)))
    }

    fn revision(&self) -> u32 {
        self.store.input_devices_revision()
    }
}

fn summary_dto(s: InputDeviceSummary) -> InputDeviceSummaryDto {
    InputDeviceSummaryDto {
        adapter_id: s.adapter_id,
        short_address: s.short_address,
        product: s.button.map(|_| PRODUCT_DB4B),
        link: s.button.and_then(|presence| presence.link).map(button_link_name),
        name: s.name,
        present: s.present,
        instance_count: s.instance_count,
        first_instance_type: s.first_instance_type,
        ha_expose: s.ha_expose,
        ha_device: ha_device_name(s.ha_on_cluster),
        last_seen_ms: s.last_seen_ms,
        last_event_at_ms: s.last_event_at_ms,
    }
}

fn feedback_dto(view: &dali2rust_registry_runtime::InstanceView) -> FeedbackDto {
    let map = view.feedback_map();
    FeedbackDto {
        probed: view.feedback_probe.is_some(),
        present: map.is_some(),
        opcode_map: map.map(opcode_map_name),
        capability: view.feedback_capability.value,
        colour_capability: view.feedback_colour_capability.value,
        timing: view.feedback_timing.value,
        active_brightness: view.feedback_active_brightness.value,
        active_colour: view.feedback_active_colour.value,
        inactive_brightness: view.feedback_inactive_brightness.value,
        inactive_colour: view.feedback_inactive_colour.value,
    }
}

const fn instance_manual_config_dto(
    held: &dali2rust_registry_runtime::ManualConfigRead,
) -> InstanceManualConfigDto {
    InstanceManualConfigDto {
        instance_103: held.part_103,
        instance_3xx: held.part_3xx,
        feature: held.feature,
        read_at_ms: held.read_at_ms,
    }
}

fn read_values<T: Copy>(values: &[dali2rust_registry_runtime::ReadValue<T>]) -> Vec<ReadValueDto<T>> {
    values.iter().map(|v| ReadValueDto::new(v.value, v.read_at_ms)).collect()
}

fn instance_dto(view: &dali2rust_registry_runtime::InstanceView) -> InstanceDto {
    InstanceDto {
        instance_number: view.instance_number,
        instance_type: view.instance_type,
        instance_type_name: view.instance_type.and_then(instance_type_name),
        instance_status: view.instance_status,
        resolution: view.resolution,
        event_scheme: ReadValueDto::new(view.event_scheme.value, view.event_scheme.read_at_ms),
        event_scheme_confirmed: view.event_scheme_confirmed(),
        event_filter: ReadValueDto::new(
            view.event_filter.value.map(|bytes| bytes.to_vec()),
            view.event_filter.read_at_ms,
        ),
        event_priority: ReadValueDto::new(
            view.event_priority.value,
            view.event_priority.read_at_ms,
        ),
        instance_groups: read_values(&view.instance_groups),
        timers: read_values(&view.timers),
        manual_config_active: view.manual_config_active,
        manual_config: instance_manual_config_dto(&view.manual_config),
        feedback: feedback_dto(view),
        runtime: InstanceRuntimeDto::new(
            view.instance_type,
            view.last_event_info,
            view.last_event_at_ms,
            view.event_count,
            view.input_value,
        ),
    }
}

#[cfg(test)]
mod tests {
    use dali2rust_contracts::msg::{ButtonLink, ButtonPresence};
    use dali2rust_registry_runtime::InputDeviceSummary;

    use super::summary_dto;

    #[test]
    fn an_input_device_summary_keeps_each_field_in_its_own_place() {
        let answers = |link| ButtonPresence { link, paused_by: None, fallback_armed: None, controllers_group: None };
        let summary = InputDeviceSummary {
            adapter_id: 1,
            device_capabilities: Some(2),
            device_status: Some(3),
            version_number: Some(4),
            short_address: 5,
            name: Some("hall".to_string()),
            present: true,
            instance_count: 6,
            first_instance_type: Some(7),
            ha_expose: false,
            ha_on_cluster: true,
            last_seen_ms: Some(8),
            last_event_at_ms: Some(9),
            button: Some(answers(Some(ButtonLink::NotAnswering))),
        };
        let unwatched = summary_dto(InputDeviceSummary { button: Some(answers(None)), ..summary.clone() });
        assert_eq!((unwatched.product, unwatched.link), (Some("db4b"), None));
        let panel = summary_dto(InputDeviceSummary { button: None, ..summary.clone() });
        assert_eq!((panel.product, panel.link), (None, None));
        let dto = summary_dto(summary);
        assert_eq!((dto.product, dto.link), (Some("db4b"), Some("not_answering")));
        assert_eq!((dto.adapter_id, dto.short_address, dto.instance_count), (1, 5, 6));
        assert_eq!((dto.present, dto.ha_expose, dto.first_instance_type), (true, false, Some(7)));
        assert_eq!((dto.last_seen_ms, dto.last_event_at_ms), (Some(8), Some(9)));
        assert_eq!(dto.name.as_deref(), Some("hall"));
        assert_eq!(dto.ha_device, "cluster");
    }
}
