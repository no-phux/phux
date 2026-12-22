//! What each program status does while you look elsewhere
//! (`[rune.activity.<status>]`): a notification, the Dock's count, a bounce
//! of its icon, a sound. Unset keys fall back to `[notifications]`, so a
//! terminal UI's choices carry over, then to the defaults.

use phux_config_core::ClientNotifications;
use phux_config_core::rune::{ActivityCfg, ActivityChannels, ActivitySound};

use crate::activity::Mark;

/// The statuses that reach past the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// An agent asks, or an action is held for approval.
    Blocked,
    Failed,
    Done,
    Bell,
}

impl Status {
    pub(crate) const fn of(mark: Mark) -> Option<Self> {
        Some(match mark {
            Mark::Blocked => Self::Blocked,
            Mark::Failed => Self::Failed,
            Mark::Done => Self::Done,
            Mark::Bell => Self::Bell,
            _ => return None,
        })
    }
}

/// A sound to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sound {
    Off,
    /// The system's alert sound.
    Alert,
    /// A system sound's name, or a sound file's path.
    Named(String),
}

/// What one status does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Channels {
    pub notify: bool,
    pub badge: bool,
    pub bounce: bool,
    pub sound: Sound,
}

/// Every status's channels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    blocked: Channels,
    failed: Channels,
    done: Channels,
    bell: Channels,
    /// `config.toml` sets `suppress-focused`, so Settings can't change it.
    pub(crate) focus_from_file: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self::new(&ActivityCfg::default(), ClientNotifications::default())
    }
}

/// `channels` laid over `base`.
fn over(base: Channels, channels: Option<&ActivityChannels>) -> Channels {
    let Some(set) = channels else {
        return base;
    };
    let sound = match &set.sound {
        None => base.sound,
        Some(ActivitySound::On(false)) => Sound::Off,
        Some(ActivitySound::On(true)) => Sound::Alert,
        Some(ActivitySound::Named(name)) if name.trim().is_empty() => Sound::Off,
        Some(ActivitySound::Named(name)) => Sound::Named(name.trim().to_owned()),
    };
    Channels {
        notify: set.notify.unwrap_or(base.notify),
        badge: set.badge.unwrap_or(base.badge),
        bounce: set.bounce.unwrap_or(base.bounce),
        sound,
    }
}

impl Policy {
    /// `[rune.activity]` over `[notifications]` over the defaults: blocked
    /// and failed notify, count and bounce; done notifies and counts; a
    /// bell counts. Sounds are off unless `[notifications] sound` is on.
    pub(crate) fn new(activity: &ActivityCfg, tui: ClientNotifications) -> Self {
        let sound = if tui.sound == Some(true) {
            Sound::Alert
        } else {
            Sound::Off
        };
        let loud = |notify: bool, bounce: bool| Channels {
            notify,
            badge: true,
            bounce,
            sound: sound.clone(),
        };
        let blocked = loud(tui.blocked.unwrap_or(true), true);
        let failed = loud(true, true);
        let done = loud(tui.done.unwrap_or(true), false);
        let bell = Channels {
            notify: false,
            badge: true,
            bounce: false,
            sound: Sound::Off,
        };
        Self {
            focus_from_file: tui.suppress_focused.is_some(),
            blocked: over(blocked, activity.blocked.as_ref()),
            failed: over(failed, activity.failed.as_ref()),
            done: over(done, activity.done.as_ref()),
            bell: over(bell, activity.bell.as_ref()),
        }
    }

    pub(crate) const fn of(&self, status: Status) -> &Channels {
        match status {
            Status::Blocked => &self.blocked,
            Status::Failed => &self.failed,
            Status::Done => &self.done,
            Status::Bell => &self.bell,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn activity(text: &str) -> (ActivityCfg, ClientNotifications) {
        let config = phux_config_core::loader::parse_client(text, std::path::Path::new("c.toml"))
            .expect("parses");
        (config.rune.activity, config.notifications)
    }

    #[test]
    fn defaults_notify_what_needs_you_and_stay_silent() {
        let policy = Policy::default();
        let blocked = policy.of(Status::Blocked);
        assert!(blocked.notify && blocked.badge && blocked.bounce);
        assert_eq!(blocked.sound, Sound::Off);
        let done = policy.of(Status::Done);
        assert!(done.notify && done.badge && !done.bounce);
        let bell = policy.of(Status::Bell);
        assert!(!bell.notify && bell.badge && !bell.bounce);
    }

    #[test]
    fn the_terminal_uis_choices_carry_over_until_rune_sets_its_own() {
        let (rune, tui) = activity("[notifications]\ndone = false\nsound = true\n");
        let policy = Policy::new(&rune, tui);
        assert!(!policy.of(Status::Done).notify);
        assert_eq!(policy.of(Status::Blocked).sound, Sound::Alert);
        let (rune, tui) = activity(
            "[notifications]\ndone = false\n[rune.activity.done]\nnotify = true\n\
             [rune.activity.blocked]\nsound = \"Glass\"\nbounce = false\n",
        );
        let policy = Policy::new(&rune, tui);
        assert!(policy.of(Status::Done).notify, "[rune.activity] wins");
        let blocked = policy.of(Status::Blocked);
        assert_eq!(blocked.sound, Sound::Named("Glass".into()));
        assert!(!blocked.bounce && blocked.notify);
    }

    #[test]
    fn only_statuses_that_need_you_reach_past_the_window() {
        assert_eq!(Status::of(Mark::Blocked), Some(Status::Blocked));
        assert_eq!(Status::of(Mark::Bell), Some(Status::Bell));
        assert_eq!(Status::of(Mark::Working), None);
        assert_eq!(Status::of(Mark::Succeeded), None);
    }
}
