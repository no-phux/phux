//! The destinations Settings lists.

/// Settings destinations, separate from preferences and connection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Appearance,
    Terminal,
    /// Each command's shortcut, to record, steal and restore.
    Keyboard,
    Notifications,
    RemoteHosts,
    Developer,
    /// Feature flags still in the works: listed for everyone.
    Labs,
    About,
}

impl Category {
    pub const ALL: [Self; 8] = [
        Self::Appearance,
        Self::Terminal,
        Self::Keyboard,
        Self::Notifications,
        Self::RemoteHosts,
        Self::Labs,
        Self::Developer,
        Self::About,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Terminal => "Terminal",
            Self::Keyboard => "Keyboard",
            Self::Notifications => "Notifications",
            Self::RemoteHosts => "Remote hosts",
            Self::Developer => "Developer",
            Self::Labs => "Labs",
            Self::About => "About & updates",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Appearance => "settings-appearance",
            Self::Terminal => "settings-terminal",
            Self::Keyboard => "settings-keyboard",
            Self::Notifications => "settings-notifications",
            Self::RemoteHosts => "settings-hosts",
            Self::Developer => "settings-developer",
            Self::Labs => "settings-labs",
            Self::About => "settings-about",
        }
    }

    /// The phone's scroller for this category's level: each level keeps
    /// its own place, apart from the list's.
    pub const fn scroller(self) -> &'static str {
        match self {
            Self::Appearance => "settings-content-appearance",
            Self::Terminal => "settings-content-terminal",
            Self::Keyboard => "settings-content-keyboard",
            Self::Notifications => "settings-content-notifications",
            Self::RemoteHosts => "settings-content-hosts",
            Self::Developer => "settings-content-developer",
            Self::Labs => "settings-content-labs",
            Self::About => "settings-content-about",
        }
    }

    /// Whether a phone's Settings has this destination: Keyboard is the
    /// desktop's alone.
    pub const fn on_phone(self) -> bool {
        !matches!(self, Self::Keyboard)
    }

    /// The destinations Settings lists: every one, Labs included.
    pub fn shown() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter()
    }
}
