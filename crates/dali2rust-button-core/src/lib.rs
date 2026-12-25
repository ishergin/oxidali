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
pub mod feedback;
pub mod frame;
pub mod governor;
mod instances;
pub mod lamps;
pub mod outbox;
mod place;
#[cfg(test)]
mod replacement;
pub mod run;
pub mod sha256;
pub mod statistics;
pub mod time;
#[cfg(test)]
mod turn_and_push;
pub mod update;
pub mod variables;

pub use dali2rust_button_record::settings;
