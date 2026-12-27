//! What waits on a computer until its owner says yes. The server tells it to
//! the owner's own devices only, and answers anew whenever it is another list.

use std::collections::BTreeMap;

use phux_client::blocks::Once;
use phux_protocol::approvals::Approval;
use phux_protocol::v2 as wire;
use phux_protocol::v2::host::{APPROVALS, ApprovalsAnswer, ApprovalsAsked, JSON};
use phux_protocol::v2::server::ToClient;

use super::Two;
use super::given::What;

/// The list, and the request that waits for the next one.
#[derive(Debug, Default)]
pub(crate) struct Approvals {
    list: Vec<Approval>,
    listens: Option<u32>,
    /// The decisions that are on their way, by what they are about.
    decided: BTreeMap<String, wire::OperationId>,
}

impl Approvals {
    /// What the person can decide now, the oldest first.
    pub(crate) fn list(&self) -> &[Approval] {
        &self.list
    }

    pub(super) fn is_over(&mut self, operation: wire::OperationId) {
        self.decided.retain(|_, sent| *sent != operation);
    }
}

impl Two {
    /// Have the list, or the next one after `seen`.
    pub(super) fn listen_for_approvals(&mut self, seen: Option<u64>) {
        let Ok(ask) = serde_json::to_vec(&ApprovalsAsked { seen }) else {
            return;
        };
        let ask = wire::Opaque::new(JSON, ask);
        self.approvals.listens = self.computer.call(wire::Target::Host, APPROVALS, ask);
    }

    /// Take the list. `false`: the message is about something else.
    pub(super) fn hear_approvals(&mut self, message: &ToClient) -> bool {
        let number = match message {
            ToClient::BlockResult(answer) => Some(answer.request_id),
            ToClient::Failed(failed) => failed.request_id,
            _ => None,
        };
        if number.is_none() || number != self.approvals.listens {
            return false;
        }
        self.approvals.listens = None;
        let answer = match message {
            ToClient::BlockResult(answer) => {
                serde_json::from_slice::<ApprovalsAnswer>(&answer.result.bytes).ok()
            }
            _ => None,
        };
        let seen = answer.as_ref().map(|answer| answer.seen);
        self.approvals.list = answer.map_or_else(Vec::new, |answer| answer.approvals);
        self.read += 1;
        // A server that tells it to no such device is asked once for each
        // connection. Nobody asked by hand, so that is not for the screen.
        if seen.is_some() {
            self.listen_for_approvals(seen);
        }
        true
    }

    pub(crate) fn has_approval(&self, id: &str) -> bool {
        self.approvals.list.iter().any(|one| one.id == *id)
    }

    pub(crate) fn is_deciding(&self, id: &str) -> bool {
        self.approvals.decided.contains_key(id)
    }

    /// Say yes or no to one, once.
    pub(crate) fn decide(&mut self, id: &str, approve: bool) {
        if self.is_deciding(id) {
            return;
        }
        self.stays();
        let id = id.to_owned();
        let decide = Once::Decide {
            id: id.clone(),
            approve,
        };
        let operation = self.once(What::Change, decide);
        self.approvals.decided.insert(id, operation);
    }
}
