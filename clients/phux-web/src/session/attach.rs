//! Choosing which session an untargeted connection attaches.
//!
//! A server advertising `ORGANIZATION` is asked for its organization page and
//! the connection opens the owner's designated Intake session. Any other
//! server is asked for its state and the connection opens its most recent
//! session. Neither path creates a session while one exists. A page that
//! names a session (`?session=`) skips both and attaches that one, by name
//! or key, or fails saying it is missing.

use super::*;
use phux_protocol::ids::{SessionId, SessionKey};
use phux_protocol::wire::frame::{OrgFilter, OrganizationPage, StateScope};
use phux_protocol::wire::info::SessionSnapshot;

/// The session a connection opens when the page names none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttachPreference {
    /// The owner's Intake session, where untargeted work lands. A server
    /// without `ORGANIZATION` has no Intake; the most recent session stands in.
    #[default]
    Intake,
    /// The most recently created session the server reports.
    MostRecent,
}

impl AttachPreference {
    /// Legacy public spelling of [`Self::Intake`].
    #[allow(non_upper_case_globals)]
    pub const Inbox: Self = Self::Intake;
}

/// Where the connection is in choosing its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Discovery {
    /// `HELLO_OK` has not arrived.
    Idle,
    /// Waiting for the `GET_ORGANIZATION` page that names Intake.
    Organization(u32),
    /// Waiting for the `GET_STATE` snapshot that lists the sessions.
    State(u32),
    /// The `ATTACH` is on the wire (or answered).
    Attaching,
}

impl Connection {
    /// Prefer Intake or the most recent session for the attach that
    /// follows `HELLO_OK`. Has no effect once the attach is chosen.
    pub fn set_attach_preference(&mut self, preference: AttachPreference) {
        self.attach_preference = preference;
    }

    /// Whether the server advertised `ORGANIZATION` in `HELLO_OK`.
    #[must_use]
    pub const fn organization_supported(&self) -> bool {
        self.organization
    }

    /// The first request after `HELLO_OK`: the organization page when the
    /// server has one and Intake is wanted, otherwise the server state.
    pub(super) fn discovery_request(&mut self) -> Vec<u8> {
        let request_id = self.next_pane_request();
        let intake = self.attach_preference == AttachPreference::Intake;
        if self.organization && intake && self.requested_session.is_none() {
            self.discovery = Discovery::Organization(request_id);
            encode(&FrameKind::Command {
                request_id,
                command: Command::GetOrganization {
                    filter: OrgFilter::Intake,
                    page_size: 0,
                    cursor: None,
                },
            })
        } else {
            self.state_request()
        }
    }

    fn state_request(&mut self) -> Vec<u8> {
        let request_id = self.next_pane_request();
        self.discovery = Discovery::State(request_id);
        encode(&FrameKind::Command {
            request_id,
            command: Command::GetState {
                scope: StateScope::Server,
            },
        })
    }

    /// Consume the reply to the discovery request, answering with the
    /// `ATTACH` (or the fallback request). Other frames pass through.
    pub(super) fn reduce_discovery_reply(&mut self, frame: &FrameKind) -> Option<Outcome> {
        let (request_id, result) = match frame {
            FrameKind::CommandResult { request_id, result } => (*request_id, Some(result)),
            FrameKind::Error {
                request_id: Some(request_id),
                ..
            } => (*request_id, None),
            _ => return None,
        };
        let send = match self.discovery {
            Discovery::Organization(pending) if pending == request_id => {
                match result {
                    Some(CommandResult::OkWith(CommandValue::OrganizationPage(page))) => {
                        self.intake_attach(page)
                    }
                    // A refused or failed read (a grant without INVENTORY, for
                    // one) still leaves the legacy state path to try.
                    _ => None,
                }
                .unwrap_or_else(|| self.state_request())
            }
            Discovery::State(pending) if pending == request_id => match result {
                Some(CommandResult::OkWith(CommandValue::State(snapshot))) => {
                    match (self.requested_session.clone(), self.requested_in(snapshot)) {
                        (None, _) => self.state_attach(snapshot),
                        (Some(_), Some((id, key))) => {
                            self.session_key = key;
                            self.attach_frame(AttachTarget::ById(id))
                        }
                        (Some(SessionPin::Url(wanted)), None) => {
                            return Some(self.missing_session(&wanted, "on this server"));
                        }
                        (Some(SessionPin::Switched(_)), None) => self.unpinned_discovery(),
                    }
                }
                // Without a readable state: a `?session=` name is asked for by
                // name, a key cannot be (no target names a key), a switched
                // pin is dropped, and otherwise the server's most recently
                // touched session. None of these creates a session.
                _ => match self.requested_session.clone() {
                    None => self.attach_frame(AttachTarget::Last),
                    Some(SessionPin::Switched(_)) => self.unpinned_discovery(),
                    Some(SessionPin::Url(wanted)) if SessionKey::parse(&wanted).is_some() => {
                        let place =
                            "this connection can look up (the server did not list its sessions)";
                        return Some(self.missing_session(&wanted, place));
                    }
                    Some(SessionPin::Url(wanted)) => {
                        self.attach_frame(AttachTarget::ByName(wanted))
                    }
                },
            },
            _ => return None,
        };
        Some(Outcome {
            send: vec![send],
            ..Outcome::default()
        })
    }

    /// Attach the designated Intake when the page names it, it is live on
    /// this server instance, and it holds work. Empty Intake falls through
    /// to the most recent session, so a browser never opens on nothing while
    /// a session with terminals exists.
    fn intake_attach(&mut self, page: &OrganizationPage) -> Option<Vec<u8>> {
        let intake = page.intake()?;
        let record = page.sessions.iter().find(|session| session.key == intake)?;
        if record.members == 0 {
            return None;
        }
        let live = record.live?;
        self.session_key = Some(intake);
        Some(self.attach_frame(AttachTarget::ById(live)))
    }

    fn state_attach(&mut self, snapshot: &SessionSnapshot) -> Vec<u8> {
        // `SessionInfo` carries no touch time, so creation time (then the
        // larger id) stands in for recency.
        let Some(recent) = snapshot
            .sessions
            .iter()
            .max_by_key(|session| (session.created_at_unix_secs, session.id.get()))
        else {
            // Legacy fallback: a server without ORGANIZATION has no Intake, and
            // an empty one has nothing to attach. Creating "default" here
            // keeps a fresh pre-organization server usable from the browser;
            // a server with any session never reaches this branch.
            return self.attach_frame(AttachTarget::CreateIfMissing {
                name: "default".to_owned(),
                command: None,
                cwd: None,
            });
        };
        self.session_key = recent.key;
        let id: SessionId = recent.id;
        self.attach_frame(AttachTarget::ById(id))
    }

    pub(super) fn attach_frame(&mut self, target: AttachTarget) -> Vec<u8> {
        self.discovery = Discovery::Attaching;
        self.awaiting_attached = true;
        encode(&FrameKind::Attach {
            attach_id: self.attach_id,
            target,
            viewport: self.viewport(),
            request_scrollback: true,
            scrollback_limit_lines: HISTORY_LINES,
            role_policy: None,
        })
    }

    /// Remember the attached session's key from the `ATTACHED` snapshot, for
    /// the organization commands a kill sends.
    pub(super) fn learn_session_key(&mut self, snapshot: &SessionSnapshot) {
        self.attached_session = Some(snapshot.focused_session);
        self.awaiting_attached = false;
        let key: Option<SessionKey> = snapshot
            .sessions
            .iter()
            .find(|session| session.id == snapshot.focused_session)
            .and_then(|session| session.key);
        if key.is_some() {
            self.session_key = key;
        }
    }
}
