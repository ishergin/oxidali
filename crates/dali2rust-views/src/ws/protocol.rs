use core::fmt::Write as _;

use dali2rust_contracts::msg::ErrorCode;
use dali2rust_platform::logs::LogLevel;
use serde::Serialize;

use super::request::{request_fields, Channels, Logs, RequestFields};
use crate::bus_codec::product_error_code_snake;

pub const PROTOCOL_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    Adapters,
    PhysicalDevices,
    VirtualLamps,
    Groups,
    Scenes,
    Operations,
    Stats,
    Diagnostics,
    Sniffer,
    Input,
    Rules,
    Logs,
    Health,
    Cluster,
    Rooms,
}

pub const V1_CHANNELS: &[Channel] = &[
    Channel::Adapters,
    Channel::PhysicalDevices,
    Channel::VirtualLamps,
    Channel::Groups,
    Channel::Scenes,
    Channel::Operations,
    Channel::Stats,
    Channel::Diagnostics,
    Channel::Sniffer,
    Channel::Input,
    Channel::Rules,
    Channel::Logs,
    Channel::Health,
    Channel::Cluster,
    Channel::Rooms,
];

impl Channel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Adapters => "adapters",
            Self::PhysicalDevices => "physical_devices",
            Self::VirtualLamps => "virtual_lamps",
            Self::Groups => "groups",
            Self::Scenes => "scenes",
            Self::Operations => "operations",
            Self::Stats => "stats",
            Self::Diagnostics => "diagnostics",
            Self::Sniffer => "sniffer",
            Self::Input => "input",
            Self::Rules => "rules",
            Self::Logs => "logs",
            Self::Health => "health",
            Self::Cluster => "cluster",
            Self::Rooms => "rooms",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        V1_CHANNELS.iter().copied().find(|c| c.as_str() == name)
    }

    pub const fn bit(self) -> u16 {
        1u16 << (self as u16)
    }

    pub fn slot(self) -> usize {
        let found = V1_CHANNELS.iter().position(|c| *c == self);
        debug_assert!(found.is_some(), "{self:?} is missing from V1_CHANNELS");
        found.unwrap_or(0)
    }
}

const _: () = assert!(
    V1_CHANNELS.len() <= u16::BITS as usize,
    "Client::subscriptions is u16; a 17th channel aliases bit 0"
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientRequest {
    Subscribe {
        channels: Vec<Channel>,
        log_level: Option<LogLevel>,
    },
    Unsubscribe(Vec<Channel>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestError {
    pub code: ErrorCode,
    pub message: String,
}

pub fn parse_client_request(text: &str) -> Result<ClientRequest, RequestError> {
    if crate::json_depth::json_too_deep(text.as_bytes()) {
        return Err(invalid_json("frame nests too deep"));
    }
    match request_fields(text) {
        Some(fields) => request_from_fields(fields),
        None => Err(invalid_json("frame is not JSON")),
    }
}

#[inline(never)]
fn invalid_json(message: &str) -> RequestError {
    RequestError {
        code: ErrorCode::InvalidJson,
        message: message.to_string(),
    }
}

#[inline(never)]
fn request_from_fields(fields: RequestFields<'_>) -> Result<ClientRequest, RequestError> {
    match fields.op.name() {
        "subscribe" => Ok(ClientRequest::Subscribe {
            channels: listed_channels(fields.channels)?,
            log_level: requested_log_level(&fields.logs)?,
        }),
        "unsubscribe" => listed_channels(fields.channels).map(ClientRequest::Unsubscribe),
        other => Err(RequestError {
            code: ErrorCode::InvalidValue,
            message: format!("unknown op: {other}"),
        }),
    }
}

fn listed_channels(channels: Channels<'_>) -> Result<Vec<Channel>, RequestError> {
    match channels {
        Channels::Listed(listed) => Ok(listed),
        Channels::NotAList => Err(RequestError {
            code: ErrorCode::InvalidValue,
            message: "channels must be an array".to_string(),
        }),
        Channels::Unknown(name) => Err(RequestError {
            code: ErrorCode::InvalidChannel,
            message: format!("unknown channel: {}", name.name()),
        }),
    }
}

fn requested_log_level(logs: &Logs<'_>) -> Result<Option<LogLevel>, RequestError> {
    let Some(requested) = &logs.min_level else {
        return Ok(None);
    };
    let name = requested.name();
    LogLevel::parse(name).map(Some).ok_or_else(|| RequestError {
        code: ErrorCode::InvalidValue,
        message: format!("unknown log level: {name}"),
    })
}

fn channel_names(channels: &[Channel]) -> Vec<&'static str> {
    channels.iter().map(|c| c.as_str()).collect()
}

pub fn hello_frame() -> String {
    serde_json::json!({
        "op": "hello",
        "protocol": PROTOCOL_VERSION,
        "channels": channel_names(V1_CHANNELS),
    })
    .to_string()
}

#[derive(Clone, Copy, Debug)]
pub enum SubscriptionAck {
    Subscribed,
    Unsubscribed,
}

impl SubscriptionAck {
    const fn op(self) -> &'static str {
        match self {
            Self::Subscribed => "subscribed",
            Self::Unsubscribed => "unsubscribed",
        }
    }
}

pub fn subscription_ack_frame(ack: SubscriptionAck, channels: &[Channel]) -> String {
    serde_json::json!({
        "op": ack.op(),
        "channels": channel_names(channels),
    })
    .to_string()
}

pub fn error_frame(code: ErrorCode, message: &str) -> String {
    serde_json::json!({
        "op": "error",
        "error": { "code": product_error_code_snake(code), "message": message },
    })
    .to_string()
}

#[derive(Clone, Copy, Debug)]
pub struct DropNotice {
    pub channel: Option<Channel>,
    pub dropped_count: u32,
}

impl DropNotice {
    pub fn to_frame(self) -> String {
        serde_json::json!({
            "type": "DropNotice",
            "channel": self.channel.map_or("*", Channel::as_str),
            "dropped_count": self.dropped_count,
        })
        .to_string()
    }
}

const DEFAULT_PAYLOAD_RESERVE_BYTES: usize = 512;

pub(crate) const ENVELOPE_RESERVE_BYTES: usize = 128;

pub fn event_frame<T: Serialize>(event_type: &str, channel: Channel, ts_ms: u64, payload: T) -> String {
    event_frame_reserving(event_type, channel, ts_ms, payload, DEFAULT_PAYLOAD_RESERVE_BYTES)
}

pub fn event_frame_reserving<T: Serialize>(
    event_type: &str,
    channel: Channel,
    ts_ms: u64,
    payload: T,
    payload_reserve_bytes: usize,
) -> String {
    let mut buf = Vec::with_capacity(payload_reserve_bytes);
    let payload = match serde_json::to_writer(&mut buf, &payload) {
        Ok(()) => String::from_utf8(buf).unwrap_or_else(|_| "null".into()),
        Err(_) => "null".into(),
    };
    event_frame_with_payload(event_type, channel, ts_ms, &payload)
}

pub fn event_frame_with_payload(
    event_type: &str,
    channel: Channel,
    ts_ms: u64,
    payload_json: &str,
) -> String {
    let mut frame = String::with_capacity(payload_json.len() + ENVELOPE_RESERVE_BYTES);
    let _ = write!(
        frame,
        r#"{{"channel":"{}","payload":{},"ts_ms":{},"type":"{}"}}"#,
        channel.as_str(),
        payload_json,
        ts_ms,
        event_type
    );
    frame
}

#[cfg(test)]
mod tests {
    use super::*;
    use dali2rust_test_support::json::nested_json;

    #[test]
    fn a_channels_bit_is_its_position_in_the_served_list() {
        for (index, channel) in V1_CHANNELS.iter().enumerate() {
            assert_eq!(
                channel.bit(),
                1u16 << index,
                "{} sits at V1_CHANNELS[{index}] but its bit is the enum's {:?}",
                channel.as_str(),
                channel.bit(),
            );
            assert_eq!(channel.slot(), index, "{}", channel.as_str());
        }
    }

    #[test]
    fn a_hand_built_envelope_matches_the_serializer_byte_for_byte() {
        let payload = serde_json::json!({
            "adapter_id": 0,
            "text": "a \"quoted\" value, and a comma",
            "nested": {"level": 254, "list": [1, 2, 3]},
            "null_field": serde_json::Value::Null,
        });
        let payload_json = serde_json::to_string(&payload).expect("payload");
        for channel in V1_CHANNELS {
            let want = serde_json::json!({
                "type": "RuntimeStateChanged",
                "channel": channel.as_str(),
                "ts_ms": 1_234_567_890_u64,
                "payload": payload,
            })
            .to_string();
            let got = event_frame_with_payload(
                "RuntimeStateChanged",
                *channel,
                1_234_567_890,
                &payload_json,
            );
            assert_eq!(got, want, "channel {}", channel.as_str());
        }
    }

    #[test]
    fn hello_lists_exactly_the_channels_this_build_serves() {
        let v: serde_json::Value = serde_json::from_str(&hello_frame()).unwrap();
        assert_eq!(v["op"], "hello");
        assert_eq!(v["protocol"], 1);
        let names: Vec<String> = serde_json::from_value(v["channels"].clone()).unwrap();
        assert_eq!(
            names,
            vec![
                "adapters",
                "physical_devices",
                "virtual_lamps",
                "groups",
                "scenes",
                "operations",
                "stats",
                "diagnostics",
                "sniffer",
                "input",
                "rules",
                "logs",
                "health",
                "cluster",
                "rooms",
            ]
        );
    }

    #[test]
    fn subscribe_parses_known_channels() {
        let req = parse_client_request(r#"{"op":"subscribe","channels":["virtual_lamps","groups"]}"#)
            .unwrap();
        assert_eq!(
            req,
            ClientRequest::Subscribe {
                channels: vec![Channel::VirtualLamps, Channel::Groups],
                log_level: None,
            }
        );
    }

    #[test]
    fn a_logs_subscription_carries_the_level_it_asked_for() {
        let req = parse_client_request(
            r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"debug"}}"#,
        )
        .unwrap();
        assert_eq!(
            req,
            ClientRequest::Subscribe {
                channels: vec![Channel::Logs],
                log_level: Some(LogLevel::Debug),
            }
        );
    }

    #[test]
    fn an_unknown_level_rejects_the_whole_request() {
        let err = parse_client_request(
            r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"waming"}}"#,
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidValue);
    }

    #[test]
    fn one_unknown_channel_rejects_the_whole_request() {
        let err =
            parse_client_request(r#"{"op":"subscribe","channels":["groups","settings_network"]}"#)
                .unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidChannel);
        assert!(err.message.contains("settings_network"));
    }

    #[test]
    fn a_non_json_frame_is_an_error_not_a_panic() {
        let err = parse_client_request("not json at all").unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidJson);
    }

    #[test]
    fn an_over_deep_frame_is_refused_before_parsing() {
        let deep = nested_json(crate::json_depth::MAX_JSON_DEPTH + 1);
        let err = parse_client_request(std::str::from_utf8(&deep).unwrap()).unwrap_err();
        assert_eq!((err.code, err.message.as_str()), (ErrorCode::InvalidJson, "frame nests too deep"));
    }

    #[test]
    fn unknown_ops_are_named_in_the_error() {
        let err = parse_client_request(r#"{"op":"publish","channels":[]}"#).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidValue);
        assert!(err.message.contains("publish"));
    }

    #[test]
    fn error_frames_use_the_shared_snake_case_code_names() {
        let f = error_frame(ErrorCode::WsClientsExhausted, "cap reached");
        let v: serde_json::Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v["op"], "error");
        assert_eq!(v["error"]["code"], "ws_clients_exhausted");
    }

    #[test]
    fn inbox_overflow_reports_the_wildcard_channel() {
        let v: serde_json::Value = serde_json::from_str(
            &DropNotice {
                channel: None,
                dropped_count: 7,
            }
            .to_frame(),
        )
        .unwrap();
        assert_eq!(v["type"], "DropNotice");
        assert_eq!(v["channel"], "*");
        assert_eq!(v["dropped_count"], 7);
    }

    const NOT_JSON: (ErrorCode, &str) = (ErrorCode::InvalidJson, "frame is not JSON");
    const NO_OP: (ErrorCode, &str) = (ErrorCode::InvalidValue, "unknown op: ");
    const NO_ARRAY: (ErrorCode, &str) = (ErrorCode::InvalidValue, "channels must be an array");
    const UNNAMED_CHANNEL: (ErrorCode, &str) = (ErrorCode::InvalidChannel, "unknown channel: ");

    const REFUSED: &[(&str, (ErrorCode, &str))] = &[
        ("not json at all", NOT_JSON),
        ("", NOT_JSON),
        ("{", NOT_JSON),
        (r#"{"op":"subscribe","channels":["nope"],"#, NOT_JSON),
        (r#"{"op":"subscribe","channels":["groups"]} x"#, NOT_JSON),
        (r#"{"op":"subscribe","channels":["groups"],"x":"\q"}"#, NOT_JSON),
        (r#"{"op":"subscribe","channels":["groups"],"x":01}"#, NOT_JSON),
        (r#"{"op":1e400,"channels":["groups"]}"#, NOT_JSON),
        (r#"{"op":"\ud800","channels":["groups"]}"#, NOT_JSON),
        (r#"{"op":"subscribe","channels":["groups"],}"#, NOT_JSON),
        (r#"{"op":"subscribe" "channels":["groups"]}"#, NOT_JSON),
        (r#"{op:"subscribe"}"#, NOT_JSON),
        (r#"{"op":"publish","channels":[]}"#, (ErrorCode::InvalidValue, "unknown op: publish")),
        (r#"{"op":"publish"}"#, (ErrorCode::InvalidValue, "unknown op: publish")),
        (r#"{"op":"Subscribe","channels":[]}"#, (ErrorCode::InvalidValue, "unknown op: Subscribe")),
        (r#"{"channels":["groups"]}"#, NO_OP),
        ("{}", NO_OP),
        ("[]", NO_OP),
        (r#"["subscribe",["groups"]]"#, NO_OP),
        (r#""subscribe""#, NO_OP),
        ("5", NO_OP),
        ("null", NO_OP),
        ("true", NO_OP),
        (r#"{"op":null,"channels":["groups"]}"#, NO_OP),
        (r#"{"op":5,"channels":["groups"]}"#, NO_OP),
        (r#"{"op":["subscribe"],"channels":["groups"]}"#, NO_OP),
        (r#"{"op":{"op":"subscribe"},"channels":["groups"]}"#, NO_OP),
        (r#"{"op":"subscribe","op":5,"channels":["groups"]}"#, NO_OP),
        (r#"{"op":"publish","channels":"groups"}"#, (ErrorCode::InvalidValue, "unknown op: publish")),
        (r#"{"op":"subscribe"}"#, NO_ARRAY),
        (r#"{"op":"unsubscribe"}"#, NO_ARRAY),
        (r#"{"op":"subscribe","channels":null}"#, NO_ARRAY),
        (r#"{"op":"subscribe","channels":"groups"}"#, NO_ARRAY),
        (r#"{"op":"subscribe","channels":{"groups":true}}"#, NO_ARRAY),
        (r#"{"op":"unsubscribe","channels":5}"#, NO_ARRAY),
        (r#"{"op":"subscribe","channels":["groups"],"channels":7}"#, NO_ARRAY),
        (r#"{"op":"subscribe","channels":["nope"]}"#, (ErrorCode::InvalidChannel, "unknown channel: nope")),
        (r#"{"op":"subscribe","channels":["settings"]}"#, (ErrorCode::InvalidChannel, "unknown channel: settings")),
        (r#"{"op":"unsubscribe","channels":["groups","Groups"]}"#, (ErrorCode::InvalidChannel, "unknown channel: Groups")),
        (r#"{"op":"subscribe","channels":[5]}"#, UNNAMED_CHANNEL),
        (r#"{"op":"subscribe","channels":[null]}"#, UNNAMED_CHANNEL),
        (r#"{"op":"subscribe","channels":[["groups"]]}"#, UNNAMED_CHANNEL),
        (r#"{"op":"subscribe","channels":[{"name":"groups"}]}"#, UNNAMED_CHANNEL),
        (r#"{"op":"subscribe","channels":["groups",true,"nope"]}"#, UNNAMED_CHANNEL),
        (r#"{"op":"subscribe","channels":["nope",true]}"#, (ErrorCode::InvalidChannel, "unknown channel: nope")),
        (
            r#"{"op":"subscribe","channels":["nope"],"logs":{"min_level":"waming"}}"#,
            (ErrorCode::InvalidChannel, "unknown channel: nope"),
        ),
        (
            r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"waming"}}"#,
            (ErrorCode::InvalidValue, "unknown log level: waming"),
        ),
        (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":null}}"#, (ErrorCode::InvalidValue, "unknown log level: ")),
        (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":3}}"#, (ErrorCode::InvalidValue, "unknown log level: ")),
        (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":["info"]}}"#, (ErrorCode::InvalidValue, "unknown log level: ")),
        (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"INFO"}}"#, (ErrorCode::InvalidValue, "unknown log level: INFO")),
        (
            r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"info","min_level":"x"}}"#,
            (ErrorCode::InvalidValue, "unknown log level: x"),
        ),
    ];

    #[test]
    fn every_refused_frame_names_the_same_code_and_message() {
        for (text, (code, message)) in REFUSED {
            let err = parse_client_request(text).expect_err(text);
            assert_eq!((err.code, err.message.as_str()), (*code, *message), "{text}");
        }
    }

    fn subscribe(channels: &[Channel], log_level: Option<LogLevel>) -> ClientRequest {
        ClientRequest::Subscribe { channels: channels.to_vec(), log_level }
    }

    fn accepted() -> Vec<(&'static str, ClientRequest)> {
        let groups = [Channel::Groups];
        vec![
            (r#"{"op":"subscribe","channels":[]}"#, subscribe(&[], None)),
            (r#" { "channels" : [ "groups" ] , "op" : "subscribe" } "#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"]}"#, subscribe(&groups, None)),
            (r#"{"op":"publish","op":"subscribe","channels":["groups"]}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["nope"],"channels":["groups"]}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups","groups"]}"#, subscribe(&[Channel::Groups, Channel::Groups], None)),
            (r#"{"op":"subscribe","channels":["groups"],"extra":{"a":[1,[2,{"b":null}]],"c":-1.5e3}}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":"debug"}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":["debug"]}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":null}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":{}}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":{"level":"waming"}}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["groups"],"logs":{"min_level":"waming"},"logs":5}"#, subscribe(&groups, None)),
            (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"x","min_level":"warn"}}"#, subscribe(&[Channel::Logs], Some(LogLevel::Warn))),
            (r#"{"op":"subscribe","channels":["logs"],"logs":{"min_level":"trace","x":{"y":[]}}}"#, subscribe(&[Channel::Logs], Some(LogLevel::Trace))),
            (r#"{"op":"unsubscribe","channels":["groups"],"logs":{"min_level":"waming"}}"#, ClientRequest::Unsubscribe(groups.to_vec())),
            (r#"{"op":"unsubscribe","channels":[]}"#, ClientRequest::Unsubscribe(Vec::new())),
        ]
    }

    #[test]
    fn every_accepted_frame_parses_to_the_same_request() {
        for (text, want) in accepted() {
            assert_eq!(parse_client_request(text), Ok(want), "{text}");
        }
    }

    #[test]
    fn every_served_channel_parses_by_its_name() {
        let names: Vec<String> = V1_CHANNELS.iter().map(|c| format!("\"{}\"", c.as_str())).collect();
        let text = format!(r#"{{"op":"subscribe","channels":[{}]}}"#, names.join(","));
        assert_eq!(parse_client_request(&text), Ok(subscribe(V1_CHANNELS, None)));
    }

    const VALUES_NO_FIELD_READS: &[&str] = &[
        r#"{"op":"subscribe","channels":["groups"],"x":1e400}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":-1e400}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\ud800"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\udc00"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\ud800\u0041"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\ud800\n"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\ud800\ud800\udc00"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":{"\udc00":1}}"#,
        r#"[1e400]"#,
        r#"{"op":[1e400],"channels":["groups"]}"#,
        r#"{"op":{"\ud800":1},"channels":["groups"]}"#,
        r#"{"op":"subscribe","channels":[[1e400]]}"#,
        r#"{"op":"subscribe","channels":["groups",{"a":"\udfff"}]}"#,
        r#"{"op":"subscribe","channels":["groups"],"logs":{"x":1e400}}"#,
        r#"{"op":"subscribe","channels":["groups"],"logs":{"min_level":[1e400]}}"#,
        r#"{"op":"subscribe","channels":["groups"],"logs":[{"min_level":"\ud800"}]}"#,
    ];

    #[test]
    fn a_value_no_field_reads_is_still_held_to_what_a_json_value_can_hold() {
        for text in VALUES_NO_FIELD_READS {
            let err = parse_client_request(text).expect_err(text);
            assert_eq!((err.code, err.message.as_str()), NOT_JSON, "{text}");
        }
    }

    const VALUES_A_JSON_VALUE_HOLDS: &[&str] = &[
        r#"{"op":"subscribe","channels":["groups"],"x":[1e-400,0e999999999999,-0,1.7976931348623157e308,18446744073709551616]}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":"\ud83d\ude00 \u00e9 \\ud800 \"\ud800\udc00"}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":{"\ud83d\ude00":"1e400"}}"#,
        r#"{"op":"subscribe","channels":["groups"],"x":10000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000}"#,
    ];

    #[test]
    fn a_value_a_json_value_holds_passes_wherever_it_sits() {
        for text in VALUES_A_JSON_VALUE_HOLDS {
            assert_eq!(parse_client_request(text), Ok(subscribe(&[Channel::Groups], None)), "{text}");
        }
    }
}
