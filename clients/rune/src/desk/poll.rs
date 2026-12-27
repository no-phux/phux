//! The window's poll: each runtime drain, in the order its parts depend on.

use std::time::Duration;

use rune::Tx;

use super::{Desk, NoticeKind};

impl Desk {
    /// A wait the view just mounted under Reduce Motion: it is due `wait`
    /// seconds from now, when the poll that finds it so shows it
    /// (`ui::delay::after`).
    pub(crate) fn begin_wait(&mut self, key: String, wait: f64) {
        self.waits.begin(key, self.clock + wait);
    }

    /// Keep on with what a person said. True while any of it waits, since each
    /// step can change what is shown, and when it ends or a notice comes.
    fn tend_dictation(&mut self, tx: &mut Tx) -> bool {
        let copied = self.take_copied_words();
        let is_copied = copied.is_some();
        if let Some(words) = copied {
            tx.copy(words);
            self.say(NoticeKind::Info, "Copied");
        }
        let before = self.words_waiting();
        let waits = self.follow_dictation();
        if waits {
            tx.wake_after(Duration::from_millis(250));
        }
        is_copied || waits || self.words_waiting() != before
    }

    /// How much of what a person said still waits, and the newest notice.
    fn words_waiting(&self) -> (usize, Option<u64>) {
        let waiting = self.phone.as_ref();
        let waiting = waiting.map_or(0, |p| p.dictations.len() + p.agents.len());
        (waiting, self.toasts().front().map(|toast| toast.id))
    }

    /// Drain the runtime once. True when anything on screen may have changed.
    pub fn poll(&mut self, clock: f64, tx: &mut Tx) -> bool {
        self.clock = clock;
        self.follow_font(tx);
        self.machines.tick_glances(clock, tx);
        self.follow_path(tx);
        let updated = self.waits.tend(clock)
            | self.tick_views(tx)
            | self.return_keyboard(tx)
            | self.pump_updates(tx)
            | self.finish_document_images()
            | self.finish_document_viewers(tx)
            | self.pump_machines()
            | self.pump_checklist()
            | self.tick_fleet()
            | self.pump_link()
            | self.pump_links()
            | self.pump_forwards()
            | self.finish_screenshot()
            | self.pump_raw_relaunch()
            | self.pump_settings(tx)
            | self.follow_host_theme()
            | self.pump_onboarding(tx)
            | self.follow_accessibility()
            | self.follow_reader(tx)
            | self.phone_return(tx)
            | self.settle_switcher(tx)
            | self.settle_landings(tx);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let updated = updated | self.pump_plugins(tx);
        let updated = updated | crate::features::before_poll(self) | self.demo_settle();
        // Before the client check: keys waiting on a link that lost its
        // client are refused out loud, not kept.
        let updated = updated | self.tend_waiting(tx);
        #[cfg(feature = "line2")]
        let updated = updated | self.poll_two(tx);
        self.sync_menu();
        // The which-key panel's coming up moves as a notice's going does.
        let mut arrived = self.expire_notice(tx) | self.which_key_due(clock);
        let updated = updated | arrived;
        let Some(client) = self.connection.client.clone() else {
            // Words wait for a computer over protocol 2 too, which has none.
            let updated = updated | self.tend_dictation(tx);
            self.animate_arrivals(arrived, false, tx);
            return updated | self.tend_link(tx);
        };
        let epoch = self.connection.view_epoch;
        let keyboard = self.shown_resource().cloned();
        let observed = self.observe(&client, client.take_activity(), tx);
        let mut changed = updated | observed.changed | self.take_globals(&client);
        let held = self.connection.reveal.is_some();
        if self.follow_reveal() {
            tx.wake_after(Duration::from_millis(250));
        } else {
            changed |= held && self.connection.reveal.is_none();
        }
        changed |= self.tend_dictation(tx);
        let rearrange = updated || observed.rearrange;
        changed |= self.drop_dead_views(&client) | self.tend_popup(&client, tx);
        let opened = self.settle_home(&client) | self.open_wanted(&client);
        changed |= opened;
        let unfocused = self.sync_focus(&client);
        self.title(tx);
        self.handoff();
        if rearrange || opened || self.layout_is_stale() {
            let laid_out = self.refresh_layout(&client);
            changed |= laid_out;
            arrived |= laid_out;
        }
        arrived |= observed.reshaped || self.shown_resource() != keyboard.as_ref();
        self.remember_place(&client);
        self.note_visit(&client);
        self.report_in_view(&client);
        changed |= self.tend_opening(&client, tx);
        self.reveal_active_tab(tx);
        // The replica's news may never come, and a split only waits so long,
        // as does a phone that waits to see whether its session ended.
        if unfocused || self.splits_waiting() || self.phone_session_ending() {
            tx.wake_after(Duration::from_millis(250));
        }
        changed |= self.finish_uploads(&client);
        changed |= self.pump_agent(&client);
        changed |= self.take_paths(&client, tx) | self.take_screens();
        changed |= self.take_changes(&client, tx);
        let alerts = self.sync_alerts();
        self.speak(tx);
        changed |= alerts | self.tick_inbox(tx) | self.tick_held(tx);
        arrived |= alerts;
        self.animate_arrivals(arrived, self.connection.view_epoch != epoch, tx);
        changed |= self.tick_open_url(tx);
        changed |= self.tick_galaxy(tx);
        self.expire_closed_tabs(tx);
        changed |= self.tend_endings(tx);
        // After `open_wanted`, so a pane just shown is followed this poll.
        changed |= crate::features::poll(self, clock, tx);
        self.settle_pointer();
        changed |= self.autoscroll(tx) | self.tick_wheel(tx);
        changed |= self.phone_touch_tick(tx);
        self.keep_find(tx);
        self.keep_copy_mode();
        changed |= self.fit_opened_pane(&client);
        // Also re-snaps cells after a display-scale change.
        self.fit_polled();
        self.wake_fits(tx);
        changed | self.blink(&client, tx) | self.glance_size(&client, tx) | self.tend_link(tx)
    }
}
