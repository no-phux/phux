//! A server that others reach, and a device at the other end of a real QUIC
//! connection, with a record in a real registry.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;
use phux_client_core::blocks::Request;
use phux_config::{PolicyCfg, PolicyMode, SatelliteConfigEntry};
use phux_core::block::BlockKey;
use phux_dial::quic::{QuicDial, dial};
use phux_dial::{CertTrust, TlsClientIdentity};
use phux_protocol::ids::StreamId;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{self as ask, FromClient, Hello};
use phux_protocol::v2::server::{Failed, HelloOk, ToClient};
use phux_protocol::wire::frame::{DetachReason, MAX_FRAME_LEN};
use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport};
use tokio::sync::watch;
use tokio::task::{JoinHandle, LocalSet};
use tokio_util::sync::CancellationToken;

use super::super::{Guests, Listen, Outside, asked};
use crate::auth::TOKEN_LEN;
use crate::hub::SatelliteSource;
use crate::runtime::ServerEnv;
use crate::server::host::Server;
use crate::server::rights::tests::guest::{Guest, LINE, Place, Tested, change, is_answer, why};
use crate::server::socket::Entry;
use crate::server::{watch as judge, way};
use crate::transport::FrameReader as _;
use crate::transport::quic::QuicReader;
use crate::workload::{
    ClientMaterial, EnrolledFor, PreparedEnrollment, WorkloadPaths, init_authority,
    prepare_enrollment,
};

/// Longer than anything here takes on a busy machine.
pub(super) const SOON: Duration = Duration::from_secs(30);

/// Longer than an address that was not there is left alone.
const LATE: Duration = Duration::from_hours(1);

pub(super) const TOKEN: [u8; TOKEN_LEN] = [0x11; TOKEN_LEN];

/// A server with a session for guests and another one, a block in each, and a
/// way in.
pub(super) struct Site {
    pub(super) place: Place,
    pub(super) block: BlockKey,
    pub(super) hidden: BlockKey,
    pub(super) paths: WorkloadPaths,
    pub(super) addr: SocketAddr,
    /// The same over WebSocket.
    pub(super) web: SocketAddr,
    /// Whether whoever comes is let in now.
    pub(super) open: watch::Sender<bool>,
    pub(super) outside: Outside,
    dir: tempfile::TempDir,
    pub(super) entry: Entry,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Site {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Site {
    pub(super) async fn new() -> Tested<Self> {
        let place = Place::new().await?;
        let block = place.block(LINE, place.ours).await?;
        let hidden = place.block(LINE, place.theirs).await?;
        // From here on it is about a network, which takes its time.
        tokio::time::resume();
        let dir = tempfile::tempdir()?;
        let at = |name: &str| dir.path().join(name);
        let paths = WorkloadPaths::in_dir(dir.path());
        init_authority(&paths.ca_cert, &paths.ca_key)?;
        let (cert, key) = (at("cert.pem"), at("key.pem"));
        crate::transport::tls::ensure_self_signed(&cert, &key)?;
        crate::auth::write_test_credential(&at("tokens"), &TOKEN);
        let env = ServerEnv {
            ws_addr: Some(([127, 0, 0, 1], 0).into()),
            quic_addr: Some(([127, 0, 0, 1], 0).into()),
            // As on an address that others can reach.
            ws_secure: true,
            ws_tokens: Some(at("tokens")),
            tls_cert: Some(cert),
            tls_key: Some(key),
            workload_ca: Some(paths.ca_cert.clone()),
            workload_ca_key: Some(paths.ca_key.clone()),
            workload_keys: Some(paths.registry.clone()),
            // The tailnet of this machine is not a test's.
            no_auto_listen: true,
            ..ServerEnv::default()
        };
        let policy = PolicyCfg {
            mode: Some(PolicyMode::Paired),
            tailnet_owner: false,
        };
        let (policy, listening) = asked(
            Listen {
                policy,
                env,
                ..Listen::default()
            },
            false,
        )?;
        let records = policy.workload_registry();
        place
            .host
            .with(|server, _| server.registry.around_mut().records = records);
        let (open, is_open) = watch::channel(true);
        let entry = Entry {
            host: place.host.clone(),
            guests: Guests::new(policy),
            ways: way::Ways::new(
                SatelliteSource::new(|| Ok(linked())),
                at("ssh").into(),
                None,
            ),
            is_open,
        };
        let watch = judge::watch(place.host.clone(), entry.guests.clone());
        let listening = listening.ok_or("no way in")?;
        let outside = Outside::new(&entry, listening, &CancellationToken::new());
        let tasks = vec![
            tokio::task::spawn_local(outside.clone().listen()),
            tokio::task::spawn_local(watch),
        ];
        let addr = bound(&place, RemoteListenerTransport::Quic).await?;
        let web = bound(&place, RemoteListenerTransport::Wss).await?;
        Ok(Self {
            place,
            block,
            hidden,
            paths,
            addr,
            web,
            open,
            outside,
            dir,
            entry,
            tasks,
        })
    }

    /// Pair a device: how it dials, and its record.
    pub(super) fn pair(&self, name: &str, scopes: &[&str]) -> Tested<(QuicDial, String)> {
        let dir = self.dir.path().join(name);
        std::fs::create_dir(&dir)?;
        let (identity, id) = enroll(&self.paths, &dir, scopes)?;
        let dial = QuicDial {
            addr: self.addr,
            alternates: Vec::new(),
            server_name: "localhost".to_owned(),
            token: Some(TOKEN.to_vec()),
            trust: CertTrust::SkipVerify,
            inner: None,
            identity: Some(identity),
        };
        Ok((dial, id))
    }

    /// A device that may do that in the session for guests, and is in.
    pub(super) async fn device(&self, name: &str, verbs: &str) -> Tested<(Far, String)> {
        let (dial, id) = self.pair(name, &[&format!("{verbs}@session:{}", self.place.ours)])?;
        let mut far = Far::dial(&dial).await?;
        far.greet().await?;
        Ok((far, id))
    }

    pub(super) fn dir(&self) -> &Path {
        self.dir.path()
    }

    /// Listen at another address too, which nothing can be bound to yet.
    pub(super) async fn waits_for(&mut self, addr: SocketAddr) -> Tested {
        let mut late = self.outside.clone();
        let env = Arc::make_mut(&mut late.listening.env);
        (env.ws_addr, env.quic_addr) = (None, Some(addr));
        self.tasks.push(tokio::task::spawn_local(late.listen()));
        let waits = |slot: &RemoteListenerSlot| !slot.bound && slot.addr == Some(addr.to_string());
        listens(&self.place, RemoteListenerTransport::Quic, waits).await?;
        Ok(())
    }

    /// Give that up.
    pub(super) async fn stops_waiting(&mut self) {
        if let Some(waits) = self.tasks.pop() {
            waits.abort();
            drop(waits.await);
        }
    }

    /// Until it listens there. The clock of a test does not wait.
    pub(super) async fn has_bound(&self) -> Tested<SocketAddr> {
        tokio::time::pause();
        tokio::time::advance(LATE).await;
        tokio::time::resume();
        bound(&self.place, RemoteListenerTransport::Quic).await
    }

    /// Take back the one token that all devices here have.
    pub(super) fn revoke_token(&self) -> Tested {
        let path = self.dir.path().join("tokens");
        let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        let one = &mut kept["credentials"][0];
        one["revoked_at"] = one["issued_at"].clone();
        std::fs::write(path, serde_json::to_vec(&kept)?)?;
        Ok(())
    }

    /// How many devices are in.
    pub(super) fn devices(&self) -> usize {
        let count = |server: &mut Server| {
            let clients = server.clients.values();
            clients.filter(|one| one.proof.is_some()).count()
        };
        self.place.host.with(|server, _| count(server))
    }

    /// Until a connection has proved who it is, and is to say hello.
    pub(super) async fn has_let_through(&self) -> Tested {
        let taken = async {
            while self.entry.guests.seats.borrow().is_empty() {
                tokio::task::yield_now().await;
            }
        };
        Ok(tokio::time::timeout(SOON, taken).await?)
    }

    pub(super) fn owner(&self) -> Guest {
        self.place.join(&crate::policy::ConnectionGrant::owner())
    }
}

/// The one computer that is linked. What is there is up to the test.
fn linked() -> Vec<SatelliteConfigEntry> {
    vec![SatelliteConfigEntry {
        name: "box".to_owned(),
        endpoint: "ssh://box".to_owned(),
        enabled: true,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: None,
    }]
}

/// The address of a listener, once it is open.
async fn bound(place: &Place, transport: RemoteListenerTransport) -> Tested<SocketAddr> {
    let slot = listens(place, transport, |slot| slot.bound).await?;
    Ok(slot.addr.ok_or("no address")?.parse()?)
}

/// What became of a listener, once `is` is true of it.
pub(super) async fn listens(
    place: &Place,
    transport: RemoteListenerTransport,
    is: impl Fn(&RemoteListenerSlot) -> bool,
) -> Tested<RemoteListenerSlot> {
    let slot = |server: &Server| {
        let mut slots = server.reached_at.read().listeners.into_iter();
        slots.find(|slot| slot.transport == transport && is(slot))
    };
    place
        .host
        .until(SOON, |server| slot(server).is_some())
        .await;
    let found = place.host.with(|server, _| slot(server));
    found.ok_or_else(|| "it does not listen as it should".into())
}

/// Pair a device: the certificate it gets, and its record.
pub(super) fn enroll(
    paths: &WorkloadPaths,
    dir: &Path,
    scopes: &[&str],
) -> Tested<(TlsClientIdentity, String)> {
    let (certificate, private_key) = (dir.join("pem"), dir.join("key"));
    let key = rcgen::KeyPair::generate()?;
    std::fs::write(&private_key, key.serialize_pem())?;
    let record = paths.enroll_test_scopes(&key, &certificate, scopes, Some(EnrolledFor::Human));
    let identity = TlsClientIdentity::PemFiles {
        certificate,
        private_key,
    };
    Ok((identity, record.id))
}

/// A key of a device and its certificate, which is in no record.
pub(super) fn signed(
    paths: &WorkloadPaths,
    dir: &Path,
) -> Tested<(TlsClientIdentity, PreparedEnrollment)> {
    let (certificate, private_key) = (dir.join("pem"), dir.join("key"));
    let key = rcgen::KeyPair::generate()?;
    std::fs::write(&private_key, key.serialize_pem())?;
    let request = rcgen::CertificateParams::default().serialize_request(&key)?;
    let request = ClientMaterial::from_pem(request.pem()?.as_bytes())?;
    let ends = jiff::Timestamp::now().as_second() + 3600;
    let signed = prepare_enrollment(paths, &request, ends)?;
    std::fs::write(&certificate, signed.issued_chain_pem().ok_or("no chain")?)?;
    let identity = TlsClientIdentity::PemFiles {
        certificate,
        private_key,
    };
    Ok((identity, signed))
}

/// The device's end.
pub(super) struct Far {
    _connection: (quinn::Endpoint, quinn::Connection),
    send: quinn::SendStream,
    from: QuicReader,
    asked: u32,
}

impl Far {
    pub(super) async fn dial(way: &QuicDial) -> Tested<Self> {
        let dialed = tokio::time::timeout(SOON, dial(way)).await??;
        let (endpoint, connection, send, recv) = dialed;
        Ok(Self {
            _connection: (endpoint, connection),
            send,
            from: QuicReader::from_stream(recv),
            asked: 0,
        })
    }

    pub(super) async fn send(&mut self, message: impl Into<FromClient>) -> Tested {
        let mut bytes = BytesMut::new();
        message.into().encode(&mut bytes)?;
        self.send.write_all(&bytes).await?;
        Ok(())
    }

    /// The bytes of the next message, or `None` when the server hung up.
    pub(super) async fn frame(&mut self) -> Tested<Option<BytesMut>> {
        let next = self.from.read_frame_capped(MAX_FRAME_LEN);
        Ok(tokio::time::timeout(SOON, next).await?.ok().flatten())
    }

    pub(super) async fn hear(&mut self) -> Tested<ToClient> {
        let frame = self.frame().await?.ok_or("it hung up")?;
        match wire::FromServer::decode(&frame.freeze())? {
            wire::FromServer::Client(message) => Ok(message),
            other @ wire::FromServer::Creator(_) => {
                Err(format!("not for a client: {other:?}").into())
            }
        }
    }

    pub(super) async fn greet(&mut self) -> Tested<HelloOk> {
        self.send(Hello::new("far\u{1b}")).await?;
        match self.hear().await? {
            ToClient::HelloOk(ok) => Ok(ok),
            other => Err(format!("not let in: {other:?}").into()),
        }
    }

    /// The answer to one request, with everything else it hears before.
    pub(super) async fn ask(
        &mut self,
        message: impl FnOnce(u32) -> FromClient,
    ) -> Tested<Result<ToClient, Failed>> {
        self.asked += 1;
        self.send(message(self.asked)).await?;
        self.answers().await
    }

    /// The next answer, to whatever was asked.
    async fn answers(&mut self) -> Tested<Result<ToClient, Failed>> {
        loop {
            match self.hear().await? {
                ToClient::Failed(no) => return Ok(Err(no)),
                other if is_answer(&other) => return Ok(Ok(other)),
                _ => {}
            }
        }
    }

    pub(super) async fn answer(&mut self) -> Tested<String> {
        Ok(in_a_word(self.answers().await?))
    }

    pub(super) async fn says(&mut self, message: impl FnOnce(u32) -> FromClient) -> Tested<String> {
        Ok(in_a_word(self.ask(message).await?))
    }

    pub(super) async fn applies(&mut self, request: &Request) -> Tested<String> {
        let change = change(request, self.asked + 1)?;
        self.says(|_| change).await
    }

    pub(super) async fn types(&mut self, stream: StreamId, text: &'static str) -> Tested {
        let typed = ask::Input {
            stream,
            seq: 1,
            format: 0,
            act: wire::Act::Typed,
            bytes: wire::Data(text.into()),
        };
        self.send(typed).await
    }

    /// Everything until the server ends the connection, and its last words.
    pub(super) async fn last(&mut self) -> Tested<(Vec<ToClient>, Option<DetachReason>)> {
        let mut heard = Vec::new();
        while let Some(frame) = self.frame().await? {
            match wire::FromServer::decode(&frame.freeze())? {
                wire::FromServer::Client(ToClient::Detached(over)) => {
                    let reason = over.reason.and_then(DetachReason::from_wire);
                    assert!(self.frame().await?.is_none(), "more after the end");
                    return Ok((heard, reason));
                }
                wire::FromServer::Client(message) => heard.push(message),
                other @ wire::FromServer::Creator(_) => {
                    return Err(format!("not for a client: {other:?}").into());
                }
            }
        }
        Ok((heard, None))
    }
}

fn in_a_word(answer: Result<ToClient, Failed>) -> String {
    answer.map_or_else(|no| why(&no), |_| "done".to_owned())
}

pub(super) async fn local(test: impl Future<Output = Tested>) -> Tested {
    LocalSet::new().run_until(test).await
}
