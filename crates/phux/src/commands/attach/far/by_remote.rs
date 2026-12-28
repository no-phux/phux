//! A verb that names its server with `--remote`.

use std::process::ExitCode;

use super::{Ends, Far, Takes, targets};
use crate::commands::Command;

/// `--remote BOX`. No command dials anything itself.
pub(super) fn open(command: &mut Command) -> Result<Option<Far>, ExitCode> {
    // A UI that is shown over the way ends by itself.
    let ends = match command {
        Command::New(args) if !args.json => Ends::Never,
        Command::Forward(args) => Ends::of_forward(args),
        _ => Ends::OnEvery,
    };
    let Some((remote, json)) = targets::remote(command) else {
        return Ok(None);
    };
    let Some(computer) = remote.take() else {
        return Ok(None);
    };
    let far = match command {
        Command::New(_) => crate::commands::verbs::begin_there(&computer, ends, json),
        _ => Far::open(&computer, Takes::Targets, ends),
    };
    far.map(Some).map_err(|refusal| refusal.emit(json))
}
