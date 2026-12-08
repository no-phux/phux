//! `[rune.activity.<status>]`: what the desktop app does when a program in
//! a terminal you aren't looking at reaches a status.

use serde::{Deserialize, Serialize};

/// `[rune.activity]`: one table per program status. A key left unset keeps
/// the app's default, or `[notifications]`' `blocked`, `done` and `sound`
/// where the terminal UI's table sets them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct ActivityCfg {
    /// An agent is blocked or asking you something. Notifies, counts on
    /// the Dock and bounces its icon until you look when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<ActivityChannels>,
    /// A command failed. Notifies, counts and bounces the icon once when
    /// unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<ActivityChannels>,
    /// An agent finished. Notifies and counts when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<ActivityChannels>,
    /// A program rang the bell. Counts when unset; in the pane you are
    /// looking at, the pane's border flashes and `sound` plays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bell: Option<ActivityChannels>,
}

impl ActivityCfg {
    /// Whether no status is configured.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What one status does. Each key left unset keeps the default.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
pub struct ActivityChannels {
    /// Post a system notification.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    /// Count it on the Dock icon's badge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<bool>,
    /// Bounce the Dock icon while another app is in front (macOS).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounce: Option<bool>,
    /// Play a sound: `true` for the system's alert sound, a macOS system
    /// sound's name (`"Glass"`, `"Ping"`), or a path to a sound file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<ActivitySound>,
}

/// `sound`: off, the system's alert sound, or a named or file sound.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
#[serde(untagged)]
pub enum ActivitySound {
    /// `false` is silent; `true` plays the system's alert sound.
    On(bool),
    /// A macOS system sound's name, or a path to a sound file.
    Named(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ActivityCfg, crate::ConfigError> {
        let parsed = crate::loader::parse_client(text, std::path::Path::new("config.toml"));
        parsed.map(|config| config.rune.activity)
    }

    #[test]
    fn statuses_take_channels_and_sounds_by_name_or_switch() {
        let text = "[rune.activity.blocked]\nbounce = false\nsound = \"Glass\"\n\
                    [rune.activity.done]\nnotify = false\nsound = true\n";
        let activity = parse(text).expect("parses");
        let blocked = activity.blocked.expect("blocked");
        assert_eq!(blocked.bounce, Some(false));
        assert_eq!(blocked.sound, Some(ActivitySound::Named("Glass".into())));
        assert_eq!(blocked.notify, None);
        let done = activity.done.expect("done");
        assert_eq!(
            (done.notify, done.sound),
            (Some(false), Some(ActivitySound::On(true)))
        );
        assert!(parse("[rune.activity.working]\nnotify = true\n").is_err());
        assert!(parse("[rune.activity.bell]\nflash = true\n").is_err());
        assert!(parse("").expect("parses").is_empty());
    }
}
