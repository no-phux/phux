//! One request to a keeper and its reply, or what its silence can mean.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::UnixStream;

use super::REPLY_TIMEOUT;
use super::lifeline::{Patience, await_reply};
use crate::error::Error;
use crate::wire::{Fault, MAX_LINE, Response};

/// Why an exchange gave no reply.
#[derive(Debug)]
pub(super) enum Failed {
    /// The keeper closed the connection without one. It may have carried the
    /// request out, unless it is known to have stopped reading.
    Unanswered(Error),
    /// The keeper is this other build. It did nothing and is leaving.
    Stale(String),
    Other(Error),
}

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

impl From<Failed> for Error {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Unanswered(error) | Failed::Other(error) => error,
            Failed::Stale(keeper) => Self::OtherBuild { keeper },
        }
    }
}

/// [`Failed::Stale`] is an explicit incompatibility acknowledgement, never a
/// missing reply.
pub(super) fn classify_reply(response: Response) -> Result<Response, Failed> {
    match response {
        Response::Fault(Fault::Stale { keeper }) => Err(Failed::Stale(keeper)),
        Response::Fault(fault) => Err(Failed::Other(fault.into())),
        response => Ok(response),
    }
}

/// The patience of an ordinary call: a reply within [`REPLY_TIMEOUT`].
pub(super) const fn prompt() -> Patience<'static> {
    Patience {
        reply: REPLY_TIMEOUT,
        lifeline: None,
    }
}

pub(super) fn exchange(
    stream: &UnixStream,
    line: &str,
    patience: Patience<'_>,
) -> Result<Response, Failed> {
    let broken = |err: std::io::Error| {
        let closed = matches!(
            err.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::NotConnected
        );
        let error = Error::Keeper(format!("exchange failed: {err}"));
        if closed {
            Failed::Unanswered(error)
        } else {
            Failed::Other(error)
        }
    };
    // macOS refuses a timeout once the keeper has closed its end. Nothing blocks
    // then either.
    let or_closed = |set: std::io::Result<()>| match set {
        Err(err) if err.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) => Ok(()),
        set => set,
    };
    or_closed(stream.set_read_timeout(Some(patience.reply))).map_err(broken)?;
    or_closed(stream.set_write_timeout(Some(REPLY_TIMEOUT))).map_err(broken)?;
    let mut writer = stream;
    // A leaving keeper may have answered before this was sent, and closed.
    let unsent = match writer.write_all(line.as_bytes()).map_err(broken) {
        Err(Failed::Unanswered(error)) => Some(error),
        sent => sent.map(|()| None)?,
    };
    await_reply(stream, patience)?;
    let mut reply = String::new();
    let read = BufReader::new(stream.take(MAX_LINE)).read_line(&mut reply);
    if let Some(error) = unsent.filter(|_| reply.is_empty()) {
        return Err(Failed::Unanswered(error));
    }
    read.map_err(broken)?;
    if reply.is_empty() {
        let error = Error::Keeper("keeper closed the connection".to_owned());
        return Err(Failed::Unanswered(error));
    }
    serde_json::from_str(&reply)
        .map_err(|err| Error::Keeper(format!("unreadable reply: {err}")).into())
}
