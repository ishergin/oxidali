use dali2rust_api::http::handlers::cluster_relay::{parse_error_answer, ErrorAnswer};
use dali2rust_contracts::msg::ClusterRelayOutcome;
use dali2rust_contracts::msg::ClusterRecordKind;
use dali2rust_domain::cluster_relay::{RelayExpect, RelayLamps};
use dali2rust_domain::registry::{ClusterRecordConflict, CLUSTER_LAMP_ADAPTER};
use dali2rust_platform::http_fetch::{FetchError, FetchResponse};

use crate::info::InfoSet;

const ACCEPTED: u16 = 202;

const CLIENT_ERRORS: core::ops::Range<u16> = 400..500;

const SUCCESSES: core::ops::Range<u16> = 200..300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub outcome: ClusterRelayOutcome,
    pub status: u16,
    pub error: String,
    pub message: String,
}

impl Verdict {
    pub(crate) fn caused(outcome: ClusterRelayOutcome, status: u16, cause: &str) -> Self {
        Self { outcome, status, error: cause.to_owned(), message: String::new() }
    }

    pub(crate) fn resolved(outcome: ClusterRelayOutcome, status: u16) -> Self {
        Self::caused(outcome, status, "")
    }
}

pub fn classify(expect: &RelayExpect, answer: Result<FetchResponse, FetchError>) -> Verdict {
    match answer {
        Ok(response) => answered(expect, &response),
        Err(error) if !error.reached_peer() => Verdict::caused(ClusterRelayOutcome::Unreachable, 0, unreached(&error)),
        Err(error) => Verdict::caused(ClusterRelayOutcome::Unknown, 0, lost(&error)),
    }
}

fn answered(expect: &RelayExpect, response: &FetchResponse) -> Verdict {
    let status = response.status;
    if status == ACCEPTED {
        return Verdict::caused(ClusterRelayOutcome::Unknown, status, "accepted");
    }
    if SUCCESSES.contains(&status) {
        return Verdict::caused(ClusterRelayOutcome::Applied, status, "");
    }
    let body = parse_error_answer(&response.body);
    if CLIENT_ERRORS.contains(&status) && created_before(expect, &body) {
        return Verdict::caused(ClusterRelayOutcome::Applied, status, "");
    }
    let outcome =
        if CLIENT_ERRORS.contains(&status) { ClusterRelayOutcome::Refused } else { ClusterRelayOutcome::Unknown };
    Verdict { outcome, status, error: body.error, message: body.message }
}

fn created_before(expect: &RelayExpect, body: &ErrorAnswer) -> bool {
    matches!(expect, RelayExpect::Created { .. }) && body.message == ClusterRecordConflict::NonceTaken.message()
}

const fn unreached(error: &FetchError) -> &'static str {
    match error {
        FetchError::NoSocket => "no_socket",
        FetchError::BadUrl => "bad_url",
        _ => "connect_failed",
    }
}

const fn lost(error: &FetchError) -> &'static str {
    match error {
        FetchError::Deadline => "deadline",
        FetchError::TooLarge => "too_large",
        FetchError::Malformed => "malformed",
        _ => "transport",
    }
}

pub(crate) fn holds(set: &InfoSet, expect: &RelayExpect) -> bool {
    match expect {
        RelayExpect::Part { kind, adapter, local, link } => {
            let part = set.part_view(*kind, *adapter, *local);
            match (part, link) {
                (None, None) => true,
                (Some(part), Some(link)) => {
                    part.record == link.record && part.send == link.send && part.accept == link.accept
                }
                _ => false,
            }
        }
        RelayExpect::Created { kind, number, nonce } => {
            set.record_view(*kind, *number).is_some_and(|record| record.mark.nonce == *nonce)
        }
        RelayExpect::Renamed { kind, number, name } => {
            set.record_view(*kind, *number).is_some_and(|record| record.name == name.as_str())
        }
        RelayExpect::Deleted { kind, number, mark } => {
            set.record_view(*kind, *number).is_none_or(|record| mark.is_some_and(|mark| record.mark != mark))
        }
        RelayExpect::Lamps { channels } => channels.iter().flatten().all(|channel| holds_lamps(set, channel)),
    }
}

fn holds_lamps(set: &InfoSet, channel: &RelayLamps) -> bool {
    let kind = ClusterRecordKind::Channel;
    let keys = set.part_key_set(kind);
    let mut parts = keys.iter().filter_map(|(adapter, local)| set.part_view(kind, adapter, local));
    let held = parts.find(|part| part.adapter == CLUSTER_LAMP_ADAPTER && part.record.number == channel.record.number);
    match held {
        None => channel.lamps == 0,
        Some(part) => channel.lamps != 0 && part.record == channel.record && part.lamps.desired == channel.lamps,
    }
}
