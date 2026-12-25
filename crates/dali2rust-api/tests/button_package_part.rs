use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::button_firmware::ButtonPackagePartHandler;
use dali2rust_bus::{BusConfig, BusHost, BusId, CorrelationIdAllocator};
use dali2rust_contracts::msg::{BusCommandPayload, ButtonPackageAction};
use dali2rust_test_support::recv_command_matching;
use dali2rust_views::http::button_firmware_state::{
    ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonUpdateOrder, UploadRefusal,
};

const BUDGET: Duration = Duration::from_secs(10);
const PATH: &str = "/api/v1/button-firmware/package/parts/0";

struct Takes(Result<(), UploadRefusal>);

impl ButtonFirmwareHttpState for Takes {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto { package: None, update: None }
    }

    fn is_updating(&self) -> bool {
        false
    }

    fn candidates(&self) -> Vec<ButtonCandidateDto> {
        Vec::new()
    }

    fn place_order(&self, _order: ButtonUpdateOrder) {}

    fn put_part(&self, _part: usize, _bytes: &[u8]) -> Result<(), UploadRefusal> {
        self.0
    }

    fn check_upload(&self, _size_bytes: usize, _crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        Err(UploadRefusal::Unfinished("parts_missing"))
    }
}

#[test]
fn a_part_taken_into_memory_starts_the_patience_for_the_rest_and_a_refused_one_does_not() {
    let (_host, publisher, commands) =
        BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(4, &["ButtonFirmwarePackageCommand"]));
    let put = |verdict| {
        let correlation = Arc::new(CorrelationIdAllocator::new());
        let handler = ButtonPackagePartHandler::new(publisher.clone(), correlation, BusId::default(), Arc::new(Takes(verdict)));
        handler.handle_request("PUT", PATH, b"part", &HashMap::from([("part".to_owned(), "0".to_owned())])).status
    };
    assert_eq!(put(Err(UploadRefusal::Damaged("part_length"))), 422);
    assert_eq!(put(Ok(())), 204);
    let told = recv_command_matching(&commands, BUDGET, |command| matches!(command, BusCommandPayload::ButtonFirmwarePackageCommand(_)));
    let BusCommandPayload::ButtonFirmwarePackageCommand(command) = &told.payload else { unreachable!() };
    assert_eq!(command.action, ButtonPackageAction::AwaitUpload);
    assert!(commands.try_iter().next().is_none(), "the refused part was told too");
}
