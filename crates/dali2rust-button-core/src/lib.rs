#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod banks;
pub mod button;
#[cfg(test)]
mod conformance;
pub mod core;
pub mod crc;
pub mod device;
pub mod encoder;
pub mod event;
pub mod fallback;
pub mod feedback;
pub mod frame;
pub mod governor;
mod instances;
pub mod outbox;
pub mod settings;
pub mod sha256;
pub mod time;
pub mod update;
pub mod variables;
