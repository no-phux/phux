//! A session close the server has yet to answer. A server can refuse to end
//! a session (`TERMINATE`), or hold the request until someone approves it, so
//! the session stays listed until the answer is in, and the window says why
//! when it isn't closed.

use std::time::Duration;

use phux_client_core::org_ops::OrgOutcome;
use phux_client_core::org_ops::SubmitError;
use phux_client_runtime::Client;
use phux_client_runtime::approvals::Approval;
use phux_protocol::ids::{OperationId, ResourceId, SessionKey};
use phux_protocol::text::quoted;
use phux_protocol::wire::frame::{CommandResult, ErrorCode, Refusal};
use rune::Tx;

use super::{Desk, NoticeKind};

/// Seconds without an answer before the window says so, for a connection
/// that can't read the approval it waits on.
const QUIET: f64 = 2.0;

/// What a server says to a request its connection may not make.
const DENIED: &str = "permission denied";

/// The command a close was sent as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// `HOLD_CLOSE` that ends the session, by request id.
    Hold(u32),
    /// `SESSION_KILL`.
    Kill(OperationId),
}

#[derive(Debug, Clone)]
struct Ending {
    asked: Asked,
    session: SessionKey,
    name: String,
    /// The terminals a hold names.
    panes: Vec<ResourceId>,
    grace: Duration,
    /// The window clock when it was sent.
    since: f64,
    /// The wait was said.
    said: bool,
}

/// Every session close without an answer yet.
#[derive(Debug, Default)]
pub(super) struct Endings(Vec<Ending>);

impl Ending {
    /// Whether `approval` is this close, held for the connection `own`.
    fn waits_on(&self, approval: &Approval, own: Option<u32>) -> bool {
        let method = match self.asked {
            Asked::Hold(_) => "HOLD_CLOSE",
            Asked::Kill(_) => "SESSION_KILL",
        };
        // A server that doesn't list the session lists its panes.
        let pane = |id: &ResourceId| id.local_id().map(|id| format!("terminal:{id}"));
        let names = |subject: &String| {
            *subject == format!("session:{}", self.session)
                || self.panes.iter().filter_map(pane).any(|p| p == *subject)
        };
        approval.method == method
            && own == Some(approval.requester.client)
            && approval.subjects.iter().any(names)
    }

    fn waiting_text(&self) -> String {
        format!("Waiting for approval to close {}", quoted(&self.name))
    }

    fn quiet_text(&self) -> String {
        format!(
            "{} isn't closed yet: the server hasn't answered. It may be waiting for approval.",
            quoted(&self.name)
        )
    }
}

/// Why the server didn't end the session, with what to do about it for a
/// device paired before pairing gave `TERMINATE`.
fn refused_text(name: &str, outcome: &OrgOutcome) -> String {
    let not_allowed = match outcome {
        OrgOutcome::Refused(Refusal::Unauthorized { .. }) => true,
        OrgOutcome::Error { code, message } => {
            *code == ErrorCode::PermissionDenied && message == DENIED
        }
        _ => false,
    };
    let name = quoted(name);
    if not_allowed {
        return format!(
            "{name} not closed: this device may not end sessions. If it was paired with an older \
             phux, run `phux workload repair-paired ID` on the server (`phux workload list` shows \
             the ID), then reconnect."
        );
    }
    let why = super::outcome::outcome_words(outcome);
    format!("{name} not closed: {why}")
}

impl Desk {
    /// Whether the server was already asked to end `session`.
    pub(super) fn is_ending(&self, session: SessionKey) -> bool {
        (self.connection.receipts.endings.0.iter()).any(|ending| ending.session == session)
    }

    /// Follow the `HOLD_CLOSE` `request`, which ends `session` and the
    /// terminals `panes` once `grace` is over.
    pub(super) fn follow_hold(
        &mut self,
        request: u32,
        session: SessionKey,
        panes: Vec<ResourceId>,
        grace: Duration,
    ) {
        self.follow_ending(Asked::Hold(request), session, panes, grace);
    }

    /// Ask the server to end `session` at once.
    pub(super) fn ask_to_end(
        &mut self,
        client: &Client,
        session: SessionKey,
    ) -> Result<(), SubmitError> {
        if self.is_ending(session) {
            return Ok(());
        }
        let operation = client.with_control(|control| control.kill_session(session))?;
        self.follow_kill(operation, session);
        Ok(())
    }

    /// Follow the `SESSION_KILL` `operation` of `session`.
    pub(super) fn follow_kill(&mut self, operation: OperationId, session: SessionKey) {
        self.follow_ending(Asked::Kill(operation), session, Vec::new(), Duration::ZERO);
    }

    fn follow_ending(
        &mut self,
        asked: Asked,
        session: SessionKey,
        panes: Vec<ResourceId>,
        grace: Duration,
    ) {
        let name = (self.connection.topology.as_ref())
            .and_then(|topology| topology.session_keyed(&session))
            .map_or_else(|| "Session".to_owned(), |session| session.name.clone());
        self.connection.receipts.endings.0.push(Ending {
            asked,
            session,
            name,
            panes,
            grace,
            since: self.clock,
            said: false,
        });
    }

    fn take_ending(&mut self, asked: Asked) -> Option<Ending> {
        let endings = &mut self.connection.receipts.endings.0;
        let at = endings.iter().position(|ending| ending.asked == asked)?;
        let ending = endings.remove(at);
        let texts = [ending.waiting_text(), ending.quiet_text()];
        self.dismiss_notices(|notice| texts.contains(&notice.text));
        Some(ending)
    }

    /// The server's answer to a hold: the session leaves the window only now.
    pub(super) fn ending_result(
        &mut self,
        client: &Client,
        request: u32,
        result: &CommandResult,
    ) -> bool {
        let Some(ending) = self.take_ending(Asked::Hold(request)) else {
            return false;
        };
        if *result == CommandResult::Ok {
            self.session_held(client, ending.session, ending.panes, ending.grace);
        } else {
            let outcome = OrgOutcome::from_result(result);
            self.say(NoticeKind::Error, refused_text(&ending.name, &outcome));
        }
        true
    }

    /// The server's answer to a `SESSION_KILL`; its topology takes an ended
    /// session off the list.
    pub(super) fn ending_outcome(&mut self, operation: OperationId, outcome: &OrgOutcome) -> bool {
        let Some(ending) = self.take_ending(Asked::Kill(operation)) else {
            return false;
        };
        if !outcome.succeeded() {
            self.say(NoticeKind::Error, refused_text(&ending.name, outcome));
        }
        true
    }

    /// The server could not carry out a close it had held: what it says about
    /// that, with the session listed again.
    pub(super) fn close_kept(&mut self, message: &str) {
        let topology = (self.connection.client.as_ref()).and_then(|client| client.topology());
        if let Some(topology) = topology {
            self.connection.topology = Some(topology);
            self.hide_held_sessions();
        }
        let mut words = message.chars();
        let first = words.next().map(char::to_uppercase);
        let text: String = first.into_iter().flatten().chain(words).collect();
        self.say(NoticeKind::Error, format!("{text}."));
    }

    /// Say once for each close that it waits: for approval, or for a server
    /// that hasn't answered.
    pub(super) fn tend_endings(&mut self, tx: &mut Tx) -> bool {
        let own = (self.connection.view_size.own_client).map(phux_protocol::ids::ClientId::get);
        let approvals = &self.inbox.approvals;
        let mut waits = Vec::new();
        for ending in &mut self.connection.receipts.endings.0 {
            if ending.said {
                continue;
            }
            let left = ending.since + QUIET - self.clock;
            if approvals.iter().any(|held| ending.waits_on(held, own)) {
                waits.push(ending.waiting_text());
            } else if left <= 0.0 {
                waits.push(ending.quiet_text());
            } else {
                tx.wake_after(Duration::from_secs_f64(left));
                continue;
            }
            ending.said = true;
        }
        let said = !waits.is_empty();
        for text in waits {
            self.say(NoticeKind::Info, text);
        }
        said
    }

    /// The connection was replaced, and a server forgets what a lost one
    /// asked it to hold: whether these sessions closed is not known here.
    pub(super) fn forget_endings(&mut self) -> bool {
        let endings = std::mem::take(&mut self.connection.receipts.endings.0);
        for ending in &endings {
            let name = quoted(&ending.name);
            let text = format!(
                "The connection dropped before the server answered: {name} may still be open."
            );
            self.say(NoticeKind::Error, text);
        }
        !endings.is_empty()
    }
}
