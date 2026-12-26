//! `wait`: answered once something was written in the checkout.

use std::path::PathBuf;
use std::time::Duration;

use phux_protocol::checkout::CheckoutAnswer;
use tokio::sync::Semaphore;
use tokio::time::Instant;

/// How long an answer waits for news. Under a hub's limit for a command.
const WAIT: Duration = Duration::from_secs(20);
/// The least time between two looks.
const PAUSE: Duration = Duration::from_secs(1);
/// A look that takes long is taken less often: a twentieth of the time.
const REST: u32 = 20;
/// Looks at once, for all waits on this server.
static LOOKS: Semaphore = Semaphore::const_new(2);

/// The state of the checkout that `folder` is in, or of `path`: at once when
/// it is not `seen`, else when it changes or after [`WAIT`]. The folder is asked
/// for each time, as a shell may go to another.
pub(super) async fn wait(
    folder: impl AsyncFn() -> Option<PathBuf>,
    seen: &str,
    path: Option<PathBuf>,
) -> CheckoutAnswer {
    let until = Instant::now() + WAIT;
    loop {
        let begun = Instant::now();
        let stamp = look(folder().await, path.clone()).await;
        let now = Instant::now();
        if stamp != seen || now >= until {
            return CheckoutAnswer::Stamp { stamp };
        }
        let rest = PAUSE.max((now - begun) * REST);
        tokio::time::sleep_until(until.min(now + rest)).await;
    }
}

async fn look(folder: Option<PathBuf>, path: Option<PathBuf>) -> String {
    let turn = LOOKS.acquire().await;
    tokio::task::spawn_blocking(move || {
        // Held until the work is done, also when the client is gone.
        let _turn = turn;
        phux_git::checkout::stamp(folder.as_deref(), path.as_deref())
    })
    .await
    .unwrap_or_default()
}
