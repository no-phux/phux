//! To be on another computer, for a person who wants to.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use phux_client::attach::AttachError;
use phux_client::blocks::Link;
use tokio::runtime::Runtime;

use super::{Server, answers_within, attach, connect_within, done};
use crate::commands::attach::far::{Ends, Far, Takes, failed, linked};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::rec::RecordSpec;
use crate::commands::remote_target::Stopped;
use crate::commands::{build_cli_runtime, cli_runtime};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE};

/// How long a server that is started first has for its welcome.
const STARTS_WITHIN: Duration = Duration::from_secs(20);

/// How long its ports have to open after it has started, which they do last.
const OPENS_WITHIN: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);

/// `phux attach` on another computer, which has to run 2.0 too.
pub(crate) fn attach_there(
    computer: &str,
    session: Option<String>,
    stopped: Option<&Stopped>,
    rec: Option<&RecordSpec>,
) -> ExitCode {
    let runtime = match cli_runtime() {
        Ok(runtime) => runtime,
        Err(code) => return code,
    };
    let (far, link) = match enter(&runtime, computer, Ends::Never, stopped) {
        Ok(entered) => entered,
        Err(refusal) => return refusal.emit(false),
    };
    let server = Server {
        link,
        json: false,
        socket: far.socket().to_owned(),
        waits: false,
    };
    done(runtime, Ok(server), |server| {
        attach::there(server, computer, session, rec)
    })
}

/// The way to `computer` for a new session there. For a script no service is
/// set up over ssh.
pub(crate) fn begin_there(computer: &str, ends: Ends, for_script: bool) -> Result<Far, Refusal> {
    let runtime = build_cli_runtime().map_err(|why| {
        let message = format!("no connection can be made: {why}");
        Refusal::new(codes::CLI_ERROR, message, "", EXIT_FAILURE)
    })?;
    let stopped = (!for_script).then(|| Stopped::named(computer)).flatten();
    enter(&runtime, computer, ends, stopped.as_ref()).map(|(far, _)| far)
}

/// Go to `computer` for a person who wants to be there. If no server runs
/// there it is started, as it is here, and that is said. Of an address where
/// nobody answers `stopped` says how.
fn enter(
    runtime: &Runtime,
    computer: &str,
    ends: Ends,
    stopped: Option<&Stopped>,
) -> Result<(Far, Link), Refusal> {
    let greet = |far: Far, within| {
        let link = runtime.block_on(connect_within(far.socket(), within));
        let link = link.map_err(|why| match why.err.code {
            codes::UNSUPPORTED_SERVER => why,
            _ => failed(computer, &AttachError::Disconnected),
        });
        link.map(|link| (far, link))
    };
    let open = || Far::open(computer, Takes::Targets, ends);
    let stopped = stopped.filter(|it| it.is_at_an_address() && linked(computer).is_none());
    let far = match (open(), stopped) {
        (Err(why), Some(stopped)) if is_unanswered(&why) => {
            return greet(wake(open, stopped, &why)?, STARTS_WITHIN);
        }
        (far, _) => far?,
    };
    match greet(far, answers_within()) {
        Err(why) if why.err.code == codes::NO_SERVER && linked(computer).is_none() => {}
        greeted => return greeted,
    }
    let far = Far::start(computer, Takes::Targets, ends)?;
    let entered = greet(far, STARTS_WITHIN)?;
    info!("started phux on {computer}");
    Ok(entered)
}

/// Nobody was there. Whoever refuses the sign-in, or has another key, was.
fn is_unanswered(why: &Refusal) -> bool {
    why.err.code == codes::TRANSPORT && why.exit == EXIT_UNREACHABLE
}

/// Start the server of a computer that did not answer, which is `unanswered`,
/// and dial until its ports are open.
fn wake(
    open: impl Fn() -> Result<Far, Refusal>,
    stopped: &Stopped,
    unanswered: &Refusal,
) -> Result<Far, Refusal> {
    stopped
        .start_as_it_is()
        .map_err(|why| stopped.not_started(unanswered, &why))?;
    let started = Instant::now();
    loop {
        match open() {
            Err(why) if !is_unanswered(&why) => return Err(why),
            Err(why) if started.elapsed() >= OPENS_WITHIN => return Err(stopped.not_reached(why)),
            Err(_) => std::thread::sleep(LOOK_AGAIN),
            opened => return opened,
        }
    }
}
