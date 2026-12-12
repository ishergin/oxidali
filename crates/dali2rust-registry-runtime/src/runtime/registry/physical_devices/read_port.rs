use super::*;

impl PhysicalDeviceReadPort for RegistryStore {
    fn physical_device_summary_view(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<PhysicalDeviceSummaryView> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        Some(self.physical_device_to_summary_view(short_address, rec))
    }

    fn physical_device_core_view(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<PhysicalDeviceCoreView> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        let mut view = self.physical_device_to_core_view(adapter_id, short_address, rec);
        view.policy_mismatch = device_policy_mismatch(&g, adapter_id, short_address, rec);
        Some(view)
    }

    fn physical_device_attribute_section(
        &self,
        adapter_id: u8,
        short_address: u8,
        kind: AttributeSectionKind,
    ) -> Option<AttributeSectionView> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        Some(kind.boxed_view(&**rec))
    }

    fn physical_device_memory_banks(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<Vec<MemoryBankSummaryView>> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        Some(memory_banks_view(&rec.memory_banks))
    }

    fn physical_device_capabilities(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<CapabilityFlagsView> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        Some(effective_capabilities_view(rec, rec.effective_color_mode()))
    }

    fn physical_device_supported_types(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<DeviceTypeSet> {
        let g = self.read_inner();
        g.physical_devices
            .get(&(adapter_id, short_address))?
            .supported_device_types
    }

    fn physical_device_known_types(
        &self,
        adapter_id: u8,
        short_address: u8,
    ) -> Option<DeviceTypeSet> {
        let g = self.read_inner();
        let rec = g.physical_devices.get(&(adapter_id, short_address))?;
        known_device_types(rec.supported_device_types, rec.device_type_override)
    }

    fn physical_device_bank1_layout(&self, adapter_id: u8, short_address: u8) -> Option<Bank1Layout> {
        let g = self.read_inner();
        g.physical_devices.get(&(adapter_id, short_address)).map(|rec| bank1_layout(rec))
    }

    fn physical_device_identity(&self, adapter_id: u8, short_address: u8) -> IdentityRead {
        let g = self.read_inner();
        g.physical_devices.get(&(adapter_id, short_address)).map_or(IdentityRead::Unread, |rec| registered_identity(rec))
    }

    fn physical_device_exists(&self, adapter_id: u8, short_address: u8) -> bool {
        self.read_inner()
            .physical_devices
            .contains_key(&(adapter_id, short_address))
    }

    fn list_physical_device_short_addresses(&self, adapter_id: u8) -> Vec<u8> {
        self.internal_known_physical_short_addresses(adapter_id)
    }
}


// IEC 62386-102 §9.10.4
// DiiA 251 §9.2.3
fn bank1_layout(rec: &PhysicalDeviceRecord) -> Bank1Layout {
    let header = rec.memory_banks.iter().find(|entry| {
        entry.bank == BANK_LUMINAIRE_INFO && entry.ranges.first().is_some_and(|range| range.start == 0)
    });
    let last_bank = rec.attributes.memory_identity.last_memory_bank;
    let format = rec.luminaire_info.as_ref().and_then(|info| info.content_format_id);
    Bank1Layout {
        implemented: last_bank.map(|last| last.value >= BANK_LUMINAIRE_INFO),
        content_format_id: format.map(|id| id.value),
        last_offset: header.and_then(|entry| entry.bytes.first().copied()),
    }
}

// IEC 62386-102 §9.10.6, Table 9
pub(crate) fn registered_identity(rec: &PhysicalDeviceRecord) -> IdentityRead {
    let from_start = |entry: &&MemoryBankRecord| entry.ranges.first().is_some_and(|range| range.start == 0);
    let bank0 = rec.memory_banks.iter().filter(|entry| entry.bank == IDENTITY_BANK).find(from_start);
    bank0.map_or(IdentityRead::Unread, |entry| IdentityRead::of_bank0(&entry.bytes))
}
