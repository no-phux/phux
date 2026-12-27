//! A computer that has no address of its own: it is reached by its key over
//! iroh, or through a relay that sees nothing of what is said.

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::BytesMut;
use phux_config::{ConnectorConfigEntry, PolicyCfg, PolicyMode};
use phux_dial::iroh::{self, Discovery, IrohDial};
use phux_dial::quic::{DialedStream, InnerTls, QuicDial, dial_stream};
use phux_dial::relay::{RelayRuntime, cert_fingerprint, config_in};
use phux_dial::{CertTrust, DialError, TlsClientIdentity};
use phux_protocol::enroll::Request;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{FromClient, Hello};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::framing::split_frame;
use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::task::JoinHandle;

use super::site::{SOON, Site, TOKEN, listens, local};
use crate::server2::listeners::{Listen, asked};
use crate::server2::rights::tests::guest::Tested;
use crate::transport::iroh::{IrohListen, secret_path};
use crate::transport::tls::{ensure_server_identity, presented_authority};
use crate::workload::tickets::{mint_ticket, tickets_path};
use crate::workload::{PAIRED_DEVICE_SCOPE, WorkloadPaths, init_authority};

const ROUTE: &str = "a-route";
/// What the device calls itself, which nobody on the way may read.
const NAME: &str = "a-device-that-the-relay-does-not-know";
const AGAIN: Duration = Duration::from_millis(20);

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|window| window == needle)
}

/// Let the site be reached in one more way. Gives the pin of its authority.
fn opens(
    site: &Site,
    paths: &WorkloadPaths,
    connectors: Vec<ConnectorConfigEntry>,
    iroh: Option<IrohListen>,
) -> Tested<(String, JoinHandle<()>)> {
    let folder = paths.registry.parent().ok_or("no folder")?;
    let (cert, key) = (folder.join("issued.pem"), folder.join("issued.key"));
    ensure_server_identity(&cert, &key, &[], paths)?;
    let authority = presented_authority(&cert)?.ok_or("nobody issued it")?;
    let mut env = (*site.outside.listening.env).clone();
    (env.ws_addr, env.quic_addr) = (None, None);
    (env.tls_cert, env.tls_key) = (Some(cert), Some(key));
    let policy = PolicyCfg {
        mode: Some(PolicyMode::Paired),
        tailnet_owner: false,
    };
    let listen = Listen {
        policy,
        env,
        connectors,
        iroh,
    };
    let mut more = site.outside.clone();
    more.listening = asked(listen, false)?.1.ok_or("no way in")?;
    Ok((authority, tokio::task::spawn_local(more.listen())))
}

/// Say hello, and hear the first word of the server.
async fn greets(stream: impl AsyncRead + AsyncWrite + Unpin) -> Tested<ToClient> {
    let mut stream = stream;
    let mut bytes = BytesMut::new();
    FromClient::from(Hello::new(NAME)).encode(&mut bytes)?;
    stream.write_all(&bytes).await?;
    stream.flush().await?;
    bytes.clear();
    let first = async {
        loop {
            if let Some(frame) = split_frame(&mut bytes)? {
                return Tested::Ok(frame);
            }
            if stream.read_buf(&mut bytes).await? == 0 {
                return Err("it hung up".into());
            }
        }
    };
    let frame = tokio::time::timeout(SOON, first).await??;
    match wire::FromServer::decode(&frame.freeze())? {
        wire::FromServer::Client(message) => Ok(message),
        wire::FromServer::Creator(_) => Err("not for a client".into()),
    }
}

/// A key that asks for its certificate with a ticket that counts once.
fn asks(paths: &WorkloadPaths) -> Tested<(rcgen::KeyPair, Request)> {
    let key = rcgen::KeyPair::generate()?;
    let names = rcgen::CertificateParams::new(Vec::<String>::new())?;
    let scopes = vec![PAIRED_DEVICE_SCOPE.to_owned()];
    let ticket = mint_ticket(&tickets_path(&paths.registry), scopes, 3600, 600)?;
    let request = Request {
        ticket: hex::decode(ticket.secret_hex)?,
        csr: names.serialize_request(&key)?.der().to_vec(),
    };
    Ok((key, request))
}

fn holds(site: &Site, chain: &str, key: &rcgen::KeyPair) -> Tested<TlsClientIdentity> {
    let at = |name: &str| site.dir().join(name);
    let (certificate, private_key) = (at("given.pem"), at("given.key"));
    std::fs::write(&certificate, chain)?;
    std::fs::write(&private_key, key.serialize_pem())?;
    Ok(TlsClientIdentity::PemFiles {
        certificate,
        private_key,
    })
}

/// Whoever knows only the key of the computer gets nowhere.
#[tokio::test(start_paused = true)]
async fn it_is_reached_by_its_key_alone() -> Tested {
    local(Box::pin(async {
        let site = Site::new().await?;
        let at = std::net::UdpSocket::bind("127.0.0.1:0")?.local_addr()?;
        let listen = IrohListen {
            discovery: Discovery::Local,
            bind: Some(at),
            secret: Some(secret_path(site.dir())),
            relays: Vec::new(),
        };
        let (authority, listener) = opens(&site, &site.paths, Vec::new(), Some(listen))?;
        let is_there = |slot: &RemoteListenerSlot| slot.bound;
        let slot = listens(&site.place, RemoteListenerTransport::Iroh, is_there).await?;
        let endpoint = slot.addr.ok_or("no address")?;
        let way = |ca: &str, token: Option<[u8; 32]>, identity| {
            let token = token.map(hex::encode);
            let mut way = IrohDial::plan(&endpoint, token.as_deref(), Some(ca), identity)?;
            (way.direct, way.discovery) = (vec![at], Discovery::Local);
            way.timeout = SOON;
            Tested::Ok(way)
        };

        let (key, request) = asks(&site.paths)?;
        let bare = way(&authority, None, TlsClientIdentity::None)?;
        let chain = iroh::enroll(&bare, &request).await?;
        let twice = iroh::enroll(&bare, &request).await;
        assert!(matches!(twice, Err(DialError::AuthRefused(_))), "{twice:?}");
        let device = holds(&site, &chain, &key)?;

        for stranger in [
            way(&authority, Some(TOKEN), TlsClientIdentity::None)?,
            way(&authority, Some([0x33; 32]), device.clone())?,
        ] {
            let heard = async {
                let (_link, stream) = iroh::dial(&stranger).await?;
                greets(stream).await
            };
            let heard: Tested<ToClient> = heard.await;
            assert!(!matches!(heard, Ok(ToClient::HelloOk(_))), "{heard:?}");
        }
        let other = way(&"ab".repeat(32), Some(TOKEN), device.clone())?;
        let other = iroh::dial(&other).await.map(|_| ());
        assert!(
            matches!(other, Err(DialError::AuthorityChanged(_))),
            "{other:?}"
        );
        assert_eq!(site.devices(), 0);

        let (_link, stream) = iroh::dial(&way(&authority, Some(TOKEN), device)?).await?;
        let heard = greets(stream).await?;
        assert!(matches!(heard, ToClient::HelloOk(_)), "{heard:?}");
        listener.abort();
        Ok(())
    }))
    .await
}

/// Dial until the server holds its route.
async fn through(way: &QuicDial) -> Result<(quinn::Endpoint, DialedStream), DialError> {
    let tries = async {
        loop {
            match dial_stream(way).await {
                Err(DialError::Connect(why)) if why.contains("route offline") => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Ok((endpoint, _connection, stream)) => return Ok((endpoint, stream)),
                Err(why) => return Err(why),
            }
        }
    };
    let late = |_| DialError::Connect("the route never came".to_owned());
    tokio::time::timeout(SOON, tries).await.map_err(late)?
}

async fn greets_through(way: &QuicDial) -> Tested<ToClient> {
    match through(way).await? {
        (_endpoint, DialedStream::Inner(stream)) => greets(*stream).await,
        (_endpoint, DialedStream::Plain { send, recv }) => {
            greets(tokio::io::join(recv, send)).await
        }
    }
}

/// What it passes on is of no use to it, and it can't put another computer in
/// the place of the one that a device knows.
#[tokio::test(start_paused = true)]
async fn a_relay_learns_nothing_of_whom_it_connects() -> Tested {
    local(Box::pin(async {
        let site = Site::new().await?;
        let folder = site.dir().join("relay");
        std::fs::create_dir(&folder)?;
        let mine = [0x31; 32];
        let routes = format!("{} {ROUTE}\n", hex::encode(mine));
        std::fs::write(folder.join("relay-tokens"), routes)?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let anywhere = ([127, 0, 0, 1], 0).into();
        let relay = RelayRuntime::new(config_in(anywhere, &folder))
            .with_observed_consumer_bytes(seen.clone())
            .bind()?;
        let addr = relay.local_addr();
        // It serves until the test ends, and its runtime with it.
        let _relay = tokio::spawn(relay.serve(std::future::pending()));
        let pin = cert_fingerprint(&folder.join("relay-cert.pem"))?;
        let token = folder.join("token");
        std::fs::write(&token, hex::encode(mine))?;
        std::fs::set_permissions(&token, Permissions::from_mode(0o600))?;
        let connector = || ConnectorConfigEntry {
            relay: addr.to_string(),
            token_file: Some(token.clone()),
            cert_fingerprint: Some(pin.clone()),
        };
        let (authority, listener) = opens(&site, &site.paths, vec![connector()], None)?;

        let session = |identity| InnerTls {
            trust: CertTrust::Authority {
                ca: authority.clone(),
            },
            identity,
            server_name: ROUTE.to_owned(),
        };
        let way = |inner| QuicDial {
            addr,
            alternates: Vec::new(),
            server_name: ROUTE.to_owned(),
            token: Some(TOKEN.to_vec()),
            trust: CertTrust::Pinned(pin.clone()),
            identity: Some(TlsClientIdentity::None),
            inner,
        };
        // Once this is answered, the relay holds its route.
        let early = greets_through(&way(Some(session(TlsClientIdentity::None)))).await;
        assert!(early.is_err(), "{early:?}");

        let (key, request) = asks(&site.paths)?;
        let enrolls = phux_dial::enroll::EnrollDial {
            addr,
            alternates: Vec::new(),
            server_name: ROUTE.to_owned(),
            trust: CertTrust::Pinned(pin.clone()),
            inner: Some(session(TlsClientIdentity::None)),
        };
        let chain = phux_dial::enroll::enroll(&enrolls, &request).await?;
        let twice = phux_dial::enroll::enroll(&enrolls, &request).await;
        assert!(matches!(twice, Err(DialError::AuthRefused(_))), "{twice:?}");
        let device = way(Some(session(holds(&site, &chain, &key)?)));
        let heard = greets_through(&device).await?;
        assert!(matches!(heard, ToClient::HelloOk(_)), "{heard:?}");
        let saw = seen.lock().map_err(|_| "it fell")?.clone();

        // Nobody without a certificate, though the way is open.
        for stranger in [way(None), way(Some(session(TlsClientIdentity::None)))] {
            let heard = greets_through(&stranger).await;
            assert!(heard.is_err(), "{heard:?}");
        }
        listener.abort();
        drop(listener.await);

        // Another computer on the same route, with an authority of its own.
        let folder = site.dir().join("other");
        std::fs::create_dir(&folder)?;
        let theirs = WorkloadPaths::in_dir(&folder);
        init_authority(&theirs.ca_cert, &theirs.ca_key)?;
        let (_, other) = opens(&site, &theirs, vec![connector()], None)?;
        // The relay may still know the one that just left.
        let answers = async {
            loop {
                match through(&device).await.map(|_| ()) {
                    Err(DialError::Connect(_)) => tokio::time::sleep(AGAIN).await,
                    answer => return answer,
                }
            }
        };
        let refused = tokio::time::timeout(SOON, answers).await?;
        assert!(
            matches!(refused, Err(DialError::AuthorityChanged(_))),
            "{refused:?}"
        );
        other.abort();

        assert!(contains(&saw, ROUTE.as_bytes()), "it saw the name it needs");
        let ticket = &request.ticket;
        for secret in [
            NAME.as_bytes(),
            &TOKEN,
            hex::encode(TOKEN).as_bytes(),
            ticket,
        ] {
            assert!(!contains(&saw, secret), "it saw more");
        }
        Ok(())
    }))
    .await
}
