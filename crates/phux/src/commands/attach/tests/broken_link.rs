//! A link that breaks is made again, and a host that is not the pinned one is
//! not asked twice.

use std::error::Error;

use phux_client_runtime::session::Session;
use phux_protocol::wire::frame::FrameKind;

use super::*;

/// The peer closes its TCP connection in the middle of a session, with no TLS
/// `close_notify`, as a proxy or a network that goes away does.
#[tokio::test]
async fn a_wss_link_that_breaks_is_a_lost_connection() -> Result<(), Box<dyn Error>> {
    use futures_util::SinkExt as _;
    use tokio_tungstenite::tungstenite::Message;

    let dir = tempfile::tempdir()?;
    let (cert, key) = (dir.path().join("cert.pem"), dir.path().join("key.pem"));
    let names = ["localhost".to_owned()];
    phux_server::transport::tls::ensure_self_signed_for(&cert, &key, &names)?;
    let acceptor = phux_server::transport::tls::acceptor_from_pem(&cert, &key)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let dial = Dial::Ws(WsDial {
        url: format!("wss://{}", listener.local_addr()?),
        token: None,
        trust: CertTrust::Pinned(phux_dial::cert::cert_fingerprint(&cert)?),
        tls_server_name: None,
        identity: None,
    });
    let peer = async {
        let (tcp, _) = listener.accept().await?;
        let mut socket = tokio_tungstenite::accept_async(acceptor.accept(tcp).await?).await?;
        let mut bytes = bytes::BytesMut::new();
        FrameKind::Pong { nonce: 7 }.encode(&mut bytes);
        socket.send(Message::Binary(bytes.freeze())).await?;
        // Dropped here: TCP ends, and TLS says nothing.
        Ok::<_, Box<dyn Error>>(())
    };
    let client = async {
        let mut session = Session::dial(&dial).await?;
        let said = session.recv().await?;
        assert!(matches!(said, FrameKind::Pong { nonce: 7 }), "{said:?}");
        Ok::<_, Box<dyn Error>>(session.recv().await)
    };
    let (served, ended) = tokio::join!(peer, client);
    served?;
    let ended = ended?.map_err(AttachError::from);
    assert!(
        matches!(ended, Err(AttachError::Disconnected)),
        "the reconnect loop acts on nothing else: {ended:?}"
    );
    Ok(())
}

/// Waited out, a changed certificate was reported as a crashed server.
#[tokio::test]
async fn a_changed_certificate_ends_the_reconnect_at_once() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    // A relay is a QUIC listener with a certificate of its own, which it
    // shows to a client that names a route it knows.
    let config = phux_dial::relay::config_in("127.0.0.1:0".parse()?, dir.path());
    phux_dial::relay::mint_route_token(&config.tokens_path, "localhost")?;
    let listener = phux_dial::relay::RelayRuntime::new(config).bind()?;
    let Dial::Quic(mut dial) = quic_dial(&listener.local_addr().to_string()) else {
        return Err("quic_dial makes a QUIC dial".into());
    };
    dial.trust = CertTrust::Pinned("ab".repeat(32));
    let peer = tokio::spawn(listener.serve(std::future::pending()));

    let policy = ReconnectPolicy {
        deadline: Duration::from_secs(10),
        ladder: Ladder::INTERACTIVE,
    };
    let outcome = wait_until_connectable(&Dial::Quic(dial), policy).await;
    peer.abort();
    assert!(
        matches!(&outcome, ReconnectOutcome::Refused(err) if err.to_string().contains("fingerprint mismatch")),
        "{outcome:?}"
    );
    Ok(())
}
