//! Choosing a session by name: `?session=` and the session picker.
//!
//! A switch stays on the connection, as the terminal client's does: `DETACH`,
//! drop the old session's stream frames until `DETACHED`, then forget every
//! per-attach view and `ATTACH` the chosen session by id under a fresh attach
//! id. If the server refuses that `ATTACH` (the session is gone), the page
//! goes back to the session it left. A share link (principal `share-link`)
//! sees only its one session, so it is never offered the list or a switch.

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

/// The session a connection asks for instead of Intake or the most recent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionPin {
    /// The page URL's `?session=`, a name or key: if it is missing the page
    /// says so and stops.
    Url(String),
    /// The session last switched to, by key when it has one (so a rename
    /// keeps it): if it is gone, the usual choice stands in.
    Switched(String),
}

impl SessionPin {
    fn wanted(&self) -> &str {
        match self {
            Self::Url(wanted) | Self::Switched(wanted) => wanted,
        }
    }
}

/// What a finished switch tells the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchNews {
    /// Now on the session with this name.
    Switched(String),
    /// The chosen session was gone and the page went back; this says so.
    Returned(String),
}

/// A switch in flight: from the session left, to the one chosen.
pub(super) struct Switch {
    phase: SwitchPhase,
    to: Picked,
    from: Option<Picked>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwitchPhase {
    /// `DETACH` sent; `DETACHED` attaches `to`.
    Detaching,
    /// `to`'s `ATTACH` sent.
    Attaching,
    /// `to` was refused; `from`'s `ATTACH` sent.
    Returning,
}

struct Picked {
    id: SessionId,
    name: String,
    key: Option<SessionKey>,
}

impl Picked {
    fn of(session: &SessionInfo) -> Self {
        Self {
            id: session.id,
            name: session.name.clone(),
            key: session.key,
        }
    }
}

impl Connection {
    /// Attach the session with this name or key instead of Intake or the
    /// most recent one. A server without it fails the connection with
    /// [`MISSING_SESSION`]; nothing is created. Set before `HELLO_OK`.
    pub fn request_session(&mut self, session: Option<String>) {
        self.pin_session(session.map(SessionPin::Url));
    }

    /// [`Self::request_session`], saying how firmly. Set before `HELLO_OK`.
    pub fn pin_session(&mut self, pin: Option<SessionPin>) {
        self.requested_session = pin.filter(|pin| !pin.wanted().is_empty());
    }

    /// The session this connection asked for, or last switched to: what a
    /// redial should attach again.
    #[must_use]
    pub const fn session_pin(&self) -> Option<&SessionPin> {
        self.requested_session.as_ref()
    }

    /// What the last finished switch has to tell the page, once.
    pub const fn take_switch_news(&mut self) -> Option<SwitchNews> {
        self.switch_news.take()
    }

    /// The attached session's id, from the `ATTACHED` snapshot.
    #[must_use]
    pub const fn attached_session(&self) -> Option<SessionId> {
        self.attached_session
    }

    /// Whether this connection may list and switch sessions: whoami
    /// answered with a record whose principal is not a share link.
    #[must_use]
    pub fn can_switch_sessions(&self) -> bool {
        !self.failed && self.kernel.is_some() && self.share_link == Some(false)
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
    /// `None` when switching is not allowed now (a share link, the attach,
    /// a switch or a pane operation in flight, or `id` is already attached).
    pub fn switch_session_frame(&mut self, id: SessionId) -> Option<Vec<u8>> {
        let ready = self.can_switch_sessions()
            && self.attach_ready
            && self.switch.is_none()
            && !self.pane_pending();
        if !ready || self.attached_session == Some(id) {
            return None;
        }
        let listed = self.session_list().and_then(Result::ok)?;
        let pick = |id: Option<SessionId>| {
            listed
                .iter()
                .find(|session| Some(session.id) == id)
                .map(Picked::of)
        };
        let to = pick(Some(id))?;
        let from = pick(self.attached_session);
        self.switch = Some(Switch {
            phase: SwitchPhase::Detaching,
            to,
            from,
        });
        Some(encode(&FrameKind::Detach))
    }

    /// The session list reply; an `ATTACH` the server refused; and a
    /// switch's drain: the old session's frames are dropped until
    /// `DETACHED`, which sends the new `ATTACH`.
    pub(super) fn reduce_switch(&mut self, frame: &FrameKind) -> Option<Outcome> {
        match frame {
            FrameKind::CommandResult { request_id, result }
                if self.session_list_pending == Some(*request_id) =>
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
            FrameKind::Error {
                request_id: None,
                code: ErrorCode::SessionNotFound,
                message,
            } if self.awaiting_attached => return Some(self.attach_refused(message)),
            FrameKind::Attached { attach_id, .. } if *attach_id == self.attach_id => {
                self.switch_attached();
                return None;
            }
            _ => {}
        }
        let id = match &self.switch {
            Some(switch) if switch.phase == SwitchPhase::Detaching => switch.to.id,
            _ => return None,
        };
        match frame {
            FrameKind::Detached { reason, .. }
                if !matches!(
                    reason,
                    Some(DetachReason::AuthorizationRevoked | DetachReason::AuthorizationExpired)
                ) =>
            {
                self.reset_attach();
                if let Some(switch) = self.switch.as_mut() {
                    switch.phase = SwitchPhase::Attaching;
                }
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

    /// The switch's `ATTACHED` arrived: remember the session for redials
    /// (by key, which survives a rename) and tell the page.
    fn switch_attached(&mut self) {
        let Some(Switch { phase, to, from }) = self.switch.take() else {
            return;
        };
        self.switch_news = Some(match (phase, from) {
            (SwitchPhase::Returning, Some(from)) => SwitchNews::Returned(format!(
                "\"{}\" is gone; back on \"{}\"",
                to.name, from.name
            )),
            _ => {
                let wanted = to
                    .key
                    .map_or_else(|| to.name.clone(), |key| key.to_string());
                self.requested_session = Some(SessionPin::Switched(wanted));
                SwitchNews::Switched(to.name)
            }
        });
    }

    /// The server refused the `ATTACH` (`SESSION_NOT_FOUND`, no request id).
    /// A switch goes back to the session it left. A first attach names the
    /// missing `?session=`, or asks again without a stale switched pin.
    fn attach_refused(&mut self, message: &str) -> Outcome {
        self.awaiting_attached = false;
        match self.switch.take() {
            Some(Switch {
                phase: SwitchPhase::Attaching,
                to,
                from: Some(from),
            }) => {
                self.attach_id = self.attach_id.wrapping_add(1).max(1);
                let send = self.attach_frame(AttachTarget::ById(from.id));
                self.switch = Some(Switch {
                    phase: SwitchPhase::Returning,
                    to,
                    from: Some(from),
                });
                Outcome {
                    send: vec![send],
                    ..Outcome::default()
                }
            }
            Some(Switch { to, from, .. }) => {
                let from =
                    from.map_or_else(String::new, |from| format!(", and so is \"{}\"", from.name));
                self.protocol_failure(&format!("\"{}\" is gone{from} ({message})", to.name))
            }
            None => match self.requested_session.clone() {
                Some(SessionPin::Url(wanted)) => self.missing_session(&wanted, "on this server"),
                Some(SessionPin::Switched(_)) => Outcome {
                    send: vec![self.unpinned_discovery()],
                    ..Outcome::default()
                },
                None => {
                    self.refused = true;
                    self.protocol_failure(&format!(
                        "the server has no session to attach ({message}); reload once one exists"
                    ))
                }
            },
        }
    }

    /// Drop a switched pin whose session is gone and choose as usual.
    pub(super) fn unpinned_discovery(&mut self) -> Vec<u8> {
        self.requested_session = None;
        self.discovery_request()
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

    /// Learn from the whoami record whether this is a share link. No
    /// record leaves it unknown, which offers no other session.
    pub(super) fn learn_principal(&mut self, record: Option<&[u8]>) {
        self.share_link = record.map(|record| {
            serde_json::from_slice::<serde_json::Value>(record)
                .ok()
                .and_then(|record| record.get("principal")?.as_str().map(str::to_owned))
                .is_some_and(|principal| principal == SHARE_LINK_PRINCIPAL)
        });
    }

    /// The pinned session in `snapshot`, by name or by key.
    pub(super) fn requested_in(
        &self,
        snapshot: &SessionSnapshot,
    ) -> Option<(SessionId, Option<SessionKey>)> {
        let wanted = self.requested_session.as_ref()?.wanted();
        let key = SessionKey::parse(wanted);
        snapshot
            .sessions
            .iter()
            .find(|session| session.name == wanted || (key.is_some() && session.key == key))
            .map(|session| (session.id, session.key))
    }

    /// Stop: the page asked for a session it cannot find `place`.
    pub(super) fn missing_session(&mut self, wanted: &str, place: &str) -> Outcome {
        self.refused = true;
        self.protocol_failure(&format!(
            "{MISSING_SESSION} \"{wanted}\" {place}; nothing was created. \
             Check the name, or open the page without ?session="
        ))
    }
}
