//! `phux launch`.
//!
//! The template is resolved as on 1.x. Only the last step differs: the block
//! is made through the same function as `phux spawn`.

use super::open::{self, ToMake};
use super::{Done, Server, codes, no_acp};
use crate::commands::LaunchArgs;
use crate::commands::launch::{self, Ready};
use crate::exit_codes::EXIT_FAILURE;

pub(super) async fn run(mut server: Server, args: LaunchArgs) -> Done {
    match launch::prepare(args) {
        Ready::Done(code) => Ok(code),
        Ready::Native => Err(no_acp()),
        Ready::Terminal(ready) => place(&mut server, *ready).await,
    }
}

async fn place(server: &mut Server, ready: launch::TerminalReady) -> Done {
    let restore = ready.restore().map_err(|err| {
        let message = format!("could not encode agent session provenance: {err}");
        super::Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    let at = open::where_to(
        server,
        ready.target.as_deref(),
        None,
        ready.split,
        ready.ratio,
    )
    .await?;
    let argv = ready.argv().to_vec();
    let made = open::make_terminal(
        server,
        ToMake {
            argv: argv.clone(),
            cwd: Some(ready.cwd().to_path_buf()),
            env: ready.env(),
            restore,
            keep: false,
            notices: None,
            parent: None,
            operation: None,
            at: Ok(at),
        },
    )
    .await?;
    let id = pane_id(&made)?;
    let selector = format!("@{id}");
    Ok(launch::report_launched(
        &ready.resolved,
        &argv,
        &selector,
        id,
        ready.json,
    ))
}

pub(super) fn pane_id(made: &open::Made) -> Result<u32, super::Refusal> {
    let Some(id) = made.terminal_id else {
        let message = "the block was made and has already gone";
        return Err(super::Refusal::new(
            codes::CLI_ERROR,
            message,
            "",
            EXIT_FAILURE,
        ));
    };
    u32::try_from(id).map_err(|_| {
        let message = "the block's number does not fit";
        super::Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })
}
