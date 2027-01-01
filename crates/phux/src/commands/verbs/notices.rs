//! `phux notify-mode`: what a person hears of a block.

use std::process::ExitCode;

use phux_client::blocks::{LinkError, same};
use phux_client_core::blocks::Request;
use phux_core::block::Notices;
use serde_json::json;

use super::asks::at_of;
use super::tag::set;
use super::{Done, Server};
use crate::commands::{NotifyModeArg, NotifyModeArgs};

pub(super) async fn run(mut server: Server, args: NotifyModeArgs) -> Done {
    let (notices, word) = match args.mode {
        NotifyModeArg::On => (Notices::On, "on"),
        NotifyModeArg::UnreadOnly => (Notices::UnreadOnly, "unread-only"),
        NotifyModeArg::Off => (Notices::Off, "off"),
    };
    let found = set(&mut server, &args.target).await?;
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
