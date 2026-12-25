use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dali2rust_api::http::handler::ApiHandler;
use dali2rust_api::http::handlers::button_firmware::ButtonUpdateHandler;
use dali2rust_bus::{BusConfig, BusFrame, BusHost, BusId, CorrelationIdAllocator};
use dali2rust_contracts::msg::{fixed_text_32, BusCommandPayload};
use dali2rust_test_support::button_watch::RunningOperation;
use dali2rust_test_support::recv_command_matching;
use dali2rust_views::http::button_firmware_state::{
    ButtonCandidateDto, ButtonFirmwareDto, ButtonFirmwareHttpState, ButtonPackageDto, ButtonUpdateOrder, ChosenButton,
    UploadRefusal,
};
use dali2rust_views::http::hex_id::HexId;

const BUDGET: Duration = Duration::from_secs(10);
const PATH: &str = "/api/v1/button-firmware/updates";
const SEEN: HexId = HexId([0xA1; 8]);
const HALL: HexId = HexId([0x05; 8]);
const DESK: HexId = HexId([0x06; 8]);
const ORDERS_KEPT: usize = 4;

struct Shelf {
    package: Option<HexId>,
    orders: Mutex<Vec<ButtonUpdateOrder>>,
}

fn package(id: HexId) -> ButtonPackageDto {
    let text = || "2.0".to_owned();
    ButtonPackageDto { id, version: text(), image_bytes: 1, gtin: text(), hardware_from: text(), hardware_to: text() }
}

fn known(short_address: u8, serial: HexId, obstacle: Option<&'static str>) -> ButtonCandidateDto {
    ButtonCandidateDto { adapter_id: 0, short_address, serial, firmware_version: None, obstacle, in_update: false }
}

impl ButtonFirmwareHttpState for Shelf {
    fn button_firmware(&self) -> ButtonFirmwareDto {
        ButtonFirmwareDto { package: self.package.map(package), update: None }
    }

    fn is_updating(&self) -> bool {
        false
    }

    fn candidates(&self) -> Vec<ButtonCandidateDto> {
        vec![known(5, HALL, None), known(6, DESK, Some("up_to_date"))]
    }

    fn place_order(&self, order: ButtonUpdateOrder) {
        self.orders.lock().expect("orders").push(order);
    }

    fn put_part(&self, _part: usize, _bytes: &[u8]) -> Result<(), UploadRefusal> {
        Ok(())
    }

    fn check_upload(&self, _size_bytes: usize, _crc32: u32) -> Result<ButtonPackageDto, UploadRefusal> {
        Err(UploadRefusal::Unfinished("parts_missing"))
    }
}

struct Desk {
    _host: BusHost,
    commands: Receiver<BusFrame>,
    shelf: Arc<Shelf>,
    handler: ButtonUpdateHandler,
}

fn desk(package: Option<HexId>) -> Desk {
    let kinds: &'static [&'static str] = &["ButtonFirmwareUpdateCommand"];
    let (host, publisher, commands) = BusHost::spawn(BusConfig::default(), |reg| reg.subscribe_commands(ORDERS_KEPT, kinds));
    let shelf = Arc::new(Shelf { package, orders: Mutex::default() });
    let operations = Arc::new(RunningOperation::default());
    let correlation = Arc::new(CorrelationIdAllocator::new());
    let handler = ButtonUpdateHandler::new(publisher, correlation, BusId::default(), Arc::clone(&shelf) as _, operations);
    Desk { _host: host, commands, shelf, handler }
}

impl Desk {
    fn order(&self, package: HexId, buttons: &[(u8, HexId)]) -> (u16, serde_json::Value) {
        let button = |(short, serial): &(u8, HexId)| serde_json::json!({ "short_address": short, "serial": serial.to_string() });
        let buttons: Vec<_> = buttons.iter().map(button).collect();
        let body = serde_json::json!({ "adapter_id": 0, "package": package.to_string(), "buttons": buttons }).to_string();
        let answer = self.handler.handle_request("POST", PATH, body.as_bytes(), &HashMap::new());
        (answer.status, serde_json::from_slice(&answer.body.into_bytes()).unwrap_or_default())
    }

    fn refuses(&self, package: HexId, buttons: &[(u8, HexId)], (status, cause): (u16, &str)) {
        let (answered, body) = self.order(package, buttons);
        assert_eq!(answered, status, "{cause}: {body}");
        assert!([&body["message"], &body["error"]].iter().any(|told| **told == cause), "{cause}: {body}");
        assert!(self.shelf.orders.lock().expect("orders").is_empty(), "{cause}: the refused order was placed");
        assert!(self.commands.try_iter().next().is_none(), "{cause}: the refused order reached the bus");
    }
}

#[test]
fn an_order_names_the_package_and_the_buttons_the_client_saw() {
    let desk = desk(Some(SEEN));
    desk.refuses(HexId([0xB2; 8]), &[(5, HALL)], (409, "package_changed"));
    desk.refuses(SEEN, &[(5, DESK)], (409, "button_replaced"));
    desk.refuses(SEEN, &[(7, HALL)], (404, "button_not_found"));
    desk.refuses(SEEN, &[(5, HALL), (6, DESK)], (422, "up_to_date"));
    desk.refuses(SEEN, &[], (422, "invalid_value"));
    desk.refuses(SEEN, &[(64, HALL)], (422, "invalid_value"));
    desk.refuses(SEEN, &[(5, HALL), (5, HALL)], (422, "invalid_value"));
}

#[test]
fn an_order_without_a_package_on_the_controller_is_refused() {
    desk(None).refuses(SEEN, &[(5, HALL)], (409, "no_package"));
}

#[test]
fn the_placed_order_and_the_command_carry_the_same_operation() {
    let desk = desk(Some(SEEN));
    let (status, body) = desk.order(SEEN, &[(5, HALL)]);
    assert_eq!(status, 202, "{body}");
    let operation_id = body["operation_id"].as_str().expect("an operation id").to_owned();
    let buttons = vec![ChosenButton { short_address: 5, serial: HALL }];
    let wanted = ButtonUpdateOrder { operation_id: operation_id.clone(), package: SEEN, buttons };
    assert_eq!(*desk.shelf.orders.lock().expect("orders"), [wanted]);
    let told = recv_command_matching(&desk.commands, BUDGET, |command| matches!(command, BusCommandPayload::ButtonFirmwareUpdateCommand(_)));
    let BusCommandPayload::ButtonFirmwareUpdateCommand(command) = &told.payload else { unreachable!() };
    assert_eq!((command.registry_adapter_id, &command.operation_key), (0, &fixed_text_32(&operation_id)));
}
