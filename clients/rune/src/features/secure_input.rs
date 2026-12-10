//! Secure keyboard entry at a password prompt, as Terminal and iTerm offer
//! it: while the pane in front waits on a password (`sudo`, `ssh`), macOS
//! stops other apps reading the keyboard.
//!
//! The server reads the pane's tty modes and marks the occupant record
//! `password` while echo is off in line mode
//! (`phux_resource::proc_query::password_mode`), so a full-screen program
//! that turned echo off never counts. The window holds secure input only
//! while it is key, the setting is on, and the pane taking its keys is at
//! such a prompt; it lets go the moment any of those changes. macOS keeps
//! one count per process, so each window's hold is balanced on its own, and
//! the system drops a crashed process's count itself.

use phux_protocol::ids::ResourceId;

use crate::desk::Desk;

/// The feature's hooks: the hold follows the window at every poll,
/// connected or not, and the focus change lets go at once
/// (`Desk::focus_changed`).
pub(crate) struct Hooks;

impl super::Feature for Hooks {
    fn before_poll(&self, desk: &mut Desk) -> bool {
        desk.sync_secure_input()
    }

    fn poll(&self, desk: &mut Desk, _clock: f64, _tx: &mut rune::Tx) -> bool {
        desk.sync_secure_input()
    }
}

/// One window's claim on macOS secure input.
#[derive(Debug, Default)]
pub(crate) struct SecureInput {
    held: bool,
}

impl SecureInput {
    /// Whether this window holds secure input now.
    pub(crate) const fn held(&self) -> bool {
        self.held
    }

    /// Take or release this window's claim; nothing happens when it is
    /// already so. True when it changed.
    fn hold(&mut self, want: bool) -> bool {
        if self.held == want {
            return false;
        }
        self.held = want;
        os::set(want);
        true
    }
}

impl Drop for SecureInput {
    fn drop(&mut self) {
        self.hold(false);
    }
}

impl Desk {
    /// Whether `terminal`'s tty is reading a password, as its server says.
    pub(crate) fn password_prompt(&self, terminal: &ResourceId) -> bool {
        let topology = self.connection.topology.as_ref();
        topology
            .and_then(|t| t.pane(terminal))
            .is_some_and(|pane| pane.password)
    }

    /// Secure input belongs on now: the window is in front, the setting is
    /// on, and the pane its keys go to waits on a password.
    fn wants_secure_input(&self) -> bool {
        self.focused
            && self.phone.is_none()
            && self.settings.mac.secure_input
            && self
                .keyboard()
                .is_some_and(|(terminal, _)| self.password_prompt(terminal))
    }

    /// Take or let go of secure input to match the window. True when it
    /// changed, so the pane's lock is drawn or taken away.
    pub(crate) fn sync_secure_input(&mut self) -> bool {
        let want = self.wants_secure_input();
        self.features.secure_input.hold(want)
    }

    /// The pane secure input guards right now, which shows a lock.
    pub(crate) fn secured(&self, terminal: &ResourceId) -> bool {
        self.features.secure_input.held() && self.keyboard().is_some_and(|(id, _)| id == terminal)
    }
}

#[cfg(all(target_os = "macos", not(test)))]
#[allow(unsafe_code)]
mod os {
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn EnableSecureEventInput() -> i32;
        fn DisableSecureEventInput() -> i32;
    }

    pub(super) fn set(on: bool) {
        // SAFETY: both take no arguments and only adjust this process's
        // count; every enable here is paired with one disable.
        let status = unsafe {
            if on {
                EnableSecureEventInput()
            } else {
                DisableSecureEventInput()
            }
        };
        // Nothing to do with a refusal: the lock follows what was asked.
        let _ = status;
    }
}

/// Tests and other systems: the claim is bookkeeping only. Tests count the
/// calls, so a test never takes the real keyboard.
#[cfg(any(not(target_os = "macos"), test))]
mod os {
    #[cfg(test)]
    thread_local! {
        pub(super) static HELD: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    }

    #[cfg_attr(not(test), allow(clippy::missing_const_for_fn))]
    pub(super) fn set(on: bool) {
        #[cfg(test)]
        HELD.with(|held| held.set(held.get() + if on { 1 } else { -1 }));
        #[cfg(not(test))]
        let _ = on;
    }
}

#[cfg(test)]
mod tests;
