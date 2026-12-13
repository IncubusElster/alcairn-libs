//! System settings shared by the console and graphical applications.
pub mod network;
#[cfg(feature = "pairing")]
pub use alcard_bluetooth::pairing;
pub mod preferences;
pub mod settings;
pub mod theme;
pub mod theme_watch;
