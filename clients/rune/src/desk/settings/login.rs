//! Open at login: the system owns the choice (System Settings › General ›
//! Login Items), so Settings reads it and asks for a change, and never
//! keeps a copy of its own. Every call may block, so each runs on a thread
//! of its own and lands back here.

use std::sync::mpsc::{Receiver, Sender, channel};

use rune::LoginItemStatus;

use super::super::{Desk, NoticeKind};

/// Where System Settings lists the apps that open at login.
const LOGIN_ITEMS: &str = "x-apple.systempreferences:com.apple.LoginItems-Settings.extension";

type Answer = Result<LoginItemStatus, String>;

/// What the system last said, and an answer on its way.
#[derive(Debug)]
pub struct LoginItem {
    /// `None` until the first read lands.
    pub status: Option<LoginItemStatus>,
    /// Whether `status` still stands. It lapses whenever Settings closes or
    /// the window comes back, since System Settings (where an approval is
    /// given) may have changed it meanwhile, so the row asks again.
    fresh: bool,
    asking: bool,
    done: (Sender<Answer>, Receiver<Answer>),
}

impl LoginItem {
    /// Let the last answer go, so Settings asks the system again when it
    /// next shows.
    pub const fn lapse(&mut self) {
        self.fresh = false;
    }
}

impl Default for LoginItem {
    fn default() -> Self {
        Self {
            status: None,
            fresh: false,
            asking: false,
            done: channel(),
        }
    }
}

/// What the row says under its title, for what the system reports.
pub(crate) const fn detail(status: Option<LoginItemStatus>) -> &'static str {
    match status {
        Some(LoginItemStatus::RequiresApproval) => {
            "Allow it in System Settings › General › Login Items. Press to open it."
        }
        Some(LoginItemStatus::NotFound) => "Needs the installed app.",
        Some(LoginItemStatus::Unsupported) => "This Mac can't open apps at login from here.",
        _ => "Start Phux Rune when you log in, so the quick terminal and notifications are ready.",
    }
}

/// Whether the switch can be pressed: once the system has answered, and
/// only where it can change anything.
pub(crate) const fn can_change(status: Option<LoginItemStatus>) -> bool {
    matches!(
        status,
        Some(
            LoginItemStatus::Enabled
                | LoginItemStatus::Disabled
                | LoginItemStatus::RequiresApproval
        )
    )
}

impl Desk {
    /// Ask the system in the background; `change` registers or unregisters
    /// first. One question at a time; false when one is already out.
    fn ask_login_item(&mut self, change: Option<bool>) -> bool {
        let login = &mut self.settings_ui.login;
        if login.asking {
            return false;
        }
        login.asking = true;
        let send = login.done.0.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let answer = change.map_or_else(|| Ok(system::status()), system::set);
            let _ = send.send(answer);
            if let Some(waker) = waker {
                waker();
            }
        });
        true
    }

    /// Take the answers that landed, then read where it stands each time
    /// Settings shows and whenever the window comes back to it. True when
    /// the row changed.
    pub(super) fn pump_login_item(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.settings_ui.login.done.1.try_recv() {
            self.settings_ui.login.asking = false;
            changed = true;
            match answer {
                Ok(status) => self.settings_ui.login.status = Some(status),
                Err(error) => self.say(NoticeKind::Error, format!("Open at login: {error}")),
            }
        }
        let wanted = self.settings_open && cfg!(target_os = "macos") && self.phone.is_none();
        if !wanted {
            self.settings_ui.login.lapse();
        } else if !self.settings_ui.login.fresh && self.ask_login_item(None) {
            self.settings_ui.login.fresh = true;
        }
        changed
    }

    /// The switch: turn it on or off, or, waiting on approval, open the
    /// pane that gives it.
    pub fn toggle_login_item(&mut self) {
        match self.settings_ui.login.status {
            Some(LoginItemStatus::RequiresApproval) => open_login_items(),
            Some(status @ (LoginItemStatus::Enabled | LoginItemStatus::Disabled)) => {
                let _ = self.ask_login_item(Some(!status.is_enabled()));
            }
            _ => {}
        }
    }
}

/// The system's login items. Tests keep their own, so no test ever reads or
/// changes this Mac's.
#[cfg(not(test))]
mod system {
    use rune::LoginItemStatus;

    pub(super) fn status() -> LoginItemStatus {
        rune::login_item_status()
    }

    pub(super) fn set(on: bool) -> super::Answer {
        rune::set_login_item(on).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod system {
    use std::sync::Mutex;

    use rune::LoginItemStatus;

    static STATUS: Mutex<LoginItemStatus> = Mutex::new(LoginItemStatus::Disabled);
    /// Held by each test that reads or changes `STATUS`, one at a time.
    pub(super) static SERIAL: Mutex<()> = Mutex::new(());

    /// A change made outside the app, as in System Settings.
    pub(super) fn change_outside(status: LoginItemStatus) {
        *STATUS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    pub(super) fn status() -> LoginItemStatus {
        *STATUS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[expect(clippy::unnecessary_wraps, reason = "the system's own can fail")]
    pub(super) fn set(on: bool) -> super::Answer {
        let status = if on {
            LoginItemStatus::Enabled
        } else {
            LoginItemStatus::Disabled
        };
        *STATUS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
        Ok(status)
    }
}

/// System Settings' Login Items.
fn open_login_items() {
    if cfg!(target_os = "macos") && !rune::is_headless() && !cfg!(test) {
        let _ = std::process::Command::new("/usr/bin/open")
            .arg(LOGIN_ITEMS)
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_says_what_the_system_allows() {
        assert!(detail(None).starts_with("Start Phux Rune"));
        assert!(detail(Some(LoginItemStatus::RequiresApproval)).contains("Login Items"));
        assert_eq!(
            detail(Some(LoginItemStatus::NotFound)),
            "Needs the installed app."
        );
        assert!(!can_change(None));
        assert!(!can_change(Some(LoginItemStatus::NotFound)));
        assert!(!can_change(Some(LoginItemStatus::Unsupported)));
        assert!(can_change(Some(LoginItemStatus::Disabled)));
    }

    /// Pump until an answer lands.
    fn wait(rt: &mut rune::Runtime<Desk>) {
        for _ in 0..200 {
            if rt.state.pump_login_item() && !rt.state.settings_ui.login.asking {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the login item never answered");
    }

    /// A Settings window over the test's own login items, starting at
    /// `start`.
    fn settings(
        start: LoginItemStatus,
    ) -> (std::sync::MutexGuard<'static, ()>, rune::Runtime<Desk>) {
        let serial = system::SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        system::change_outside(start);
        let rt =
            crate::test_support::app(crate::test_support::settings_window(), (800.0, 500.0), 2.0);
        (serial, rt)
    }

    #[test]
    fn toggling_registers_and_reads_back_in_memory() {
        // Tests keep their own login items, off this Mac's.
        let (_serial, mut rt) = settings(LoginItemStatus::Disabled);
        if !cfg!(target_os = "macos") {
            return;
        }
        wait(&mut rt);
        assert_eq!(
            rt.state.settings_ui.login.status,
            Some(LoginItemStatus::Disabled)
        );
        rt.state.toggle_login_item();
        wait(&mut rt);
        assert_eq!(
            rt.state.settings_ui.login.status,
            Some(LoginItemStatus::Enabled)
        );
        rt.state.toggle_login_item();
        wait(&mut rt);
        assert_eq!(
            rt.state.settings_ui.login.status,
            Some(LoginItemStatus::Disabled)
        );
    }

    #[test]
    fn the_row_follows_a_change_made_in_system_settings() {
        let (_serial, mut rt) = settings(LoginItemStatus::RequiresApproval);
        if !cfg!(target_os = "macos") {
            return;
        }
        wait(&mut rt);
        let status = |rt: &rune::Runtime<Desk>| rt.state.settings_ui.login.status;
        assert_eq!(status(&rt), Some(LoginItemStatus::RequiresApproval));

        // The press opens System Settings; the person approves there and
        // comes back to the window.
        rt.state.toggle_login_item();
        system::change_outside(LoginItemStatus::Enabled);
        rt.state.focus_changed(false);
        rt.state.focus_changed(true);
        wait(&mut rt);
        assert_eq!(status(&rt), Some(LoginItemStatus::Enabled));

        // Turned off there while Settings was closed: reopening reads it.
        rt.state.settings_open = false;
        assert!(!rt.state.pump_login_item());
        system::change_outside(LoginItemStatus::Disabled);
        rt.state.settings_open = true;
        wait(&mut rt);
        assert_eq!(status(&rt), Some(LoginItemStatus::Disabled));
        assert!(!rt.state.pump_login_item(), "one read per showing");
        assert!(!rt.state.settings_ui.login.asking);
    }
}
