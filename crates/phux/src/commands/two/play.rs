//! `phux play` on a 2.0 server: the block it plays in, and the size of that.

use std::path::Path;
use std::process::ExitCode;

use phux_protocol::v2::terminal::SCREEN;

use super::open::{ToMake, make_terminal, where_to};
use super::{EXIT_FAILURE, Refusal, Two, codes, there};
use crate::commands::SpawnSplit;

/// Open a terminal that runs `argv`, beside `target`, else beside the block this
/// was typed in, else in a new tab. Gives its number, `@N`, or how the command
/// ends without one.
pub(crate) fn opens(
    socket: &Path,
    argv: Vec<String>,
    target: Option<&str>,
    (split, ratio): (SpawnSplit, f32),
) -> Result<u32, ExitCode> {
    let (runtime, two) = there(socket.to_owned(), false)?;
    let made = two.and_then(|mut two| {
        runtime.block_on(async {
            let own = two.own_block().await?.map(|_| "self");
            let want = ToMake {
                argv,
                cwd: None,
                env: Vec::new(),
                restore: None,
                keep: false,
                operation: None,
                at: where_to(&mut two, target.or(own), None, split, ratio).await,
            };
            make_terminal(&mut two, want).await
        })
    });
    let number = |made: super::open::Made| made.terminal_id.and_then(|id| id.try_into().ok());
    match made {
        Ok(made) => number(made).ok_or(ExitCode::FAILURE),
        Err(why) => Err(why.emit(crate::json_output_requested())),
    }
}

/// Give the block this runs in that many columns and rows, and say how many it
/// has then.
pub(crate) fn sizes(socket: &Path, size: (u16, u16)) -> Result<(u32, u32), ExitCode> {
    let (runtime, two) = there(socket.to_owned(), false)?;
    let sized = async |mut two: Two| {
        let nowhere = || Refusal::new(codes::CLI_ERROR, "this runs in no block", "", EXIT_FAILURE);
        let own = two.own_block().await?.ok_or_else(nowhere)?;
        Ok(two.sized(&own, SCREEN, size).await?)
    };
    let sized = two.and_then(|two| runtime.block_on(sized(two)));
    sized.map_err(|why| why.emit(crate::json_output_requested()))
}
