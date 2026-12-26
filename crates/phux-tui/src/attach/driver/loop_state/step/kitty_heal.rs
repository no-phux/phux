//! Heal kitty images the outer terminal may have dropped (see
//! `attach::kitty_heal`), on the loop's housekeeping timer it shares with
//! agent notifications and on outer focus-in.

use std::time::Instant;

use super::super::{RepaintLevel, SidebarReservation};

impl super::super::SessionLoop {
    /// The earlier of the next agent notification and the next kitty heal.
    pub(in crate::attach::driver::loop_state) fn housekeeping_deadline(
        &self,
    ) -> Option<tokio::time::Instant> {
        let heal = self.mirror.kitty_heal.deadline(&self.mirror.panes);
        [
            self.notifier.deadline(),
            self.mirror.kept_typing.deadline(),
            heal.map(tokio::time::Instant::from_std),
            self.open_urls
                .borrow()
                .deadline()
                .map(tokio::time::Instant::from_std),
            self.clipboard_reads
                .borrow()
                .deadline()
                .map(tokio::time::Instant::from_std),
            self.lua.asking_until.map(tokio::time::Instant::from_std),
            self.settings
                .theme_watch
                .deadline()
                .map(tokio::time::Instant::from_std),
            self.lua
                .focus
                .as_ref()
                .map(|f| tokio::time::Instant::from_std(f.until)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Run whichever of the notifier, the kitty heal and an unanswered link
    /// came due.
    pub(in crate::attach::driver::loop_state) fn on_housekeeping_due<
        W: crate::attach::RenderSink,
    >(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        self.on_notify_due(out);
        // A saved edit to the selected theme file applies at once.
        if self.settings.theme_watch.changed(Instant::now()) {
            self.reload_config(out, sidebar);
        }
        self.heal_kitty_images(out, sidebar, Instant::now(), false);
        if self
            .lua
            .asking_until
            .is_some_and(|until| until <= Instant::now())
        {
            self.lua.asking_until = None;
        }
        if self.overlays.dismiss_expired() {
            self.repaint_view(out, sidebar, RepaintLevel::Full);
            self.paint_overlay(out, sidebar);
        }
    }

    /// The outer terminal reported its focus; regaining it heals images that
    /// may have gone while it was elsewhere.
    pub(in crate::attach::driver::loop_state) fn on_host_focus<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        focused: bool,
    ) {
        self.mirror.kitty_heal.note_focus(focused);
        if focused {
            self.heal_kitty_images(out, sidebar, Instant::now(), true);
        }
    }

    /// Mark the images due a heal at `now` for re-sending and repaint the
    /// visible panes' rows in place; deferred under an overlay or held switch.
    pub(in crate::attach::driver::loop_state) fn heal_kitty_images<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
        now: Instant,
        on_focus: bool,
    ) {
        if self.overlays.is_active() || self.paint_held() {
            self.mirror.kitty_heal.defer(now);
            return;
        }
        let mirror = &mut self.mirror;
        let healed = if on_focus {
            mirror.kitty_heal.heal_on_focus(&mut mirror.panes, now)
        } else {
            mirror.kitty_heal.heal_due(&mut mirror.panes, now)
        };
        if healed {
            self.repaint_view(out, sidebar, RepaintLevel::Rows);
        }
    }
}
