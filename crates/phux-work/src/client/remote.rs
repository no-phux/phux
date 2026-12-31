//! Calls to a keeper on another host, and waits that outlast its server.

use std::os::fd::BorrowedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};

use super::exchange::classify_reply;
use super::lifeline::Patience;
use super::{Exchange, REPLY_TIMEOUT, encode_request};
use crate::endpoint::timespec;
use crate::error::Error;
use crate::wire::{Request, Response};

/// How long a wait that lost its hub looks for it: longer than an upgrade or a
/// restart takes.
const HUB_BACK_WITHIN: Duration = Duration::from_secs(60);
/// Between two tries. The first one gives a hub that is leaving time to go.
const PAUSE: Duration = Duration::from_millis(500);

pub(super) fn call(
    remote: &Arc<dyn Exchange>,
    mut request: Request,
    patience: Patience<'_>,
) -> Result<Response, Error> {
    let mut asked = Instant::now();
    let mut answer = ask(remote, &request, patience);
    let Some(mut left) = request.waits() else {
        // What was asked for may have been done.
        return answer.map_err(|why| match why {
            Error::HubLost(why) => Error::Keeper(why),
            why => why,
        });
    };
    if !matches!(answer, Err(Error::HubLost(_))) {
        return answer;
    }
    let mut lost = Instant::now();
    // A wait whose own time is over looks once more, for what came meanwhile.
    // One that was only to look, such as a hook's, is over.
    while !left.is_zero() && lost.elapsed() < HUB_BACK_WITHIN {
        pause(patience.lifeline)?;
        request.has_waited(asked.elapsed());
        asked = Instant::now();
        left = request.waits().unwrap_or_default();
        let patience = Patience {
            reply: left.saturating_add(REPLY_TIMEOUT),
            ..patience
        };
        answer = ask(remote, &request, patience);
        match &answer {
            Err(Error::NotAsked(_)) => {}
            // It was there in between.
            Err(Error::HubLost(_)) => lost = Instant::now(),
            _ => break,
        }
    }
    answer
}

fn ask(
    remote: &Arc<dyn Exchange>,
    request: &Request,
    patience: Patience<'_>,
) -> Result<Response, Error> {
    let line = encode_request(request)?;
    let reply = remote.exchange(&line, patience.reply, patience.lifeline)?;
    let response = serde_json::from_str(&reply)
        .map_err(|err| Error::Keeper(format!("unreadable reply: {err}")))?;
    Ok(classify_reply(response)?)
}

/// Sleep, unless the caller of this wait exits.
fn pause(lifeline: Option<BorrowedFd<'_>>) -> Result<(), Error> {
    let Some(lifeline) = lifeline else {
        std::thread::sleep(PAUSE);
        return Ok(());
    };
    let mut fds = [PollFd::from_borrowed_fd(lifeline, PollFlags::IN)];
    match rustix::event::poll(&mut fds, Some(&timespec(PAUSE))) {
        Ok(0) | Err(rustix::io::Errno::INTR) => Ok(()),
        Ok(_) => Err(Error::Keeper(
            "the waiting caller exited; nothing was taken".to_owned(),
        )),
        Err(err) => Err(Error::Keeper(format!(
            "wait: {}",
            std::io::Error::from(err)
        ))),
    }
}
