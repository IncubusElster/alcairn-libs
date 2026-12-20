//! Shared settings page/action model and frontend-independent operations.
pub mod access;
mod atomic;
mod boot;
pub use boot::BootAction;
mod flatpak;
pub use flatpak::InstalledRef;
mod inventory;
pub use atomic::{factory_target, UpdateAction};
mod adjustment;
mod operation;
pub use adjustment::Adjustment;
mod services;

pub use inventory::{installed_timezones, refresh_networks, rows};
pub use operation::{reload_shell, step_volume};

pub const BT: &str = "/usr/bin/bluetoothctl";
const WP: &str = "/usr/bin/wpctl";
const SINK: &str = "@DEFAULT_AUDIO_SINK@";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    System,
    Updates,
    Channels,
    Boot,
    Flatpaks,
    Access(InstalledRef, u8),
    FlatpakApp(Vec<InstalledRef>),
    FlatpakPermissions(InstalledRef, bool),
    Language,
    Layouts,
    Clock,
    Network,
    NetworkMenu { uuid: String, wifi: bool },
    Device(String),
    Profiles,
    Profile(String),
    Bluetooth,
    BtDevice(String),
    Power,
    Sound,
    Appearance,
}
impl Page {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Access(_, _) => "ac.title",
            Self::Home => "app.settings",
            Self::Boot => "boot.title",
            Self::Channels => "s.os_channel",
            Self::Updates => "s.os_updates",
            Self::Flatpaks => "s.flatpaks",
            Self::FlatpakApp(_) => "s.flatpak_app",
            Self::FlatpakPermissions(_, false) => "s.declared",
            Self::FlatpakPermissions(_, true) => "s.effective",
            Self::System => "s.system",
            Self::Language => "s.language",
            Self::Layouts => "s.layouts",
            Self::Clock => "step.time",
            Self::Network => "step.network",
            Self::NetworkMenu { .. } => "s.net_actions",
            Self::Device(_) => "s.interface",
            Self::Profiles => "s.profiles",
            Self::Profile(_) => "s.profile",
            Self::Bluetooth => "s.bluetooth",
            Self::BtDevice(_) => "s.device",
            Self::Power => "s.power",
            Self::Sound => "s.sound",
            Self::Appearance => "s.appearance",
        }
    }
}
#[derive(Clone, Debug)]
pub enum Operation {
    Atomic(UpdateAction),
    Reboot,
    Boot(BootAction),
    Access(access::Edit),
    System(&'static str),
    Preference(Option<&'static str>, &'static str),
    Radio,
    Wifi { iface: String, ssid: String },
    Disconnect { active_path: String },
    ActivateDevice(String),
    Profile { uuid: String, field: &'static str },
    Bluetooth(&'static str, String),
    Mute,
    Output,
}
#[derive(Clone, Debug)]
pub enum Action {
    Adjust(Adjustment, u32),
    Caption,
    Connected {
        iface: String,
        uuid: String,
        active_path: String,
        wifi: bool,
    },
    Read,
    Group(u8),
    Inline(access::Control),
    Open(Page),
    Edit(Operation),
    Password(Operation),
    Select(Operation, Vec<String>),
    Apply(Operation, String),
    Confirm(Operation, String),
}
#[derive(Clone, Debug)]
pub struct Row {
    pub key: &'static str,
    pub value: String,
    pub action: Action,
}
