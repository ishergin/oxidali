use crate::http::button_firmware_state::ButtonFirmwareHttpState;
use crate::ws::protocol::{event_frame_with_payload, Channel};

pub const BUTTON_FIRMWARE_FRAME_CEILING_BYTES: usize = 5_632;

#[must_use]
pub fn button_firmware_frame(state: &dyn ButtonFirmwareHttpState, ts_ms: u64) -> String {
    let payload = serde_json::to_string(&state.button_firmware()).unwrap_or_else(|_| "null".into());
    event_frame_with_payload("ButtonFirmware", Channel::Operations, ts_ms, &payload)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::button_firmware_state::{
        ButtonCandidateDto, ButtonFirmwareDto, ButtonPackageDto, ButtonParticipantDto, ButtonUpdateDto, ButtonUpdateOrder,
        UploadRefusal,
    };
    use crate::http::hex_id::HexId;

    const WIDEST_KEY: &str = "btn-fw-255-18446744073709551615";
    const ADDRESSES: usize = 64;

    struct Widest;

    impl ButtonFirmwareHttpState for Widest {
        fn button_firmware(&self) -> ButtonFirmwareDto {
            let version = || "255.255".to_owned();
            let participant = ButtonParticipantDto { short_address: 63, from_version: Some(version()), state: "left_the_transfer" };
            let package = ButtonPackageDto {
                id: HexId([u8::MAX; 8]),
                version: version(),
                image_bytes: u32::MAX,
                gtin: "281474976710655".into(),
                hardware_from: version(),
                hardware_to: version(),
            };
            let update = ButtonUpdateDto {
                operation_id: WIDEST_KEY.into(),
                adapter_id: u8::MAX,
                version: version(),
                phase: "interrupted",
                percent: 100,
                seconds_left: Some(u32::MAX),
                participants: vec![participant; ADDRESSES],
            };
            ButtonFirmwareDto { package: Some(package), update: Some(update) }
        }

        fn is_updating(&self) -> bool {
            true
        }

        fn candidates(&self) -> Vec<ButtonCandidateDto> {
            Vec::new()
        }

        fn place_order(&self, _order: ButtonUpdateOrder) {}

        fn put_part(&self, _part: usize, _bytes: &[u8]) -> Result<(), UploadRefusal> {
            Ok(())
        }

        fn check_upload(&self, _size_bytes: usize, _crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
            Err(UploadRefusal::Unfinished("parts_missing"))
        }
    }

    #[test]
    fn the_button_firmware_frame_of_a_full_segment_fits_its_ceiling_and_carries_the_resource() {
        let frame = button_firmware_frame(&Widest, u64::MAX);
        eprintln!("worst-case ButtonFirmware: {} B of {BUTTON_FIRMWARE_FRAME_CEILING_BYTES} B ceiling", frame.len());
        assert!(frame.len() <= BUTTON_FIRMWARE_FRAME_CEILING_BYTES);
        let parsed: serde_json::Value = serde_json::from_str(&frame).expect("json");
        assert_eq!((parsed["type"].as_str(), parsed["channel"].as_str()), (Some("ButtonFirmware"), Some("operations")));
        assert_eq!(parsed["payload"], serde_json::to_value(Widest.button_firmware()).expect("json"));
    }
}
