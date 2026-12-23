#![allow(
    clippy::derivable_impls,
    clippy::manual_contains,
    clippy::needless_borrow,
    clippy::new_without_default,
    clippy::unnecessary_map_or,
    clippy::unwrap_or_default,
    reason = "Adapter composition, persistence codecs, and runtime workers intentionally keep explicit wiring."
)]

pub mod dali;
pub mod display;
pub mod http;
#[cfg(not(target_os = "espidf"))]
pub mod host_node;
pub mod ota;
pub mod log;
pub mod runtime;

pub use runtime::{
    build_http_test_stack, build_router_with_bus_and_transport, fixed_boot_epoch, mixed_boot_epoch,
    wall_clock_now, BusStackRuntime, ButtonFirmwareOptions, ClusterComposition, EpochSource, HttpTestPorts, StackOptions, WsHub,
};
pub use dali2rust_api::http::handlers::static_assets::StaticAsset;
pub use dali2rust_display_runtime::{DisplayPanel, DisplayView, HardwareDisplay, RecordingPanel};
pub use dali2rust_dali_runtime::{ContentConfirmPolicy, DaliRuntimeConfig};
pub use dali2rust_poller_runtime::PollerConfig;
