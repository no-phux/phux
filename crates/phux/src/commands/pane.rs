//! `phux pane link`: the `phux://pane/...` link a client opens to show a pane.

use std::path::PathBuf;
use std::process::ExitCode;

use phux_config::socket::default_socket_path;

use crate::commands::{PaneAction, PaneArgs, block_on};

pub(crate) fn run(args: PaneArgs, socket: Option<PathBuf>) -> ExitCode {
    let PaneAction::Link { json, target } = args.action;
    let socket = socket.unwrap_or_else(default_socket_path);
    let target = match super::resource::target_or_own(target, &socket) {
        Ok(target) => target,
        Err(refusal) => return refusal.emit(json.json),
    };
    block_on(async {
        let id = match super::resource::resolve(&socket, target.as_deref(), "pane link", json.json)
            .await
        {
            Ok(id) => id,
            Err(code) => return code,
        };
        let id = super::attach::far::address(&id);
        let link = format!("phux://pane/{id}");
        if json.json {
            crate::output::json(&serde_json::json!({ "id": id, "link": link }))
        } else {
            outln!("{link}");
            ExitCode::SUCCESS
        }
    })
}
