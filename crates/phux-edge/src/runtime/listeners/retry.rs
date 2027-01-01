//! Retry a remote bind that failed for a reason that clears by itself: a
//! server started at boot before the network assigned its listen address, or
//! while a port is still briefly held. A 2.0 server also waits for one that a
//! server of phux 1.x has, and leaves it alone while that is only restarted.

use phux_protocol::wire::RemoteListenerTransport;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);
/// A port that was held while a 1.x server ran is its own until it was free for
/// this long. Its service tries five times to start it, 30 s apart.
const STAYS_FREE: Duration = Duration::from_mins(3);
/// The same once it was stopped, as no service starts it then. Meanwhile
/// nobody who knows only that port gets in.
const STAYS_FREE_STOPPED: Duration = Duration::from_secs(30);
/// What a port waits for that long.
const KEPT: &str = "it is free, and kept for a while in case phux 1.x comes back";
/// How often that is looked at. A restart is not missed by this.
const LOOKS: Duration = Duration::from_secs(5);

/// What is there of a server of phux 1.x, which comes first at a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum First {
    /// It runs. A port that it holds is waited for without an end.
    Runs,
    /// It broke down, and may be started again.
    Broke,
    /// It was stopped, or there never was one.
    Gone,
}

/// Looks for it.
pub type ComesFirst = Box<dyn Fn() -> First>;

/// Whether a bind error may clear without operator action.
pub(super) fn is_transient(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::AddrNotAvailable | ErrorKind::AddrInUse
    )
}

/// Bind and drop a throwaway socket of the kind `transport` listens on.
pub(super) fn probe_bind(transport: RemoteListenerTransport, addr: SocketAddr) -> io::Result<()> {
    let policy = phux_config::machine_policy::MachinePolicy::read();
    if policy.listener(transport, addr)?.is_some() {
        return Ok(());
    }
    match transport {
        RemoteListenerTransport::Wss => std::net::TcpListener::bind(addr).map(drop),
        _ => std::net::UdpSocket::bind(addr).map(drop),
    }
}

/// Capped exponential backoff: 1s, 2s, 4s, ... up to [`MAX_DELAY`].
pub(super) const fn backoff() -> crate::hub::link::Backoff {
    crate::hub::link::Backoff::new(FIRST_DELAY, MAX_DELAY)
}

/// How [`retry_until_bindable`] ended.
#[derive(Debug)]
pub(super) enum Retried {
    /// The address binds now.
    Bindable,
    /// The error turned permanent.
    GaveUp(io::Error),
    /// The server is shutting down.
    Cancelled,
}

/// Probe with capped exponential backoff until the address binds, the error
/// stops being transient, or `token` fires. `on_change` runs once per change of error kind, never
/// per attempt, so a box waiting hours for its address logs one line. A port that
/// is free and not taken yet is such a change too.
pub(super) async fn retry_until_bindable(
    first: ErrorKind,
    comes_first: ComesFirst,
    mut probe: impl FnMut() -> io::Result<()>,
    mut on_change: impl FnMut(&io::Error),
    token: &CancellationToken,
) -> Retried {
    let mut last = first;
    let mut backoff = backoff();
    let mut is_behind = comes_first() == First::Runs;
    let mut was_held = first == ErrorKind::AddrInUse;
    let mut free_since: Option<Instant> = None;
    loop {
        let delay = if is_behind {
            LOOKS
        } else {
            backoff.next_delay()
        };
        tokio::select! {
            () = token.cancelled() => return Retried::Cancelled,
            () = tokio::time::sleep(delay) => {}
        }
        // It is away for a moment while it is restarted.
        let first = comes_first();
        is_behind |= first == First::Runs;
        let stays = match first {
            First::Gone => STAYS_FREE_STOPPED,
            First::Runs | First::Broke => STAYS_FREE,
        };
        let err = match probe() {
            Ok(()) if !(is_behind && was_held) => return Retried::Bindable,
            Ok(()) => match free_since {
                Some(since) if since.elapsed() >= stays => return Retried::Bindable,
                Some(_) => continue,
                None => {
                    free_since = Some(Instant::now());
                    io::Error::other(KEPT)
                }
            },
            Err(err) if !is_transient(&err) => return Retried::GaveUp(err),
            Err(err) => {
                free_since = None;
                was_held |= err.kind() == ErrorKind::AddrInUse;
                err
            }
        };
        if err.kind() != last {
            last = err.kind();
            on_change(&err);
        }
    }
}

/// Wait until no 1.x server lives that comes first, and none came back for as
/// long as a port of it has to stay free. Whether it is so; if not, the server
/// stops. For a way that has no port of its own: both servers would be found
/// under one name.
pub(super) async fn until_alone(
    comes_first: impl Fn() -> ComesFirst,
    token: &CancellationToken,
) -> bool {
    let old = comes_first();
    if old() != First::Runs {
        return true;
    }
    let probe = || {
        if old() == First::Runs {
            Err(ErrorKind::AddrInUse.into())
        } else {
            Ok(())
        }
    };
    let ended = retry_until_bindable(ErrorKind::AddrInUse, comes_first(), probe, |_| {}, token);
    matches!(ended.await, Retried::Bindable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nobody() -> ComesFirst {
        Box::new(|| First::Gone)
    }

    /// One that breaks down whenever it is not there.
    fn breaks(is_there: impl Fn() -> bool + 'static) -> ComesFirst {
        Box::new(move || {
            if is_there() {
                First::Runs
            } else {
                First::Broke
            }
        })
    }

    fn err(kind: ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    #[tokio::test(start_paused = true)]
    async fn a_bind_that_fails_then_succeeds_reports_bindable_and_logs_once() {
        let mut attempts = 0;
        let mut changes = Vec::new();
        let outcome = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            nobody(),
            || {
                attempts += 1;
                match attempts {
                    1..=3 => Err(err(ErrorKind::AddrNotAvailable)),
                    4 => Err(err(ErrorKind::AddrInUse)),
                    _ => Ok(()),
                }
            },
            |e| changes.push(e.kind()),
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Retried::Bindable), "{outcome:?}");
        assert_eq!(attempts, 5);
        // Three more "not available" are silent; only the switch to
        // "in use" is a state change.
        assert_eq!(changes, vec![ErrorKind::AddrInUse]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_address_is_retried_indefinitely_with_capped_backoff() {
        let start = Instant::now();
        let mut attempts = 0_u32;
        let outcome = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            nobody(),
            || {
                attempts += 1;
                if attempts < 200 {
                    Err(err(ErrorKind::AddrNotAvailable))
                } else {
                    Ok(())
                }
            },
            |_| panic!("no state change"),
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Retried::Bindable));
        // Capped at 30s: 200 attempts take under two hours, not 2^200 s.
        assert!(start.elapsed() < Duration::from_mins(100));
    }

    #[tokio::test(start_paused = true)]
    async fn a_permanent_error_gives_up() {
        let token = CancellationToken::new();
        let denied = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            nobody(),
            || Err(err(ErrorKind::PermissionDenied)),
            |_| {},
            &token,
        )
        .await;
        assert!(
            matches!(denied, Retried::GaveUp(ref e) if e.kind() == ErrorKind::PermissionDenied)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_of_1x_that_is_restarted_keeps_its_port() {
        let start = Instant::now();
        // Ten times it is away for 40 s, and then for good.
        let is_there = move || {
            let at = start.elapsed().as_secs();
            at < 1000 && at % 100 < 60
        };
        let mut said = vec![ErrorKind::AddrInUse];
        let outcome = retry_until_bindable(
            ErrorKind::AddrInUse,
            breaks(is_there),
            || {
                if is_there() {
                    Err(err(ErrorKind::AddrInUse))
                } else {
                    Ok(())
                }
            },
            |why| said.push(why.kind()),
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Retried::Bindable));
        let waited = start.elapsed().as_secs();
        assert!((1140..1180).contains(&waited), "after {waited} s");
        // Whether it is in use or only kept is said whenever that changes.
        assert!(said.len() > 2 && said.is_sorted_by(|one, next| one != next));
        assert_eq!(said.last(), Some(&ErrorKind::Other));
    }

    /// Whoever dials it reaches nobody until then.
    #[tokio::test(start_paused = true)]
    async fn the_port_of_a_1x_server_that_was_stopped_is_taken_soon() {
        let start = Instant::now();
        let is_there = move || start.elapsed() < Duration::from_hours(1);
        let outcome = retry_until_bindable(
            ErrorKind::AddrInUse,
            Box::new(move || if is_there() { First::Runs } else { First::Gone }),
            || {
                if is_there() {
                    Err(err(ErrorKind::AddrInUse))
                } else {
                    Ok(())
                }
            },
            |_| {},
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Retried::Bindable));
        let waited = start.elapsed().as_secs();
        assert!((3630..=3640).contains(&waited), "after {waited} s");
    }

    #[tokio::test(start_paused = true)]
    async fn a_port_that_no_1x_server_has_is_taken_at_once() {
        let start = Instant::now();
        let outcome = retry_until_bindable(
            ErrorKind::AddrInUse,
            nobody(),
            || {
                if start.elapsed() < Duration::from_hours(1) {
                    Err(err(ErrorKind::AddrInUse))
                } else {
                    Ok(())
                }
            },
            |_| {},
            &CancellationToken::new(),
        )
        .await;
        assert!(matches!(outcome, Retried::Bindable));
        assert!(start.elapsed() < Duration::from_hours(1) + MAX_DELAY);
    }

    #[tokio::test(start_paused = true)]
    async fn a_way_without_a_port_waits_until_1x_is_gone() {
        let start = Instant::now();
        let token = CancellationToken::new();
        let lives = |until: u64| move || breaks(move || start.elapsed().as_secs() < until);
        assert!(until_alone(lives(0), &token).await);
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(until_alone(lives(1000), &token).await);
        let waited = start.elapsed().as_secs();
        assert!((1180..1220).contains(&waited), "after {waited} s");
        token.cancel();
        assert!(!until_alone(lives(9000), &token).await);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_stops_the_retry() {
        let token = CancellationToken::new();
        token.cancel();
        let outcome = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            nobody(),
            || panic!("no probe after shutdown"),
            |_| {},
            &token,
        )
        .await;
        assert!(matches!(outcome, Retried::Cancelled));
    }
}
