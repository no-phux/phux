//! What the window keeps for OpenCode timelines: session-view's own view
//! state, each followed session's transcript, and what the pane in front
//! writes (`compose`).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use opencode_kit::model::{Message, Transcript};

/// One OpenCode session a pane shows, by OpenCode's own id.
#[derive(Debug)]
pub(super) struct Session {
    pub(super) transcript: Transcript,
    /// Moves whenever `transcript` may have changed, so the timeline keeps
    /// its projection while it holds (`TimelineHost::transcript_version`).
    pub(super) version: u64,
}

impl Session {
    pub(super) const fn new(transcript: Transcript) -> Self {
        Self {
            transcript,
            version: 1,
        }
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
    /// Their titles, as the server last told them.
    pub(super) titles: HashMap<String, String>,
    /// Overrides for individual code blocks of this transcript source.
    pub(super) code_wrap: HashMap<String, bool>,
    /// The live connection, when there is one (`live`).
    pub(super) live: super::live::Live,
    /// The machine identity (`link.server`, `machines.current`) the current
    /// drafts and attachments belong to.
    pub(super) machine: Option<(u64, Option<String>)>,
    /// The window tokens' version the `phux` theme was last registered for.
    pub(super) theme: Cell<Option<u64>>,
    /// The window's waker, for the live connection.
    pub(super) waker: Option<rune::Waker>,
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

    /// Drop every transcript and title: they came through another phux
    /// connection on the same machine, so unsent drafts stay.
    pub(super) fn forget(&mut self) {
        self.sessions = rune::Tracked::default();
        self.titles.clear();
        self.code_wrap.clear();
        self.active = None;
        self.front = None;
        self.compose.forget();
    }

    /// Drop every transcript, title, draft, and attachment: the window moved
    /// to another machine or is shutting down.
    pub(super) fn forget_machine(&mut self) {
        self.sessions = rune::Tracked::default();
        self.titles.clear();
        self.code_wrap.clear();
        self.active = None;
        self.front = None;
        self.compose.forget_machine();
    }

    /// `messages` as session `id`'s, merged into what is held.
    pub(super) fn merge(&mut self, id: String, messages: Vec<Message>) {
        if let Some(session) = self.sessions.get_mut(&id) {
            session.transcript.merge(messages);
            session.version += 1;
            return;
        }
        let transcript = Transcript {
            session: id.clone(),
            messages,
        };
        self.sessions.insert(id, Session::new(transcript));
    }

    /// Fold one event from a server's stream into the held transcripts of
    /// `on`, the sessions that server serves. True when one changed.
    pub(super) fn apply(
        &mut self,
        ty: &str,
        data: &serde_json::Value,
        on: &HashSet<String>,
    ) -> bool {
        let at = self.now_ms;
        let mut changed = false;
        let held = self.sessions.iter_mut().filter(|(id, _)| on.contains(*id));
        for (_, session) in held {
            if session.transcript.apply(ty, data, at) {
                session.version += 1;
                changed = true;
            }
        }
        changed
    }
}
