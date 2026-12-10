//! Shared graphics and non-secret dialog state; no authorization or IPC.
#[cfg(feature = "artwork")]
pub mod artwork;
pub mod chrome;
pub mod dialog;
pub mod font;
#[cfg(feature = "gamepad")]
pub mod gamepad;
pub mod icons;
pub mod shm;
pub use alcard_settings_core::{preferences, theme};
