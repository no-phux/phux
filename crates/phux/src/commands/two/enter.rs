//! To be on another computer, for a person who wants to.

use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::blocks::Link;
use tokio::runtime::Runtime;

use super::{Two, answers_within, attach, connect_within, done};
use crate::commands::attach::far::{Ends, Far, Takes, failed, linked};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::rec::RecordSpec;
use crate::commands::{build_cli_runtime, cli_runtime};
use crate::exit_codes::EXIT_FAILURE;

/// How long a server that is started first has for its welcome.
const STARTS_WITHIN: Duration = Duration::from_secs(20);

/// `phux attach` on another computer, which has to run 2.0 too.
pub(crate) fn attach_there(
    computer: &str,
    session: Option<String>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let runtime = match cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let (far, link) = match enter(&runtime, computer, Ends::Never) {
        Ok(entered) => entered,
        Err(refusal) => return refusal.emit(false),
    };
    let two = Two {
        link,
        json: false,
        socket: far.socket().to_owned(),
    };
    done(runtime, Ok(two), |two| {
        attach::there(two, computer, session, rec)
    })
}

/// The way to `computer` for a new session there.
pub(crate) fn begin_there(computer: &str, ends: Ends) -> Result<Far, Refusal> {
    let runtime = build_cli_runtime().map_err(|why| {
        let message = format!("no connection can be made: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    enter(&runtime, computer, ends).map(|(far, _)| far)
}

/// Go to `computer` for a person who wants to be there. If no server runs
/// there it is started, as it is here, and that is said.
fn enter(runtime: &Runtime, computer: &str, ends: Ends) -> Result<(Far, Link), Refusal> {
    let greet = |far: Far, within| {
        let link = runtime.block_on(connect_within(far.socket(), within));
        let link = link.map_err(|why| match why.err.code {
            codes::UNSUPPORTED_SERVER => why,
            _ => failed(computer, &AttachError::Disconnected),
        });
        link.map(|link| (far, link))
    };
    let far = Far::open(computer, Takes::Targets, ends)?;
    match greet(far, answers_within()) {
        Err(why) if why.err.code == codes::NO_SERVER && linked(computer).is_none() => {}
        greeted => return greeted,
    }
    let far = Far::start(computer, Takes::Targets, ends)?;
    let entered = greet(far, STARTS_WITHIN)?;
    info!("started phux on {computer}");
    Ok(entered)
}
