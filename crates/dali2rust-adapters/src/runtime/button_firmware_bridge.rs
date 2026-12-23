use std::sync::Arc;

use dali2rust_button_update_runtime::package::PackageInfo;
use dali2rust_button_update_runtime::record::{ButtonProgress, Phase};
use dali2rust_button_update_runtime::shared::{ButtonUpdates, Progress};
use dali2rust_button_update_runtime::store::UploadFault;
use dali2rust_contracts::msg::ButtonIdentity;
use dali2rust_domain::dali::dev103::MAX_SHORT_ADDRESS;
use dali2rust_domain::registry::AdapterReadPort;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_views::http::button_firmware_state::{
    version_text, ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonParticipantDto,
    ButtonUpdateDto, UploadRefusal,
};

pub(crate) struct ButtonFirmwareBridge {
    updates: Arc<ButtonUpdates>,
    store: Arc<RegistryStore>,
}

fn package_dto(info: &PackageInfo) -> ButtonPackageDto {
    ButtonPackageDto {
        version: version_text(info.version),
        image_bytes: info.image_bytes(),
        gtin: gtin_text(info.gtin),
        hardware_from: version_text(info.hardware.first),
        hardware_to: version_text(info.hardware.last),
    }
}

fn gtin_text(gtin: [u8; 6]) -> String {
    gtin.iter().fold(0, |number, byte| number << u8::BITS | u64::from(*byte)).to_string()
}

fn update_dto(progress: &Progress) -> ButtonUpdateDto {
    let record = &progress.record;
    let sending = record.phase == Phase::Sending;
    let participant = |button: &ButtonProgress| ButtonParticipantDto {
        short_address: button.short_address,
        from_version: button.from_version.map(version_text),
        state: button.state.as_str(),
    };
    ButtonUpdateDto {
        operation_id: record.operation_key.clone(),
        adapter_id: record.adapter_id,
        version: version_text(record.version),
        phase: record.phase.as_str(),
        percent: progress.percent(),
        seconds_left: sending.then(|| progress.pace.seconds_left()),
        participants: record.buttons.iter().map(participant).collect(),
    }
}

fn refusal(fault: UploadFault) -> UploadRefusal {
    match fault {
        UploadFault::PartsMissing => UploadRefusal::Unfinished(fault.as_str()),
        _ => UploadRefusal::Damaged(fault.as_str()),
    }
}

impl ButtonFirmwareBridge {
    pub(crate) fn new(updates: Arc<ButtonUpdates>, store: Arc<RegistryStore>) -> Self {
        Self { updates, store }
    }

    fn candidate(&self, adapter_id: u8, short_address: u8) -> Option<ButtonCandidateDto> {
        let identity = self.store.input_device_button(adapter_id, short_address)?.identity;
        Some(ButtonCandidateDto {
            adapter_id,
            short_address,
            firmware_version: identity.firmware.map(version_text),
            obstacle: self.obstacle(&identity),
        })
    }

    fn obstacle(&self, identity: &ButtonIdentity) -> Option<&'static str> {
        let package = self.updates.package.info()?;
        package.suits(identity).err().map(|misfit| misfit.as_str())
    }
}

impl ButtonFirmwareHttpState for ButtonFirmwareBridge {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto {
            package: self.updates.package.info().as_ref().map(package_dto),
            update: self.updates.progress().as_ref().map(update_dto),
        }
    }

    fn is_updating(&self) -> bool {
        self.updates.unfinished().is_some()
    }

    fn candidates(&self) -> Vec<ButtonCandidateDto> {
        let adapters = 0..self.store.adapter_count();
        let places = adapters.flat_map(|adapter| (0..=MAX_SHORT_ADDRESS).map(move |short| (adapter, short)));
        places.filter_map(|(adapter, short)| self.candidate(adapter, short)).collect()
    }

    fn put_part(&self, part: usize, bytes: &[u8]) -> Result<(), UploadRefusal> {
        self.updates.package.put_part(part, bytes).map_err(refusal)
    }

    fn check_upload(&self, size_bytes: usize, crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        self.updates.package.seal(size_bytes, crc32).map(|info| package_dto(&info)).map_err(refusal)
    }
}
