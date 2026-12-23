use serde::{Deserialize, Serialize};

use super::kinds::DeviceCommandScope;

// IEC 62386-105 Table 6
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceFirmwareStep {
    Device { scope: DeviceCommandScope, action: DeviceFirmwareAction },
    Session(FirmwareSessionAction),
}

impl DeviceFirmwareStep {
    pub const WORST: Self = Self::Device {
        scope: DeviceCommandScope::Short(63),
        action: DeviceFirmwareAction::QueryRestartEnabled,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DeviceFirmwareAction {
    StartTransfer = 0,
    Restart = 1,
    EnableRestart = 2,
    QueryFeatures = 3,
    QueryRestartEnabled = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FirmwareSessionAction {
    Finish = 0,
    Cancel = 1,
    QueryRunning = 2,
    QueryBlockFault = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceFirmwareAnswer {
    Silence,
    Value(u8),
    Garbled,
}

impl DeviceFirmwareAnswer {
    // IEC 62386-101 §8.2.5
    #[must_use]
    pub const fn is_yes(self) -> bool {
        !matches!(self, Self::Silence)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FirmwareBlockOutcome {
    Accepted,
    Faulty,
    NobodyReceives,
    Paused { next_frame: u8, cause: FirmwarePauseCause },
}

impl FirmwareBlockOutcome {
    pub const WORST: Self = Self::Paused { next_frame: u8::MAX, cause: FirmwarePauseCause::Contended };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ButtonPackageAction {
    Store = 0,
    Delete = 1,
    AwaitUpload = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FirmwarePauseCause {
    Preempted = 0,
    Passive = 1,
    Quiescent = 2,
    Contended = 3,
}
