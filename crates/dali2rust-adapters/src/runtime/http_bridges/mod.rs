mod cluster_rules;
mod config_transfer;
mod controller;
mod counters;
mod diagnostics;
mod firmware;
mod input_devices;
mod key_actions;
mod redundancy;
mod registry_ports;
mod rooms;
mod rules;
mod stats;

pub(crate) use cluster_rules::RulesClusterBridge;
pub(crate) use config_transfer::{ForeignSliceBridge, OwnWritesBridge, SliceTransferBridge, TransferSeams};
pub(crate) use controller::ControllerSummaryBridge;
pub(crate) use diagnostics::DiagnosticsBridge;
pub use firmware::FirmwareBridge;
pub(crate) use firmware::ButtonFirmwareBridge;
pub(crate) use key_actions::KeyActionsBridge;
#[cfg(test)]
pub(crate) use redundancy::RoleBridge;
pub(crate) use redundancy::RedundancyBridge;
pub(crate) use registry_ports::{ClusterHttpPorts, RegistryHttpPorts, wire_registry_http_ports};
pub(crate) use rooms::{HomeSun, LampsInRoomsBridge, RoomSensorsBridge, RoomSightBridge, TableLightBridge};
pub use rules::RegistryNameResolver;
pub(crate) use rules::{RulesHttpBridge, RulesMqttBridge, RulesWorldBridge};
pub(crate) use stats::{PlatformGauges, StatsBridge, StatsCausesBridge};
