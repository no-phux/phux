//! Retry a remote bind that failed for a reason that clears by itself: a
//! server started at boot before the network assigned its listen address, or
//! while another program holds the port, as the server of phux 1.x does until
//! the next login.

use phux_protocol::wire::RemoteListenerTransport;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(30);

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
/// stops being transient or `token` fires. `on_change` runs once per change of error kind, never
/// per attempt, so a box waiting hours for its address logs one line.
pub(super) async fn retry_until_bindable(
    first: ErrorKind,
    mut probe: impl FnMut() -> io::Result<()>,
    mut on_change: impl FnMut(&io::Error),
    token: &CancellationToken,
) -> Retried {
    let mut last = first;
    let mut backoff = backoff();
    loop {
        tokio::select! {
            () = token.cancelled() => return Retried::Cancelled,
            () = tokio::time::sleep(backoff.next_delay()) => {}
        }
        let err = match probe() {
            Ok(()) => return Retried::Bindable,
            Err(err) => err,
        };
        if !is_transient(&err) {
            return Retried::GaveUp(err);
        }
        if err.kind() != last {
            last = err.kind();
            on_change(&err);
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::Instant;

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
    async fn an_address_that_is_missing_or_held_is_retried_indefinitely_with_capped_backoff() {
        for kind in [ErrorKind::AddrNotAvailable, ErrorKind::AddrInUse] {
            let start = Instant::now();
            let mut attempts = 0_u32;
            let outcome = retry_until_bindable(
                kind,
                || {
                    attempts += 1;
                    if attempts < 200 {
                        Err(err(kind))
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
    }

    #[tokio::test(start_paused = true)]
    async fn a_permanent_error_gives_up() {
        let token = CancellationToken::new();
        let denied = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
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
    async fn shutdown_stops_the_retry() {
        let token = CancellationToken::new();
        token.cancel();
        let outcome = retry_until_bindable(
            ErrorKind::AddrNotAvailable,
            || panic!("no probe after shutdown"),
            |_| {},
            &token,
        )
        .await;
        assert!(matches!(outcome, Retried::Cancelled));
    }
}
