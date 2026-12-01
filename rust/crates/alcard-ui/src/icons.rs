//! Semantic identities shared by desktop entries and the Shell icon catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconKind {
    Terminal,
    Files,
    Settings,
    Web,
    Network,
    Music,
    Games,
    Calendar,
    Notes,
    Image,
    Generic,
    Info,
    Warning,
    Error,
    Notifications,
}

impl IconKind {
    /// Exact, bounded semantic aliases; never guess a category from a hash.
    /// Absolute paths are left to the caller's local image resolver.
    pub fn from_name(value: &str) -> Option<Self> {
        if value.len() > 256 || value.contains(['/', '\\']) {
            return None;
        }
        let value = value.to_ascii_lowercase();
        let value = value
            .strip_suffix(".desktop")
            .or_else(|| value.strip_suffix(".png"))
            .unwrap_or(&value);
        Some(match value {
            "utilities-terminal" | "terminal" | "terminal-emulator" | "org.gnome.terminal"
            | "foot" | "alacritty" | "kitty" | "konsole" | "xterm" | "alcard-terminal" => {
                Self::Terminal
            }
            "system-file-manager"
            | "folder"
            | "inode-directory"
            | "file-manager"
            | "org.gnome.nautilus"
            | "nautilus"
            | "thunar"
            | "pcmanfm"
            | "org.kde.dolphin"
            | "dolphin"
            | "alcard-files" => Self::Files,
            "preferences-system"
            | "preferences-desktop"
            | "settings"
            | "systemsettings"
            | "org.gnome.settings"
            | "org.kde.systemsettings"
            | "alcard-settings" => Self::Settings,
            "web-browser"
            | "internet-web-browser"
            | "firefox"
            | "org.mozilla.firefox"
            | "chromium"
            | "chromium-browser"
            | "google-chrome"
            | "org.gnome.epiphany"
            | "alcard-browser" => Self::Web,
            "network-workgroup"
            | "network-wired"
            | "network-wireless"
            | "network-transmit-receive"
            | "network-manager"
            | "nm-connection-editor"
            | "alcard-network" => Self::Network,
            "multimedia-player" | "audio-x-generic" | "audio-player" | "music" | "rhythmbox"
            | "org.gnome.music" | "vlc" | "mpv" | "alcard-music" => Self::Music,
            "applications-games" | "input-gaming" | "games" | "alcard-games" => Self::Games,
            "x-office-calendar" | "office-calendar" | "calendar" | "org.gnome.calendar"
            | "alcard-calendar" => Self::Calendar,
            "accessories-text-editor"
            | "text-editor"
            | "text-x-generic"
            | "notes"
            | "org.gnome.texteditor"
            | "org.gnome.gedit"
            | "mousepad"
            | "leafpad"
            | "alcard-notes" => Self::Notes,
            "image-x-generic"
            | "image-viewer"
            | "applications-graphics"
            | "org.gnome.loupe"
            | "org.gnome.eog"
            | "ristretto"
            | "alcard-image" => Self::Image,
            "dialog-information" | "information" | "info" => Self::Info,
            "dialog-warning" | "warning" => Self::Warning,
            "dialog-error" | "error" => Self::Error,
            "preferences-system-notifications" | "notification" | "notifications" => {
                Self::Notifications
            }
            "application-x-executable"
            | "application-default-icon"
            | "application-x-generic"
            | "alcard-shell" => Self::Generic,
            _ => return None,
        })
    }
    pub fn basename(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Files => "files",
            Self::Settings => "settings",
            Self::Web => "web",
            Self::Network => "network",
            Self::Music => "music",
            Self::Games => "games",
            Self::Calendar => "calendar",
            Self::Notes => "notes",
            Self::Image => "image",
            Self::Generic => "generic",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Notifications => "notifications",
        }
    }
}
