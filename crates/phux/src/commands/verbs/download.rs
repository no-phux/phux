//! `phux download`.

use std::process::ExitCode;

use phux_client::blocks::LinkError;
use phux_client::download::{CHUNK, DownloadRequest, Refusal, download_with};
use phux_protocol::v2::host::FileAsked;
use tokio::time::Instant;

use super::{Done, EXIT_FAILURE, Server, codes};
use crate::commands::DownloadArgs;
use crate::commands::download::{print_receipt, request};
use crate::commands::json_err::Refusal as Said;
use crate::output::quoted;

/// What to read and where to put it.
pub(super) fn asked(args: &DownloadArgs, json: bool) -> Result<DownloadRequest, ExitCode> {
    request(&args.source, args.local.clone(), args.force, json)
}

pub(super) async fn run(mut server: Server, args: DownloadArgs) -> Done {
    let deadline = Instant::now() + args.timeout.get();
    let request = match asked(&args, server.json) {
        Ok(request) => request,
        Err(code) => return Ok(code),
    };
    if let Some(host) = &request.host {
        // One that is known was dialed before.
        let message = format!("no computer called {} is known here", quoted(host));
        let remedy = "`phux host ls` lists those that are";
        let code = codes::NO_SUCH_TARGET;
        return Err(Said::new(code, message, remedy, EXIT_FAILURE));
    }
    let path = request.remote_path.clone();
    let receipt = download_with(request, deadline, async |offset| {
        let asked = FileAsked {
            path: path.clone(),
            offset,
            max_bytes: CHUNK,
        };
        match server.link.read_file(&asked).await {
            Ok(piece) => Ok(Ok(piece)),
            Err(LinkError::Refused(no)) => Ok(Err(Refusal {
                code: Some(no.code.as_wire()),
                message: no.message,
            })),
            Err(why) => Err(why),
        }
    })
    .await?;
    Ok(print_receipt(&receipt, server.json))
}
