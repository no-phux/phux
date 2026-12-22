//! `phux clipboard`: copy to or paste from the clipboard of the person typing
//! in this pane (`docs/scripting.md#the-clipboard`).

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::connection::Connection;
use phux_protocol::caps::ServerFeatureExt2;
use phux_protocol::clipboard::{CLIPBOARD_SECS, ClipboardOp};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, ErrorCode, MAX_CLIPBOARD_TEXT,
};

use crate::commands::cli::{ClipboardAction, ClipboardArgs};
use crate::commands::ctx;
use crate::commands::json_err::{Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_USAGE};

/// The server answers a paste within [`CLIPBOARD_SECS`]; the rest is for the
/// trip.
const REPLY_DEADLINE: Duration = Duration::from_secs(CLIPBOARD_SECS + 10);

pub(crate) fn run(args: &ClipboardArgs, socket: Option<PathBuf>) -> ExitCode {
    ctx::run_local(socket, false, |ctx| {
        let own = crate::environment::own_pane_on(ctx.socket());
        let pane = own.target().ok_or_else(|| {
            let remedy = "run it in a pane of the server it talks to";
            Refusal::new(
                codes::USAGE_ERROR,
                own.unconfirmed().map_or_else(
                    || "not running in a phux pane".to_owned(),
                    ToString::to_string,
                ),
                remedy,
                EXIT_USAGE,
            )
        })?;
        let op = match args.action {
            ClipboardAction::Copy => ClipboardOp::Copy {
                text: stdin_text()?,
            },
            ClipboardAction::Paste => ClipboardOp::Paste,
        };
        ctx.rt.block_on(async {
            let unreachable = |err| ctx.unreachable(&err, "clipboard");
            let mut conn = Connection::connect(ctx.socket())
                .await
                .map_err(unreachable)?;
            if !conn
                .server_features_ext2()
                .contains(ServerFeatureExt2::Clipboard)
            {
                return Err(refused(
                    codes::SERVER_TOO_OLD,
                    "this server can't reach a client's clipboard",
                ));
            }
            // A person may answer a paste.
            conn.set_reply_deadline(Some(REPLY_DEADLINE));
            let command = Command::Clipboard {
                terminal_id: ResourceId::local(pane),
                op,
            };
            let reply = conn.request(1, command).await.map_err(unreachable)?;
            match reply.into_parts().0 {
                CommandResult::OkWith(CommandValue::Bytes(text)) => {
                    let mut out = std::io::stdout().lock();
                    out.write_all(&text)
                        .and_then(|()| out.flush())
                        .map_err(|err| refused(codes::TRANSPORT, &err.to_string()))?;
                    Ok(ExitCode::SUCCESS)
                }
                CommandResult::Error { code, message } => {
                    let code = if code == ErrorCode::PermissionDenied {
                        codes::PERMISSION_DENIED
                    } else {
                        codes::TRANSPORT
                    };
                    Err(refused(code, &message))
                }
                _ => Ok(ExitCode::SUCCESS),
            }
        })
    })
}

/// Standard input as the text to copy: UTF-8, at most `MAX_CLIPBOARD_TEXT`.
fn stdin_text() -> Result<String, Refusal> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_CLIPBOARD_TEXT).unwrap_or(u64::MAX) + 1;
    std::io::stdin()
        .lock()
        .take(limit)
        .read_to_end(&mut bytes)
        .map_err(|err| refused(codes::TRANSPORT, &format!("reading standard input: {err}")))?;
    if bytes.len() > MAX_CLIPBOARD_TEXT {
        return Err(refused(
            codes::INPUT_TOO_LARGE,
            "standard input is over 1 MiB",
        ));
    }
    String::from_utf8(bytes).map_err(|_| refused(codes::USAGE_ERROR, "standard input is not UTF-8"))
}

fn refused(code: &'static str, message: &str) -> Refusal {
    Refusal::new(code, message, "", EXIT_FAILURE)
}
