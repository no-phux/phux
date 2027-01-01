//! What waits until the owner approves it: `approvals`,
//! `approve` and `deny`.

use phux_client::approvals::Decision;
use phux_client::blocks::LinkError;
use phux_protocol::ids::ApprovalId;
use phux_resource::now_unix_ms;

use super::{Done, Server};
use crate::commands::approvals::{
    confirmation_prompt, not_pending, print_approvals, print_decided, read_id,
};
use crate::commands::confirm::confirmed_for;
use crate::commands::{ApproveArgs, DenyArgs};
use std::process::ExitCode;

pub(super) async fn list(mut server: Server) -> Done {
    print_approvals(server.json, &server.link.approvals().await?);
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn approve(mut server: Server, args: ApproveArgs) -> Done {
    let id = read_id("approve", &args.id)?;
    if !args.yes {
        let waits = server.link.approvals().await?;
        let shown = waits.iter().find(|one| one.id == args.id);
        let prompt = confirmation_prompt(shown.ok_or_else(not_pending)?, now_unix_ms());
        if let Err(code) = confirmed_for(server.json, false, &prompt) {
            return Ok(code);
        }
    }
    decide(server, id, Decision::Approve).await
}

pub(super) async fn deny(server: Server, args: DenyArgs) -> Done {
    let id = read_id("deny", &args.id)?;
    decide(server, id, Decision::Deny).await
}

async fn decide(mut server: Server, id: ApprovalId, decision: Decision) -> Done {
    let done = server.link.approve(id, decision == Decision::Approve).await;
    done.map_err(|why| match why {
        LinkError::Refused(no) if no.refusal.as_ref().is_some_and(|no| no.reason == "refused") => {
            not_pending()
        }
        why => why.into(),
    })?;
    Ok(print_decided(server.json, id, decision))
}
