//! `phux pane link`: the link that shows a pane in the desktop app.

use std::process::ExitCode;

use serde_json::json;

use super::{Done, Server};
use crate::commands::attach::far::from_here;
use crate::commands::{PaneAction, PaneArgs};

pub(super) async fn run(mut server: Server, args: PaneArgs) -> Done {
    let PaneAction::Link { target, .. } = args.action;
    let found = server.own_or_read(target.as_deref()).await?;
    let id = from_here(found.alias.0).to_string();
    let link = format!("phux://pane/{id}");
    if server.json {
        return Ok(crate::output::json(&json!({ "id": id, "link": link })));
    }
    outln!("{link}");
    Ok(ExitCode::SUCCESS)
}
