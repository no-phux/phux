//! Writing to an OpenCode session from its pane: session-view's composer
//! (send, Stop) and its permission and question docks, answered through
//! OpenCode's own API on the connection the pane follows.
//!
//! Only a pane that holds its session's endpoint writes (`Live::writer`):
//! the phux server hands one out only to a caller with input on the
//! session's terminal and on the server, which may type into the agent
//! already. A view-only window never gets one, so it never draws a
//! composer or a dock.
//!
//! A permission is approved only by a press or by ⌘↩ (Ctrl+Return off
//! macOS), never by a plain Return, Space or a held key, as phux's own
//! held actions are decided (`desk::inbox`). Deny takes any of them.
//!
//! A session phux's ACP host runs asks its permissions over ACP while its
//! turn is live, and the host waits on that answer. Those show as phux's
//! own question (the Inbox's, drawn in the dock's place), so the decision
//! goes over ACP and both sides close it; OpenCode's copy of the request
//! stays out of the dock (`acp_holds`). A question OpenCode asks (its
//! question tool's form) only ever shows here: phux's ACP host takes none.
//!
//! The composer also carries the session's agent and model, picked with
//! session-view's own pickers (`pick`), and files (`attach`).

use std::collections::{HashMap, HashSet};

use opencode_kit::client::Write;
use opencode_kit::model::{Attachment, Pending};
use opencode_pickers::PickerHost as _;
use phux_protocol::ids::ResourceId;
use rune::{El, Key, KeyEvent, TextEdit, Tx};
use session_view::composer::ComposerState;
use session_view::dock::{self, DockHost, permission};

use super::live::ReceiptLane;
use crate::desk::Desk;

pub(super) mod attach;
mod hear;
mod host;
pub(super) mod pick;
pub(super) mod slash;

/// How a session's last prompt stands until it lands in the timeline.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Outgoing {
    /// Handed to OpenCode, not yet taken: its words and files come back to
    /// the composer if OpenCode turns it away.
    Sending {
        id: String,
        lane: ReceiptLane,
        text: String,
        files: Vec<Attachment>,
        busy: bool,
    },
    /// Taken, and waiting for the turn that is running to end.
    Queued { id: String },
    /// Not taken, and why, in the pane's words.
    Failed { why: String },
}

/// The window's writing state for OpenCode sessions, by OpenCode's id.
#[derive(Default)]
pub(super) struct Compose {
    /// Each session's unsent prompt.
    drafts: HashMap<String, TextEdit>,
    /// What the composer edits while no session is in front.
    spare: TextEdit,
    /// Each session's last prompt, until it lands.
    pub(super) outgoing: HashMap<String, Outgoing>,
    /// Open permissions and questions, as the servers told of them.
    pub(super) pending: Vec<Pending>,
    /// A reopened request gets a new identity even on the same server.
    request_generations: HashMap<String, u64>,
    next_request_generation: u64,
    /// Opaque context for upstream's bound dock callbacks. No endpoint data.
    dock_context: String,
    /// Each session OpenCode named, and its parent: a subagent's request
    /// shows on its root's pane.
    pub(super) parents: HashMap<String, Option<String>>,
    /// session-view's dock: the question's place and the permission queue.
    pub(super) dock: dock::Dock,
    /// Requests whose answer is on its way; their buttons are off.
    replying: HashMap<String, ReceiptLane>,
    /// Sessions a Stop went to, until OpenCode says how it went.
    stopping: HashMap<String, ReceiptLane>,
    /// The dock face last drawn, so a new one takes the keyboard.
    shown: Option<String>,
    /// Why an answer, a Stop or a file didn't go, by session.
    pub(super) note: HashMap<String, String>,
    /// Muted status feedback for slash commands and config reloads, by session.
    pub(super) status: HashMap<String, String>,
    /// In-flight server `/command` executions, keyed by client-minted request id.
    pub(super) running_commands: HashMap<String, slash::RunningCommand>,
    /// Inline `/` slash command popover state.
    pub(super) slash: slash::Slash,
    /// The agent and model pickers and what they list.
    pub(super) picks: pick::Picks,
    /// Each session's files for its next prompt (session-view's own
    /// keeping: only its `files` are used).
    pub(super) attached: ComposerState,
    /// Files read off the window's thread, as they land.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    reads: attach::Reads,
    /// Files are being dragged over the pane that writes.
    pub(super) drop_over: bool,
    /// Sessions whose last prompt may or may not have reached OpenCode: the
    /// connection ended before it confirmed the attempt. Nothing is
    /// replayed on its own.
    unconfirmed: HashSet<String>,
}

/// What a pane says about a prompt whose delivery the lost connection never
/// confirmed.
pub(super) const UNCONFIRMED: &str =
    "Delivery unconfirmed. Check the timeline before sending again.";

impl std::fmt::Debug for Compose {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compose")
            // Prompts and drafts are the person's words: never in a log.
            .field("outgoing", &self.outgoing.len())
            .field("pending", &self.pending.len())
            .field("replying", &self.replying)
            .field("picks", &self.picks)
            .field("attached", &self.attached.files.len())
            .finish_non_exhaustive()
    }
}

impl Compose {
    pub(super) fn sending(&self, session: &str) -> bool {
        matches!(self.outgoing.get(session), Some(Outgoing::Sending { .. }))
    }

    pub(super) fn request_generation(&self, id: &str) -> u64 {
        self.request_generations.get(id).copied().unwrap_or(0)
    }

    /// Cancel preedit (and optionally blur) on `session`'s draft directly,
    /// without allocating a draft entry or touching any other session.
    pub(super) fn clear_draft_input(&mut self, session: &str, blur: bool) -> bool {
        let Some(edit) = self.drafts.get_mut(session) else {
            return false;
        };
        if !(edit.is_composing() || blur && edit.focused) {
            return false;
        }
        edit.cancel_composition();
        if blur {
            edit.focused = false;
        }
        true
    }

    /// Whether any retained prompt draft (or spare) other than `keep_session`
    /// currently holds focus or transient preedit.
    pub(super) fn has_unmounted_draft_input(&self, keep_session: Option<&str>) -> bool {
        self.spare.focused
            || self.spare.is_composing()
            || self.drafts.iter().any(|(session, edit)| {
                keep_session != Some(session.as_str()) && (edit.focused || edit.is_composing())
            })
    }

    /// Blur and cancel preedit on every retained prompt draft (and spare)
    /// except `keep_session`, preserving committed draft text.
    pub(super) fn retire_draft_inputs(&mut self, keep_session: Option<&str>) -> bool {
        let mut retired = false;
        for (session, edit) in &mut self.drafts {
            if keep_session != Some(session.as_str()) && (edit.focused || edit.is_composing()) {
                edit.focused = false;
                edit.cancel_composition();
                retired = true;
            }
        }
        if self.spare.focused || self.spare.is_composing() {
            self.spare.focused = false;
            self.spare.cancel_composition();
            retired = true;
        }
        retired
    }

    /// Whether `session`'s last attempt may or may not have reached OpenCode.
    pub(super) fn unconfirmed(&self, session: &str) -> bool {
        self.unconfirmed.contains(session)
    }

    pub(super) fn has_connection_state(&self) -> bool {
        !self.outgoing.is_empty()
            || !self.running_commands.is_empty()
            || !self.pending.is_empty()
            || !self.parents.is_empty()
            || !self.replying.is_empty()
            || !self.stopping.is_empty()
            || self.shown.is_some()
            || !self.note.is_empty()
            || !self.status.is_empty()
            || self.drop_over
    }

    #[cfg(test)]
    pub(super) fn draft_for(&self, session: &str) -> Option<&str> {
        self.drafts.get(session).map(|edit| edit.text.as_str())
    }
}

/// The pane in front, its session and its write lane, while it holds an
/// endpoint.
fn lane(desk: &Desk) -> Option<(String, &super::live::conn::Lane<Write>, ReceiptLane)> {
    let oc = &desk.features.opencode;
    let id = writable_front(desk)?;
    let session = oc.active.clone()?;
    let (writer, generation) = oc.live.writer(id)?;
    Some((
        session,
        writer,
        ReceiptLane {
            pane: id.clone(),
            generation,
        },
    ))
}

/// Whether pane `id` may write: it is the one in front on a qualified,
/// attached server incarnation, and the phux server handed it its endpoint.
pub(super) fn writable(desk: &Desk, id: &ResourceId) -> bool {
    if !desk.opencode_source_qualified() {
        return false;
    }
    let oc = &desk.features.opencode;
    desk.shown_resource() == Some(id)
        && oc.front.as_ref() == Some(id)
        && oc
            .active
            .as_deref()
            .is_some_and(|native| super::view::drawn(desk, id) == Some(native))
        && oc.live.writer(id).is_some()
}

pub(super) fn writable_front(desk: &Desk) -> Option<&ResourceId> {
    desk.features
        .opencode
        .front
        .as_ref()
        .filter(|id| writable(desk, id))
}

/// A delayed press belongs to this request on this connection, even if a
/// different server later reuses the same request ID.
pub(super) fn permission_key(desk: &Desk, id: &str) -> String {
    let oc = &desk.features.opencode;
    let connection = oc
        .front
        .as_ref()
        .and_then(|front| oc.live.conn_generation(front));
    format!(
        "approval-{}-{connection:?}-{}",
        desk.connection_epoch(),
        oc.compose.request_generation(id)
    )
}

/// Recheck captured identity even if the action is invoked without a pointer.
pub(super) fn permission_action(desk: &Desk, button: El, id: &str, decision: &'static str) -> El {
    let Some(front) = writable_front(desk) else {
        return button.disabled(true);
    };
    let oc = &desk.features.opencode;
    let Some(generation) = oc.live.conn_generation(front) else {
        return button.disabled(true);
    };
    let epoch = desk.connection_epoch();
    let front = front.clone();
    let active = oc.active.clone();
    let session = desk.request_session(id);
    let request = oc.compose.request_generation(id);
    let id = id.to_owned();
    button.on_press(move |d: &mut Desk, tx: &mut Tx| {
        let oc = &d.features.opencode;
        if d.connection_epoch() != epoch
            || writable_front(d) != Some(&front)
            || oc.active != active
            || oc.live.conn_generation(&front) != Some(generation)
            || oc.compose.request_generation(&id) != request
            || d.dock_busy(&id)
        {
            return;
        }
        if permission::asked(d)
            .is_some_and(|p| p.id() == id && Some(p.session()) == session.as_deref())
        {
            permission::decide(d, &id, decision, tx);
        }
    })
}

/// phux's ACP host for agent session `id`, when it runs it: its parent
/// terminal and whether a question of its is open there.
fn acp(desk: &Desk, id: &ResourceId) -> Option<(ResourceId, bool, bool)> {
    let topology = desk.connection.topology.as_ref()?;
    let agent = topology.agent_sessions.iter().find(|a| &a.id == id)?;
    let terminal = agent.parent.clone()?;
    let (session, view) = desk.inbox.questions.views.get(&terminal)?;
    (session == id && view.connected).then(|| {
        let asking = !view.questions.is_empty();
        let turn = view.turn_id.is_some();
        (terminal, asking, turn)
    })
}

/// Whether phux's ACP host holds this pane's permissions: one of its
/// questions is open, or its turn is live and will ask over ACP. OpenCode's
/// copy of the request then stays out of the dock, so nothing is answered
/// twice or by two different routes.
pub(super) fn acp_holds(desk: &Desk, id: &ResourceId) -> bool {
    acp(desk, id).is_some_and(|(_, asking, turn)| asking || turn)
}

/// The prompt handles Done in its own toolbar. Any other foreground
/// surface, including an ACP question, keeps its own keyboard controls.
pub(super) fn inline_phone_controls(desk: &Desk) -> bool {
    if desk.pickers().open().is_some() || !crate::desk::native_input::feature_input_allowed(desk) {
        return false;
    }
    let Some(id) = writable_front(desk) else {
        return false;
    };
    dock::question::id(desk).is_none() && acp_showing(desk, id).is_none()
}

/// Parent terminal whose ACP question panel currently replaces `session-view`'s
/// composer/dock on pane `id` (the single seam shared by rendering and native
/// input routing).
pub(super) fn acp_showing(desk: &Desk, id: &ResourceId) -> Option<ResourceId> {
    if desk.inbox.open || !writable(desk, id) {
        return None;
    }
    let (terminal, asking, _) = acp(desk, id)?;
    if !asking {
        return None;
    }
    desk.inbox.questions.ask(&terminal)?;
    Some(terminal)
}

/// phux's own question for this pane's session, drawn where the dock
/// goes: the same draft, buttons and receipts as its Inbox row.
pub(super) fn acp_panel(desk: &Desk, id: &ResourceId, t: &crate::ui::tokens::Tokens) -> Option<El> {
    let terminal = acp_showing(desk, id)?;
    let ask = desk.inbox.questions.ask(&terminal)?;
    Some(crate::ui::questions::panel(desk, &terminal, &ask, t))
}

/// Each poll: keep the permission queue in step with what is open, and
/// when the dock's face changes, morph to it and give it the keyboard.
pub(super) fn sync(desk: &mut Desk, tx: &mut Tx) -> bool {
    let oc = &desk.features.opencode;
    let writes = oc.front.as_ref().is_some_and(|front| writable(desk, front));
    let mut changed = permission::sync(desk) | pick::sync(desk, tx) | attach::drain(desk);
    changed |= opencode_pickers::hover::poll(desk, desk.features.opencode.clock, tx);
    // Only the pane that writes draws a dock, and only it takes the keyboard.
    let shown = writes.then(|| dock::shown(desk)).flatten();
    let can_pick =
        shown.is_none() && writable_front(desk).is_some_and(|id| acp_showing(desk, id).is_none());
    changed |= pick::close_stray(desk, can_pick);
    if shown == desk.features.opencode.compose.shown {
        super::native_fields::sync_question_focus(desk, tx);
        return changed;
    }
    changed = true;
    desk.features.opencode.compose.shown.clone_from(&shown);
    dock::morph(desk, tx);
    match shown {
        Some(_) if dock::question::id(desk).is_some() => {
            tx.focus(dock::question::initial_focus(desk), true);
        }
        Some(_) => tx.focus(permission::PERMISSION_FOCUS, true),
        None => {}
    }
    super::native_fields::sync_question_focus(desk, tx);
    changed
}

/// The keys an open picker or a dock takes while its pane has the
/// keyboard: the picker's own, the question's own, and ⌘↩ / ⌘⌫ to allow
/// once or deny a permission.
pub(super) fn key(desk: &mut Desk, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if desk.pickers().open().is_some() {
        return desk.picker_key(ev, tx);
    }
    if slash::on_key(desk, ev, tx) {
        return true;
    }
    if dock::question::id(desk).is_some() {
        return dock::question::key(desk, ev, tx);
    }
    let Some(asked) = permission::asked(desk) else {
        return false;
    };
    let decision = match ev.key {
        Key::Enter => "once",
        Key::Backspace => "reject",
        _ => return false,
    };
    if !decision_chord(ev, tx) {
        return false;
    }
    if !desk.dock_busy(asked.id()) {
        permission::decide(desk, asked.id(), decision, tx);
    }
    true
}

/// ⌘ on a Mac, Ctrl elsewhere, without a repeat: the chord that decides.
fn decision_chord(ev: &KeyEvent, tx: &Tx) -> bool {
    let m = ev.mods;
    let held = if cfg!(target_os = "macos") {
        m.cmd && !m.ctrl
    } else {
        m.ctrl && !m.cmd
    };
    held && !m.alt && !m.shift && !tx.key_repeat()
}

/// The buttons that approve a permission.
const APPROVE: [&str; 2] = ["perm-once", "perm-always"];

/// Plain Return or Space on Allow is swallowed before the button sees it,
/// and every key that repeats is: an approval is a press or the chord.
pub(super) fn guard_approval(desk: &mut Desk, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let on_approve = tx.focused().is_some_and(|key| APPROVE.contains(&key));
    let activates = matches!(ev.key, Key::Enter) || matches!(&ev.key, Key::Text(t) if t == " ");
    if !on_approve || !activates {
        return false;
    }
    // Never let the focused button turn the one-time chord into Allow always.
    if ev.key == Key::Enter && decision_chord(ev, tx) {
        key(desk, ev, tx);
    }
    true
}
