//! `phux clipboard`, for a program in any block. The client of
//! the person who has that block in front does it, if their config lets it.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_protocol::v2::host::clipboard::{COPY, Copied, PASTE, Paste};
use phux_protocol::wire::frame::ErrorCode;
use serde_json::Value;

use super::{Done, EXIT_FAILURE, EXIT_USAGE, Refusal, Server, codes};
use crate::commands::cli::{ClipboardAction, ClipboardArgs};
use crate::commands::clipboard::{prints, stdin_text};
use crate::commands::update::handoff::command_at;

pub(super) async fn run(mut server: Server, args: ClipboardArgs) -> Done {
    let Some(own) = server.own_block().await? else {
        let message = "this does not run in a pane, so it is nobody's clipboard";
        let remedy = "run it in one";
        return Err(Refusal::new(
            codes::USAGE_ERROR,
            message,
            remedy,
            EXIT_USAGE,
        ));
    };
    let block = own.block.block;
    let (method, asked) = match args.action {
        ClipboardAction::Copy => {
            let text = stdin_text()?;
            (COPY, serde_json::to_value(Copied { block, text }))
        }
        ClipboardAction::Paste => (PASTE, serde_json::to_value(Paste { block })),
    };
    let asked =
        asked.map_err(|why| Refusal::new(codes::CLI_ERROR, why.to_string(), "", EXIT_FAILURE))?;
    let said = match server.link.call_host(method, &asked).await {
        Err(LinkError::Refused(no)) if no.code == ErrorCode::NotFound => {
            let version = server.link.version();
            return Err(Refusal::new(
                codes::UNSUPPORTED_SERVER,
                format!("the server runs an older phux ({version}), which reaches no clipboard"),
                format!("`{}` takes it along", command_at(&server.socket)),
                EXIT_FAILURE,
            ));
        }
        // As on 1.x, a no of the person is no wrong use.
        said => said.map_err(|why| {
            let mut no = Refusal::from(why);
            no.exit = EXIT_FAILURE;
            no
        })?,
    };
    if let Value::String(text) = said {
        prints(text.as_bytes())?;
    }
    Ok(ExitCode::SUCCESS)
}
