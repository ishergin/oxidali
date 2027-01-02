use std::collections::HashMap;

use dali2rust_contracts::msg::{ErrorCode, NightTurnCommand};
use dali2rust_domain::rooms::night::{NightRefusal, NightSettings};
use dali2rust_views::http::night_state::{parse_night_scope, parse_night_settings};
use dali2rust_views::http::rooms_state::RoomsHttpState;
use dali2rust_views::http::types::HttpResponse;

use super::rooms::{read_table, refusal_told, tell};
use crate::http::dispatcher::ApiBusContext;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{json_stream_dto, parse_body_object};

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
        let table = read_table(&self.state)?;
        NightSettings::from(&told).take_the_place_of(table.rooms.night(), told.seen_revision).map_err(refused)?;
        tell(&self.bus, told)
    }

    fn turn(&self, begins: bool, body: &[u8]) -> Result<(), HttpResponse> {
        let body = parse_body_object(body, &["scope", "room_id", "room_ids"], &[])?;
        let scope = parse_night_scope(&body, &read_table(&self.state)?.rooms).map_err(|field| wrong_field(&field))?;
        tell(&self.bus, NightTurnCommand { begins, scope })
    }
}

fn refused(refusal: NightRefusal) -> HttpResponse {
    match refusal {
        NightRefusal::Field(field) => wrong_field(field),
        NightRefusal::Stale => refusal_told((ErrorCode::Conflict, refusal.name()), None, |_| {}),
    }
}

fn wrong_field(field: &str) -> HttpResponse {
    refusal_told((ErrorCode::InvalidValue, field), Some(field.to_owned()), |_| {})
}
