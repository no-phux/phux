//! `phux reopen`: Undo Close from the command line (`REOPEN_CLOSED`).

use std::path::PathBuf;
use std::process::ExitCode;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue};

use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::EXIT_FAILURE;

pub(crate) fn run(json: bool, socket: Option<PathBuf>) -> ExitCode {
    ctx::run_local(socket, json, |ctx| {
        ctx.rt.block_on(async {
            let unreachable = |err| ctx.unreachable(&err, "reopen");
            let mut conn = Connection::connect(ctx.socket())
                .await
                .map_err(unreachable)?;
            if !conn
                .server_features_ext2()
                .contains(ServerFeatureExt2::UndoClose)
            {
                return Err(refused(
                    codes::SERVER_TOO_OLD,
                    "this server can't bring a closed pane back",
                ));
            }
            let reopen = Command::ReopenClosed { ids: Vec::new() };
            let reply = conn.request(1, reopen).await.map_err(unreachable)?;
            match reply.into_parts().0 {
                CommandResult::OkWith(CommandValue::ResourceId(pane)) => {
                    if json {
                        let reopened = serde_json::json!({ "terminal_id": pane.to_string() });
                        return Ok(crate::output::json(&reopened));
                    }
                    crate::output::line(format_args!("{pane}"));
                    Ok(ExitCode::SUCCESS)
                }
                CommandResult::Error { message, .. } => {
                    Err(refused(codes::NO_SUCH_TARGET, &message))
                }
                _ => Ok(ExitCode::SUCCESS),
            }
        })
    })
}

fn refused(code: &'static str, message: &str) -> Refusal {
    Refusal::new(code, message, "", EXIT_FAILURE)
}
