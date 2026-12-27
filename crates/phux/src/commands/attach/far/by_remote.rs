//! A verb that names its server with `--remote`.

use std::process::ExitCode;

use phux_config::socket::{default_socket_path, is_line_two};

use super::{Ends, Far, Takes, linked, remote, targets};
use crate::commands::Command;
use crate::commands::json_err::Refusal;

/// `--remote BOX`, when the way to that computer is ssh or the server here. The
/// client of 2.0 dials nothing itself, so there it is every way.
pub(super) fn open(command: &mut Command) -> Result<Option<Far>, ExitCode> {
    // A UI that is shown over the way ends by itself.
    let ends = match command {
        Command::New(args) if !args.json => Ends::Never,
        Command::Forward(args) => Ends::of_forward(args),
        _ => Ends::OnEvery,
    };
    let is_forward = matches!(command, Command::Forward(_));
    let Some((remote, json)) = targets::remote(command) else {
        return Ok(None);
    };
    let is_two = is_line_two(&default_socket_path());
    // That of 1.x dials by itself.
    if is_forward && !is_two {
        return Ok(None);
    }
    let over = |name: &String| {
        is_two
            || remote::find(name).map_or_else(
                || linked(name).is_some(),
                |entry| entry.endpoint.starts_with("ssh://"),
            )
    };
    let Some(computer) = remote.take_if(|name| over(name)) else {
        return Ok(None);
    };
    let far = match command {
        Command::New(_) => begin(&computer, ends, json),
        _ => Far::open(&computer, Takes::Targets, ends),
    };
    far.map(Some).map_err(|refusal| refusal.emit(json))
}

/// The way for a session that a person makes there.
fn begin(
    computer: &str,
    ends: Ends,
    #[cfg_attr(not(feature = "line2"), expect(unused, reason = "2.0 asks"))] json: bool,
) -> Result<Far, Refusal> {
    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(&default_socket_path()) {
        return crate::commands::two::begin_there(computer, ends, json);
    }
    Far::start(computer, Takes::Targets, ends)
}
