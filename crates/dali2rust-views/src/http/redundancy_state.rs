use serde::{Deserialize, Serialize};

use super::config_transfer::SliceVersion;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    Unreadable,
    DeviceUnknown,
    DeviceInUse,
    #[serde(other)]
    Unknown,
}

impl RefusalReason {
    #[must_use]
    pub const fn may_pass(self) -> bool {
        matches!(self, Self::DeviceUnknown | Self::DeviceInUse)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedSliceDto {
    pub slice: String,
    #[serde(flatten)]
    pub version: SliceVersion,
    pub why: RefusalReason,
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
    pub refused: Vec<RefusedSliceDto>,
}

pub mod not_taken {
    pub const WAITING: &str = "waiting";
    pub const LEADING: &str = "leading";
    pub const NOT_PAIRED: &str = "not_paired";
    pub const PEER_UNREACHABLE: &str = "peer_unreachable";
    pub const PEER_REDUNDANCY_DISABLED: &str = "peer_redundancy_disabled";
    pub const PEER_WITHOUT_PEER_URL: &str = "peer_without_peer_url";
    pub const PEER_TOO_OLD: &str = "peer_too_old";
    pub const PEER_CANNOT_READ: &str = "peer_cannot_read";
    pub const PEER_DEVICE_UNKNOWN: &str = "peer_device_unknown";
    pub const PEER_DEVICE_IN_USE: &str = "peer_device_in_use";
}

#[derive(Deserialize)]
struct PeerPairing {
    enabled: bool,
    peer_url_set: Option<bool>,
    #[serde(default)]
    replication: PeerReplication,
}

#[derive(Default, Deserialize)]
struct PeerReplication {
    #[serde(default)]
    refused: Vec<RefusedSliceDto>,
}

pub type OfferedSlice = (String, SliceVersion);

#[must_use]
pub fn why_the_peer_takes_nothing(redundancy_body: &[u8], offered: &[OfferedSlice]) -> Option<&'static str> {
    match serde_json::from_slice::<PeerPairing>(redundancy_body) {
        Ok(PeerPairing { peer_url_set: Some(_), enabled: false, .. }) => Some(not_taken::PEER_REDUNDANCY_DISABLED),
        Ok(PeerPairing { peer_url_set: Some(false), .. }) => Some(not_taken::PEER_WITHOUT_PEER_URL),
        Ok(PeerPairing { peer_url_set: Some(true), replication, .. }) => why_refused(&replication.refused, offered),
        Ok(PeerPairing { peer_url_set: None, .. }) | Err(_) => Some(not_taken::PEER_TOO_OLD),
    }
}

fn why_refused(refused: &[RefusedSliceDto], offered: &[OfferedSlice]) -> Option<&'static str> {
    let ours = |row: &&RefusedSliceDto| offered.iter().any(|(name, version)| *name == row.slice && *version == row.version);
    let reasons: Vec<RefusalReason> = refused.iter().filter(ours).map(|row| row.why).collect();
    let named = [
        (RefusalReason::Unreadable, not_taken::PEER_CANNOT_READ),
        (RefusalReason::DeviceUnknown, not_taken::PEER_DEVICE_UNKNOWN),
        (RefusalReason::DeviceInUse, not_taken::PEER_DEVICE_IN_USE),
    ];
    named.into_iter().find(|(reason, _)| reasons.contains(reason)).map(|(_, why)| why)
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
    use super::RefusalReason::{DeviceInUse, DeviceUnknown, Unreadable};
    use super::*;

    #[test]
    fn what_keeps_the_peer_from_taking_a_change_is_read_from_its_own_state() {
        let why = |body: &str| why_the_peer_takes_nothing(body.as_bytes(), &[]);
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
        assert_eq!(why_the_peer_takes_nothing(&serde_json::to_vec(&state).expect("state"), &[]), None);
    }

    fn refused(slice: &str, crc32: u32, why: RefusalReason) -> RefusedSliceDto {
        RefusedSliceDto { slice: slice.into(), version: SliceVersion { bytes: 40, crc32 }, why }
    }

    fn why_with(refused: Vec<RefusedSliceDto>, offered: &[OfferedSlice]) -> Option<&'static str> {
        let replication = RedundancyReplicationDto { refused, ..RedundancyReplicationDto::default() };
        let state = RedundancyStateDto { enabled: true, peer_url_set: true, replication, ..RedundancyStateDto::default() };
        why_the_peer_takes_nothing(&serde_json::to_vec(&state).expect("state"), offered)
    }

    #[test]
    fn a_refusal_names_the_reason_only_for_the_version_that_is_offered() {
        let offered = [("a0/lamps".to_string(), SliceVersion { bytes: 40, crc32: 7 })];
        let why = |slice, crc, reason| why_with(vec![refused(slice, crc, reason)], &offered);
        assert_eq!(why("a0/lamps", 7, DeviceUnknown), Some(not_taken::PEER_DEVICE_UNKNOWN));
        assert_eq!(why("a0/lamps", 7, DeviceInUse), Some(not_taken::PEER_DEVICE_IN_USE));
        assert_eq!(why("a0/lamps", 7, Unreadable), Some(not_taken::PEER_CANNOT_READ));
        assert_eq!(why("a0/lamps", 8, Unreadable), None, "an older change of ours");
        assert_eq!(why("a0/groups", 7, Unreadable), None, "another slice");
        assert_eq!(why("a0/lamps", 7, RefusalReason::Unknown), None, "a reason this build does not know");
        let both = |first, second| vec![refused("a0/lamps", 7, first), refused("a0/lamps", 7, second)];
        assert_eq!(why_with(both(DeviceUnknown, Unreadable), &offered), Some(not_taken::PEER_CANNOT_READ));
        assert_eq!(why_with(both(DeviceInUse, DeviceUnknown), &offered), Some(not_taken::PEER_DEVICE_UNKNOWN));
    }

    #[test]
    fn a_reason_of_a_later_firmware_does_not_make_the_peer_look_old() {
        let body = r#"{"enabled":true,"peer_url_set":true,"replication":{"refused":[
            {"slice":"a0/lamps","bytes":40,"crc32":7,"why":"moon_phase"}]}}"#;
        assert_eq!(why_the_peer_takes_nothing(body.as_bytes(), &[]), None);
    }
}
