//! What clients do that the audit log keeps.

use phux_core::actor::PrincipalId;
use phux_protocol::wire::frame::ErrorCode;
use serde_json::json;

use super::client::Client;
use super::host::Server;
use crate::audit::{self, AuditActor, Kind, Outcome};
use crate::edge2::No;
use crate::policy::principal_name;

/// What it proved to be, unless it is the owner at this computer.
pub(super) fn credential(one: &Client) -> Option<String> {
    let principal = &one.caller.actor.principal;
    matches!(principal, PrincipalId::Credential(_)).then(|| principal_name(principal).to_owned())
}

/// Who did it. Nobody is the server itself.
pub(super) fn actor(one: Option<&Client>) -> AuditActor {
    let mut actor = AuditActor::server();
    actor.credential = one.and_then(credential);
    actor
}

impl Server {
    /// Keep a record of a request that `client` had no right to.
    pub(super) fn record_refused(&self, client: u32, action: &str, no: &No) {
        if no.code != ErrorCode::PermissionDenied || !audit::enabled() {
            return;
        }
        let one = self.clients.get(&client);
        let name = one.map(|one| &one.name);
        let detail = json!({"client": client, "name": name, "reason": no.message});
        let kind = Kind::CommandRefused;
        audit::emit(kind, actor(one), action, None, Outcome::Denied, detail);
    }
}

/// Keep a record of a method that changes something: which, and how much came
/// with it, but not what.
pub(super) fn record_call(by: &Client, on: String, method: &str, bytes: usize) {
    if !audit::enabled() {
        return;
    }
    let detail = json!({"client": by.id, "name": by.name, "bytes": bytes});
    let actor = actor(Some(by));
    audit::emit(
        Kind::Command,
        actor,
        method,
        Some(on),
        Outcome::Allowed,
        detail,
    );
}
