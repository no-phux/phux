//! Replace a runtime namespace, not the window that happens to display it.
use super::Desk;
use crate::activity::Activities;
use crate::desk::fleet::Fleet;
use crate::desk::galaxy::Galaxy;
use crate::desk::inbox::Inbox;
use crate::desk::onboarding::Onboarding;
use crate::desk::phone::navigation::Offset;
use crate::desk::scene_host::SceneHost;
use crate::desk::settings::SettingsUi;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::desk) enum Replacement {
    Retry,
    Machine,
}

#[cfg(test)]
mod tests;

impl Desk {
    /// An ended client is replaced; a transport reconnect on the same client
    /// keeps its replay-safe receipt namespace and never comes through here.
    pub(super) fn renew(&mut self) {
        self.replace_connection(Replacement::Retry);
    }

    pub(in crate::desk) fn replace_connection(&mut self, policy: Replacement) {
        self.retire_pending();
        let returning = self.connection.resources.returning.or_else(|| {
            self.connection
                .shown
                .as_ref()
                .and_then(|shown| self.connection.resources.entries.get(&shown.resource))
                .map(|document| document.record.key)
        });
        // Releases must target the old views/client, never their replacements.
        self.phone_interrupted();
        self.release_capture();
        self.end_drag();
        self.cancel_quick_move("the main window's connection was replaced");
        self.release_connection_views();
        self.retire_session_creation();
        let next = self.connection.successor();
        let mut old = std::mem::replace(&mut self.connection, next);
        old.resources.carry_images(&mut self.connection.resources);
        if policy == Replacement::Retry {
            self.connection.resources.returning = returning;
            self.connection.resources.dismissed = old.resources.dismissed;
            self.retire_answers();
        } else {
            self.leave_machine_ui();
        }
        self.reset_connection_interactions(policy);
        self.generation += 1;
    }

    fn reset_connection_interactions(&mut self, policy: Replacement) {
        if let Some(panel) = self.quick.as_mut() {
            panel.forget_move();
        }
        if let Some(phone) = &mut self.phone {
            phone.reconcile(None, None);
            phone.picker = false;
            use crate::desk::phone::navigation::Page;
            // Sessions and Actions belong to the window. The switcher's
            // preview and row IDs belong to the retired connection.
            phone.page = match (policy, phone.page) {
                (Replacement::Machine, _) => None,
                (Replacement::Retry, Some(Page::Switcher)) => Some(Page::Sessions),
                (Replacement::Retry, page) => page,
            };
            phone.switcher = None;
            if policy == Replacement::Machine {
                phone.return_to = None;
                phone.query.clear();
                phone.reveal = None;
                phone.sessions_scroll = Offset::default();
            }
            phone.menu = None;
            phone.release();
        }
        if let Some(native) = &mut self.native {
            native.paste_requested = false;
            native.attach_requested = false;
            // A picker may still be loading, but its numeric pane belongs to
            // the retired runtime. Keep IDs monotonic so late replies stay old.
            native.attaching.clear();
        }
        // The opener's asynchronous error channel belongs to the window.
        let failed = self.pointer.failed.clone();
        self.pointer = super::super::links::Pointer::default();
        self.pointer.failed = failed;
        if matches!(
            self.palette_mode,
            crate::palette::Mode::Paths | crate::palette::Mode::Screens
        ) {
            self.palette_mode = crate::palette::Mode::All;
        }
        // Selected scenes can contain handles from the retired namespace.
        self.playground = None;
        self.galaxy = Galaxy::default();
        self.reef = SceneHost::default();
        self.pitch = SceneHost::default();
        self.kitchen = SceneHost::default();
        self.pitlane = SceneHost::default();
        self.hive = SceneHost::default();
        self.fleet = Fleet::default();
        // Migration panes and outstanding CLI results cannot be inherited by
        // a new runtime namespace. Saved onboarding progress is unaffected.
        self.onboarding = Onboarding::default();
    }

    fn leave_machine_ui(&mut self) {
        self.left_server();
        self.inbox = Inbox::default();
        self.activities = Activities::default();
        self.close_palette();
        self.palette_query.clear();
        self.palette_picked = 0;
        self.palette_mode = crate::palette::Mode::All;
        self.close_settings();
        self.settings_ui = SettingsUi::default();
        self.clear_notices();
    }
}
