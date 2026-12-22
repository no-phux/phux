//! What the window keeps for OpenCode timelines: session-view's own view
//! state, each followed session's transcript, and what the pane in front
//! writes (`compose`).

use std::cell::Cell;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

use opencode_kit::client::{PreparedToolEvent, StreamDelta, StreamPartLifecycle, StreamStep};
use opencode_kit::model::{Message, PreparedToolProgress, Transcript};
use phux_protocol::ids::ResourceId;

mod stream;
/// Maximum per-session `(version, changed_from)` records retained for
/// `TimelineHost::transcript_changed_from`.
const EDIT_LOG_CAP: usize = 64;

/// Display refresh rate reported by the host (`FrameEncoded::refresh_hz` on
/// desktop, `UIScreen.maximumFramesPerSecond` on iOS), stored as `f64::to_bits`.
static DISPLAY_HZ: AtomicU64 = AtomicU64::new(0);

/// Record the active display refresh rate in Hz (ignored if invalid).
pub(crate) fn set_display_hz(hz: f64) {
    if hz.is_finite() && (15.0..=480.0).contains(&hz) {
        DISPLAY_HZ.store(hz.to_bits(), Ordering::Relaxed);
    }
}

/// Active display refresh rate in Hz, when reported by the window/platform host.
pub(super) fn display_hz() -> Option<f64> {
    let bits = DISPLAY_HZ.load(Ordering::Relaxed);
    (bits != 0).then(|| f64::from_bits(bits))
}

/// One OpenCode session a pane shows, by OpenCode's own id.
#[derive(Debug)]
pub(super) struct Session {
    pub(super) transcript: Transcript,
    /// Moves whenever `transcript` may have changed, so the timeline keeps
    /// its projection while it holds (`TimelineHost::transcript_version`).
    pub(super) version: u64,
    /// Bounded `(version, changed_from)` edit log so `session-view` narrows
    /// streaming delta invalidation to `O(1)` instead of wiping caches.
    edits: VecDeque<(u64, usize)>,
    /// Assistant steps open across a stream drop (`Transcript::open_steps`):
    /// while non-empty, deltas use `apply_caught` and pages use `merge_caught`.
    pub(super) gapped: HashSet<String>,
}

impl Session {
    pub(super) fn new(transcript: Transcript) -> Self {
        Self {
            transcript,
            version: 1,
            edits: VecDeque::new(),
            gapped: HashSet::new(),
        }
    }

    pub(super) fn record_edit(&mut self, from: usize) {
        self.version += 1;
        if self.edits.len() >= EDIT_LOG_CAP {
            self.edits.pop_front();
        }
        self.edits.push_back((self.version, from));
    }

    /// Earliest message index that may have changed since `since`, or `None`
    /// when `since` predates the retained edit window.
    pub(super) fn changed_from(&self, since: u64) -> Option<usize> {
        if since == self.version {
            return Some(self.transcript.messages.len());
        }
        if since == 0 || since > self.version {
            return None;
        }
        let first = self.edits.front()?;
        if first.0 > since + 1 {
            return None;
        }
        // Versions in the edit log are strictly increasing, so only the tail
        // newer than `since` can narrow the changed range.
        let mut min_from = self.transcript.messages.len();
        for &(ver, from) in self.edits.iter().rev() {
            if ver <= since {
                break;
            }
            min_from = min_from.min(from);
        }
        Some(min_from)
    }
}

/// The window's OpenCode timelines.
#[derive(Default)]
pub(crate) struct OpenCode {
    /// session-view's per-window state: disclosures, copy marks, diagrams,
    /// media, line reveal, the jump ends and display math.
    pub(super) view: session_view::ViewState,
    /// The timeline's tuning values, at their defaults.
    pub(super) knobs: rune_knobs::Knobs,
    /// The app clock and the wall clock as the last poll saw them.
    pub(super) clock: f64,
    pub(super) now_ms: i64,
    /// The session the pane in front shows: the one session-view animates,
    /// and the one its composer and docks write to.
    pub(super) active: Option<String>,
    /// The pane in front: the keyboard's, when it draws a timeline.
    pub(super) front: Option<phux_protocol::ids::ResourceId>,
    /// Drafts, prompts on their way, and open requests.
    pub(super) compose: super::compose::Compose,
    /// Every session a pane has shown, by OpenCode's id. The cell identity
    /// fences upstream's thread-local caches across windows and connections.
    pub(super) sessions: rune::Tracked<HashMap<String, Session>>,
    /// Sessions whose stream dropped or retired before their first message
    /// page arrived, so that initial page enters the upstream gap barrier.
    pre_hydration_gapped: HashSet<String>,
    /// Their titles, as the server last told them.
    pub(super) titles: HashMap<String, String>,
    /// Overrides for individual code blocks of this transcript source.
    pub(super) code_wrap: HashMap<String, bool>,
    /// Monotonic revision bumped when `code_wrap` or `ViewState` mutates,
    /// so `rune::region_with` around the timeline skips composer keystrokes
    /// without ever serving a stale disclosure, copy, media, or math frame.
    pub(super) view_fx_rev: u64,
    /// Conversations the window has already listed, so auto-view switches
    /// each one only when it first appears in a shown terminal.
    pub(super) auto_seen: HashSet<(ResourceId, String)>,
    /// The live connection, when there is one (`live`).
    pub(super) live: super::live::Live,
    /// The machine identity (`link.server`, `machines.current`) the current
    /// drafts and attachments belong to.
    pub(super) machine: Option<(u64, Option<String>)>,
    /// The window tokens' version the `phux` theme was last registered for.
    pub(super) theme: Cell<Option<u64>>,
    /// Reduced-motion state snapshotted during view build for `TimelineHost`.
    pub(super) reduced_motion: Cell<bool>,
    /// Window rendering tier snapshotted during view build for `TimelineHost`.
    pub(super) render_tier: Cell<Option<rune::RenderTier>>,
    /// The window's waker, for the live connection.
    pub(super) waker: Option<rune::Waker>,
    /// Whether the Phux client was attached on the previous poll, so a
    /// non-attached -> attached recovery expedites backed-off endpoint asks.
    pub(super) was_attached: bool,
    /// Connection generation whose `media:` ref fetcher is installed on `view`.
    pub(super) media_conn_gen: Option<u64>,
    /// The in-app launch (New/Resume) and its honest status.
    #[cfg(feature = "opencode-view")]
    pub(super) launch: super::launch::Launch,
}

impl std::fmt::Debug for OpenCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenCode")
            .field("active", &self.active)
            .field("sessions", &self.sessions.len())
            .field("live", &self.live)
            .field("compose", &self.compose)
            .finish_non_exhaustive()
    }
}

impl OpenCode {
    /// Whether any connection-scoped transcript, live pane, credential, or
    /// in-flight compose state is held (excluding unsent drafts, attachments,
    /// and delivery notes).
    pub(super) fn has_connection_state(&self) -> bool {
        !self.sessions.is_empty()
            || !self.titles.is_empty()
            || self.active.is_some()
            || self.front.is_some()
            || self.live.has_panes()
            || self.live.has_conns()
            || self.compose.has_connection_state()
    }

    pub(super) const fn view_mut(&mut self) -> &mut session_view::ViewState {
        self.view_fx_rev = self.view_fx_rev.wrapping_add(1);
        &mut self.view
    }

    /// Drop every transcript and title: they came through another phux
    /// connection on the same machine, so unsent drafts stay.
    pub(super) fn forget(&mut self) {
        self.forget_transcripts();
        self.compose.forget();
    }

    /// Drop every transcript, title, draft, and attachment: the window moved
    /// to another machine or is shutting down.
    pub(super) fn forget_machine(&mut self) {
        self.forget_transcripts();
        self.compose.forget_machine();
        #[cfg(feature = "opencode-view")]
        {
            self.launch = super::launch::Launch::default();
        }
    }

    fn forget_transcripts(&mut self) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        session_view::forget_sessions(&ids);
        self.sessions = rune::Tracked::default();
        self.pre_hydration_gapped.clear();
        self.auto_seen.clear();
        self.titles.clear();
        self.code_wrap.clear();
        self.view_fx_rev = self.view_fx_rev.wrapping_add(1);
        self.active = None;
        self.front = None;
        self.media_conn_gen = None;
        *self.view_mut() = session_view::ViewState::default();
        if let Some(waker) = &self.waker {
            self.view.setup(waker.clone(), false);
        }
    }

    /// Immediately release any installed authenticated `media:` ref fetcher so
    /// no cloned `Server` credential survives retirement or ambiguous splits.
    pub(super) fn clear_media_fetcher(&mut self) {
        if self.media_conn_gen.take().is_some() {
            let none: session_view::images::Fetch = std::sync::Arc::new(|_: &str| {
                let future: opencode_kit::async_task::BoxFuture<'static, Result<Vec<u8>, String>> =
                    Box::pin(async { Err::<Vec<u8>, String>("no server".to_owned()) });
                future
            });
            self.view.media.set_fetch(none);
        }
    }

    /// Fold already-arrived write-delivery/settlement receipts from retiring
    /// connections without mutating transcripts, titles, or pending requests.
    pub(super) fn fold_retiring_receipts(
        &mut self,
        receipts: Vec<(
            opencode_kit::client::Incoming,
            std::sync::Arc<HashSet<String>>,
            u64,
        )>,
    ) -> bool {
        let sessions = &self.sessions;
        let mut changed = false;
        for (heard, _, generation) in receipts {
            let exclude = match &heard {
                opencode_kit::client::Incoming::PromptAccepted { id, .. } => Some(id.as_str()),
                _ => None,
            };
            let busy = |id: &str| Self::transcript_busy_excluding(sessions, id, exclude);
            changed |= self.compose.hear(&heard, generation, busy);
        }
        changed
    }

    /// Expedite backed-off OpenCode endpoint/stream retries after a Phux
    /// transport recovery or mobile resume.
    pub(crate) fn expedite_transport(&mut self) -> bool {
        self.live.expedite_transport(std::time::Instant::now())
    }

    /// A local forward stopped: synchronously drop connections targeting that
    /// released port, fold already-arrived write receipts, mark affected
    /// sessions gapped, and recover any lost receipt lanes.
    pub(crate) fn invalidate_forward(&mut self, local_port: u16) -> bool {
        let (receipts, sessions) = self
            .live
            .invalidate_forward(local_port, std::time::Instant::now());
        if receipts.is_empty() && sessions.is_empty() {
            return false;
        }
        self.clear_media_fetcher();
        let mut changed = self.fold_retiring_receipts(receipts);
        self.mark_gapped(&sessions);
        changed |= self.compose.recover_lost_receipts(&self.live);
        changed || !sessions.is_empty()
    }

    /// Record the open assistant steps on `on` when a stream drops or retires,
    /// so post-reconnect deltas and page reads run through the upstream gap
    /// barrier instead of silently joining across missing text.
    pub(super) fn mark_gapped(&mut self, on: &HashSet<String>) {
        for id in on {
            if let Some(session) = self.sessions.get_mut(id) {
                session.gapped = session.transcript.open_steps();
            } else {
                self.pre_hydration_gapped.insert(id.clone());
            }
        }
    }

    /// Whether `id` is busy with a turn other than an optimistic local user
    /// message `exclude_msg` that we just sent.
    pub(super) fn transcript_busy_excluding(
        sessions: &HashMap<String, Session>,
        id: &str,
        exclude_msg: Option<&str>,
    ) -> bool {
        let Some(session) = sessions.get(id) else {
            return false;
        };
        let last = session
            .transcript
            .messages
            .iter()
            .rev()
            .find(|m| !matches!(m, Message::Notice(_)));
        match last {
            Some(Message::User { id, .. }) if exclude_msg == Some(id.as_str()) => false,
            _ => session.transcript.busy(),
        }
    }

    /// Append an optimistic local user message before the server echoes it
    /// back under the same client-minted `msg_id`.
    pub(super) fn push_local_user(&mut self, id: &str, msg_id: String, text: String) {
        let Some(session) = self.sessions.get_mut(id) else {
            return;
        };
        let at = session.transcript.messages.len();
        session.transcript.messages.push(Message::User {
            id: msg_id,
            text: text.into(),
        });
        session.transcript.bump_structural_rev();
        session.record_edit(at);
    }

    /// Remove a previously inserted optimistic local user message when its send
    /// failed before the server admitted it.
    pub(super) fn remove_local_user(&mut self, id: &str, msg_id: &str) -> bool {
        let Some(session) = self.sessions.get_mut(id) else {
            return false;
        };
        let Some(at) = session
            .transcript
            .messages
            .iter()
            .position(|m| matches!(m, Message::User { id, .. } if id == msg_id))
        else {
            return false;
        };
        // Only remove if no assistant reply or later server message followed it.
        if at + 1 != session.transcript.messages.len() {
            return false;
        }
        session.transcript.messages.remove(at);
        session.transcript.bump_structural_rev();
        session.record_edit(at);
        true
    }

    /// `messages` as session `id`'s, merged into what is held. True when the
    /// transcript changed or was inserted for the first time.
    pub(super) fn merge(&mut self, id: String, messages: Vec<Message>) -> bool {
        if let Some(session) = self.sessions.get_mut(&id) {
            if !session.gapped.is_empty() {
                session
                    .transcript
                    .merge_caught(messages, &mut session.gapped);
                session.record_edit(0);
                return true;
            }
            let from = session.transcript.merge_from(messages);
            if from != usize::MAX {
                session.record_edit(from);
                return true;
            }
            return false;
        }
        let pre_gapped = self.pre_hydration_gapped.remove(&id);
        let mut transcript = Transcript::new(id.clone(), Vec::new());
        let mut gapped = HashSet::new();
        if pre_gapped {
            gapped = transcript.open_steps();
            transcript.merge_caught(messages, &mut gapped);
        } else {
            transcript.messages = messages;
        }
        let mut session = Session::new(transcript);
        session.gapped = gapped;
        self.sessions.insert(id, session);
        true
    }

    /// Fold one event from a server's stream into the held transcript named
    /// by `data["sessionID"]`, when `on` follows it. Returns whether the
    /// transcript changed and whether a gapped step ended and needs a page
    /// reread.
    pub(super) fn apply(
        &mut self,
        ty: &str,
        data: &serde_json::Value,
        on: &HashSet<String>,
    ) -> (bool, Option<String>) {
        if !Transcript::may_apply(ty) {
            return (false, None);
        }
        let Some(session_id) = data["sessionID"].as_str() else {
            return (false, None);
        };
        if !on.contains(session_id) {
            return (false, None);
        }
        let at = self.now_ms;
        let Some(session) = self.sessions.get_mut(session_id) else {
            return (false, None);
        };
        let (from, reread) = if session.gapped.is_empty() {
            (session.transcript.apply_from(ty, data, at), false)
        } else {
            (session.transcript).apply_caught_from(ty, data, at, &mut session.gapped)
        };
        let Some(changed_from) = from else {
            return (false, reread.then(|| session_id.to_owned()));
        };
        session.record_edit(changed_from);
        (true, reread.then(|| session_id.to_owned()))
    }
}

#[cfg(test)]
mod tests;
