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
/// A port someone else holds is retried only this long: a process on its way
/// out frees it quickly; one that is staying never will.
const IN_USE_WINDOW: Duration = Duration::from_secs(60);
/// A port that was held while a 1.x server ran is its own until it was free for
/// this long. Its service tries five times to start it, 30 s apart.
const STAYS_FREE: Duration = Duration::from_mins(3);
/// How often that is looked at. A restart is not missed by this.
const LOOKS: Duration = Duration::from_secs(5);

/// How long a server waits for a port that is held.
pub(crate) enum Waits {
    /// [`IN_USE_WINDOW`].
    Briefly,
    /// Without an end, and behind the server of phux 1.x, if that lives.
    #[cfg_attr(
        not(any(test, feature = "line2")),
        expect(dead_code, reason = "only a 2.0 server waits this way")
    )]
    Behind(Box<dyn Fn() -> bool>),
}

impl Waits {
    /// Whether a 1.x server lives that comes first.
    pub(super) fn is_behind(&self) -> bool {
        matches!(self, Self::Behind(lives) if lives())
    }
}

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
    /// The error turned permanent, or the port stayed in use too long.
    GaveUp(io::Error),
    /// The server is shutting down.
    Cancelled,
}

/// Probe with capped exponential backoff until the address binds, the error
/// stops being transient (or the port stays in use for longer than `waits`),
/// or `token` fires. `on_change` runs once per change of error kind, never
/// per attempt, so a box waiting hours for its address logs one line.
pub(super) async fn retry_until_bindable(
    first: ErrorKind,
    waits: Waits,
    mut probe: impl FnMut() -> io::Result<()>,
    mut on_change: impl FnMut(&io::Error),
    token: &CancellationToken,
) -> Retried {
    let mut last = first;
    let mut in_use_since = (first == ErrorKind::AddrInUse).then(Instant::now);
    let mut backoff = backoff();
    let mut is_behind = waits.is_behind();
    let mut was_held = first == ErrorKind::AddrInUse;
    let mut free_since = None;
    loop {
        let delay = free_since.map_or_else(|| backoff.next_delay(), |_| LOOKS);
        tokio::select! {
            () = token.cancelled() => return Retried::Cancelled,
            () = tokio::time::sleep(delay) => {}
        }
        // It is away for a moment while it is restarted.
        is_behind |= waits.is_behind();
        let err = match probe() {
            Ok(()) if !(is_behind && was_held) => return Retried::Bindable,
            Ok(()) => {
                if free_since.get_or_insert_with(Instant::now).elapsed() >= STAYS_FREE {
                    return Retried::Bindable;
                }
                continue;
            }
            Err(err) => err,
        };
        free_since = None;
        was_held |= err.kind() == ErrorKind::AddrInUse;
        if !is_transient(&err) {
            return Retried::GaveUp(err);
        }
        if err.kind() == ErrorKind::AddrInUse {
            let since = in_use_since.get_or_insert_with(Instant::now);
            if matches!(waits, Waits::Briefly) && since.elapsed() >= IN_USE_WINDOW {
                return Retried::GaveUp(err);
            }
        } else {
            in_use_since = None;
        }
        if err.kind() != last {
            last = err.kind();
            on_change(&err);
        }
    }
}

/// Wait until no 1.x server lives that comes first, and none came back for
/// [`STAYS_FREE`]. Whether it is so; if not, the server stops. For a way that
/// has no port of its own: both servers would be found under one name.
#[cfg_attr(
    not(any(test, feature = "line2")),
    expect(dead_code, reason = "only a 2.0 server waits this way")
)]
pub(super) async fn until_alone(waits: impl Fn() -> Waits, token: &CancellationToken) -> bool {
    let old = waits();
    if !old.is_behind() {
        return true;
    }
    let probe = || {
        if old.is_behind() {
            Err(ErrorKind::AddrInUse.into())
        } else {
            Ok(())
        }
    };
    let ended = retry_until_bindable(ErrorKind::AddrInUse, waits(), probe, |_| {}, token);
    matches!(ended.await, Retried::Bindable)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(kind: ErrorKind) -> io::Error {
        io::Error::from(kind)
    }

    #[tokio::test(start_paused = true)]
    async fn a_bind_that_fails_then_succeeds_reports_bindable_and_logs_once() {
        let mut attempts = 0;
        let mut changes = Vec::new();
        let outcome = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            Waits::Briefly,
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
            Waits::Briefly,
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
    async fn a_port_held_past_the_window_or_a_permanent_error_gives_up() {
        let token = CancellationToken::new();
        let held = retry_until_bindable(
            ErrorKind::AddrInUse,
            Waits::Briefly,
            || Err(err(ErrorKind::AddrInUse)),
            |_| {},
            &token,
        )
        .await;
        assert!(matches!(held, Retried::GaveUp(ref e) if e.kind() == ErrorKind::AddrInUse));
        let denied = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            Waits::Briefly,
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
        let outcome = retry_until_bindable(
            ErrorKind::AddrInUse,
            Waits::Behind(Box::new(is_there)),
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
        assert!((1140..1180).contains(&waited), "after {waited} s");
    }

    #[tokio::test(start_paused = true)]
    async fn a_port_that_no_1x_server_has_is_taken_at_once() {
        let start = Instant::now();
        let outcome = retry_until_bindable(
            ErrorKind::AddrInUse,
            Waits::Behind(Box::new(|| false)),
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
        let lives =
            |until: u64| move || Waits::Behind(Box::new(move || start.elapsed().as_secs() < until));
        assert!(until_alone(lives(0), &token).await);
        assert!(until_alone(|| Waits::Briefly, &token).await);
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
            Waits::Briefly,
            || panic!("no probe after shutdown"),
            |_| {},
            &token,
        )
        .await;
        assert!(matches!(outcome, Retried::Cancelled));
    }
}
