use std::sync::Arc;

use dali2rust_button_update_runtime::package::PackageInfo;
use dali2rust_button_update_runtime::record::{ButtonProgress, UpdateRecord};
use dali2rust_button_update_runtime::shared::{ButtonUpdates, Progress, UpdateOrder};
use dali2rust_button_update_runtime::store::UploadFault;
use dali2rust_contracts::msg::ButtonIdentity;
use dali2rust_domain::dali::dev103::MAX_SHORT_ADDRESS;
use dali2rust_domain::registry::AdapterReadPort;
use dali2rust_registry_runtime::RegistryStore;
use dali2rust_views::http::button_firmware_state::{
    ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonParticipantDto,
    ButtonUpdateDto, ButtonUpdateOrder, UploadRefusal, version_text,
};
use dali2rust_views::http::firmware_state::{FirmwareStateDto, FirmwareUpdateDto};
use dali2rust_views::http::hex_id::HexId;

pub struct FirmwareBridge {
    state: Arc<dali2rust_ota_runtime::OtaState>,
    port: Option<Arc<dyn dali2rust_platform::firmware::FirmwareUpdatePort>>,
}

impl FirmwareBridge {
    pub fn new(
        state: Arc<dali2rust_ota_runtime::OtaState>,
        port: Option<Arc<dyn dali2rust_platform::firmware::FirmwareUpdatePort>>,
    ) -> Self {
        Self { state, port }
    }
}

impl dali2rust_views::http::firmware_state::FirmwareHttpState for FirmwareBridge {
    fn firmware_dto(&self) -> dali2rust_views::http::firmware_state::FirmwareStateDto {
        let slot = match &self.port {
            Some(port) => port.slot(),
            None => dali2rust_platform::firmware::FirmwareSlot::new("", false, false),
        };
        let snapshot = self.state.snapshot(slot);
        FirmwareStateDto {
            running_slot: slot.label_str().to_string(),
            ota_capable: slot.ota_capable,
            pending_verify: slot.pending_verify,
            update: FirmwareUpdateDto {
                state: snapshot.phase.as_str(),
                url: snapshot.url.as_str().to_string(),
                downloaded_bytes: snapshot.downloaded_bytes,
                total_bytes: snapshot.total_bytes,
                percent: snapshot.percent(),
                error: snapshot.error.map(|e| e.as_str()),
            },
        }
    }
}

pub(crate) struct ButtonFirmwareBridge {
    updates: Arc<ButtonUpdates>,
    store: Arc<RegistryStore>,
}

fn button_package_dto(info: &PackageInfo) -> ButtonPackageDto {
    ButtonPackageDto {
        id: HexId(info.session),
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

fn button_update_dto(progress: &Progress) -> ButtonUpdateDto {
    let record = &progress.record;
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
        percent: record.percent(),
        seconds_left: progress.pace.seconds_left(),
        participants: record.buttons.iter().map(participant).collect(),
    }
}

fn upload_refusal(fault: UploadFault) -> UploadRefusal {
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
            serial: HexId(identity.serial),
            firmware_version: identity.firmware.map(version_text),
            obstacle: self.obstacle(&identity),
            in_update: self.is_in_the_update(adapter_id, short_address, &identity),
        })
    }

    fn is_in_the_update(&self, adapter_id: u8, short_address: u8, identity: &ButtonIdentity) -> bool {
        let chose = |record: &UpdateRecord| record.adapter_id == adapter_id && record.chose(short_address, identity.serial);
        self.updates.progress().is_some_and(|progress| chose(&progress.record))
    }

    fn obstacle(&self, identity: &ButtonIdentity) -> Option<&'static str> {
        let package = self.updates.package.info()?;
        package.suits(identity).err().map(|misfit| misfit.as_str())
    }
}

impl ButtonFirmwareHttpState for ButtonFirmwareBridge {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto {
            package: self.updates.package.info().as_ref().map(button_package_dto),
            update: self.updates.progress().as_ref().map(button_update_dto),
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

    fn place_order(&self, order: ButtonUpdateOrder) {
        let buttons = order.buttons.iter().map(|button| (button.short_address, button.serial.0)).collect();
        self.updates.place_order(UpdateOrder { operation_key: order.operation_id, package: order.package.0, buttons });
    }

    fn put_part(&self, part: usize, bytes: &[u8]) -> Result<(), UploadRefusal> {
        self.updates.package.put_part(part, bytes).map_err(upload_refusal)
    }

    fn check_upload(&self, size_bytes: usize, crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        self.updates.package.seal(size_bytes, crc32).map(|info| button_package_dto(&info)).map_err(upload_refusal)
    }
}
