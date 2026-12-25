#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod action;
pub mod bank;
mod bytes;
pub mod raw;
pub mod settings;
pub mod statistics;
pub mod step;
#[cfg(test)]
mod tests;

pub use action::{Action, Condition, Gesture, NewAction, Source, Turn, MAX_STEPS};
pub use settings::{
    PortMode, RecordError, Settings, SettingsWriter, KEYS, NO_CONTROLLERS_GROUP, POOL_BYTES, SETTINGS_BYTES,
};
pub use step::{Step, Target};
