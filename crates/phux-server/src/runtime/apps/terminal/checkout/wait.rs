//! `wait`: answered once something was written in the checkout.

use std::path::PathBuf;
use std::time::Duration;

use phux_protocol::checkout::{CheckoutAnswer, CheckoutRefusalCode};

use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};

use crate::resource::ResourceHandle;

/// How long an answer waits for news. Under a hub's limit for a command.
const WAIT: Duration = Duration::from_secs(20);
/// The least time between two looks.
const PAUSE: Duration = Duration::from_secs(1);
/// A look that takes long is taken less often: a twentieth of the time.
const REST: u32 = 20;
/// So much longer a look may take that began in time. One at a folder whose
/// computer is gone never ends.
const LATE: Duration = Duration::from_secs(5);
/// Looks at once, for all waits on this server.
static LOOKS: Semaphore = Semaphore::const_new(2);

/// The state of the checkout that the pane is in, or of `path`: at once when
/// it is not `seen`, else when it changes or after [`WAIT`].
pub(super) async fn wait(
    handle: &ResourceHandle,
    seen: &str,
    path: Option<PathBuf>,
) -> CheckoutAnswer {
    until_new(seen, async || look(handle, path.clone()).await).await
}

async fn until_new(seen: &str, look: impl AsyncFn() -> String) -> CheckoutAnswer {
    let until = Instant::now() + WAIT;
    loop {
        let begun = Instant::now();
        let Ok(stamp) = timeout_at(until + LATE, look()).await else {
            let why = "the folder does not answer";
            return super::refused(CheckoutRefusalCode::Timeout, why);
        };
        let now = Instant::now();
        if stamp != seen || now >= until {
            return CheckoutAnswer::Stamp { stamp };
        }
        let rest = PAUSE.max((now - begun) * REST);
        tokio::time::sleep_until(until.min(now + rest)).await;
    }
}

async fn look(handle: &ResourceHandle, path: Option<PathBuf>) -> String {
    // Asked each time, as the shell may go to another folder.
    let cwd = super::cwd(handle).await;
    let turn = LOOKS.acquire().await;
    tokio::task::spawn_blocking(move || {
        // Held until the work is done, also when the client is gone.
        let _turn = turn;
        phux_git::checkout::stamp(cwd.as_deref(), path.as_deref())
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_look_that_never_ends_is_refused() {
        let begun = Instant::now();
        let answer = until_new("x", std::future::pending::<String>).await;
        assert!(matches!(answer, CheckoutAnswer::Refused(_)), "{answer:?}");
        assert_eq!(begun.elapsed(), WAIT + LATE);
    }
}
