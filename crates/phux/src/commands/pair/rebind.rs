//! Waiting for a restarted server to bind its listeners again.

use std::path::Path;
use std::time::{Duration, Instant};

use phux_client::attach::connection::Connection;

use super::{ListenerQueryError, live_listeners, no_live_server};

/// How long to wait for the restarted server to answer, and then for an
/// overlay listener to show up, after `phux upgrade` re-binds it.
const REBIND_WAIT: Duration = Duration::from_secs(15);
/// Once the restarted server is answering and still unbound, how long
/// overlay detection gets before the refusal names `--listen` / `--quic`.
const LISTENER_SETTLE: Duration = Duration::from_secs(3);
/// Cadence of the post-restart listener poll.
const REBIND_POLL: Duration = Duration::from_millis(100);
/// One `GET_STATE` during that poll. A wedged accept must not hold the wait.
const REBIND_QUERY_TIMEOUT: Duration = Duration::from_millis(500);

/// Re-exec the server so the config just written takes effect, then wait
/// until it answers again. Panes stay attached (`phux upgrade`).
pub(crate) fn rebind_server(socket: &Path) -> Result<(), String> {
    let runtime = crate::commands::build_cli_runtime()
        .map_err(|err| format!("could not build a runtime to wait for the server: {err}"))?;
    let before = ask(&runtime, socket).ok().and_then(|answer| answer.server);
    let outcome = crate::commands::upgrade::LiveUpgrade::new(socket, false).and_then(|mut env| {
        // Same consent as `phux upgrade` with no `--close-agent-sessions`:
        // a current server re-binds without a second question. Only a
        // server old enough to refuse while agent sessions exist asks again.
        crate::commands::upgrade::drive(
            &mut env,
            crate::commands::upgrade::Consent::detect(false),
            Some(socket),
        )
    });
    match outcome {
        Ok(crate::commands::upgrade::UpgradeAck::Upgrading) => {
            wait_for_rebind(&runtime, socket, before.as_deref())
        }
        Ok(
            crate::commands::upgrade::UpgradeAck::Refused(message)
            | crate::commands::upgrade::UpgradeAck::Unexpected(message),
        ) => Err(format!(
            "could not restart the server to bind a listener: {message}"
        )),
        Err(err) => Err(format!(
            "could not restart the server at {} to bind a listener: {err}",
            socket.display()
        )),
    }
}

/// One poll of the restarting server's listeners.
#[derive(Clone, Copy)]
enum ListenerProbe {
    /// A listener is bound: done.
    Bound,
    /// The server answers but has no listener bound yet. `restarted` when it
    /// names itself as another one than before.
    Unbound { restarted: bool },
    /// The server does not answer: it is restarting.
    Down,
}

/// How far a restart has got, as [`wait_for_rebind`] sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rebind {
    /// The old server may still be answering; no restart seen yet.
    AwaitingRestart,
    /// The server went away: the restart is under way.
    Down,
    /// The restarted server has answered, unbound, since this instant.
    UpUnbound(Instant),
}

impl Rebind {
    /// Advance on one probe at `now`; whether waiting can stop. An unbound
    /// answer counts only after a restart was seen, and only once the new
    /// server has been up for [`LISTENER_SETTLE`].
    fn settled_after(&mut self, probe: ListenerProbe, now: Instant) -> bool {
        match (probe, *self) {
            (ListenerProbe::Bound, _) => return true,
            (ListenerProbe::Down, _) => *self = Self::Down,
            // Most restarts are over between two probes, and nobody sees the
            // server down.
            (ListenerProbe::Unbound { .. }, Self::Down)
            | (ListenerProbe::Unbound { restarted: true }, Self::AwaitingRestart) => {
                *self = Self::UpUnbound(now);
            }
            // Not restarted yet, or already counting the settle time.
            (ListenerProbe::Unbound { .. }, Self::AwaitingRestart | Self::UpUnbound(_)) => {}
        }
        matches!(*self, Self::UpUnbound(since) if now.duration_since(since) >= LISTENER_SETTLE)
    }
}

/// What a server that answers says of itself.
struct Answer {
    /// Which server it is; a restart makes it another one.
    server: Option<Vec<u8>>,
    /// Whether a listener is bound.
    bound: bool,
}

fn ask(runtime: &tokio::runtime::Runtime, socket: &Path) -> Result<Answer, String> {
    let pending = async {
        let mut conn = Connection::connect(socket).await?;
        let server = conn.server_id().map(<[u8]>::to_vec);
        let view = phux_client::state::get_state_on(&mut conn).await?;
        let bound = !matches!(
            live_listeners(view.snapshot().listeners()),
            Err(ListenerQueryError::Unbound { .. })
        );
        Ok(Answer { server, bound })
    };
    let answer =
        runtime.block_on(async { tokio::time::timeout(REBIND_QUERY_TIMEOUT, pending).await });
    let answer =
        answer.map_err(|_| format!("no answer within {} ms", REBIND_QUERY_TIMEOUT.as_millis()))?;
    answer.map_err(|err| no_live_server(socket, &err))
}

/// Poll until a listener is bound, or until the server that restarted (it was
/// `before`) has been up long enough that overlay detection would have
/// recorded one.
fn wait_for_rebind(
    runtime: &tokio::runtime::Runtime,
    socket: &Path,
    before: Option<&[u8]>,
) -> Result<(), String> {
    let deadline = Instant::now() + REBIND_WAIT;
    let mut rebind = Rebind::AwaitingRestart;
    loop {
        let asked = ask(runtime, socket);
        let probe = match &asked {
            Ok(Answer { bound: true, .. }) => ListenerProbe::Bound,
            Ok(Answer { server, .. }) => ListenerProbe::Unbound {
                restarted: before.is_some() && server.is_some() && server.as_deref() != before,
            },
            Err(_) => ListenerProbe::Down,
        };
        let now = Instant::now();
        if rebind.settled_after(probe, now) {
            return Ok(());
        }
        if now >= deadline {
            return asked.map(drop).map_err(|message| {
                format!(
                    "the server at {} did not come back after the restart: {message}",
                    socket.display()
                )
            });
        }
        std::thread::sleep(REBIND_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::{LISTENER_SETTLE, ListenerProbe, Rebind};
    use std::time::{Duration, Instant};

    const UNSEEN: ListenerProbe = ListenerProbe::Unbound { restarted: false };
    const ANOTHER: ListenerProbe = ListenerProbe::Unbound { restarted: true };

    #[test]
    fn unbound_before_any_restart_keeps_waiting() {
        let now = Instant::now();
        let mut rebind = Rebind::AwaitingRestart;
        assert!(!rebind.settled_after(UNSEEN, now + LISTENER_SETTLE * 4));
        assert_eq!(rebind, Rebind::AwaitingRestart);
    }

    #[test]
    fn a_restarted_server_settles_after_staying_up_unbound() {
        let now = Instant::now();
        let mut rebind = Rebind::AwaitingRestart;
        assert!(!rebind.settled_after(ListenerProbe::Down, now));
        assert!(!rebind.settled_after(UNSEEN, now));
        assert!(!rebind.settled_after(UNSEEN, now + LISTENER_SETTLE / 2));
        assert!(rebind.settled_after(UNSEEN, now + LISTENER_SETTLE));
    }

    #[test]
    fn a_restart_nobody_saw_settles_by_the_server_s_own_name() {
        let now = Instant::now();
        let mut rebind = Rebind::AwaitingRestart;
        assert!(!rebind.settled_after(UNSEEN, now));
        assert!(!rebind.settled_after(ANOTHER, now));
        assert!(rebind.settled_after(ANOTHER, now + LISTENER_SETTLE));
    }

    #[test]
    fn going_down_again_restarts_the_settle_clock() {
        let now = Instant::now();
        let mut rebind = Rebind::Down;
        assert!(!rebind.settled_after(UNSEEN, now));
        assert!(!rebind.settled_after(ListenerProbe::Down, now + LISTENER_SETTLE));
        let later = now + LISTENER_SETTLE + Duration::from_millis(1);
        assert!(!rebind.settled_after(UNSEEN, later));
        assert_eq!(rebind, Rebind::UpUnbound(later));
    }

    #[test]
    fn a_bound_listener_ends_the_wait_from_any_state() {
        let now = Instant::now();
        for mut rebind in [
            Rebind::AwaitingRestart,
            Rebind::Down,
            Rebind::UpUnbound(now),
        ] {
            assert!(rebind.settled_after(ListenerProbe::Bound, now));
        }
    }
}
