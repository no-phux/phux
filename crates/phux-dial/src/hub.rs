//! Dialing a hub at the address that a computer joined it under.
//!
//! While a 1.x server has the port that a 2.0 hub was given, the hub listens
//! [`BESIDE_OLD`] ports further on, and a computer that joins then writes that
//! port down. It closes once 1.x has stopped, and the hub is on its own port.

use std::time::Duration;

use crate::{DialError, QuicDial, quic};

/// Where a 2.0 server listens while a 1.x server beside it has the port that
/// both were given: so many ports further on.
pub const BESIDE_OLD: u16 = 2;

/// How long the port that was written down is dialed alone. While 1.x runs the
/// other one is its, so it is only for when nobody answers here.
const ALONE: Duration = Duration::from_secs(2);

/// [`quic::connect_with_alpn`], or the same [`BESIDE_OLD`] ports below when
/// nobody answers there. The certificate must match the same pin.
///
/// # Errors
///
/// As [`quic::connect_with_alpn`], of the port that was written down.
pub async fn connect(
    dial: &QuicDial,
    alpn: &[u8],
) -> Result<(quinn::Endpoint, quinn::Connection), DialError> {
    let written = quic::connect_with_alpn(dial, alpn);
    let Some(stays) = below(dial) else {
        return written.await;
    };
    let stays = async {
        tokio::time::sleep(ALONE).await;
        quic::connect_with_alpn(&stays, alpn).await
    };
    tokio::pin!(written);
    tokio::select! {
        found = &mut written => found,
        Ok(found) = stays => Ok(found),
    }
}

/// The dial for the port that this one stands in for, if it does.
fn below(dial: &QuicDial) -> Option<QuicDial> {
    let mut stays = dial.clone();
    for addr in std::iter::once(&mut stays.addr).chain(&mut stays.alternates) {
        let port = addr.port().checked_sub(BESIDE_OLD);
        addr.set_port(port.filter(|port| *port != 0)?);
    }
    Some(stays)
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

    #[test]
    fn no_port_is_below_the_first_ones() -> Tested {
        assert!(below(&at("127.0.0.1:2".parse()?)).is_none());
        let stays = below(&at("127.0.0.1:8790".parse()?)).ok_or("none")?;
        assert_eq!(stays.addr.port(), 8788);
        Ok(())
    }
}
