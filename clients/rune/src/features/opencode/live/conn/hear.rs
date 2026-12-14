//! Incoming stream/HTTP event handling for one OpenCode server connection.

use std::time::{Duration, Instant};

use opencode_kit::client::Incoming;
use opencode_kit::wire_error::{WireError, WireKind};

use super::{Conn, ReadRetry};
use crate::features::opencode::live::{Stream, backoff};
use crate::features::opencode::why::Why;

/// Backoff bounds for transient transcript GET failures (`1s, 2s, 4s, 8s, 15s`).
const READ_RETRY_FIRST: Duration = Duration::from_secs(1);
const READ_RETRY_MOST: Duration = Duration::from_secs(15);

fn read_retry_backoff(tries: u32) -> Duration {
    READ_RETRY_FIRST
        .saturating_mul(1 << tries.saturating_sub(1).min(4))
        .min(READ_RETRY_MOST)
}

fn is_auth_rejection(error: &WireError) -> bool {
    matches!(error.status(), Some(401 | 403))
}

fn read_failure_sentence(error: &WireError, transient: bool) -> String {
    if !transient {
        return "Couldn't load this conversation. Try again.".to_owned();
    }
    match &error.kind {
        WireKind::Unreachable(_) => "OpenCode isn't answering yet. Retrying…".to_owned(),
        WireKind::TimedOut | WireKind::Dropped(_) => {
            "Loading the conversation timed out. Retrying…".to_owned()
        }
        WireKind::Status { status, .. } if *status >= 500 => {
            "OpenCode had trouble loading this conversation. Retrying…".to_owned()
        }
        _ => "Couldn't load this conversation. Retrying…".to_owned(),
    }
}

/// Extract the exact session id and whether `path` targets `/message` from a
/// session GET path (`/api/session/<id>` or `/api/session/<id>/message...`).
fn parse_session_get_path(path: &str) -> Option<(&str, bool)> {
    let rest = path.strip_prefix("/api/session/")?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let segment = &rest[..end];
    if segment.is_empty() {
        return None;
    }
    let tail = &rest[end..];
    let is_messages =
        tail == "/message" || tail.starts_with("/message?") || tail.starts_with("/message/");
    Some((segment, is_messages))
}

fn percent_decode(segment: &str) -> Option<String> {
    if !segment.contains('%') {
        return None;
    }
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

fn is_decision_event(ty: &str) -> bool {
    matches!(
        ty,
        "permission.asked"
            | "form.created"
            | "permission.replied"
            | "form.replied"
            | "form.cancelled"
    )
}

/// Whether `ty` ends a session's run.
fn run_ended(ty: &str) -> bool {
    matches!(
        ty,
        "session.execution.succeeded"
            | "session.execution.failed"
            | "session.execution.interrupted"
    )
}

/// What [`Conn::hear`] decides for one incoming message.
pub(in crate::features::opencode::live) enum Heard {
    /// Forward the message to the timeline/compose fold.
    Forward,
    /// Drop a superseded message (for example, a delayed pending snapshot).
    Drop,
    /// Forward the message, then stop the affected panes for `why`.
    Stop(Stop, Why),
}

/// Which panes a connection's news stops.
pub(in crate::features::opencode::live) enum Stop {
    /// Every pane on the connection to this URL.
    Conn,
    /// The panes showing this OpenCode session.
    Session(String),
}

impl Conn {
    fn resolve_session_from_path(&self, path: &str) -> Option<(String, bool)> {
        let (segment, is_messages) = parse_session_get_path(path)?;
        if self.sessions.contains(segment) {
            return Some((segment.to_owned(), is_messages));
        }
        let decoded = percent_decode(segment)?;
        self.sessions
            .contains(&decoded)
            .then_some((decoded, is_messages))
    }

    fn record_get_failure(&mut self, error: &WireError, now: Instant) -> Heard {
        let Some((id, is_messages)) = self.resolve_session_from_path(&error.path) else {
            return Heard::Forward;
        };
        if is_messages {
            self.fetching_messages.remove(&id);
            self.dirty_messages.remove(&id);
        } else {
            self.fetching_info.remove(&id);
        }
        if error.status() == Some(404) {
            self.read_retries.remove(&id);
            return Heard::Stop(Stop::Session(id), Why::UnknownSession);
        }
        if is_messages {
            let transient = error.transient();
            let tries = self.read_retries.get(&id).map_or(0, |r| r.tries) + 1;
            let retry_at = transient.then(|| now + read_retry_backoff(tries));
            self.read_retries.insert(
                id,
                ReadRetry {
                    tries,
                    retry_at,
                    message: read_failure_sentence(error, transient),
                },
            );
        }
        Heard::Forward
    }

    fn hear_stream_open(&mut self, reconnected: bool) {
        self.stream = Stream::Live;
        self.rechecks = 0;
        self.recheck = None;
        if !reconnected {
            return;
        }
        self.fetching_messages.clear();
        self.dirty_messages.clear();
        self.fetching_info.clear();
        self.pending_in_flight.clear();
        self.dirty_pending.clear();
        let ids: Vec<String> = self.sessions.iter().cloned().collect();
        for id in ids {
            self.ask(&id);
        }
        // Keep looked-up subagent ids bounded while still refreshing pending
        // decisions for any known child session that may have settled in the gap.
        let children: Vec<String> = self.looked.iter().cloned().collect();
        for id in children {
            self.ask_pending(&id);
        }
    }

    fn hear_stream_down(&mut self, now: Instant) {
        self.stream = Stream::Down;
        let wait = backoff(self.rechecks + 2);
        self.recheck.get_or_insert(now + wait);
    }

    fn hear_pending(
        &mut self,
        session: &str,
        epoch: u64,
        permissions: &Result<Vec<opencode_kit::model::Pending>, WireError>,
        forms: &Result<Vec<opencode_kit::model::Pending>, WireError>,
    ) -> Heard {
        if permissions.as_ref().err().is_some_and(is_auth_rejection)
            || forms.as_ref().err().is_some_and(is_auth_rejection)
        {
            self.pending_in_flight.remove(session);
            self.dirty_pending.remove(session);
            return Heard::Stop(Stop::Conn, Why::Rejected);
        }
        let clears_in_flight = epoch == 0
            || self
                .pending_in_flight
                .get(session)
                .is_some_and(|&active| active == epoch);
        if clears_in_flight {
            self.pending_in_flight.remove(session);
        }
        let min_epoch = self.pending_epochs.get(session).copied().unwrap_or(0);
        if epoch > 0 && epoch < min_epoch {
            // Re-issue one coalesced replacement snapshot so other pre-existing
            // pending requests in the dropped snapshot are not lost.
            if self.tracks_session(session) {
                self.ask_pending(session);
            }
            return Heard::Drop;
        }
        if self.dirty_pending.remove(session) && self.tracks_session(session) {
            self.ask_pending(session);
        }
        Heard::Forward
    }

    fn hear_event(&mut self, ty: &str, data: &serde_json::Value) -> Heard {
        if ty == "session.inbox.delivered" {
            self.delivered(data);
        } else if is_decision_event(ty) {
            if ty == "permission.asked" || ty == "form.created" {
                self.look_up(data);
            }
            self.bump_pending_from_event(data);
        } else if run_ended(ty)
            && let Some(id) = data["sessionID"].as_str()
            && self.tracks_session(id)
        {
            // A tool stopped while waiting on a permission drops the request
            // without `permission.replied`: re-read only relevant sessions.
            self.ask_pending(id);
        }
        Heard::Forward
    }

    /// Fold `m`, heard on the connection to `url`, into its state: a stream
    /// that came back asks for every followed session again (anything may
    /// have changed in the gap), and one that is down asks the phux server
    /// again after a while. A refused password (from any worker variant) or
    /// an unknown session is what to stop.
    pub(in crate::features::opencode::live) fn hear(
        &mut self,
        m: &Incoming,
        now: Instant,
    ) -> Heard {
        match m {
            Incoming::Opened => {
                self.hear_stream_open(false);
                Heard::Forward
            }
            Incoming::Reconnected => {
                self.hear_stream_open(true);
                Heard::Forward
            }
            Incoming::StreamDown(error) if is_auth_rejection(error) => {
                Heard::Stop(Stop::Conn, Why::Rejected)
            }
            Incoming::StreamDown(_) | Incoming::Unanswered(_) => {
                self.hear_stream_down(now);
                Heard::Forward
            }
            Incoming::Messages { session, .. } => {
                self.fetching_messages.remove(session);
                self.read_retries.remove(session);
                if self.dirty_messages.remove(session) && self.sessions.contains(session) {
                    self.ask_messages(session);
                }
                Heard::Forward
            }
            Incoming::Info(info) => {
                self.fetching_info.remove(info.id.as_str());
                Heard::Forward
            }
            Incoming::Pending {
                session,
                epoch,
                permissions,
                forms,
                ..
            } => self.hear_pending(session, *epoch, permissions, forms),
            Incoming::RequestReplied(_) => {
                // Advance followed pending epochs so an in-flight snapshot
                // cannot resurrect a request settled over HTTP without SSE.
                self.bump_all_followed_pending_epochs();
                Heard::Forward
            }
            Incoming::SendFailed { error, .. } if is_auth_rejection(error) => {
                Heard::Stop(Stop::Conn, Why::Rejected)
            }
            Incoming::Event { ty, data } => self.hear_event(ty, data),
            Incoming::Failed(error) => {
                if is_auth_rejection(error) {
                    return Heard::Stop(Stop::Conn, Why::Rejected);
                }
                if error.method == "GET" {
                    return self.record_get_failure(error, now);
                }
                Heard::Forward
            }
            _ => Heard::Forward,
        }
    }
}
