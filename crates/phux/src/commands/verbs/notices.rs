//! `phux notify-mode`: what a person hears of a block.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::Notices;
use phux_protocol::v2::words::Target;
use phux_protocol::wire::frame::ErrorCode;
use serde_json::json;

use super::aim::read;
use super::asks::at_of;
use super::change::Thing;
use super::tag::set;
use super::{Done, Refusal, Server};
use crate::commands::{NotifyModeArg, NotifyModeArgs};

pub(super) async fn run(mut server: Server, args: NotifyModeArgs) -> Done {
    let notices = args.mode.notices();
    let word = match args.mode {
        NotifyModeArg::On => "on",
        NotifyModeArg::UnreadOnly => "unread-only",
        NotifyModeArg::Off => "off",
    };
    // First, so that a block that is made meanwhile is not left out.
    let is_empty = of_session(&mut server, &args.target, notices).await?;
    let found = if is_empty {
        Vec::new()
    } else {
        set(&mut server, &args.target).await?
    };
    let mut names = Vec::with_capacity(found.len());
    for one in &found {
        let block = same(&one.block.block).map_err(LinkError::from)?;
        server.done(&Request::notices(block, notices)).await?;
        names.push(at_of(one.alias.0));
    }
    if !server.json {
        return Ok(ExitCode::SUCCESS);
    }
    Ok(crate::output::json(&json!({
        "schema_version": 1,
        "terminals": names,
        "mode": word,
    })))
}

/// Where the target is a session, change what is heard of the blocks made in it
/// from now on. Gives whether it is a session with nothing in it.
async fn of_session(server: &mut Server, target: &str, notices: Notices) -> Result<bool, Refusal> {
    if matches!(read(target)?.target, Target::Tag(_)) {
        return Ok(false);
    }
    let Thing::Session(session) = server.thing(target).await? else {
        return Ok(false);
    };
    let is_empty = server.view()?.blocks().next().is_none();
    match server
        .link
        .done(&Request::session_notices(session, notices))
        .await
    {
        // An older server can still change the blocks that are there.
        Err(LinkError::Refused(no)) if no.code == ErrorCode::Unsupported && !is_empty => {
            warn!("the server runs an older phux: blocks made in `{target}` later are not changed");
        }
        done => drop(done?),
    }
    Ok(is_empty)
}
