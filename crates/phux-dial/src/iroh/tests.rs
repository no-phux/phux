use std::sync::Arc;

use rustls::pki_types::CertificateDer;
use tokio::io::AsyncReadExt as _;

use super::*;
use crate::tls::tests::{Issued, authority, issue};

async fn bound() -> (iroh::Endpoint, Vec<SocketAddr>) {
    let endpoint = endpoint(
        Discovery::Local,
        Some(SecretKey::generate()),
        vec![IROH_ALPN.to_vec()],
        &[],
        Some("127.0.0.1:0".parse().expect("addr")),
    )
    .await
    .expect("server endpoint");
    let addrs = endpoint.bound_sockets();
    (endpoint, addrs)
}

fn acceptor(presented: Issued) -> tokio_rustls::TlsAcceptor {
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(crate::tls::provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(presented.chain, presented.key)
        .map(|mut config| {
            config.alpn_protocols = vec![QUIC_ALPN.to_vec()];
            config
        })
        .expect("server config");
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

/// A loopback iroh server presenting `presented` inside each stream: it
/// reads one bearer preamble and answers with the token it read.
async fn server(presented: Issued) -> (iroh::Endpoint, Vec<SocketAddr>) {
    let (endpoint, addrs) = bound().await;
    let acceptor = acceptor(presented);
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        while let Some(incoming) = accepting.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let connection = incoming.await.ok()?;
                let (send, recv) = connection.accept_bi().await.ok()?;
                let mut stream = acceptor.accept(tokio::io::join(recv, send)).await.ok()?;
                let len = stream.read_u32().await.ok()?;
                let mut token = vec![0_u8; usize::try_from(len).ok()?];
                stream.read_exact(&mut token).await.ok()?;
                stream.write_all(&token).await.ok()?;
                stream.flush().await.ok()?;
                connection.closed().await;
                Some(())
            });
        }
    });
    (endpoint, addrs)
}

fn local_dial(
    server: &iroh::Endpoint,
    addrs: Vec<SocketAddr>,
    ca: &CertificateDer<'_>,
) -> IrohDial {
    let ca = crate::tls::authority_fingerprint(ca);
    let mut dial = IrohDial::plan(
        &address(&server.id()),
        Some("c0ffee"),
        Some(&ca),
        TlsClientIdentity::None,
    )
    .expect("plan");
    dial.direct = addrs;
    dial.discovery = Discovery::Local;
    dial
}

#[tokio::test]
async fn a_pinned_session_crosses_a_direct_iroh_connection() {
    let (issuer, ca) = authority();
    let (server, addrs) = server(issue(&issuer, &ca)).await;
    let dial = local_dial(&server, addrs, &ca);

    let (link, mut stream) = super::dial(&dial).await.expect("dial");
    let mut echoed = [0_u8; 3];
    stream.read_exact(&mut echoed).await.expect("echo");
    assert_eq!(
        echoed,
        [0xc0, 0xff, 0xee],
        "the token crossed inside the session"
    );
    assert!(link.is_direct(), "loopback is a direct path, not a relay");
    let (_, session) = stream.get_ref();
    assert_eq!(
        session
            .negotiated_key_exchange_group()
            .map(rustls::crypto::SupportedKxGroup::name),
        Some(rustls::NamedGroup::X25519MLKEM768),
        "the session inside prefers post-quantum key exchange"
    );
    link.close();
    server.close().await;
}

/// Adversarial: whoever holds the endpoint id's key but not the server's
/// CA is refused by the session inside, naming the authority change.
#[tokio::test]
async fn a_server_under_another_authority_is_refused() {
    let (issuer, ca) = authority();
    let (rogue_issuer, rogue_ca) = authority();
    let (server, addrs) = server(issue(&rogue_issuer, &rogue_ca)).await;
    let dial = local_dial(&server, addrs, &ca);
    drop(issuer);

    let refused = super::dial(&dial).await.map(drop);
    assert!(
        matches!(refused, Err(DialError::AuthorityChanged(_))),
        "{refused:?}"
    );
    server.close().await;
}

#[tokio::test]
async fn an_unreachable_endpoint_is_unreachable_not_a_hang() {
    let (issuer, ca) = authority();
    let (server, _) = server(issue(&issuer, &ca)).await;
    let mut dial = local_dial(&server, Vec::new(), &ca);
    server.close().await;
    dial.direct = vec!["127.0.0.1:9".parse().expect("addr")];
    dial.timeout = Duration::from_secs(2);
    let started = tokio::time::Instant::now();
    let failed = super::dial(&dial).await.map(drop);
    assert!(failed.is_err(), "nothing answers");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "bounded by the dial timeout"
    );
}

#[test]
fn plan_parses_ids_and_refuses_unpinned_or_malformed_addresses() {
    let id = SecretKey::generate().public();
    let ca = "ab".repeat(32);
    for endpoint in [address(&id), id.to_string(), format!("{}/", address(&id))] {
        let dial = IrohDial::plan(&endpoint, None, Some(&ca), TlsClientIdentity::None)
            .expect("an id with or without the scheme");
        assert_eq!(dial.endpoint_id, id);
        assert_eq!(dial.inner.server_name, INNER_SERVER_NAME);
    }
    assert_eq!(
        IrohDial::plan(&address(&id), None, None, TlsClientIdentity::None).map(drop),
        Err(PlanRefusal::UnpinnedIroh)
    );
    assert_eq!(
        IrohDial::plan("iroh://not-a-key", None, Some(&ca), TlsClientIdentity::None).map(drop),
        Err(PlanRefusal::BadEndpointId)
    );
    assert_eq!(
        IrohDial::plan(
            &address(&id),
            Some("zz"),
            Some(&ca),
            TlsClientIdentity::None
        )
        .map(drop),
        Err(PlanRefusal::BadToken)
    );
    assert!(is_iroh(&address(&id)));
    assert!(!is_iroh("quic://example:4433"));
}

/// The server says that it has the token, and then it is told to refuse it.
type Turns = Arc<[tokio::sync::Notify; 2]>;

/// A server that refuses whoever shows it a token.
async fn refuses(presented: Issued, turns: Turns) -> (iroh::Endpoint, Vec<SocketAddr>) {
    let (endpoint, addrs) = bound().await;
    let acceptor = acceptor(presented);
    let accepting = endpoint.clone();
    tokio::spawn(async move {
        while let Some(incoming) = accepting.accept().await {
            let Ok(connection) = incoming.await else {
                continue;
            };
            let Ok((send, recv)) = connection.accept_bi().await else {
                continue;
            };
            let Ok(mut stream) = acceptor.accept(tokio::io::join(recv, send)).await else {
                continue;
            };
            let mut shown = [0_u8; 7];
            stream.read_exact(&mut shown).await.ok();
            turns[0].notify_one();
            turns[1].notified().await;
            connection.close(AUTH_FAILED_CODE.into(), b"unauthorized");
        }
    });
    (endpoint, addrs)
}

/// The program does not get to run until the server has forgotten it.
#[test]
fn a_client_that_was_slow_hears_that_it_was_refused() -> Result<(), Box<dyn std::error::Error>> {
    let (issuer, ca) = authority();
    let alone = || {
        let mut runtime = tokio::runtime::Builder::new_current_thread();
        runtime.enable_all().build()
    };
    let (here, there) = (alone()?, alone()?);
    let presented = issue(&issuer, &ca);
    let turns = Turns::default();
    let told = Arc::clone(&turns);
    let (says, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        there.block_on(async {
            says.send(refuses(presented, told).await).ok();
            std::future::pending::<()>().await;
        });
    });
    let (server, addrs) = heard.recv()?;
    let dial = local_dial(&server, addrs, &ca);
    here.block_on(async {
        let (link, mut stream) = super::dial(&dial).await?;
        let (_never, slow) = std::sync::mpsc::channel::<()>();
        turns[0].notified().await;
        turns[1].notify_one();
        slow.recv_timeout(Duration::from_secs(4)).ok();
        assert!(stream.read_u8().await.is_err(), "it was refused");
        // What iroh says in the end. If it keeps the refusal one day, `first` can go.
        let forgotten = async {
            while link.connection.close_reason() != Some(ConnectionError::Reset) {
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), forgotten).await?;
        let why = link.why();
        assert!(matches!(why, Some(DialError::AuthRefused(_))), "{why:?}");
        Ok(())
    })
}
