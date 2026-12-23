//! A view-only connection, such as a share link
//! (`docs/remote.md#sharing-a-session-read-only`): the server's whoami
//! record grants no `input`, so the page sends no input or resize and shows
//! a "Viewing" badge. The server refuses both regardless; this only keeps
//! the page from offering what it cannot do.

use phux_protocol::wire::frame::{FrameKind, Scope, WHOAMI_KEY};
use serde_json::Value;

use super::{Connection, Outcome, encode};

impl Connection {
    /// Ask the server what this connection may do.
    pub(super) fn whoami_request(&mut self) -> Vec<u8> {
        let request_id = self.next_pane_request();
        self.whoami_pending = Some(request_id);
        encode(&FrameKind::GetMetadata {
            request_id,
            scope: Scope::Global,
            key: WHOAMI_KEY.to_owned(),
        })
    }

    /// Learn from the whoami reply whether this connection is view-only.
    pub(super) fn reduce_whoami(&mut self, frame: &FrameKind) -> Option<Outcome> {
        let FrameKind::MetadataValue { request_id, value } = frame else {
            return None;
        };
        if self.whoami_pending != Some(*request_id) {
            return None;
        }
        self.whoami_pending = None;
        self.view_only = value.as_deref().is_some_and(grants_no_input);
        if let Some(record) = value.as_deref() {
            self.learn_principal(record);
        }
        Some(Outcome {
            panes: true,
            ..Outcome::default()
        })
    }

    /// Whether the server granted this connection no input.
    #[must_use]
    pub const fn view_only(&self) -> bool {
        self.view_only
    }
}

/// Whether a `phux.whoami/v1` record grants something and no `input`.
#[must_use]
pub fn grants_no_input(record: &[u8]) -> bool {
    let Ok(record) = serde_json::from_slice::<Value>(record) else {
        return false;
    };
    let Some(grants) = record.get("grant").and_then(Value::as_array) else {
        return false;
    };
    let types = |grant: &Value| {
        grant
            .get("verbs")
            .and_then(Value::as_array)
            .is_some_and(|verbs| verbs.iter().any(|verb| verb == "input"))
    };
    !grants.is_empty() && !grants.iter().any(types)
}
