//! Dialing a hub at the address that a computer joined it under.
//!
//! While a 1.x server has the port that a 2.0 hub was given, the hub listens
//! [`BESIDE_OLD`] ports further on, and a computer that joins then writes that
//! port down. It closes once 1.x has stopped, and the hub is on its own port.
//!
//! The other way round, after 1.x has stopped, nobody is on the port that devices
//! know until the 2.0 server takes it. So [`connect`] looks at both sides, and
//! [`or_beside`] is for who knows which one.

use std::time::Duration;

use crate::{DialError, QuicDial, quic};

/// Where a 2.0 server listens while a 1.x server beside it has the port that
/// both were given: so many ports further on.
pub const BESIDE_OLD: u16 = 2;

/// How long the port that was written down is dialed alone. While 1.x runs the
/// other one is its, so it is only for when nobody answers here.
const ALONE: Duration = Duration::from_secs(2);

/// [`quic::connect_with_alpn`], or the same [`BESIDE_OLD`] ports below or above
/// when nobody answers there. The certificate must match the same pin.
///
/// # Errors
///
/// As [`quic::connect_with_alpn`], of the port that was written down.
pub async fn connect(
    dial: &QuicDial,
    alpn: &[u8],
) -> Result<(quinn::Endpoint, quinn::Connection), DialError> {
    let written = quic::connect_with_alpn(dial, alpn);
    let sides: Vec<_> = [u16::checked_sub, u16::checked_add]
        .into_iter()
        .filter_map(|to| beside(dial, to))
        .collect();
    let dials = sides
        .iter()
        .map(|side| Box::pin(quic::connect_with_alpn(side, alpn)));
    let other = (!sides.is_empty()).then_some(async move {
        let found = futures_util::future::select_ok(dials).await;
        found.ok().map(|(found, _)| found)
    });
    or_beside(written, other, |_| false).await
}

/// What `first` brings, or `other` when nobody answers there.
///
/// That is when nothing came of it for two seconds, or when it failed and
/// `is_unanswered`. The other is not begun before. Where that one brings nothing
/// it is as if there were only the first.
///
/// # Errors
///
/// That of `first`.
pub async fn or_beside<T, E>(
    first: impl Future<Output = Result<T, E>>,
    other: Option<impl Future<Output = Option<T>>>,
    is_unanswered: impl Fn(&E) -> bool,
) -> Result<T, E> {
    let Some(other) = other else {
        return first.await;
    };
    let (mut first, mut other) = (std::pin::pin!(first), std::pin::pin!(other));
    match tokio::time::timeout(ALONE, &mut first).await {
        Ok(Err(why)) if is_unanswered(&why) => other.await.ok_or(why),
        Ok(made) => made,
        Err(_) => tokio::select! {
            made = &mut first => made,
            Some(found) = &mut other => Ok(found),
        },
    }
}

/// The dial for the ports that are [`BESIDE_OLD`] further in that direction.
fn beside(dial: &QuicDial, to: fn(u16, u16) -> Option<u16>) -> Option<QuicDial> {
    let mut beside = dial.clone();
    for addr in std::iter::once(&mut beside.addr).chain(&mut beside.alternates) {
        let port = to(addr.port(), BESIDE_OLD);
        addr.set_port(port.filter(|port| *port != 0)?);
    }
    Some(beside)
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, UdpSocket};

    use phux_protocol::policy::SATELLITE_ALPN;

    use super::*;
    use crate::{CertTrust, TlsClientIdentity};

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn at(addr: SocketAddr) -> QuicDial {
        QuicDial {
            addr,
            alternates: Vec::new(),
            server_name: "localhost".to_owned(),
            token: None,
            trust: CertTrust::SkipVerify,
            identity: Some(TlsClientIdentity::None),
            inner: None,
        }
    }

    /// A hub, and the port beside its own, which is free.
    fn hub(dir: &std::path::Path) -> Result<(quinn::Endpoint, UdpSocket), std::io::Error> {
        loop {
            let hub = crate::testing::quic_server(dir, SATELLITE_ALPN);
            let mut beside = hub.local_addr()?;
            beside.set_port(beside.port().saturating_add(BESIDE_OLD));
            if let Ok(beside) = UdpSocket::bind(beside) {
                return Ok((hub, beside));
            }
        }
    }

    async fn answers(hub: quinn::Endpoint) {
        while let Some(incoming) = hub.accept().await {
            if let Ok(connection) = incoming.await {
                tokio::spawn(async move { connection.closed().await });
            }
        }
    }

    #[tokio::test]
    async fn a_hub_is_found_after_the_port_beside_its_own_closed() -> Tested {
        let dir = tempfile::tempdir()?;
        let (hub, beside) = hub(dir.path())?;
        let (stays, closed) = (hub.local_addr()?, beside.local_addr()?);
        drop(beside);
        tokio::spawn(answers(hub));
        let (_endpoint, found) = connect(&at(closed), SATELLITE_ALPN).await?;
        assert_eq!(found.remote_address(), stays);
        Ok(())
    }

    /// The hub was joined while 1.x had its port, and is beside it still.
    #[tokio::test]
    async fn a_hub_is_found_beside_the_port_that_1x_left() -> Tested {
        let dir = tempfile::tempdir()?;
        let (free, written) = hub(dir.path())?;
        let left = free.local_addr()?;
        drop(free);
        let stands_in = written.local_addr()?;
        drop(written);
        let tls = crate::testing::server_tls(dir.path(), Some(SATELLITE_ALPN));
        let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls)?;
        let config = quinn::ServerConfig::with_crypto(std::sync::Arc::new(tls));
        tokio::spawn(answers(quinn::Endpoint::server(config, stands_in)?));
        let (_endpoint, found) = connect(&at(left), SATELLITE_ALPN).await?;
        assert_eq!(found.remote_address(), stands_in);
        Ok(())
    }

    /// While both servers run the port below is that of 1.x.
    #[tokio::test]
    async fn the_port_that_was_written_down_comes_first() -> Tested {
        let dir = tempfile::tempdir()?;
        let (old, beside) = hub(dir.path())?;
        let written = beside.local_addr()?;
        drop(beside);
        let tls = crate::testing::server_tls(dir.path(), Some(SATELLITE_ALPN));
        let tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls)?;
        let config = quinn::ServerConfig::with_crypto(std::sync::Arc::new(tls));
        tokio::spawn(answers(quinn::Endpoint::server(config, written)?));
        tokio::spawn(answers(old));
        let (_endpoint, found) = connect(&at(written), SATELLITE_ALPN).await?;
        assert_eq!(found.remote_address(), written);
        Ok(())
    }

    /// One that refuses is there, and the other is not asked.
    #[tokio::test(start_paused = true)]
    async fn the_other_is_only_for_when_nobody_answers() {
        use std::future::{pending, ready};
        let gone = |why: &&str| *why == "gone";
        let no: Result<u8, &str> = Err("gone");
        assert_eq!(
            or_beside(ready(no), Some(ready(Some(2))), gone).await,
            Ok(2)
        );
        assert_eq!(or_beside(ready(no), Some(ready(None)), gone).await, no);
        let refused = or_beside(ready(Err("no")), Some(ready(Some(2))), gone).await;
        assert_eq!(refused, Err("no"));
        assert_eq!(
            or_beside(ready(Ok(1)), Some(ready(Some(2))), gone).await,
            Ok(1)
        );

        let begun = tokio::time::Instant::now();
        let silent = or_beside(pending(), Some(ready(Some(2))), gone).await;
        assert_eq!((silent, begun.elapsed()), (Ok(2), ALONE));
        // The first still counts after the other brought nothing.
        let (ended, other_ended) = tokio::sync::oneshot::channel();
        let late = async { other_ended.await.map_or(Err("no"), |()| Ok(1)) };
        let nothing = async { ended.send(()).err().map(|()| 2) };
        assert_eq!(or_beside(late, Some(nothing), gone).await, Ok(1));
    }

    #[test]
    fn no_port_is_below_the_first_ones() -> Tested {
        assert!(beside(&at("127.0.0.1:2".parse()?), u16::checked_sub).is_none());
        let stays = beside(&at("127.0.0.1:8790".parse()?), u16::checked_sub).ok_or("none")?;
        assert_eq!(stays.addr.port(), 8788);
        Ok(())
    }
}
