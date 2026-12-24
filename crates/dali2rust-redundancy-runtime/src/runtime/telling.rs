use std::time::Duration;

use super::peer_wake::PEER_WAKE_PATH;
use super::replication::{stance, ReplicationDeps, Stance, REPLICATION_INTERVAL_MS};

pub const TELL_INTERVAL_MS: u32 = 5_000;

pub const QUICK_TELLS: u32 = 6;

#[derive(Debug, Default)]
pub struct Telling {
    told_at: Option<u32>,
    told: u32,
}

impl Telling {
    fn interval_ms(&self) -> u32 {
        if self.told < QUICK_TELLS {
            TELL_INTERVAL_MS
        } else {
            u32::try_from(REPLICATION_INTERVAL_MS).unwrap_or(u32::MAX)
        }
    }

    pub fn tell_the_peer(&mut self, deps: &ReplicationDeps, now_ms: u32) -> Option<Duration> {
        let peer_url = match stance(deps) {
            Stance::Following(peer_url) if !deps.persisted.edits.is_empty() => peer_url,
            _ => {
                *self = Self::default();
                return None;
            }
        };
        let left = self.told_at.map_or(0, |at| self.interval_ms().saturating_sub(now_ms.wrapping_sub(at)));
        if left > 0 {
            return Some(Duration::from_millis(u64::from(left)));
        }
        self.told_at = Some(now_ms);
        self.told = self.told.saturating_add(1);
        if let Err(e) = deps.fetch.post(&peer_url, PEER_WAKE_PATH) {
            log::info!("replication: the peer was not told of a change made in the lead: {e:?}");
        }
        Some(Duration::from_millis(u64::from(self.interval_ms())))
    }
}
