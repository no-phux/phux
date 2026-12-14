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
    /// Assistant steps open across a stream drop (`Transcript::open_steps`):
    /// while non-empty, deltas use `apply_caught` and pages use `merge_caught`.
    pub(super) gapped: HashSet<String>,
}

impl Session {
    pub(super) fn new(transcript: Transcript) -> Self {
        Self {
            transcript,
            version: 1,
            gapped: HashSet::new(),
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
    /// Sessions whose stream dropped or retired before their first message
    /// page arrived, so that initial page enters the upstream gap barrier.
    pre_hydration_gapped: HashSet<String>,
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

    /// Drop every transcript and title: they came through another phux
    /// connection on the same machine, so unsent drafts stay.
    pub(super) fn forget(&mut self) {
        self.sessions = rune::Tracked::default();
        self.pre_hydration_gapped.clear();
        self.titles.clear();
        self.code_wrap.clear();
        self.active = None;
        self.front = None;
        self.reset_view();
        self.compose.forget();
    }

    /// Drop every transcript, title, draft, and attachment: the window moved
    /// to another machine or is shutting down.
    pub(super) fn forget_machine(&mut self) {
        self.sessions = rune::Tracked::default();
        self.pre_hydration_gapped.clear();
        self.titles.clear();
        self.code_wrap.clear();
        self.active = None;
        self.front = None;
        self.reset_view();
        self.compose.forget_machine();
        #[cfg(feature = "opencode-view")]
        {
            self.launch = super::launch::Launch::default();
        }
    }

    fn reset_view(&mut self) {
        self.media_conn_gen = None;
        self.view = session_view::ViewState::default();
        if let Some(waker) = &self.waker {
            self.view.setup(waker.clone(), false);
        }
    }

    /// Immediately release any installed authenticated `media:` ref fetcher so
    /// no cloned `Server` credential survives retirement or ambiguous splits.
    pub(super) fn clear_media_fetcher(&mut self) {
        if self.media_conn_gen.take().is_some() {
            self.view
                .media
                .set_fetch(std::sync::Arc::new(|_| Err("no server".to_owned())));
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
        let busy = |id: &str| sessions.get(id).is_some_and(|s| s.transcript.busy());
        let mut changed = false;
        for (heard, _, generation) in receipts {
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

    /// `messages` as session `id`'s, merged into what is held. True when the
    /// transcript changed or was inserted for the first time.
    pub(super) fn merge(&mut self, id: String, messages: Vec<Message>) -> bool {
        if let Some(session) = self.sessions.get_mut(&id) {
            if !session.gapped.is_empty() {
                session
                    .transcript
                    .merge_caught(messages, &mut session.gapped);
                session.version += 1;
                return true;
            }
            if session.transcript.merge_from(messages) != usize::MAX {
                session.version += 1;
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
        let (changed, reread) = if session.gapped.is_empty() {
            (session.transcript.apply(ty, data, at), false)
        } else {
            let (from, reread) =
                (session.transcript).apply_caught_from(ty, data, at, &mut session.gapped);
            (from.is_some(), reread)
        };
        if changed {
            session.version += 1;
        }
        (changed, reread.then(|| session_id.to_owned()))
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
        assert!(oc.apply("session.step.started", &data, &on).0);
        assert!(oc.apply("session.text.started", &data, &on).0);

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
        assert!(oc.apply("session.text.delta", &delta, &on).0);
        let transcript = &oc.sessions[id].transcript;
        let body = transcript.open_reply().unwrap().parts.first().unwrap();
        assert!(matches!(body, Part::Text { text } if text == delta["delta"].as_str().unwrap()));
    }

    #[test]
    fn stream_drop_gap_holds_back_mid_gap_deltas_and_requests_reread_on_step_end() {
        let id = "ses_gap_test";
        let reply = "msg_gap_test";
        let on = HashSet::from([id.to_owned()]);
        let data = json!({"sessionID": id, "assistantMessageID": reply, "ordinal": 0});
        let mut oc = OpenCode::default();
        assert!(oc.merge(id.to_owned(), Vec::new()));
        assert!(oc.apply("session.step.started", &data, &on).0);
        assert!(oc.apply("session.text.started", &data, &on).0);
        let mut d1 = data.clone();
        d1["delta"] = json!("Hello ");
        assert!(oc.apply("session.text.delta", &d1, &on).0);

        // Stream drops mid-reply: mark open steps gapped.
        oc.mark_gapped(&on);
        let mut d2 = data.clone();
        d2["delta"] = json!("missed-middle world");
        let (changed, reread) = oc.apply("session.text.delta", &d2, &on);
        assert!(!changed, "mid-gap delta must be held back");
        assert_eq!(reread, None);

        // Step ends without full text: requests a page reread.
        let (_, reread) = oc.apply("session.step.ended", &data, &on);
        assert_eq!(reread.as_deref(), Some(id));

        // Authoritative page reconciles through merge_caught.
        assert!(oc.merge(
            id.to_owned(),
            parse_messages(&json!({"data": [{
                "id": reply, "type": "assistant", "time": {"created": 1, "completed": 2},
                "content": [{"type": "text", "text": "Hello full world"}],
            }]})),
        ));
        let msg = &oc.sessions[id].transcript.messages[0];
        let text = match msg {
            Message::Assistant(a) => match a.parts.first() {
                Some(Part::Text { text }) => text.as_cow().into_owned(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        assert_eq!(text, "Hello full world");
        assert!(oc.sessions[id].gapped.is_empty());
    }

    #[test]
    fn stream_drop_before_initial_hydration_arms_gap_barrier_for_first_page() {
        let id = "ses_pre_gap";
        let reply = "msg_pre_gap";
        let on = HashSet::from([id.to_owned()]);
        let mut oc = OpenCode::default();
        // Stream drops before any Messages page ever arrived.
        oc.mark_gapped(&on);
        assert!(oc.merge(
            id.to_owned(),
            parse_messages(&json!({"data": [{
                "id": reply, "type": "assistant", "time": {"created": 1},
                "content": [{"type": "text", "text": "partial"}],
            }]})),
        ));
        // An open step from that first post-drop page must join the gap barrier.
        let delta = json!({
            "sessionID": id,
            "assistantMessageID": reply,
            "ordinal": 0,
            "delta": " stray-middle",
        });
        assert!(
            !oc.apply("session.text.delta", &delta, &on).0,
            "delta for an open step discovered after a pre-hydration drop must be held back"
        );
    }
}
