use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use dali2rust_contracts::msg::{
    BusCommandPayload, ErrorCode, RoomCommitCommand, RoomDeleteCommand, RoomKeyChoiceCommand, RoomStageCommand,
};
use dali2rust_domain::rooms::sensors::MAX_MQTT_SENSORS;
use dali2rust_domain::rooms::together::MAX_LINKS;
use dali2rust_domain::rooms::{
    is_a_room_id, room_bytes, room_chunks, Room, RoomRefusal, Rooms, RoomsTable, RoomsTrouble, LAST_ROOM_ID, MAX_ROOMS, MAX_ROOM_ROWS,
};
use dali2rust_views::http::rooms_state::{
    parse_key_choice, parse_new_room, parse_room_save, parse_seen_revision, RoomDeletedDto, RoomsHttpState,
};
use dali2rust_views::http::types::HttpResponse;
use serde_json::{json, Value};

use crate::http::dispatcher::{dispatch_and_wait_for_success, publish_series_and_wait_for_success, ApiBusContext};
use crate::http::handler::ApiHandler;
use crate::http::handlers::common::{json_err, json_stream_dto, parse_body_object, parse_resource_id_param, serialize_or_log};

const ROOM_FIELDS: &[&str] = &["revision", "name", "off_order", "pause_ms", "rows", "night", "sensors", "by_sensor"];
const REFUSED_BY_THE_TABLE: [u16; 2] = [409, 422];

type Answer = Result<HttpResponse, HttpResponse>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsRoute {
    List,
    Create,
    Get,
    Put,
    Delete,
    KeyChoiceBegin,
    KeyChoiceEnd,
}

pub struct RoomsHandler {
    bus: ApiBusContext,
    state: RoomsHttpState,
    route: RoomsRoute,
}

impl ApiHandler for RoomsHandler {
    fn handle_request(&self, _method: &str, _path: &str, body: &[u8], params: &HashMap<String, String>) -> HttpResponse {
        self.act(body, params).unwrap_or_else(|refusal| refusal)
    }
}

impl RoomsHandler {
    pub const fn new(bus: ApiBusContext, state: RoomsHttpState, route: RoomsRoute) -> Self {
        Self { bus, state, route }
    }

    fn act(&self, body: &[u8], params: &HashMap<String, String>) -> Answer {
        match self.route {
            RoomsRoute::List => Ok(self.list()),
            RoomsRoute::Create => self.create(body),
            RoomsRoute::Get => self.shown(room_id(params)?),
            RoomsRoute::Put => self.put(room_id(params)?, body),
            RoomsRoute::Delete => self.delete(room_id(params)?, body),
            RoomsRoute::KeyChoiceBegin => self.choose_a_key(key_choice_seconds(body)?),
            RoomsRoute::KeyChoiceEnd => self.choose_a_key(0),
        }
    }

    fn list(&self) -> HttpResponse {
        let state = self.state.clone();
        HttpResponse::json_stream(200, Box::new(move |out: &mut dyn Write| state.write_all(out)))
    }

    fn shown(&self, id: u8) -> Answer {
        if let Some(room) = self.state.room(id) {
            return Ok(json_stream_dto(room));
        }
        read_table(&self.state)?;
        Err(refused(&RoomRefusal::Unknown))
    }

    fn create(&self, body: &[u8]) -> Answer {
        let body = parse_body_object(body, &["name"], &["id", "revision", "off_order", "pause_ms", "rows", "night", "sensors", "by_sensor", "keys", "only_colour_from"])?;
        let room = parse_new_room(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        let id = table.rooms.free_id(|id| self.state.is_led_to(id)).map_err(|refusal| refused(&refusal))?;
        self.write(&table.rooms, id, room, None)
    }

    fn put(&self, id: u8, body: &[u8]) -> Answer {
        let body = parse_body_object(body, ROOM_FIELDS, &["id", "keys", "only_colour_from"])?;
        let save = parse_room_save(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        let seen_revision = Some(save.revision);
        table.rooms.check_seen(id, seen_revision).map_err(|refusal| refused(&refusal))?;
        let held = table.rooms.room(id).ok_or_else(|| refused(&RoomRefusal::Unknown))?;
        let room = save.over(held);
        self.state.check_what_it_listens_to(held, &room).map_err(|refusal| refused(&refusal))?;
        self.write(&table.rooms, id, room, seen_revision)
    }

    #[inline(never)]
    fn write(&self, rooms: &Rooms, room_id: u8, room: Room, seen_revision: Option<u32>) -> Answer {
        let (bytes, revision) = (room_bytes(&room), room.revision());
        rooms.with(room_id, room.clone(), &self.state.lamps()).map_err(|refusal| refused(&refusal))?;
        commit(&self.bus, room_id, &bytes, (revision, seen_revision))
            .map_err(|answer| self.explained(answer, room_id, room, seen_revision))?;
        self.shown(room_id)
    }

    fn explained(&self, answer: HttpResponse, room_id: u8, room: Room, seen_revision: Option<u32>) -> HttpResponse {
        if !is_refused_by_the_table(&answer) {
            return answer;
        }
        let table = self.state.table();
        let again = table.rooms.check_seen(room_id, seen_revision).and_then(|()| table.rooms.with(room_id, room, &self.state.lamps()));
        again.map_or_else(|refusal| refused(&refusal), |_| answer)
    }

    fn delete(&self, room_id: u8, body: &[u8]) -> Answer {
        let body = parse_body_object(body, &["revision"], &[])?;
        let seen_revision = parse_seen_revision(&body).map_err(wrong_field)?;
        let table = read_table(&self.state)?;
        table.rooms.check_seen(room_id, Some(seen_revision)).map_err(|refusal| refused(&refusal))?;
        let keys = self.state.keys_without_their_room(room_id);
        self.told(RoomDeleteCommand { room_id, seen_revision })?;
        Ok(json_stream_dto(RoomDeletedDto { keys }))
    }

    fn choose_a_key(&self, seconds: u8) -> Answer {
        self.told(RoomKeyChoiceCommand { seconds }).map(|()| HttpResponse::no_content())
    }

    fn told(&self, command: impl Into<BusCommandPayload>) -> Result<(), HttpResponse> {
        tell(&self.bus, command)
    }
}

pub(super) fn tell(bus: &ApiBusContext, command: impl Into<BusCommandPayload>) -> Result<(), HttpResponse> {
    let corr = bus.correlation.next_id();
    let frame = bus.frame(corr, command.into());
    dispatch_and_wait_for_success(&bus.publisher, &bus.slots, corr, bus.timeout_ms, frame)
}

pub(super) fn commit(bus: &ApiBusContext, room_id: u8, bytes: &[u8], (revision, seen_revision): (u32, Option<u32>)) -> Result<(), HttpResponse> {
    let corr = bus.correlation.next_id();
    let total_len = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    let commit = bus.frame(corr, RoomCommitCommand { room_id, total_len, revision, seen_revision });
    let stages = room_chunks(bytes).map(|(chunk_index, bytes)| bus.frame(corr, RoomStageCommand { chunk_index, bytes }));
    let frames = stages.chain(std::iter::once(commit)).collect();
    publish_series_and_wait_for_success(&bus.publisher, &bus.slots, bus.timeout_ms, corr, frames)
}

pub(super) fn is_refused_by_the_table(answer: &HttpResponse) -> bool {
    REFUSED_BY_THE_TABLE.contains(&answer.status)
}

pub(super) fn read_table(state: &RoomsHttpState) -> Result<Arc<RoomsTable>, HttpResponse> {
    let table = state.table();
    if table.trouble == Some(RoomsTrouble::Unreadable) {
        return Err(json_err(503, ErrorCode::StoreFailed.rest_name()));
    }
    Ok(table)
}

pub(super) fn room_id(params: &HashMap<String, String>) -> Result<u8, HttpResponse> {
    let id = parse_resource_id_param(params, "room_id", u16::from(LAST_ROOM_ID))?;
    is_a_room_id(id).then_some(id).ok_or_else(|| json_err(400, ErrorCode::InvalidResourceId.rest_name()))
}

fn key_choice_seconds(body: &[u8]) -> Result<u8, HttpResponse> {
    let body = parse_body_object(body, &["seconds"], &[])?;
    parse_key_choice(&body).map_err(wrong_field)
}

fn wrong_field(field: String) -> HttpResponse {
    refused(&RoomRefusal::Field(field))
}

pub(super) fn refused(refusal: &RoomRefusal) -> HttpResponse {
    let message = if let RoomRefusal::Field(field) = refusal { field } else { refusal.name() };
    refusal_told((refusal.code(), message), refusal.field(), |body| name_what_is_in_the_way(refusal, body))
}

pub(super) fn refusal_told((code, message): (ErrorCode, &str), field: Option<String>, names: impl FnOnce(&mut Value)) -> HttpResponse {
    let status = match code {
        ErrorCode::NotFound => return json_err(404, code.rest_name()),
        ErrorCode::InvalidValue => 422,
        _ => 409,
    };
    let mut body = json!({ "error": code.rest_name(), "message": message });
    if let Some(field) = field {
        body["field"] = json!(field);
    }
    names(&mut body);
    HttpResponse::json(status, serialize_or_log(&body))
}

fn name_what_is_in_the_way(refusal: &RoomRefusal, body: &mut Value) {
    match refusal {
        RoomRefusal::NameTaken { room } | RoomRefusal::LightTaken { room, .. } => body["room_id"] = json!(room),
        RoomRefusal::CannotTakeAlong { room } | RoomRefusal::IsTakenAlong { by: room } => body["room_id"] = json!(room),
        RoomRefusal::LampTaken { lamp, room, .. } => {
            body["lamp"] = json!({ "adapter_id": lamp.adapter_id, "id": lamp.id });
            body["room_id"] = json!(room);
        }
        RoomRefusal::TooManyRooms => body["limit"] = json!(MAX_ROOMS),
        RoomRefusal::TooManyRows => body["limit"] = json!(MAX_ROOM_ROWS),
        RoomRefusal::TooManySensors => body["limit"] = json!(MAX_MQTT_SENSORS),
        RoomRefusal::Field(_) | RoomRefusal::Unknown | RoomRefusal::Stale => {}
        RoomRefusal::LightUnknown { .. } | RoomRefusal::HomeUnknown { .. } => {}
        RoomRefusal::SourceUnknown { .. } | RoomRefusal::SourceCannotLead { .. } => {}
        RoomRefusal::LeadsAnother { room, .. } => body["room_id"] = json!(room),
        RoomRefusal::TooManyLinks => body["limit"] = json!(MAX_LINKS),
        RoomRefusal::SensorUnknown { .. } | RoomRefusal::TopicOfTheBridge { .. } => {}
    }
}
