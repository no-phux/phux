//! The server of this computer, for a verb that starts one when there is none.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::time::{Duration, Instant};

use phux_client::blocks::{Link, LinkError};
use phux_config::socket::{SocketState, probe_settled};
use tokio::runtime::Runtime;
use tokio::time::error::Elapsed;

use super::{answers_within, greeted, judged};
use crate::commands::build_cli_runtime;
use crate::commands::json_err::{Refusal, codes};
use crate::commands::server::{EnsureDisposition, ensure_server_unseeded};
use crate::exit_codes::EXIT_FAILURE;

/// How long a server that is dying may hang up on whoever wants the next one.
const DIES_WITHIN: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(20);
/// How long `phux server --ensure` waits for a greeting.
const ENSURED_WITHIN: Duration = Duration::from_millis(500);

const FIX_IT: &str = "fix that cause (`error.auto_start_error` with --json), then try again";

type Met<T> = Result<Result<T, LinkError>, Elapsed>;

pub(super) fn started(runtime: &Runtime, socket: &Path, json: bool) -> Result<Link, Refusal> {
    let ensure = || {
        ensure_server_unseeded(socket, json).map_err(|why| {
            let message = format!("no server at {}: {why}", socket.display());
            let mut refusal = Refusal::new(codes::NO_SERVER, message, FIX_IT, EXIT_FAILURE);
            refusal.err.auto_start_error = Some(why.to_string());
            refusal
        })
    };
    let within = answers_within();
    let (_, met) = outlive(
        ensure,
        || greet(runtime, socket, within),
        || is_there(socket),
    )?;
    judged(socket, within, met)
}

/// What `ensure` made sure of, for whoever connects next. One that is busy is
/// still there, so silence is no failure.
pub(crate) fn ensured(
    socket: &Path,
    ensure: impl FnMut() -> io::Result<EnsureDisposition>,
) -> io::Result<EnsureDisposition> {
    let runtime = build_cli_runtime()?;
    let greet = || greet(&runtime, socket, ENSURED_WITHIN);
    let (how, met) = outlive(ensure, greet, || is_there(socket))?;
    match met {
        Ok(Err(why)) if why.is_lost() || matches!(why, LinkError::Newer) => {
            Err(io::Error::other(why))
        }
        _ => Ok(how),
    }
}

fn greet(runtime: &Runtime, socket: &Path, within: Duration) -> Met<Link> {
    runtime.block_on(async { tokio::time::timeout(within, greeted(socket)).await })
}

fn is_there(socket: &Path) -> bool {
    probe_settled(socket) == SocketState::Live
}

/// Greet the server that `ensure` made sure of. One that is dying may still
/// accept, so it looks alive and then hangs up: wait until it is gone, and make
/// sure of the next. A refusal is an answer, and a server that was started just
/// now and falls is not started again.
fn outlive<T, E>(
    mut ensure: impl FnMut() -> Result<EnsureDisposition, E>,
    mut greet: impl FnMut() -> Met<T>,
    mut is_there: impl FnMut() -> bool,
) -> Result<(EnsureDisposition, Met<T>), E> {
    let mut how = ensure()?;
    let begun = Instant::now();
    loop {
        let met = greet();
        let is_lost = matches!(&met, Ok(Err(why)) if is_hung_up(why));
        let was_there = matches!(how, EnsureDisposition::Reused | EnsureDisposition::Joined);
        if !is_lost || !was_there || begun.elapsed() >= DIES_WITHIN {
            return Ok((how, met));
        }
        std::thread::sleep(LOOK_AGAIN);
        if !is_there() {
            how = ensure()?;
        }
    }
}

/// Whoever may not reach a server is told so at once.
fn is_hung_up(why: &LinkError) -> bool {
    let is_forbidden =
        matches!(why, LinkError::Unreached(why) if why.kind() == ErrorKind::PermissionDenied);
    why.is_lost() && !is_forbidden
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// How often a server was made sure of and greeted, when the first is found
    /// as `how` and answers as `why` says, and each later one is started.
    fn rounds(how: EnsureDisposition, why: fn() -> LinkError) -> (u32, u32, bool) {
        let (ensured, greeted) = (Cell::new(0), Cell::new(0));
        let ensure = || {
            ensured.set(ensured.get() + 1);
            let is_first = ensured.get() == 1;
            Ok::<_, ()>(if is_first {
                how
            } else {
                EnsureDisposition::DaemonStarted
            })
        };
        let greet = || {
            greeted.set(greeted.get() + 1);
            Ok(if ensured.get() == 1 {
                Err(why())
            } else {
                Ok(())
            })
        };
        // It is there for one more look.
        let is_there = || greeted.get() < 2;
        let met = outlive(ensure, greet, is_there);
        let is_met = matches!(met, Ok((_, Ok(Ok(())))));
        (ensured.get(), greeted.get(), is_met)
    }

    fn hangs_up() -> LinkError {
        LinkError::Io(ErrorKind::ConnectionReset.into())
    }

    #[test]
    fn one_that_was_there_and_hangs_up_is_outlived() {
        for how in [EnsureDisposition::Reused, EnsureDisposition::Joined] {
            assert_eq!(rounds(how, hangs_up), (2, 3, true), "{how:?}");
        }
    }

    #[test]
    fn a_refusal_is_not_asked_again() {
        let refuses = || LinkError::Nonsense("no".to_owned());
        assert_eq!(rounds(EnsureDisposition::Reused, refuses), (1, 1, false));
        let forbids = || LinkError::Unreached(ErrorKind::PermissionDenied.into());
        assert_eq!(rounds(EnsureDisposition::Reused, forbids), (1, 1, false));
    }

    #[test]
    fn one_that_was_just_started_and_falls_is_not_started_again() {
        let new = [
            EnsureDisposition::DaemonStarted,
            EnsureDisposition::SupervisedStarted,
        ];
        for how in new {
            assert_eq!(rounds(how, hangs_up), (1, 1, false), "{how:?}");
        }
    }
}
