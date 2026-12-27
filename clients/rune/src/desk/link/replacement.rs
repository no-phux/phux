//! Replace a runtime namespace, not the window that happens to display it.
use super::Desk;
use crate::activity::Activities;
use crate::desk::fleet::Fleet;
use crate::desk::galaxy::Galaxy;
use crate::desk::inbox::Inbox;
use crate::desk::onboarding::Onboarding;
use crate::desk::phone::navigation::Offset;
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
        let pane = self.shown_pane_key();
        #[cfg(feature = "line2")]
        if policy == Replacement::Machine {
            self.leave_two();
        }
        // The picture stays on screen until the new connection's own lands.
        let held = self.hold_picture(policy == Replacement::Machine);
        // Releases must target the old views/client, never their replacements.
        self.phone_interrupted();
        self.release_capture();
        self.end_drag();
        self.cancel_quick_move("the main window's connection was replaced");
        self.release_connection_views();
        self.retire_session_creation();
        // While the old client can still be asked: the new one cannot end
        // a session it has not heard of.
        self.drop_bare();
        let next = self.connection.successor();
        let mut old = std::mem::replace(&mut self.connection, next);
        self.link.stage.held = held;
        // Panes on their way to a first frame are the new connection's.
        self.link.stage.panes = super::PaneFades::default();
        old.resources.carry_images(&mut self.connection.resources);
        if policy == Replacement::Retry {
            self.connection.resources.returning = returning;
            self.connection.resources.returning_pane = pane.or(old.resources.returning_pane);
            self.connection.resources.dismissed = old.resources.dismissed;
            self.retire_answers();
        } else {
            self.leave_machine_ui();
        }
        self.reset_connection_interactions(policy);
        crate::features::before_poll(self);
        self.generation += 1;
    }

    /// A window that has heard this server before: no first-run tour.
    #[cfg(test)]
    pub(crate) const fn heard_before(&mut self) {
        self.link.heard = true;
    }

    /// A client dialed as `connect` dials one, its theme installed: the
    /// motion gate's server is a fixture it attaches itself.
    #[cfg(test)]
    pub(crate) fn attach_undialed(&mut self, client: std::sync::Arc<phux_client_runtime::Client>) {
        self.connection.client = Some(client);
        self.apply_theme();
    }

    /// Retry as the banner's Retry does on an ended client, onto `client`.
    #[cfg(test)]
    pub(crate) fn retry_undialed(&mut self, client: std::sync::Arc<phux_client_runtime::Client>) {
        self.renew();
        self.attach_undialed(client);
    }

    /// Move to `machine` as the machines sheet does, onto `client`.
    #[cfg(test)]
    pub(crate) fn switch_undialed(
        &mut self,
        machine: &str,
        client: std::sync::Arc<phux_client_runtime::Client>,
    ) {
        self.replace_connection(Replacement::Machine);
        self.machines.current = Some(machine.to_owned());
        self.attach_undialed(client);
    }

    fn reset_connection_interactions(&mut self, policy: Replacement) {
        use crate::desk::phone::navigation::Page;
        if let Some(panel) = self.quick.as_mut() {
            panel.forget_move();
        }
        if let Some(phone) = &mut self.phone {
            phone.reconcile(None, None);
            phone.picker = false;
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
            crate::palette::Mode::Paths
                | crate::palette::Mode::Tabs
                | crate::palette::Mode::Screens
                | crate::palette::Mode::SplitHosts
        ) {
            self.palette_mode = crate::palette::Mode::All;
        }
        // A picked star can be a handle from the retired namespace.
        self.galaxy = Galaxy::default();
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
