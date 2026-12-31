use std::collections::HashMap;
use std::sync::Arc;

use dali2rust_contracts::msg::{BusCommandPayload, ErrorCode, NightTurnCommand};
use dali2rust_domain::rooms::night::{NightRefusal, NightSettings};
use dali2rust_domain::rooms::{RoomsTable, RoomsTrouble};
use dali2rust_views::http::night_state::{parse_night_scope, parse_night_settings};
use dali2rust_views::http::rooms_state::RoomsHttpState;
use dali2rust_views::http::types::HttpResponse;
use serde_json::json;

use crate::http::dispatcher::{dispatch_and_wait_for_success, ApiBusContext};
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{json_err, json_stream_dto, parse_body_object, serialize_or_log};

const SETTINGS_FIELDS: &[&str] =
    &["revision", "not_before", "at_latest", "until_weekday", "until_weekend", "dark_minutes", "quiet_minutes", "asks_lamps"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NightRoute {
    Get,
    Put,
    Begin,
    End,
    ForThePeer,
}

pub struct NightHandler {
    bus: ApiBusContext,
    state: RoomsHttpState,
    route: NightRoute,
}

impl ApiHandler for NightHandler {
    fn handle_request(&self, _method: &str, _path: &str, body: &[u8], _params: &HashMap<String, String>) -> HttpResponse {
        let done = match self.route {
            NightRoute::Get => Ok(()),
            NightRoute::Put => self.put(body),
            NightRoute::Begin => self.turn(true, body),
            NightRoute::End => self.turn(false, body),
            NightRoute::ForThePeer => return json_stream_dto(self.state.night_for_the_peer()),
        };
        done.map_or_else(|refusal| refusal, |()| json_stream_dto(self.state.night()))
    }
}

impl NightHandler {
    pub const fn new(bus: ApiBusContext, state: RoomsHttpState, route: NightRoute) -> Self {
        Self { bus, state, route }
    }

    fn put(&self, body: &[u8]) -> Result<(), HttpResponse> {
        let body = parse_body_object(body, SETTINGS_FIELDS, &[])?;
        let told = parse_night_settings(&body).map_err(|field| wrong_field(&field))?;
        let table = self.readable_table()?;
        NightSettings::from(&told).take_the_place_of(table.rooms.night(), told.seen_revision).map_err(refused)?;
        self.told(told)
    }

    fn turn(&self, begins: bool, body: &[u8]) -> Result<(), HttpResponse> {
        let body = parse_body_object(body, &["scope", "room_id", "room_ids"], &[])?;
        let scope = parse_night_scope(&body, &self.readable_table()?.rooms).map_err(|field| wrong_field(&field))?;
        self.told(NightTurnCommand { begins, scope })
    }

    fn readable_table(&self) -> Result<Arc<RoomsTable>, HttpResponse> {
        let table = self.state.table();
        let is_readable = table.trouble != Some(RoomsTrouble::Unreadable);
        is_readable.then_some(table).ok_or_else(|| json_err(503, ErrorCode::StoreFailed.rest_name()))
    }

    fn told(&self, command: impl Into<BusCommandPayload>) -> Result<(), HttpResponse> {
        let corr = self.bus.correlation.next_id();
        let frame = self.bus.frame(corr, command.into());
        dispatch_and_wait_for_success(&self.bus.publisher, &self.bus.slots, corr, self.bus.timeout_ms, frame)
    }
}

fn refused(refusal: NightRefusal) -> HttpResponse {
    match refusal {
        NightRefusal::Field(field) => wrong_field(field),
        NightRefusal::Stale => json_message(409, ErrorCode::Conflict, refusal.name()),
    }
}

fn json_message(status: u16, code: ErrorCode, message: &str) -> HttpResponse {
    HttpResponse::json(status, serialize_or_log(&json!({ "error": code.rest_name(), "message": message })))
}

fn wrong_field(field: &str) -> HttpResponse {
    let body = json!({ "error": ErrorCode::InvalidValue.rest_name(), "message": field, "field": field });
    HttpResponse::json(422, serialize_or_log(&body))
}
