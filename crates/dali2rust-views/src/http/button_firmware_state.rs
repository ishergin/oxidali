use serde::{Deserialize, Serialize};

use crate::http::hex_id::HexId;

pub type VersionNumber = [u8; 2];

#[must_use]
pub fn version_text([major, minor]: VersionNumber) -> String {
    format!("{major}.{minor}")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonFirmwareDto {
    pub package: Option<ButtonPackageDto>,
    pub update: Option<ButtonUpdateDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonPackageDto {
    pub id: HexId,
    pub version: String,
    pub image_bytes: u32,
    pub gtin: String,
    pub hardware_from: String,
    pub hardware_to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonUpdateDto {
    pub operation_id: String,
    pub adapter_id: u8,
    pub version: String,
    pub phase: &'static str,
    pub percent: u32,
    pub seconds_left: Option<u32>,
    pub participants: Vec<ButtonParticipantDto>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonParticipantDto {
    pub short_address: u8,
    pub from_version: Option<String>,
    pub state: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ButtonCandidateDto {
    pub adapter_id: u8,
    pub short_address: u8,
    pub serial: HexId,
    pub firmware_version: Option<String>,
    pub obstacle: Option<&'static str>,
    pub in_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenButton {
    pub short_address: u8,
    pub serial: HexId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonUpdateOrder {
    pub operation_id: String,
    pub package: HexId,
    pub buttons: Vec<ChosenButton>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadRefusal {
    Unfinished(&'static str),
    Damaged(&'static str),
}

pub trait ButtonFirmwareHttpState: Send + Sync {
    fn button_firmware(&self) -> ButtonFirmwareDto;
    fn is_updating(&self) -> bool;
    fn candidates(&self) -> Vec<ButtonCandidateDto>;
    fn place_order(&self, order: ButtonUpdateOrder);
    fn put_part(&self, part: usize, bytes: &[u8]) -> Result<(), UploadRefusal>;
    fn check_upload(&self, size_bytes: usize, crc32: u32) -> Result<ButtonPackageDto, UploadRefusal>;
}
