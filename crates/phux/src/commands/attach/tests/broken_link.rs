//! A link that breaks is made again, and a host that refuses is not asked
//! twice.

use std::error::Error;

use phux_client_runtime::connection::Final;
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
    assert!(matches!(ended, Err(AttachError::Disconnected)), "{ended:?}");
    Ok(())
}

/// Why a try to reach `dial` failed for good, if it did.
async fn refused(dial: &Dial) -> Result<Option<String>, Box<dyn Error>> {
    let Err(failure) = Session::dial(dial).await else {
        return Err("it let the client in".into());
    };
    match dial.is_final(&failure) {
        Some(Final::Refused) => Ok(Some(failure.to_string())),
        None => Ok(None),
        Some(other) => Err(format!("{other:?}").into()),
    }
}

/// Waited out, a changed certificate was reported as a crashed server.
#[tokio::test]
async fn a_changed_certificate_is_a_refusal() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    // A relay is a QUIC listener with a certificate of its own, which it
    // shows to a client that names a route it knows.
    let config = phux_dial::relay::config_in("127.0.0.1:0".parse()?, dir.path());
    phux_dial::relay::mint_route_token(&config.tokens_path, "localhost")?;
    let listener = phux_dial::relay::RelayRuntime::new(config).bind()?;
    let dial = Dial::Quic(QuicDial {
        addr: listener.local_addr(),
        alternates: Vec::new(),
        server_name: "localhost".to_owned(),
        token: None,
        trust: CertTrust::Pinned("ab".repeat(32)),
        identity: None,
        inner: None,
    });
    let peer = tokio::spawn(listener.serve(std::future::pending()));
    let why = refused(&dial).await;
    peer.abort();
    assert!(why?.is_some_and(|why| why.contains("fingerprint mismatch")));
    Ok(())
}

/// ADR-0133: a refused token ends the attach with the status the server sent;
/// one that may heal does not.
#[tokio::test]
async fn an_upgrade_that_is_refused_is_final_and_a_busy_server_is_not() -> Result<(), Box<dyn Error>>
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    for (status, is_final) in [
        ("401 Unauthorized", true),
        ("503 Service Unavailable", false),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let dial = Dial::Ws(WsDial {
            url: format!("ws://{}", listener.local_addr()?),
            token: None,
            trust: CertTrust::SkipVerify,
            tls_server_name: None,
            identity: None,
        });
        let peer = async {
            let (mut stream, _) = listener.accept().await?;
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await?);
            }
            let answer =
                format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).await?;
            stream.shutdown().await
        };
        let (served, why) = tokio::join!(peer, refused(&dial));
        served?;
        assert_eq!(
            why?.is_some_and(|why| why.contains("401")),
            is_final,
            "{status}"
        );
    }
    Ok(())
}
