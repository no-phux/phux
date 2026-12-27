//! Words for the user: what kind of thing a notice says, how long it
//! stays, and the word a tip offers to press.
//!
//! Notices are toasts in a kit [`ToastStack`]: the newest in front, older
//! ones peeking behind it, and timers that pause while the pointer holds
//! the stack open or the phone app is away. The stack lives here; the
//! toast region draws [`Desk::toasts`] and steps it with
//! [`Desk::toast_input`]. `Desk::notice` mirrors the front toast for the
//! readers that show one line (the inbox footer).

use std::time::Duration;

use phux_client_core::note::{Note, NoteLevel};
use phux_protocol::ids::ResourceId;
use rune::Tx;
use rune::machine::Effects;
use rune_kit::toast_stack::{
    ToastEffect, ToastEntry, ToastEvent, ToastPage, ToastStack, ToastStackState, ToastTimer,
};

use super::Desk;

mod voice;
use crate::alerts::{Alert, Target};

/// Set once the "New here?" tip has been shown, or onboarding taught its keys.
pub(super) const TOUR_OFFERED: &str = "tour_offered";

/// What kind of thing a notice says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Error,
    /// Something worth knowing, with a way to act on it; stays until read.
    Tip,
}

impl NoticeKind {
    /// Seconds on screen; a failure stays long enough to be read twice.
    pub(super) const fn lasts(self) -> f64 {
        match self {
            Self::Info => 6.0,
            Self::Error => 12.0,
            Self::Tip => 30.0,
        }
    }
}

/// What an action that needs the connection says without one.
pub(crate) const NOT_CONNECTED: &str = "Not connected to phux. Reconnect, then try again.";

/// A word to press on a tip, and what pressing it does.
pub(crate) type Offer = (&'static str, fn(&mut Desk));

/// Words for the user, in a toast and the inbox's footer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    pub text: String,
    /// A word to press and what it does; the toast shows it as a button.
    pub action: Option<Offer>,
    /// The command a chord also reaches the action by: the button shows
    /// that chord, as the window's keymap has it.
    pub chord: Option<crate::keys::Shortcut>,
    /// What the notice is about, whoever posted it: its Show goes there.
    pub target: Option<Target>,
}

/// What the toast region tells the stack. The stack reads the window's
/// clock itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastInput {
    /// The pointer came onto the stack or moved over it: it expands.
    PointerOver,
    /// The pointer left the stack: it collapses, unless a click pinned it.
    PointerLeft,
    /// A click on a toast: pins the stack open, or lets a pinned one go.
    Pin,
}

impl ToastInput {
    const fn event(self, now: f64, pinned: bool) -> Option<ToastEvent<Notice>> {
        match self {
            Self::PointerOver => Some(ToastEvent::PointerOver { now }),
            Self::PointerLeft if pinned => None,
            Self::PointerLeft => Some(ToastEvent::PointerLeft { now }),
            // Pinning opens it as its hotkey would; letting go closes it
            // even under the pointer, which opens it again on its way back.
            Self::Pin if pinned => Some(ToastEvent::Escape { now }),
            Self::Pin => Some(ToastEvent::Hotkey { now }),
        }
    }
}

/// The window's toasts: the kit stack.
#[derive(Debug, Default)]
pub struct Toasts {
    stack: ToastStack<Notice>,
    /// The toast whose offer is running, while it runs.
    taking: Option<u64>,
    /// What that toast was about: the toast itself is already gone.
    taken: Option<Target>,
    /// A click holds the stack open after the pointer leaves.
    pinned: bool,
}

impl Toasts {
    /// Oldest first; the last is in front.
    pub fn entries(&self) -> &[ToastEntry<Notice>] {
        self.stack.entries()
    }

    /// Collapsed, expanded, or held by a press.
    pub fn state(&self) -> ToastStackState {
        self.stack.stack()
    }

    /// Every toast lays out at its own height.
    pub fn expanded(&self) -> bool {
        self.state().expanded()
    }

    /// A click holds the stack open.
    pub const fn pinned(&self) -> bool {
        self.pinned
    }

    /// The toast in front.
    pub fn front(&self) -> Option<&ToastEntry<Notice>> {
        self.stack.front()
    }

    /// The app-clock time the next timer comes due.
    pub fn next_due(&self) -> Option<f64> {
        self.stack.next_due()
    }

    pub fn is_empty(&self) -> bool {
        self.entries().is_empty()
    }

    fn ids(&self, pick: impl Fn(&Notice) -> bool) -> Vec<u64> {
        let picked = self.entries().iter().filter(|e| pick(&e.options));
        picked.map(|e| e.id).collect()
    }
}

/// The key two copies of one notice share, so a repeat pulses in place.
fn key_of(notice: &Notice) -> String {
    format!("{:?}:{}", notice.kind, notice.text)
}

impl Desk {
    /// Put a line in front of the user.
    pub fn say(&mut self, kind: NoticeKind, text: impl Into<String>) {
        self.post(kind, text.into(), None, None);
    }

    /// A line about `target` (a pane, the inbox), with Show to go there.
    /// Without a target it is a plain line.
    pub(crate) fn say_about(
        &mut self,
        kind: NoticeKind,
        text: impl Into<String>,
        target: Option<Target>,
    ) {
        let offer = target
            .is_some()
            .then_some(("Show", Self::show_noticed as fn(&mut Self)));
        let secs = kind.lasts();
        self.post_target(secs, kind, text.into(), offer, None, target);
    }

    /// Show's press: go where the toast pointed.
    fn show_noticed(&mut self) {
        match self.toasts.taken.take() {
            Some(Target::Terminal { id, session }) => self.show(&id, &session),
            Some(Target::Inbox) if !self.inbox.open => self.toggle_inbox(),
            Some(Target::Inbox) | None => {}
        }
    }

    /// Where a pane's notice points, while the server lists the pane.
    pub(crate) fn pane_target(&self, terminal: &ResourceId) -> Option<Target> {
        let pane = self.connection.topology.as_ref()?.pane(terminal)?;
        Some(Target::Terminal {
            id: terminal.clone(),
            session: pane.session_name.clone(),
        })
    }

    /// A tip with a way to act on it: `label` is the button, `action` what
    /// pressing it does. Pressing dismisses the tip.
    pub fn offer(&mut self, text: impl Into<String>, label: &'static str, action: fn(&mut Self)) {
        self.post(NoticeKind::Tip, text.into(), Some((label, action)), None);
    }

    /// A failure with the one thing to do about it: `label` is the button,
    /// `action` what pressing it does.
    pub(crate) fn fail(
        &mut self,
        text: impl Into<String>,
        label: &'static str,
        action: fn(&mut Self),
    ) {
        self.post(NoticeKind::Error, text.into(), Some((label, action)), None);
    }

    /// [`Self::fail`] that stays until its button is pressed or it is put
    /// away. The toast's number.
    pub(crate) fn fail_until_taken(
        &mut self,
        text: &str,
        label: &'static str,
        action: fn(&mut Self),
    ) -> Option<u64> {
        const LONG: f64 = 24.0 * 60.0 * 60.0;
        let offer = Some((label, action));
        self.post_for(LONG, NoticeKind::Error, text.to_owned(), offer, None);
        self.toast_saying(text)
    }

    /// Something needed the connection, and there isn't one.
    pub(crate) fn say_not_connected(&mut self) {
        self.fail(NOT_CONNECTED, "Retry", Self::reconnect);
    }

    /// [`Self::offer`] for `secs`: an undo, gone with its time limit. A
    /// `chord` whose command also runs the action shows on its button, so
    /// the toast teaches it.
    pub(crate) fn offer_for(
        &mut self,
        secs: f64,
        text: impl Into<String>,
        label: &'static str,
        action: fn(&mut Self),
        chord: Option<crate::keys::Shortcut>,
    ) {
        let offer = Some((label, action));
        self.post_for(secs, NoticeKind::Tip, text.into(), offer, chord);
    }

    /// The window's toasts, for the toast region.
    pub const fn toasts(&self) -> &Toasts {
        &self.toasts
    }

    /// The toast region heard the pointer.
    pub fn toast_input(&mut self, input: ToastInput, tx: &mut Tx) {
        let Some(event) = input.event(self.clock, self.toasts.pinned) else {
            return;
        };
        if input == ToastInput::Pin {
            self.toasts.pinned = !self.toasts.pinned;
        }
        let effects = self.toasts.stack.step(event);
        self.toast_effects(effects, Some(tx));
    }

    /// Hold a phone notice for a contact without claiming its scroll or tap.
    pub(crate) fn press_toast(&mut self, tx: &mut Tx) {
        // This native event can land between frames, after the last poll.
        self.clock = self.clock.max(tx.clock());
        let effects = self
            .toasts
            .stack
            .step(ToastEvent::Pressed { now: self.clock });
        self.toast_effects(effects, Some(tx));
    }

    /// Touch has no hover after lift or cancellation. Resume the remaining
    /// time unless the reader explicitly pinned the notice open.
    pub(crate) fn release_toast(&mut self, tx: &mut Tx) {
        self.clock = self.clock.max(tx.clock());
        let now = self.clock;
        let input = if self.toasts.pinned {
            ToastInput::PointerOver
        } else {
            ToastInput::PointerLeft
        };
        self.toast_input(input, tx);
        let effects = self.toasts.stack.step(ToastEvent::Released { now });
        self.toast_effects(effects, Some(tx));
    }

    /// A click on a toast: pins the stack open, or lets a pinned one go.
    /// A press handler has no `Tx`, so a wake has the next poll set the
    /// timers that letting go resumes.
    pub fn pin_toasts(&mut self) {
        self.toast_input(ToastInput::Pin, &mut Tx::default());
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    /// Toast `id`'s offer: the toast goes, then its action runs.
    pub fn take_offer_of(&mut self, id: u64) {
        let Some(notice) = (self.toasts.entries().iter())
            .find(|e| e.id == id)
            .map(|e| e.options.clone())
        else {
            return;
        };
        self.dismiss_toast(id);
        if let Some((_, action)) = notice.action {
            self.toasts.taking = Some(id);
            self.toasts.taken = notice.target;
            action(self);
            self.toasts.taking = None;
            self.toasts.taken = None;
        }
    }

    /// The toast whose offer is running: an action that acts on what its
    /// own tip named looks it up by this.
    pub(super) const fn offer_taken(&self) -> Option<u64> {
        self.toasts.taking
    }

    /// The toast saying `text` now, if one does.
    pub(super) fn toast_saying(&self, text: &str) -> Option<u64> {
        (self.toasts.entries().iter())
            .find(|entry| entry.options.text == text)
            .map(|entry| entry.id)
    }

    /// Once per install, on the first connection: point a newcomer at the
    /// keys worth learning first. The palette lists them; `Keyboard
    /// Shortcuts: Essentials` reopens the list any time.
    pub(crate) fn offer_tour(&mut self) {
        // The tour teaches chords; a phone has the accessory bar instead.
        if self.phone.is_some() || self.prefs.get::<bool>(TOUR_OFFERED).unwrap_or(false) {
            return;
        }
        let _ = self.prefs.set(TOUR_OFFERED, &true);
        self.offer(
            "New here? A few keys do most of the work.",
            "Show me",
            Self::show_essentials,
        );
    }

    fn post(
        &mut self,
        kind: NoticeKind,
        text: String,
        action: Option<Offer>,
        chord: Option<crate::keys::Shortcut>,
    ) {
        self.post_for(kind.lasts(), kind, text, action, chord);
    }

    fn post_for(
        &mut self,
        secs: f64,
        kind: NoticeKind,
        text: String,
        action: Option<Offer>,
        chord: Option<crate::keys::Shortcut>,
    ) {
        self.post_target(secs, kind, text, action, chord, None);
    }

    fn post_target(
        &mut self,
        secs: f64,
        kind: NoticeKind,
        text: String,
        action: Option<Offer>,
        chord: Option<crate::keys::Shortcut>,
        target: Option<Target>,
    ) {
        let options = Notice {
            kind,
            text,
            action,
            chord,
            target,
        };
        let effects = self.toasts.stack.step(ToastEvent::Shown {
            key: key_of(&options),
            options,
            secs: Some(secs),
            now: self.clock,
        });
        self.toast_effects(effects, None);
        // This may come after the frame's `expire_notice`, in a handler or
        // later in `poll`: another poll sets its timer.
        if let Some(waker) = &self.waker {
            waker();
        }
    }

    /// A program posted a note for its pane (`phux notify`, OSC 9 or 777): a
    /// toast, and a system notification when an alerting note's pane is out
    /// of sight.
    pub(super) fn note_posted(&mut self, terminal: &ResourceId, note: &Note) -> bool {
        // The main window speaks for both; the quick terminal would repeat it.
        if self.quick.is_some() || self.recently_closed(terminal) {
            return false;
        }
        let pane = self
            .connection
            .topology
            .as_ref()
            .and_then(|t| t.pane(terminal));
        let who = pane.map_or_else(|| self.unnamed_pane(terminal), crate::palette::pane_label);
        let session = pane.map_or_default(|p| p.session_name.clone());
        let text = note.body.as_ref().map_or_else(
            || format!("{who}: {}", note.title),
            |body| format!("{who}: {} — {body}", note.title),
        );
        let kind = match note.level {
            NoteLevel::Error => NoticeKind::Error,
            NoteLevel::Warn | NoteLevel::Info => NoticeKind::Info,
        };
        // Show only reaches a pane out of sight; one in view is already shown.
        let target = (!self.visible_panes().contains(terminal))
            .then(|| self.pane_target(terminal))
            .flatten();
        self.say_about(kind, text, target);
        if self.posts_note(terminal, note) {
            self.inbox.alerts.post_now(&Alert {
                // One per pane, so a newer note replaces the last.
                id: format!("{terminal}:note"),
                title: format!("{who}: {}", note.title),
                body: note.body.clone().unwrap_or_default(),
                target: Target::Terminal {
                    id: terminal.clone(),
                    session,
                },
                status: None,
                actions: crate::alerts::Actions::None,
                urgent: note.level == NoteLevel::Error,
            });
        }
        true
    }

    /// Whether `note` for `terminal` is also a system notification: a
    /// `warn`, `error` or program-notification one whose pane is out of sight,
    /// posted by the main window alone. Another window on the same server
    /// toasts it but would post it twice, and its click would reach only
    /// the main window, which doesn't know the id.
    fn posts_note(&self, terminal: &ResourceId, note: &Note) -> bool {
        if self.recently_closed(terminal) {
            return false;
        }
        if !self.posts_alerts()
            || !note.alerts()
            || !self.settings.notifications
            || !self.pane_alerts(terminal)
        {
            return false;
        }
        self.settings.alert_focused || !self.visible_panes().contains(terminal)
    }

    /// The front toast goes; the one behind it comes forward.
    pub fn dismiss_notice(&mut self) {
        if let Some(id) = self.toasts.front().map(|e| e.id) {
            self.dismiss_toast(id);
        }
    }

    /// Toast `id` goes (its close button).
    pub fn dismiss_toast(&mut self, id: u64) {
        let now = self.clock;
        let effects = (self.toasts.stack).step(ToastEvent::Dismissed { id: Some(id), now });
        self.toast_effects(effects, None);
    }

    /// Every toast goes.
    pub fn clear_notices(&mut self) {
        let now = self.clock;
        let effects = self
            .toasts
            .stack
            .step(ToastEvent::Dismissed { id: None, now });
        self.toast_effects(effects, None);
    }

    /// Every toast that `pick` names goes. True when one did.
    pub(in crate::desk) fn dismiss_notices(&mut self, pick: impl Fn(&Notice) -> bool) -> bool {
        let ids = self.toasts.ids(pick);
        for id in &ids {
            self.dismiss_toast(*id);
        }
        !ids.is_empty()
    }

    /// The window shows or is away (a phone app in the background): no
    /// toast's time runs while it is away.
    pub(super) fn toasts_shown(&mut self, shown: bool) {
        let page = if shown {
            ToastPage::Shown
        } else {
            ToastPage::Hidden
        };
        let now = self.clock;
        let effects = self.toasts.stack.step(ToastEvent::Page { page, now });
        self.toast_effects(effects, None);
    }

    /// Take down the toasts whose time is up, and wake for the next one.
    /// "Uploading" stays for as long as that's true.
    pub(crate) fn expire_notice(&mut self, tx: &mut Tx) -> bool {
        let released = self.hold_for_uploads();
        let now = self.clock;
        let effects = self.toasts.stack.step(ToastEvent::Tick { now });
        self.toast_effects(effects, Some(tx)) | released
    }

    /// An info toast whose time is up waits, untimed, while an upload is on
    /// its way, and goes once none is. True when one went.
    fn hold_for_uploads(&mut self) -> bool {
        let uploading = !self.connection.uploads.is_empty();
        let now = self.clock;
        for entry in self.toasts.stack.entries_mut() {
            let due = matches!(entry.timer, ToastTimer::Running { due } if now + 1e-3 >= due);
            if uploading && due && entry.options.kind == NoticeKind::Info {
                entry.timer = ToastTimer::Forever;
            }
        }
        !uploading && self.release_held()
    }

    /// Info toasts are always timed, so an untimed one is one an upload
    /// held: it goes.
    fn release_held(&mut self) -> bool {
        let held = |e: &&ToastEntry<Notice>| {
            e.options.kind == NoticeKind::Info && e.timer == ToastTimer::Forever
        };
        let ids: Vec<u64> = self
            .toasts
            .entries()
            .iter()
            .filter(held)
            .map(|e| e.id)
            .collect();
        for id in &ids {
            self.dismiss_toast(*id);
        }
        !ids.is_empty()
    }

    /// What a step asks for: a wake for the next timer (a repeat's pulse
    /// is not drawn).
    /// True when a toast closed on its own.
    fn toast_effects(&mut self, effects: Effects<ToastEffect>, mut tx: Option<&mut Tx>) -> bool {
        let mut closed = false;
        for effect in effects {
            match effect {
                ToastEffect::Pulse(_) => {}
                ToastEffect::Closed(_) => closed = true,
                ToastEffect::WakeAt(due) => {
                    if let Some(tx) = tx.as_deref_mut() {
                        tx.wake_after(Duration::from_secs_f64((due - self.clock).max(0.0)));
                    }
                }
            }
        }
        self.notice = self.toasts.front().map(|e| e.options.clone());
        // Dismissing the last notice while a finger holds it leaves the
        // stack Held until lift; the pin must not carry to the next notice.
        if self.toasts.is_empty() || !self.toasts.expanded() {
            self.toasts.pinned = false;
        }
        closed
    }
}

#[cfg(test)]
mod tests;
