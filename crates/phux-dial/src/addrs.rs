//! Every address a name resolves to, dialed Happy Eyeballs style (RFC 8305).
//!
//! A name often resolves to more than one address, and the first is not
//! always reachable: macOS answers `*.localhost` with `::1` before
//! `127.0.0.1`, and a campus name can carry an AAAA record whose path is
//! broken. QUIC runs over UDP, so a dead address is not refused, it just
//! never answers. Dialing only the first address then waits out the whole
//! handshake timeout. A dial starts the first attempt, starts the next
//! after [`ATTEMPT_DELAY`] (or as soon as one fails), and takes whichever
//! handshake completes first.
//!
//! Trust keys on the first address (loopback or routable), so
//! [`Resolved::alternates`] keeps only the addresses of the same class: a
//! name never switches from a loopback dial's trust to a routable address.

use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::stream::FuturesUnordered;

use crate::DialError;

/// How long an attempt runs alone before the next address is tried too
/// (RFC 8305 section 5 recommends 250 ms).
pub const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

/// A name's addresses, in resolver order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    /// The first address; trust and loopback decisions key on it.
    pub addr: SocketAddr,
    /// The rest, deduplicated, of the same loopback class as [`Self::addr`].
    pub alternates: Vec<SocketAddr>,
}

impl Resolved {
    /// The addresses of a lookup, or `None` when it returned none.
    #[must_use]
    pub fn from_addrs(addrs: impl IntoIterator<Item = SocketAddr>) -> Option<Self> {
        let mut addrs = addrs.into_iter();
        let addr = addrs.next()?;
        let loopback = addr.ip().is_loopback();
        let mut alternates: Vec<SocketAddr> = Vec::new();
        for candidate in addrs {
            let same_class = candidate.ip().is_loopback() == loopback;
            if same_class && candidate != addr && !alternates.contains(&candidate) {
                alternates.push(candidate);
            }
        }
        Some(Self { addr, alternates })
    }
}

/// Resolve `host:port` to all of its addresses. An IP literal resolves to
/// itself without a lookup.
///
/// # Errors
///
/// The resolver's error, or [`std::io::ErrorKind::NotFound`] when the name
/// has no addresses.
pub async fn lookup(host: &str, port: u16) -> std::io::Result<Resolved> {
    let bare = host.trim_matches(['[', ']']);
    let policy = crate::network::MachinePolicy::read();
    policy.transport("quic", None)?;
    policy.hostname(bare)?;
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(Resolved {
            addr: SocketAddr::new(ip, port),
            alternates: Vec::new(),
        });
    }
    let addrs = tokio::net::lookup_host((bare, port)).await?;
    Resolved::from_addrs(addrs).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{bare} resolved to no addresses"),
        )
    })
}

/// The order to try `addr` and `alternates` in: alternating address
/// families, starting with `addr`'s (RFC 8305 section 4).
pub(crate) fn attempt_order(addr: SocketAddr, alternates: &[SocketAddr]) -> Vec<SocketAddr> {
    let (same, other): (Vec<SocketAddr>, Vec<SocketAddr>) = alternates
        .iter()
        .copied()
        .partition(|candidate| candidate.is_ipv6() == addr.is_ipv6());
    let mut first = std::iter::once(addr).chain(same);
    let mut second = other.into_iter();
    let mut order = Vec::with_capacity(alternates.len() + 1);
    loop {
        let (a, b) = (first.next(), second.next());
        if a.is_none() && b.is_none() {
            return order;
        }
        order.extend(a);
        order.extend(b);
    }
}

/// Run `attempt` for each address in `addrs`, staggered by `delay`, and
/// return the first success. Losing attempts are dropped (cancelled).
///
/// # Errors
///
/// When every attempt failed: the most telling failure, an answer from a
/// server (a refusal, a changed authority) over a silent address.
pub(crate) async fn race<T, Fut>(
    addrs: Vec<SocketAddr>,
    delay: Duration,
    attempt: impl Fn(SocketAddr) -> Fut,
) -> Result<T, DialError>
where
    Fut: Future<Output = Result<T, DialError>>,
{
    let mut pending = addrs.into_iter();
    let mut running = FuturesUnordered::new();
    let mut failure: Option<DialError> = None;
    let Some(first) = pending.next() else {
        return Err(DialError::Unreachable("no address to dial".to_owned()));
    };
    running.push(attempt(first));
    let mut next_start = tokio::time::Instant::now() + delay;
    loop {
        let more = pending.len() > 0;
        tokio::select! {
            Some(result) = running.next() => match result {
                Ok(value) => return Ok(value),
                Err(err) => {
                    failure = Some(more_telling(failure, err));
                    if let Some(addr) = pending.next() {
                        running.push(attempt(addr));
                        next_start = tokio::time::Instant::now() + delay;
                    } else if running.is_empty() {
                        return Err(failure.unwrap_or_else(|| {
                            DialError::Unreachable("no address answered".to_owned())
                        }));
                    }
                }
            },
            () = tokio::time::sleep_until(next_start), if more => {
                if let Some(addr) = pending.next() {
                    running.push(attempt(addr));
                }
                next_start = tokio::time::Instant::now() + delay;
            }
        }
    }
}

/// Keep the earlier failure unless it was silence and `err` is an answer.
fn more_telling(kept: Option<DialError>, err: DialError) -> DialError {
    match kept {
        Some(DialError::Unreachable(_)) | None => err,
        Some(kept) => kept,
    }
}

#[cfg(test)]
mod tests;
