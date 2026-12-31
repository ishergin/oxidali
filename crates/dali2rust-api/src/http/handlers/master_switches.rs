use std::collections::HashMap;
use std::io::Write;

use dali2rust_contracts::msg::{ErrorCode, RoomDeleteCommand, RoomLightCommand};
use dali2rust_domain::key_actions::KeyTarget;
use dali2rust_domain::rooms::masters::{
    master_bytes, master_id_of, number_of_a_master, Master, MasterRefusal, MAX_MASTERS, MAX_ROWS_OF_ALL_MASTERS,
};
use dali2rust_domain::rooms::Rooms;
use dali2rust_views::http::key_actions::KeyTargetDto;
use dali2rust_views::http::master_switches_state::{parse_master, parse_master_save, parse_master_turn};
use dali2rust_views::http::rooms_state::{parse_seen_revision, RoomDeletedDto, RoomsHttpState};
use dali2rust_views::http::types::HttpResponse;
use serde_json::{json, Value};

use super::rooms::{commit, is_refused_by_the_table, read_table, refusal_told, tell};
use crate::http::dispatcher::ApiBusContext;
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{json_err, json_stream_dto, parse_body_object, parse_resource_id_param};

const FIELDS: &[&str] = &["revision", "name", "pause_ms", "night", "rows"];
const FIELDS_AT_FIRST: &[&str] = &["name", "pause_ms", "night", "rows"];
const READ_ONLY: &[&str] = &["id", "keys", "part_of"];

type Answer = Result<HttpResponse, HttpResponse>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MasterSwitchesRoute {
    List,
    Create,
    Get,
    Put,
    Delete,
    Turn,
}

pub struct MasterSwitchesHandler {
    bus: ApiBusContext,
    state: RoomsHttpState,
    route: MasterSwitchesRoute,
}

impl ApiHandler for MasterSwitchesHandler {
    fn handle_request(&self, _method: &str, _path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        self.act(body, params).unwrap_or_else(|refusal| refusal)
    }
}

impl MasterSwitchesHandler {
    pub const fn new(bus: ApiBusContext, state: RoomsHttpState, route: MasterSwitchesRoute) -> Self {
        Self { bus, state, route }
    }

    fn act(&self, body: &[u8], params: &HashMap<String, String>) -> Answer {
        match self.route {
            MasterSwitchesRoute::List => Ok(self.list()),
            MasterSwitchesRoute::Create => self.create(body),
            MasterSwitchesRoute::Get => self.shown(master_id(params)?),
            MasterSwitchesRoute::Put => self.put(master_id(params)?, body),
            MasterSwitchesRoute::Delete => self.delete(master_id(params)?, body),
            MasterSwitchesRoute::Turn => self.turn(master_id(params)?, body),
        }
    }

    fn list(&self) -> HttpResponse {
        let state = self.state.clone();
        HttpResponse::json_stream(200, Box::new(move |out: &mut dyn Write| state.write_all_master_switches(out)))
    }

    fn shown(&self, id: u8) -> Answer {
        if let Some(master) = self.state.master_switch(id) {
            return Ok(json_stream_dto(master));
        }
        read_table(&self.state)?;
        Err(refused(&MasterRefusal::Unknown))
    }

    fn create(&self, body: &[u8]) -> Answer {
        let body = parse_body_object(body, FIELDS_AT_FIRST, READ_ONLY)?;
        let master = parse_master(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        let id = table.rooms.free_master_id(|id| self.state.is_led_to(id)).map_err(|refusal| refused(&refusal))?;
        self.write(&table.rooms, id, master, None)
    }

    fn put(&self, id: u8, body: &[u8]) -> Answer {
        let body = parse_body_object(body, FIELDS, READ_ONLY)?;
        let save = parse_master_save(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        table.rooms.check_seen_master(id, Some(save.revision)).map_err(|refusal| refused(&refusal))?;
        self.write(&table.rooms, id, save.master, Some(save.revision))
    }

    #[inline(never)]
    fn write(&self, rooms: &Rooms, id: u8, master: Master, seen_revision: Option<u32>) -> Answer {
        let (bytes, revision) = (master_bytes(&master), master.revision());
        rooms.with_master(id, master.clone(), &self.state.lamps()).map_err(|refusal| refused(&refusal))?;
        commit(&self.bus, id, &bytes, (revision, seen_revision)).map_err(|answer| self.explained(answer, id, master, seen_revision))?;
        self.shown(id)
    }

    fn explained(&self, answer: HttpResponse, id: u8, master: Master, seen_revision: Option<u32>) -> HttpResponse {
        if !is_refused_by_the_table(&answer) {
            return answer;
        }
        let rooms = &self.state.table().rooms;
        let again = rooms.check_seen_master(id, seen_revision).and_then(|()| rooms.with_master(id, master, &self.state.lamps()));
        again.map_or_else(|refusal| refused(&refusal), |_| answer)
    }

    fn delete(&self, id: u8, body: &[u8]) -> Answer {
        let body = parse_body_object(body, &["revision"], &[])?;
        let seen_revision = parse_seen_revision(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        let free = table.rooms.check_seen_master(id, Some(seen_revision)).and_then(|()| table.rooms.without_master(id));
        free.map_err(|refusal| refused(&refusal))?;
        let keys = self.state.keys_without_their_room(id);
        tell(&self.bus, RoomDeleteCommand { room_id: id, seen_revision })?;
        Ok(json_stream_dto(RoomDeletedDto { keys }))
    }

    fn turn(&self, id: u8, body: &[u8]) -> Answer {
        let body = parse_body_object(body, &["verb"], &[])?;
        let verb = parse_master_turn(&body).map_err(wrong_field)?;
        read_table(&self.state)?.rooms.master(id).ok_or_else(|| refused(&MasterRefusal::Unknown))?;
        tell(&self.bus, RoomLightCommand { room_id: id, verb }).map(|()| HttpResponse::no_content())
    }
}

fn master_id(params: &HashMap<String, String>) -> Result<u8, HttpResponse> {
    let number = parse_resource_id_param(params, "master_id", MAX_MASTERS as u16)?;
    master_id_of(number).ok_or_else(|| json_err(400, ErrorCode::InvalidResourceId.rest_name()))
}

fn wrong_field(field: String) -> HttpResponse {
    refused(&MasterRefusal::Field(field))
}

fn refused(refusal: &MasterRefusal) -> HttpResponse {
    let message = if let MasterRefusal::Field(field) = refusal { field } else { refusal.name() };
    refusal_told((refusal.code(), message), refusal.field(), |body| name_what_is_in_the_way(refusal, body))
}

fn name_what_is_in_the_way(refusal: &MasterRefusal, body: &mut Value) {
    match refusal {
        MasterRefusal::NameTaken { master } => body["master_id"] = json!(number_of_a_master(*master)),
        MasterRefusal::LightTwice { holder, light, .. } => {
            body["master_id"] = json!(holder.map(number_of_a_master));
            body["light"] = json!(light.map(|light| KeyTargetDto::from(KeyTarget::from(light))));
        }
        MasterRefusal::IsAPart { by, .. } | MasterRefusal::IsHeld { by } => body["master_id"] = json!(number_of_a_master(*by)),
        MasterRefusal::TooManyMasters => body["limit"] = json!(MAX_MASTERS),
        MasterRefusal::TooManyRows => body["limit"] = json!(MAX_ROWS_OF_ALL_MASTERS),
        MasterRefusal::Field(_) | MasterRefusal::Unknown | MasterRefusal::Stale => {}
        MasterRefusal::RowUnknown { .. } | MasterRefusal::HoldsMasters { .. } => {}
    }
}
