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

/// Passes on what both say. Until `held` is over the client hears nothing and is not heard, like a program that does not
/// get to run.
async fn between(server: SocketAddr, held: Arc<OnceLock<Instant>>) -> Tested<SocketAddr> {
    let here = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
    let there = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
    there.connect(server).await?;
    let addr = here.local_addr()?;
    let client = Arc::new(OnceLock::new());
    let (to, from, who) = (Arc::clone(&there), Arc::clone(&here), Arc::clone(&client));
    let silent = Arc::clone(&held);
    tokio::spawn(async move {
        let mut said = vec![0; 65_536];
        while let Ok((n, client)) = from.recv_from(&mut said).await {
            who.get_or_init(|| client);
            if silent.get().is_none_or(|until| *until <= Instant::now()) {
                to.send(&said[..n]).await.ok();
            }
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
    let listener = crate::testing::quic_server(dir.path(), QUIC_ALPN);
    let held = Arc::new(OnceLock::new());
    let addr = between(listener.local_addr()?, Arc::clone(&held)).await?;
    let server = async {
        let conn = listener.accept().await.ok_or("no client")?.await?;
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
    let (endpoint, connection, _send, _recv) = dialed?;
    let ended = Ended::of(&connection);

    // With the reset the client has nothing more to wait for.
    tokio::time::timeout(Duration::from_secs(10), endpoint.wait_idle()).await?;
    // What quinn says then. If it keeps the refusal one day, `Ended` can go.
    let quinns = connection.close_reason();
    assert_eq!(quinns, Some(quinn::ConnectionError::Reset));
    let why = ended.why();
    assert!(matches!(why, Some(DialError::AuthRefused(_))), "{why:?}");
    Ok(())
}
