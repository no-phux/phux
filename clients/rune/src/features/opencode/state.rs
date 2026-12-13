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
        #[cfg(feature = "opencode-view")]
        {
            self.launch = super::launch::Launch::default();
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::model::{Part, parse_messages};
    use serde_json::json;

    #[test]
    fn an_inbox_refresh_keeps_the_first_live_reply_delta() {
        let id = "ses_stream_after_inbox_refresh";
        let reply = "msg_stream_after_inbox_refresh";
        let on = HashSet::from([id.to_owned()]);
        let data = json!({"sessionID": id, "assistantMessageID": reply, "ordinal": 0});
        let mut oc = OpenCode::default();
        oc.merge(id.to_owned(), Vec::new());
        assert!(oc.apply("session.step.started", &data, &on));
        assert!(oc.apply("session.text.started", &data, &on));

        // The inbox-delivered page returns the empty persisted part before
        // the first SSE delta. It must not turn a followed step into a gap.
        oc.merge(
            id.to_owned(),
            parse_messages(&json!({"data": [{
                "id": reply, "type": "assistant", "time": {"created": 1},
                "content": [{"type": "text", "text": ""}],
            }]})),
        );
        let mut delta = data;
        delta["delta"] = json!("Still working; you can stop this turn.");
        assert!(oc.apply("session.text.delta", &delta, &on));
        let transcript = &oc.sessions[id].transcript;
        let body = transcript.open_reply().unwrap().parts.first().unwrap();
        assert!(matches!(body, Part::Text { text } if text == delta["delta"].as_str().unwrap()));
    }
}
