use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_contracts::bus::command_envelope;
use dali2rust_contracts::msg::{fixed_text_32, ErrorCode, FadeWrite, OperationType, Origin, RoomFadeExecuteCommand};
use dali2rust_contracts::SOURCE_ID_UNSPECIFIED;
use dali2rust_domain::registry::OperationReadPort;
use dali2rust_domain::rooms::{RoomFadeReadPort, RoomRefusal};
use dali2rust_views::http::room_fade_state::{parse_fade, RoomFadeDto, WrongFade, FADE_FIELDS};
use dali2rust_views::http::rooms_state::RoomsHttpState;
use dali2rust_views::http::types::HttpResponse;
use serde_json::json;

use super::rooms::{read_table, refused, room_id};
use crate::http::dispatcher::ApiBusContext;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{json_err_with_message, json_stream_dto, parse_body_object, publish_apply_execute, serialize_or_log};

const NOTHING_TO_WRITE: &str = "nothing_to_write";
const ALREADY_RUNNING: &str = "room_fade_running";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomFadeRoute {
    Get,
    Write,
}

pub struct RoomFadeHandler {
    pub bus: ApiBusContext,
    pub state: RoomsHttpState,
    pub fade: Arc<dyn RoomFadeReadPort>,
    pub operations: Arc<dyn OperationReadPort>,
    pub route: RoomFadeRoute,
}

impl ApiHandler for RoomFadeHandler {
    fn handle_request(&self, _method: &str, _path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        let answer = room_id(params).and_then(|id| match self.route {
            RoomFadeRoute::Get => self.held(id),
            RoomFadeRoute::Write => self.write(id, body),
        });
        answer.unwrap_or_else(|refusal| refusal)
    }
}

impl RoomFadeHandler {
    fn held(&self, id: u8) -> Result<HttpResponse, HttpResponse> {
        if let Some(room) = self.fade.room_fade(id) {
            return Ok(json_stream_dto(RoomFadeDto::from(room)));
        }
        read_table(&self.state)?;
        Err(refused(&RoomRefusal::Unknown))
    }

    fn write(&self, id: u8, body: &[u8]) -> Result<HttpResponse, HttpResponse> {
        let fade = parse_fade(&parse_body_object(body, FADE_FIELDS, &[])?).map_err(wrong)?;
        if read_table(&self.state)?.rooms.room(id).is_none() {
            return Err(refused(&RoomRefusal::Unknown));
        }
        if self.operations.has_active_operation(OperationType::RoomFade, id) {
            return Err(json_err_with_message(409, ErrorCode::Conflict.rest_name(), ALREADY_RUNNING));
        }
        self.begin(id, fade)
    }

    fn begin(&self, room_id: u8, fade: FadeWrite) -> Result<HttpResponse, HttpResponse> {
        let (workflow, bus_id) = (self.bus.correlation.next_id(), self.bus.bus_id);
        let operation_id = format!("room-fade-{room_id}-{workflow}");
        let command = RoomFadeExecuteCommand { room_id, fade, operation_key: fixed_text_32(&operation_id) };
        let execute = command_envelope(SOURCE_ID_UNSPECIFIED, workflow, bus_id.0, Some(Origin::Api), command);
        publish_apply_execute(&self.bus.publisher, bus_id, OperationType::RoomFade, operation_id, execute)
    }
}

fn wrong(fade: WrongFade) -> HttpResponse {
    let code = ErrorCode::InvalidValue.rest_name();
    match fade {
        WrongFade::Nothing => json_err_with_message(422, code, NOTHING_TO_WRITE),
        WrongFade::Beyond { field, least, most } => {
            let body = json!({ "error": code, "message": field, "field": field, "least": least, "most": most });
            HttpResponse::json(422, serialize_or_log(&body))
        }
    }
}
