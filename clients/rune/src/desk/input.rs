//! What the user does to the shown terminal: keys and shortcuts, paste and
//! copy, history scrolling, and selection.

use phux_client_runtime::ViewId;
use phux_client_runtime::control::{ControlPlane, DeliveryOutcome};
use phux_client_runtime::engine::Scroll;
use phux_client_runtime::publication::GridFrame;
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::{Desk, NoticeKind, Pending};
use crate::keys::{self, Shortcut, Typed};

mod echo;
pub(super) mod focus;
mod list_nav;
mod modal;
mod paste;
mod regions;
pub(super) mod selection;
mod sequence;
mod shortcuts;
mod waiting;
mod window_keys;
pub(super) use list_nav::list_nav;
pub(super) use modal::Modal;
pub(super) use paste::paste_needs_confirmation;
#[cfg(test)]
pub(super) use waiting::tests::{replace, resize};
pub(super) use waiting::{Waiting, redialing};

/// What the window says while keys can't reach the terminal; the next key
/// that does takes it back.
pub(super) const INPUT_PAUSED: &str = "Not connected; input isn't reaching the pane.";
/// What the phone says to keys typed while a switch stands in for the
/// terminal on its way: the one under it is not where they were meant.
pub(crate) const INPUT_OPENING: &str = "Still opening; input isn't reaching a pane yet.";

/// Whether a view's frame shows a highlight.
fn has_selection(frame: &GridFrame) -> bool {
    frame
        .buffer
        .cells
        .iter()
        .any(|cell| cell.flags & phux_client_core::grid::CELL_SELECTED != 0)
}

impl Desk {
    /// Every key nothing else took. True consumes it.
    /// Recheck queued clipboard work against today's foreground owner.
    pub fn key(&mut self, event: &rune::KeyEvent, tx: &mut Tx) -> bool {
        // Opening takes the release, so the window builds the composer now.
        if self.chief_tap(event, tx) {
            return true;
        }
        if let rune::Key::Modifier { modifier, pressed } = event.key {
            self.option_key(modifier, pressed);
            self.modifiers_changed(event.mods.cmd);
            return false;
        }
        phux_perf::echo_hop::record("stdin");
        // Esc takes back an answer still waiting out its hold, wherever it was given.
        if event.key == rune::Key::Escape && self.undo_held_answer() {
            return true;
        }
        if self.pane_number_key(event) {
            return true;
        }
        let chord = keys::event_chord(&event.key, event.mods, tx.key_base(), tx.physical_key());
        let action = chord.and_then(|chord| self.features.keys.action(chord));
        if let Some(modal) = self.modal() {
            self.features.typing.cancel();
            self.modal_key(modal, event, action, tx);
            return true;
        }
        if let Some(taken) = self.sequence_key(event, tx) {
            return taken;
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if let Some((plugin, id)) = chord
            .and_then(|chord| self.features.keys.plugin(chord))
            .cloned()
        {
            if !crate::features::bound(self, &plugin, &id) {
                self.invoke_plugin_key(&plugin, &id);
            }
            return true;
        }
        if let Some(taken) = self.held_control_key(event, action, tx) {
            return taken;
        }
        self.command_or_terminal_key(event, action, tx)
    }

    /// A key while `modal` has the keyboard: never terminal input.
    fn modal_key(
        &mut self,
        modal: Modal,
        event: &rune::KeyEvent,
        action: Option<Shortcut>,
        tx: &mut Tx,
    ) {
        if event.key == rune::Key::Escape && self.dismiss_surface(modal) {
            return;
        }
        if self.modal_content_key(modal, event, action, tx)
            || self.navigation_sheet_key(modal, event)
            || self.modal_field_key(modal, event, action, tx)
        {
            return;
        }
        if let Some(action) = action {
            self.modal_command(modal, action, tx);
        }
    }

    /// What Escape does to a surface that closes on it: the one table for
    /// every route a key takes (no focus, a native field, the key bar).
    pub(in crate::desk) fn dismiss_surface(&mut self, modal: Modal) -> bool {
        match modal {
            Modal::ContextMenu => self.close_menu(),
            Modal::Rename => self.cancel_rename(),
            Modal::News => self.close_news(),
            Modal::Grant => self.close_grant_sheet(),
            Modal::Chief => self.close_chief(),
            Modal::Machines => self.close_machines(),
            Modal::RawRelaunch => self.cancel_raw_relaunch(),
            _ => return false,
        }
        true
    }

    fn modal_content_key(
        &mut self,
        modal: Modal,
        event: &rune::KeyEvent,
        action: Option<Shortcut>,
        tx: &mut Tx,
    ) -> bool {
        match modal {
            Modal::PhoneNavigation => {
                self.phone_navigation_key(event, tx);
            }
            Modal::FeatureSheet => crate::features::sheet_key(self, event, action, tx),
            Modal::Popup if action.is_none() => {
                self.type_key(event, tx);
            }
            Modal::Inbox => return self.inbox_key(event, tx),
            Modal::Onboarding => return self.onboarding_key(event),
            Modal::FeatureField => return crate::features::key(self, event, tx),
            _ => return false,
        }
        true
    }

    fn modal_field_key(
        &mut self,
        modal: Modal,
        event: &rune::KeyEvent,
        action: Option<Shortcut>,
        tx: &mut Tx,
    ) -> bool {
        match modal {
            Modal::Settings if action.is_none() => self.settings_key(event, tx),
            Modal::Confirm => self.confirm_bar_key(event, tx),
            Modal::PhonePicker => {
                self.phone_picker_key(event);
            }
            _ => return false,
        }
        true
    }

    /// A command while `modal` has the keyboard, from a chord or a menu pick.
    /// Whatever the field or sheet doesn't take is a command or nothing, never
    /// terminal input (Ctrl-C must not reach the job from the find field).
    pub(super) fn modal_command(&mut self, modal: Modal, action: Shortcut, tx: &mut Tx) {
        if modal == Modal::FeatureSheet {
            crate::features::sheet_command(self, action, tx);
            return;
        }
        if !modal.allows(action) {
            return;
        }
        if modal == Modal::Settings && action == Shortcut::Find {
            self.focus_settings_search();
            return;
        }
        // Close means what's in front: Settings, never the pane under it.
        if modal == Modal::Settings
            && matches!(action, Shortcut::CloseTerminal | Shortcut::CloseTab)
        {
            self.close_settings();
            tx.blur();
            return;
        }
        if modal == Modal::Palette {
            tx.blur();
        }
        self.shortcut(action, tx);
    }

    /// A key while the confirm bar holds the keyboard: an answer or nothing,
    /// never an edit to the field underneath or terminal input.
    pub(super) fn confirm_bar_key(&mut self, event: &rune::KeyEvent, tx: &mut Tx) {
        if self.retire_unobserved_pending() {
            return;
        }
        if self.clipboard_key(event, tx).is_none()
            && self.open_url_key(event, tx).is_none()
            && self.agent_sign_key(event, tx).is_none()
        {
            self.confirm_key(event);
        }
    }

    /// The confirm bar's keys. True when `event` answered it.
    pub(super) fn confirm_key(&mut self, event: &rune::KeyEvent) -> bool {
        // A link can arrive while the person types, so Return declines it.
        let link = matches!(self.pending, Some(super::Pending::Folder(_)));
        match &event.key {
            rune::Key::Text(text) if link && text.eq_ignore_ascii_case("o") => {
                self.confirm_pending();
            }
            rune::Key::Enter if !link => self.confirm_pending(),
            rune::Key::Enter | rune::Key::Escape => self.pending = None,
            _ => return false,
        }
        true
    }

    /// A key that is terminal input, or `false` when it isn't.
    fn type_key(&mut self, event: &rune::KeyEvent, tx: &Tx) -> bool {
        self.restart_blink();
        let Some(typed) = keys::typed(
            &event.key,
            event.mods,
            tx.key_base(),
            tx.physical_key(),
            self.option_sends_meta(),
        ) else {
            return false;
        };
        self.send_typed(&typed);
        true
    }

    const fn local_echo(&self, terminal: &ResourceId) -> bool {
        self.machines.current.is_none() && self.native.is_none() && terminal.host().is_none()
    }

    fn send_synced(
        control: &mut ControlPlane,
        others: &[ResourceId],
        send: impl Fn(&mut ControlPlane, &ResourceId) -> bool,
    ) {
        for other in others {
            if control.input_ready(other) {
                send(control, other);
            }
        }
    }

    /// Send to the focused pane and its synced peers, or report a refusal.
    /// Only a resize or redial can return a queue. The server's echo
    /// confirms or replaces the predictive text in `guess`.
    #[must_use]
    pub(super) fn send_input(
        &mut self,
        origin: Option<&Waiting>,
        guess: Option<&str>,
        send: impl Fn(&mut ControlPlane, &ResourceId) -> bool,
    ) -> Option<Waiting> {
        self.stop_coast();
        self.leave_copy_mode(false);
        if self.switch_covers() {
            self.say(NoticeKind::Info, INPUT_OPENING);
            return None;
        }
        let (Some(client), Some((terminal, Some(view)))) =
            (self.connection.client.clone(), self.keyboard())
        else {
            return None;
        };
        let terminal = terminal.clone();
        // This computer's server echoes inside a frame (see `echo::passed`).
        let local = self.local_echo(&terminal);
        let guess = echo::passed(
            guess,
            self.predictive_echo,
            local,
            self.native.is_some(),
            || client.with_control(|control| control.round_trip()),
        );
        let others = self.sync_others(&terminal);
        let frame = client.acquire_view(view);
        let behind = frame.as_ref().is_some_and(|f| !f.scrollbar.at_tail());
        let delivered = client.with_control(|control| {
            if !self.input_matches(control, &terminal, origin) {
                client.trace_input(false);
                return Ok(false);
            }
            if !control.input_ready(&terminal) {
                if let Some(wait) = Waiting::admit(control, &terminal, self.clock) {
                    return Err(wait);
                }
                client.trace_input(false);
                return Ok(false);
            }
            if behind {
                let _ = control.scroll_view(view, Scroll::Bottom);
            }
            let delivered = send(control, &terminal);
            client.trace_input(delivered);
            if let Some(text) = guess.filter(|_| delivered) {
                let _ = control.predict_view_text(view, text);
            }
            Self::send_synced(control, &others, send);
            Ok(delivered)
        });
        match delivered {
            Err(wait) => return Some(wait),
            Ok(false) => self.refuse_waiting(),
            Ok(true) => self.input_sent(&client, view, frame.as_ref(), local),
        }
        None
    }

    fn input_sent(
        &mut self,
        client: &phux_client_runtime::Client,
        view: ViewId,
        frame: Option<&std::sync::Arc<GridFrame>>,
        local: bool,
    ) {
        phux_perf::echo_hop::record("send");
        crate::perf::launch::key_sent();
        // A remote server would stall every key for nothing.
        if let Some(before) = frame.filter(|_| local) {
            echo::await_echo(client, view, before);
        }
        self.nudge_typing(client);
        self.reclaim_fits();
        self.dismiss_notices(|n| n.text == INPUT_PAUSED);
        if frame.is_some_and(|f| has_selection(f))
            && let Some(engine) = client.engine()
        {
            let _ = engine.clear_view_selection(view);
        }
    }

    /// Rune falls back to the app for IME when the focused control is not a
    /// text field. That doesn't make the terminal the keyboard owner.
    pub(crate) fn runtime_ime(&mut self, event: &rune::Ime, tx: &Tx) -> bool {
        if self.focus_takes_ime(tx) {
            self.connection.preedit = None;
            return false;
        }
        self.ime(event)
    }

    /// What the input method composed: dead keys, CJK, the emoji picker.
    /// Plain characters arrive as keys instead. While something else has the
    /// keyboard none of it is the terminal's.
    pub fn ime(&mut self, event: &rune::Ime) -> bool {
        if self.modal().is_some()
            || self.active_composer().is_some()
            || self
                .connection
                .shown
                .as_ref()
                .is_none_or(|s| s.view.is_none())
        {
            self.connection.preedit = None;
            return false;
        }
        match event {
            rune::Ime::Preedit(text, ..) => {
                self.connection.preedit = Some(text.clone()).filter(|t| !t.is_empty());
            }
            rune::Ime::Commit(text) => {
                self.connection.preedit = None;
                self.restart_blink();
                // Composed text follows the rule typed keys do: it waits
                // for the pane a switch lands on, or a resize's replacement.
                self.send_typed(&Typed::Text(text.clone()));
            }
            // Select reconverts editable text, not server-owned terminal
            // output. Enabled/Disabled aren't terminal input either.
            _ => return false,
        }
        true
    }

    fn scroll(&mut self, scroll: Scroll) {
        let (Some(client), Some(shown)) = (&self.connection.client, &self.connection.shown) else {
            return;
        };
        let Some(view) = shown.view else { return };
        let _ = client.with_control(|control| control.scroll_view(view, scroll));
        self.generation += 1;
    }

    /// Scroll the focused pane by `halves` half pages; a page is its height
    /// less a row, as copy mode pages.
    pub(super) fn scroll_page(&mut self, halves: i64) {
        self.scroll(Scroll::Delta(self.page_rows(halves)));
    }

    /// The rows `halves` half pages scroll the focused pane, negative
    /// toward older rows.
    pub(super) fn page_rows(&self, halves: i64) -> i64 {
        let view = self.connection.shown.as_ref().and_then(|s| s.view);
        let rows = view
            .and_then(|view| self.connection.client.as_ref()?.acquire_view(view))
            .map_or(1, |frame| frame.rows);
        let page = i64::from(rows.saturating_sub(1).max(1));
        let rows = if halves.abs() == 2 {
            page
        } else {
            (page / 2).max(1)
        };
        rows * halves.signum()
    }

    /// Back to the live tail of a pane scrolled into history.
    pub fn follow_live(&mut self, terminal: &ResourceId) {
        let (Some(client), Some(view)) = (self.connection.client.clone(), self.view_of(terminal))
        else {
            return;
        };
        let _ = client.with_control(|control| control.scroll_view(view, Scroll::Bottom));
        self.generation += 1;
    }

    /// The view showing `terminal`, focused or not.
    pub fn view_of(&self, terminal: &ResourceId) -> Option<ViewId> {
        match &self.connection.shown {
            Some(shown) if &shown.resource == terminal => shown.view,
            _ => (self.connection.others.get(terminal).copied().flatten())
                .or_else(|| self.connection.popup.view_of(terminal)),
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod runtime;
