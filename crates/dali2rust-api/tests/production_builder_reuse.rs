use dali2rust_api::http::handlers::json_command::{
    DaliCommandRequest, LevelRequest, RawFrameRequest,
};

#[test]
fn the_command_body_round_trips_through_the_handler_dto() {
    let body = serde_json::to_vec(&DaliCommandRequest { wire_address: 7, command: 160, repeat_count: 2 }).expect("encode");
    let req: DaliCommandRequest = serde_json::from_slice(&body).expect("handler must accept its own shape");
    assert_eq!((req.wire_address, req.command, req.repeat_count), (7, 160, 2));
}

#[test]
fn the_level_body_round_trips_through_the_handler_dto() {
    let body = serde_json::to_vec(&LevelRequest { wire_address: 4, level: 128 }).expect("encode");
    let req: LevelRequest = serde_json::from_slice(&body).expect("handler must accept its own shape");
    assert_eq!((req.wire_address, req.level), (4, 128));
}

#[test]
fn the_raw_body_round_trips_through_the_handler_dto() {
    let body = serde_json::to_vec(&RawFrameRequest { frame: 0xFE00, expects_backward: true }).expect("encode");
    let req: RawFrameRequest = serde_json::from_slice(&body).expect("handler must accept its own shape");
    assert_eq!((req.frame, req.expects_backward), (0xFE00, true));
}

#[test]
fn repeat_count_defaults_when_the_field_is_absent() {
    let req: DaliCommandRequest =
        serde_json::from_slice(br#"{"wire_address":2,"command":254}"#).expect("parse");
    assert_eq!(req.repeat_count, 1, "serde default must supply repeat_count");
}
