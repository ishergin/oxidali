use std::sync::{Mutex, MutexGuard, PoisonError};

use dali2rust_contracts::msg::{fixed_text_96, FixedText96};
use dali2rust_platform::firmware::{FirmwareError, FirmwareSlot};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OtaPhase {
    #[default]
    Idle = 0,
    Downloading = 1,
    Finishing = 2,
    ReadyToReboot = 3,
    Failed = 4,
}

impl OtaPhase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Downloading => "downloading",
            Self::Finishing => "finishing",
            Self::ReadyToReboot => "ready_to_reboot",
            Self::Failed => "failed",
        }
    }

    pub const fn accepts_new_update(self) -> bool {
        matches!(self, Self::Idle | Self::Failed)
    }
}

#[derive(Debug, Clone)]
pub struct OtaSnapshot {
    pub phase: OtaPhase,
    pub downloaded_bytes: u32,
    pub total_bytes: u32,
    pub error: Option<FirmwareError>,
    pub url: FixedText96,
    pub slot: FirmwareSlot,
}

impl OtaSnapshot {
    pub fn percent(&self) -> Option<u8> {
        if self.total_bytes == 0 {
            return None;
        }
        let done = u64::from(self.downloaded_bytes) * 100 / u64::from(self.total_bytes);
        Some(done.min(100) as u8)
    }
}

#[derive(Debug, Default)]
struct Progress {
    phase: OtaPhase,
    downloaded: u32,
    total: u32,
    error: Option<FirmwareError>,
    url: FixedText96,
}

#[derive(Debug, Default)]
pub struct OtaState(Mutex<Progress>);

impl OtaState {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&self, url: &str) {
        *self.progress() = Progress {
            phase: OtaPhase::Downloading,
            url: fixed_text_96(url),
            ..Progress::default()
        };
    }

    pub fn set_total(&self, bytes: u32) {
        self.progress().total = bytes;
    }

    pub fn add_downloaded(&self, bytes: u32) {
        let mut progress = self.progress();
        progress.downloaded = progress.downloaded.saturating_add(bytes);
    }

    pub fn set_phase(&self, phase: OtaPhase) {
        self.progress().phase = phase;
    }

    pub fn fail(&self, error: FirmwareError) {
        let mut progress = self.progress();
        progress.error = Some(error);
        progress.phase = OtaPhase::Failed;
    }

    pub fn phase(&self) -> OtaPhase {
        self.progress().phase
    }

    pub fn snapshot(&self, slot: FirmwareSlot) -> OtaSnapshot {
        let progress = self.progress();
        OtaSnapshot {
            phase: progress.phase,
            downloaded_bytes: progress.downloaded,
            total_bytes: progress.total,
            error: progress.error,
            url: progress.url.clone(),
            slot,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot() -> FirmwareSlot {
        FirmwareSlot::new("ota_0", false, true)
    }

    #[test]
    fn a_new_run_clears_the_previous_failure() {
        let state = OtaState::default();
        state.start("http://x/a.bin");
        state.set_total(1024);
        state.add_downloaded(512);
        state.fail(FirmwareError::Fetch);
        assert_eq!(state.snapshot(slot()).error, Some(FirmwareError::Fetch));

        state.start("http://x/b.bin");
        let snap = state.snapshot(slot());
        assert_eq!(snap.error, None, "the new run must not inherit the old error");
        assert_eq!(snap.phase, OtaPhase::Downloading);
        assert_eq!(snap.downloaded_bytes, 0);
        assert_eq!(snap.total_bytes, 0);
        assert_eq!(snap.url.as_str(), "http://x/b.bin");
    }

    #[test]
    fn progress_without_a_total_reports_no_percentage() {
        let state = OtaState::default();
        state.start("http://x/a.bin");
        state.add_downloaded(4096);
        assert_eq!(state.snapshot(slot()).percent(), None);

        state.set_total(8192);
        assert_eq!(state.snapshot(slot()).percent(), Some(50));
    }

    #[test]
    fn a_written_image_refuses_a_second_update_but_a_failure_does_not() {
        assert!(OtaPhase::Idle.accepts_new_update());
        assert!(OtaPhase::Failed.accepts_new_update());
        assert!(!OtaPhase::Downloading.accepts_new_update());
        assert!(!OtaPhase::Finishing.accepts_new_update());
        assert!(!OtaPhase::ReadyToReboot.accepts_new_update());
    }

    #[test]
    fn progress_is_clamped_at_a_hundred() {
        let state = OtaState::default();
        state.start("u");
        state.set_total(1000);
        state.add_downloaded(4000);
        assert_eq!(state.snapshot(slot()).percent(), Some(100));
    }
}
