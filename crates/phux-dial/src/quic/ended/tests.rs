use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::Instant;

use super::*;
use crate::quic::{AUTH_FAILED_CODE, QUIC_ALPN, QuicDial, dial};
use crate::tls::CertTrust;

type Tested<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// Longer than a server knows a connection that it closed.
const SLOW: Duration = Duration::from_millis(600);

/// Passes on what both say, and what the server says only when `held` is over.
async fn between(server: SocketAddr, held: Arc<OnceLock<Instant>>) -> Tested<SocketAddr> {
    let here = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
    let there = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
    there.connect(server).await?;
    let addr = here.local_addr()?;
    let client = Arc::new(OnceLock::new());
    let (to, from, who) = (Arc::clone(&there), Arc::clone(&here), Arc::clone(&client));
    tokio::spawn(async move {
        let mut said = vec![0; 65_536];
        while let Ok((n, client)) = from.recv_from(&mut said).await {
            who.get_or_init(|| client);
            to.send(&said[..n]).await.ok();
        }
    });
    tokio::spawn(async move {
        let mut said = vec![0; 65_536];
        while let Ok(n) = there.recv(&mut said).await {
            if let Some(until) = held.get() {
                tokio::time::sleep_until(*until).await;
            }
            if let Some(client) = client.get() {
                here.send_to(&said[..n], client).await.ok();
            }
        }
    });
    Ok(addr)
}

#[tokio::test]
async fn a_refusal_stays_one_when_the_server_has_forgotten_the_client() -> Tested {
    let dir = tempfile::tempdir()?;
    let endpoint = crate::testing::quic_server(dir.path(), QUIC_ALPN);
    let held = Arc::new(OnceLock::new());
    let addr = between(endpoint.local_addr()?, Arc::clone(&held)).await?;
    let server = async {
        let conn = endpoint.accept().await.ok_or("no client")?.await?;
        let _stream = conn.accept_bi().await?;
        held.get_or_init(|| Instant::now() + SLOW);
        conn.close(AUTH_FAILED_CODE.into(), b"unauthorized");
        Tested::Ok(())
    };
    let to = QuicDial {
        addr,
        alternates: Vec::new(),
        server_name: "localhost".to_owned(),
        token: Some(vec![0xAB; 32]),
        trust: CertTrust::SkipVerify,
        identity: None,
        inner: None,
    };
    let (dialed, refused) = tokio::join!(dial(&to), server);
    refused?;
    let (_endpoint, connection, _send, _recv) = dialed?;
    let ended = Ended::of(&connection);

    // quinn says so then. If it no longer does, `Ended` can go.
    let forgotten = async {
        while connection.close_reason() != Some(quinn::ConnectionError::Reset) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), forgotten).await?;
    let why = ended.why();
    assert!(matches!(why, Some(DialError::AuthRefused(_))), "{why:?}");
    Ok(())
}
