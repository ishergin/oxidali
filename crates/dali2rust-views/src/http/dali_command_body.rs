use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub struct DaliCommandRequest {
    pub wire_address: u8,
    pub command: u8,
    #[serde(default = "default_repeat")]
    pub repeat_count: u8,
}

fn default_repeat() -> u8 {
    1
}

#[derive(Deserialize, Serialize)]
pub struct LevelRequest {
    pub wire_address: u8,
    pub level: u8,
}

#[derive(Deserialize, Serialize)]
pub struct RawFrameRequest {
    pub frame: u16,
    #[serde(default)]
    pub expects_backward: bool,
}
