//! `wait`: answered once something was written in the checkout.

use std::path::PathBuf;
use std::time::Duration;

use phux_protocol::checkout::CheckoutAnswer;

use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::resource::ResourceHandle;

/// How long an answer waits for news. Under a hub's limit for a command.
const WAIT: Duration = Duration::from_secs(20);
/// The least time between two looks.
const PAUSE: Duration = Duration::from_secs(1);
/// A look that takes long is taken less often: a twentieth of the time.
const REST: u32 = 20;
/// Looks at once, for all waits on this server.
static LOOKS: Semaphore = Semaphore::const_new(2);

/// The state of the checkout that the pane is in, or of `path`: at once when
/// it is not `seen`, else when it changes or after [`WAIT`].
pub(super) async fn wait(
    handle: &ResourceHandle,
    seen: &str,
    path: Option<PathBuf>,
) -> CheckoutAnswer {
    let until = Instant::now() + WAIT;
    loop {
        let begun = Instant::now();
        let stamp = look(handle, path.clone()).await;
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
