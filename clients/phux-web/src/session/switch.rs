//! Choosing a session by name: `?session=` and the session picker.
//!
//! A switch stays on the connection, as the terminal client's does: `DETACH`,
//! drop the old session's stream frames until `DETACHED`, then forget every
//! per-attach view and `ATTACH` the chosen session by id under a fresh attach
//! id. A share link (principal `share-link`) sees only its one session, so it
//! is never offered the list or a switch.

use phux_protocol::ids::{SessionId, SessionKey};
use phux_protocol::wire::frame::{DetachReason, StateScope};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};

use super::*;

/// Leads the failure message when the page asked for a session the server
/// does not have, so a redial loop can stop on it.
pub const MISSING_SESSION: &str = "no session named";

/// Whether a connection failure `message` is a missing `?session=`.
#[must_use]
pub fn is_missing_session(message: &str) -> bool {
    message.starts_with(MISSING_SESSION)
}

/// The whoami principal every share link carries.
const SHARE_LINK_PRINCIPAL: &str = "share-link";

impl Connection {
    /// Attach the session with this name or key instead of Intake or the
    /// most recent one. A server without it fails the connection with
    /// [`MISSING_SESSION`]; nothing is created. Set before `HELLO_OK`.
    pub fn request_session(&mut self, session: Option<String>) {
        self.requested_session = session.filter(|name| !name.is_empty());
    }

    /// The session this connection asked for, or last switched to: what a
    /// redial should attach again.
    #[must_use]
    pub fn requested_session(&self) -> Option<&str> {
        self.requested_session.as_deref()
    }

    /// The attached session's id, from the `ATTACHED` snapshot.
    #[must_use]
    pub const fn attached_session(&self) -> Option<SessionId> {
        self.attached_session
    }

    /// Whether this connection may list and switch sessions: whoami has
    /// answered and the principal is not a share link.
    #[must_use]
    pub fn can_switch_sessions(&self) -> bool {
        !self.failed && self.kernel.is_some() && self.whoami_pending.is_none() && !self.share_link
    }

    /// The `GET_STATE` that lists the sessions for the picker.
    pub fn session_list_request(&mut self) -> Option<Vec<u8>> {
        if !self.can_switch_sessions() {
            return None;
        }
        let request_id = self.next_pane_request();
        self.session_list_pending = Some(request_id);
        Some(encode(&FrameKind::Command {
            request_id,
            command: Command::GetState {
                scope: StateScope::Server,
            },
        }))
    }

    /// Whether the picker's list is in flight.
    #[must_use]
    pub const fn session_list_pending(&self) -> bool {
        self.session_list_pending.is_some()
    }

    /// The sessions the last list reply named, or why it failed.
    #[must_use]
    pub fn session_list(&self) -> Option<Result<&[SessionInfo], &str>> {
        self.session_list
            .as_ref()
            .map(|list| list.as_deref().map_err(String::as_str))
    }

    /// Start switching to the listed session `id`: the `DETACH` to send.
    /// `None` when switching is not allowed now (a share link, the attach
    /// or a pane operation still in flight, or `id` is already attached).
    pub fn switch_session_frame(&mut self, id: SessionId) -> Option<Vec<u8>> {
        let ready = self.can_switch_sessions()
            && self.attach_ready
            && !matches!(self.discovery, Discovery::Detaching(_))
            && !self.pane_pending();
        if !ready || self.attached_session == Some(id) {
            return None;
        }
        let name = self
            .session_list()
            .and_then(Result::ok)
            .and_then(|list| list.iter().find(|session| session.id == id))
            .map(|session| session.name.clone())?;
        self.requested_session = Some(name);
        self.discovery = Discovery::Detaching(id);
        Some(encode(&FrameKind::Detach))
    }

    /// The session list reply, and a switch's drain: the old session's
    /// frames are dropped until `DETACHED`, which sends the new `ATTACH`.
    pub(super) fn reduce_switch(&mut self, frame: &FrameKind) -> Option<Outcome> {
        if let FrameKind::CommandResult { request_id, result } = frame
            && self.session_list_pending == Some(*request_id)
        {
            self.session_list_pending = None;
            self.session_list = Some(match result {
                CommandResult::OkWith(CommandValue::State(snapshot)) => {
                    Ok(snapshot.sessions.clone())
                }
                _ => Err("the server did not list its sessions".to_owned()),
            });
            return Some(Outcome {
                panes: true,
                ..Outcome::default()
            });
        }
        let Discovery::Detaching(id) = self.discovery else {
            return None;
        };
        match frame {
            FrameKind::Detached { reason, .. }
                if !matches!(
                    reason,
                    Some(DetachReason::AuthorizationRevoked | DetachReason::AuthorizationExpired)
                ) =>
            {
                self.reset_attach();
                Some(Outcome {
                    send: vec![self.attach_frame(AttachTarget::ById(id))],
                    render: true,
                    badges: true,
                    panes: true,
                    ..Outcome::default()
                })
            }
            FrameKind::ResourceClosed { .. } => Some(Outcome::default()),
            _ if KernelInput::from_stream_frame(frame).is_some() => Some(Outcome::default()),
            _ => None,
        }
    }

    /// Forget the detached session: its replicas, panes, documents, agents
    /// and any input still unanswered for its terminals. Connection state
    /// (negotiation, whoami, approvals, request counters) stays.
    fn reset_attach(&mut self) {
        for terminal in self.terminal_order.clone() {
            self.retire_input(&terminal, "the page switched to another session");
        }
        if let (Some(profile), Some(limits)) = (self.selected_profile, self.bootstrap_limits) {
            self.kernel = Some(self.new_kernel(profile, limits));
        }
        self.effects.clear();
        self.attach_id = self.attach_id.wrapping_add(1).max(1);
        self.attach_ready = false;
        self.render_visible = false;
        self.focused_terminal = None;
        self.terminal_order.clear();
        self.exits.clear();
        self.documents.clear();
        self.document_order.clear();
        self.layout = None;
        self.pane_sizes.clear();
        self.failed_pane_views.clear();
        self.pending_split = None;
        self.pending_kill = None;
        self.pending_agents.clear();
        self.agent_discoveries.clear();
        self.awaiting_agent_inventory = true;
        self.pane_error = None;
        self.session_key = None;
        self.attached_session = None;
        self.cancel_path_query();
    }

    /// A kernel for the negotiated profile and limits.
    pub(super) fn new_kernel(
        &self,
        profile: BootstrapProfile,
        limits: BootstrapLimits,
    ) -> SessionKernel<WebEngine> {
        let history_config = HistoryCacheConfig {
            request_max_bytes: limits.max_history_page_bytes(),
            ..HistoryCacheConfig::default()
        };
        SessionKernel::with_history_config(
            WebEngine {
                vt: Rc::clone(&self.vt),
                limits,
            },
            profile,
            history_config,
        )
    }

    /// Learn from the whoami record whether this is a share link.
    pub(super) fn learn_principal(&mut self, record: &[u8]) {
        self.share_link = serde_json::from_slice::<serde_json::Value>(record)
            .ok()
            .and_then(|record| record.get("principal")?.as_str().map(str::to_owned))
            .is_some_and(|principal| principal == SHARE_LINK_PRINCIPAL);
    }

    /// The requested session in `snapshot`, by name or by key.
    pub(super) fn requested_in(
        &self,
        snapshot: &SessionSnapshot,
    ) -> Option<(SessionId, Option<SessionKey>)> {
        let wanted = self.requested_session.as_deref()?;
        let key = SessionKey::parse(wanted);
        snapshot
            .sessions
            .iter()
            .find(|session| session.name == wanted || (key.is_some() && session.key == key))
            .map(|session| (session.id, session.key))
    }

    /// Stop: the page asked for a session this server does not have.
    pub(super) fn missing_session(&mut self, wanted: &str) -> Outcome {
        self.refused = true;
        self.protocol_failure(&format!(
            "{MISSING_SESSION} \"{wanted}\" on this server; nothing was created. \
             Check the name, or open the page without ?session="
        ))
    }
}
