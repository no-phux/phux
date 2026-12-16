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

    const fn labels(self) -> (&'static str, &'static str, &'static str) {
        macro_rules! labels {
            ($name:literal, $id:literal) => {
                (
                    $name,
                    concat!("settings-", $id),
                    concat!("settings-content-", $id),
                )
            };
        }
        match self {
            Self::Appearance => labels!("Appearance", "appearance"),
            Self::Terminal => labels!("Terminal", "terminal"),
            Self::Keyboard => labels!("Keyboard", "keyboard"),
            Self::Notifications => labels!("Notifications", "notifications"),
            Self::RemoteHosts => labels!("Remote hosts", "hosts"),
            Self::Developer => labels!("Developer", "developer"),
            Self::Labs => labels!("Labs", "labs"),
            Self::About => labels!("About & updates", "about"),
        }
    }

    pub const fn name(self) -> &'static str {
        self.labels().0
    }

    pub const fn key(self) -> &'static str {
        self.labels().1
    }

    /// The phone's scroller for this category's level: each level keeps
    /// its own place, apart from the list's.
    pub const fn scroller(self) -> &'static str {
        self.labels().2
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
