//! A one-operation local-owner review connection, shared by native bindings.
//! Call on a worker thread. No reconnect, refreshed recipe, or automatic approval.
use crate::{Target, Transport, session::Session};
use phux_protocol::ids::{OperationId, ResourceKey, Revision};
use phux_protocol::native_agent::{
    NativeRequest, NativeRequestPayload, relaunch::RelaunchApproval,
};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

/// Retains the exact inert host proposal and its original owner connection.
/// Dropping it cancels review without admitting execution.
pub struct RelaunchReview {
    runtime: tokio::runtime::Runtime,
    session: Session,
    approval: RelaunchApproval,
    document: String,
}

impl std::fmt::Debug for RelaunchReview {
    // Recipe, environment and session details stay out of logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelaunchReview").finish_non_exhaustive()
    }
}

impl RelaunchReview {
    /// Prepare one local-owner review; no execution is admitted.
    ///
    /// # Errors
    /// Remote transports, unavailable/unsupported peers and host refusals fail
    /// closed. This synchronous entry belongs on a native worker, not a UI loop.
    pub fn prepare(
        target: &Target,
        operation: OperationId,
        resource: ResourceKey,
        expected: Revision,
    ) -> Result<Self, String> {
        if !matches!(target.transport, Transport::Uds(_)) {
            return Err("A stopped pane can be restarted only from this computer.".into());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let (session, approval) = runtime.block_on(async {
            let mut session = Session::connect_target(
                target,
                "phux-raw-recipe-review".into(),
                crate::session::control_caps(),
            )
            .await
            .map_err(|error| error.to_string())?;
            let request = NativeRequestPayload::new(NativeRequest::PrepareRelaunch {
                operation,
                resource,
                expected,
            })?;
            let (reply, _) = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                session.request(1, Command::NativeAgent { request }),
            )
            .await
            .map_err(|_| "phux took too long to read the saved command. Nothing was started.".to_owned())?
            .map_err(|error| error.to_string())?
            .into_parts();
            let CommandResult::OkWith(CommandValue::Json(json)) = reply else {
                return Err(format!("phux couldn't read the saved command: {}.", reply_words(&reply)));
            };
            let approval: RelaunchApproval =
                serde_json::from_str(&json).map_err(|error| error.to_string())?;
            if approval.operation != operation
                || approval.resource != resource
                || approval.expected != expected
            {
                return Err("phux read a different saved command than the one asked for. Nothing was started.".into());
            }
            Ok::<_, String>((session, approval))
        })?;
        let document =
            serde_json::to_string_pretty(&approval).map_err(|error| error.to_string())?;
        Ok(Self {
            runtime,
            session,
            approval,
            document,
        })
    }

    /// What the person approves, in plain lines ([`RelaunchApproval::summary`]).
    #[must_use]
    pub fn summary(&self) -> Vec<String> {
        self.approval.summary()
    }

    /// The complete escaped JSON document the owner must review, without clipping.
    #[must_use]
    pub fn document(&self) -> &str {
        &self.document
    }

    /// Consume an explicit owner decision for exactly the displayed document.
    /// No boolean, altered document, reconnect or conflict-refresh is accepted.
    ///
    /// # Errors
    /// Changed documents are not sent. Transport failure is an unknown outcome
    /// carrying the original operation, never permission to replay fresh intent.
    pub fn approve(mut self, reviewed_document: &str) -> Result<CommandResult, String> {
        if reviewed_document != self.document {
            return Err("The saved command changed. Nothing was started.".into());
        }
        let operation = self.approval.operation;
        let request = NativeRequestPayload::new(NativeRequest::ApproveRelaunch {
            approval: self.approval,
        })?;
        self.runtime.block_on(async {
            // The operation id stays in the words for support; a retry
            // without checking could start the command twice.
            let unknown = |why: &str| format!("phux lost track of the restart ({why}), so it may have started. Check the pane before trying again. Operation {}.", operation.to_hex());
            let reply = tokio::time::timeout(std::time::Duration::from_secs(30),
                self.session.request(2, Command::NativeAgent { request })).await
                .map_err(|_| unknown("no answer in 30 seconds"))?
                .map_err(|error| unknown(&error.to_string()))?.into_parts().0;
            if matches!(&reply, CommandResult::Accepted { operation: acknowledged } if *acknowledged != operation)
                || matches!(&reply, CommandResult::OkWith(CommandValue::Committed(receipt)) if receipt.operation != operation) {
                return Err(unknown("the server answered for another request"));
            }
            Ok(reply)
        })
    }
}

/// A reply that isn't a proposal, as the reason it isn't.
fn reply_words(reply: &CommandResult) -> String {
    match reply {
        CommandResult::Refused(refusal) => phux_client_core::org_ops::refusal_sentence(refusal),
        CommandResult::Error { message, .. } => message.clone(),
        _ => "the server's answer wasn't one phux understands".to_owned(),
    }
}
