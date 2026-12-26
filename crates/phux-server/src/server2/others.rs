//! What a client asks about its own earlier requests, and about the other
//! clients.

use phux_core::OperationId;
use phux_core::block::{Op, answered};
use phux_protocol::v2::client::{DetachClients, ReceiptRead};
use phux_protocol::v2::server::AppliedOk;
use phux_protocol::wire::frame::ErrorCode;

use super::asks::{Answer, broken};
use super::host::Server;
use crate::edge2::{No, applied};

impl Server {
    /// What an earlier request of this caller did, as it was answered then.
    pub(super) fn receipt_read(&self, client: u32, ask: &ReceiptRead) -> Answer {
        let Some(one) = self.clients.get(&client) else {
            return Ok(());
        };
        let operation = OperationId::from_bytes(*ask.operation.as_bytes());
        if self.claimed.contains(&operation) {
            return Err(No::used());
        }
        let model = self.registry.model();
        let done = answered(model, operation, &one.caller).ok_or_else(|| {
            let why = "nothing is known of that request";
            No::new(ErrorCode::NotFound, "no_such_operation", why)
        })?;
        let mut applied = applied(&done, model, &one.viewer())?;
        let receipt = model.receipt(operation);
        applied.is_close = receipt.map(|receipt| matches!(receipt.op, Op::Close { .. }));
        one.out.say(AppliedOk {
            request_id: ask.request_id,
            applied: Box::new(applied),
        });
        Ok(())
    }

    /// Make the others leave that show this session, or any.
    pub(super) fn dismiss(&self, asker: u32, ask: &DetachClients) -> Answer {
        let Some(one) = self.clients.get(&asker) else {
            return Ok(());
        };
        let session = ask.session;
        let host = self.moment().host(&self.name, &one.viewer());
        for line in host.map_err(|why| broken(&why))?.clients {
            let shows = line.session.is_some() && (session.is_none() || line.session == session);
            let other = line.client.id != asker;
            if let Some(client) = self.clients.get(&line.client.id).filter(|_| shows && other) {
                client.out.dismiss();
            }
        }
        self.done(asker, ask.request_id);
        Ok(())
    }
}
