use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct RedundancyTransitionDto {
    pub now_active: bool,
    pub reason: &'static str,
    pub detected_at_ms: u32,
    pub completed_at_ms: u32,
    pub took_ms: u32,
    pub last_peer_answer_ms: u32,
    pub missed_probes: u8,
}

#[must_use]
pub fn transition_reason_name(code: u8) -> &'static str {
    match code {
        0 => "peer_silent",
        1 => "peer_answered",
        2 => "manual",
        3 => "handover",
        _ => "boot",
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct RedundancyProbeDto {
    pub published: u32,
    pub ingress_rejected: u32,
    pub owned: u32,
    pub unowned: u32,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct RedundancyArbitrationDto {
    pub defended: u32,
    pub worker_stale: u32,
    pub answered: u32,
    pub suppressed: u32,
    pub cell_busy: u32,
    pub aborted: u32,
    pub window_closed: u32,
    pub late: u32,
    pub probe_failed: u32,
    pub handover_incomplete: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RedundancyReplicationDto {
    pub passes: u32,
    pub peer_unreachable: u32,
    pub pulled: u32,
    pub rejected: u32,
    pub reload_publish_failed: u32,
    pub wakes_sent: u32,
    pub wakes_failed: u32,
    pub wakes_received: u32,
    pub pending: Vec<String>,
    pub not_taken: Option<&'static str>,
    pub conflicts: u32,
    pub conflict_slices: Vec<String>,
}

pub mod not_taken {
    pub const WAITING: &str = "waiting";
    pub const LEADING: &str = "leading";
    pub const NOT_PAIRED: &str = "not_paired";
    pub const PEER_UNREACHABLE: &str = "peer_unreachable";
    pub const PEER_REDUNDANCY_DISABLED: &str = "peer_redundancy_disabled";
    pub const PEER_WITHOUT_PEER_URL: &str = "peer_without_peer_url";
    pub const PEER_TOO_OLD: &str = "peer_too_old";
}

#[derive(serde::Deserialize)]
struct PeerPairing {
    enabled: bool,
    peer_url_set: Option<bool>,
}

#[must_use]
pub fn why_the_peer_takes_nothing(redundancy_body: &[u8]) -> Option<&'static str> {
    match serde_json::from_slice::<PeerPairing>(redundancy_body) {
        Ok(PeerPairing { peer_url_set: Some(_), enabled: false }) => Some(not_taken::PEER_REDUNDANCY_DISABLED),
        Ok(PeerPairing { peer_url_set: Some(false), .. }) => Some(not_taken::PEER_WITHOUT_PEER_URL),
        Ok(PeerPairing { peer_url_set: Some(true), .. }) => None,
        Ok(PeerPairing { peer_url_set: None, .. }) | Err(_) => Some(not_taken::PEER_TOO_OLD),
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RedundancyStateDto {
    pub now_ms: u32,
    pub enabled: bool,
    pub peer_url_set: bool,
    pub role: &'static str,
    pub active: bool,
    pub answering: bool,
    pub lease_remaining_ms: u32,
    pub quiescent_remaining_ms: Option<u32>,
    pub controllers_group: Option<u8>,
    pub controllers_group_confirmed: bool,
    pub armed_buttons: Vec<u8>,
    pub takeover_blocked_by: Option<&'static str>,
    pub arbitration: RedundancyArbitrationDto,
    pub probes: RedundancyProbeDto,
    pub takeovers: u32,
    pub stand_downs: u32,
    pub role_publish_failed: u32,
    pub ignored_events: u32,
    pub replication: RedundancyReplicationDto,
    pub peer_version: Option<String>,
    pub transitions: Vec<RedundancyTransitionDto>,
}

pub trait RedundancyHttpState: Send + Sync {
    fn redundancy_state_dto(&self) -> RedundancyStateDto;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_keeps_the_peer_from_taking_a_change_is_read_from_its_own_state() {
        let why = |body: &str| why_the_peer_takes_nothing(body.as_bytes());
        assert_eq!(why(r#"{"enabled":true,"peer_url_set":true}"#), None);
        assert_eq!(why(r#"{"enabled":true,"peer_url_set":false}"#), Some(not_taken::PEER_WITHOUT_PEER_URL));
        assert_eq!(why(r#"{"enabled":false,"peer_url_set":true}"#), Some(not_taken::PEER_REDUNDANCY_DISABLED));
        assert_eq!(why(r#"{"enabled":false,"peer_url_set":false}"#), Some(not_taken::PEER_REDUNDANCY_DISABLED));
        assert_eq!(why(r#"{"enabled":true}"#), Some(not_taken::PEER_TOO_OLD));
        assert_eq!(why("not json"), Some(not_taken::PEER_TOO_OLD));
    }

    #[test]
    fn the_state_this_build_serves_is_one_a_peer_can_read() {
        let state = RedundancyStateDto { enabled: true, peer_url_set: true, ..RedundancyStateDto::default() };
        assert_eq!(why_the_peer_takes_nothing(&serde_json::to_vec(&state).expect("state")), None);
    }
}
