//! Direct device-to-device connections over iroh: a server whose only remote
//! door is its iroh endpoint, dialed by endpoint id with the production iroh
//! dialer. Discovery stays on loopback; the admission is the production one.
//!
//! ```text
//! device --iroh "phux-iroh/1" (endpoint id)--> server endpoint --> dispatch
//!        \_______ TLS 1.3 (server CA pin, bearer inside) _______/
//! ```

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use phux_dial::iroh::{Discovery, IrohDial};
use phux_dial::{DialError, TlsClientIdentity};
use phux_protocol::wire::RemoteListenerTransport;
use phux_protocol::wire::frame::FrameKind;
use phux_server::ServerConfig;
use phux_server::transport::iroh::{IrohListen, endpoint_id, secret_path};
use phux_server::workload::WorkloadPaths;
use phux_server_testkit::WIRE_RECV_TIMEOUT;
use tokio::sync::oneshot;

use crate::relay_common::{hello, private_dir, read_frame, write_frame, write_private};

/// A server whose only remote door is its iroh endpoint on loopback.
struct IrohServer {
    _dir: tempfile::TempDir,
    authority: String,
    bearer: Vec<u8>,
    paths: WorkloadPaths,
    endpoint: String,
    addr: SocketAddr,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Result<(), phux_server::ServerError>>,
}

/// A loopback UDP port nothing holds now.
fn free_udp_port() -> SocketAddr {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").expect("probe");
    socket.local_addr().expect("addr")
}

impl IrohServer {
    async fn start(paired: bool) -> Self {
        let dir = private_dir();
        let root = dir.path();
        let paths = WorkloadPaths::with_overrides(
            Some(root.join("workload-ca.pem")),
            Some(root.join("workload-ca.key")),
            Some(root.join("workload-keys")),
        );
        let (cert, key) = (root.join("remote-cert.pem"), root.join("remote-key.pem"));
        phux_server::transport::tls::ensure_server_identity(&cert, &key, &[], &paths)
            .expect("server identity");
        let authority = phux_server::transport::tls::presented_authority(&cert)
            .expect("chain")
            .expect("issued by the CA");
        let bearer = phux_server_testkit::embedder::mint_bearer(&root.join("consumer-tokens"));
        let mut cfg = ServerConfig {
            socket_path: root.join("phux.sock"),
            pre_seeded_session: None,
            seed_with_pty: false,
            seed_command: None,
            env: phux_server::ServerEnv {
                ws_tokens: Some(root.join("consumer-tokens")),
                tls_cert: Some(cert),
                tls_key: Some(key),
                ..phux_server::ServerEnv::default()
            },
            ..ServerConfig::with_default_socket()
        };
        if paired {
            cfg.policy_mode = Some(phux_config::PolicyMode::Paired);
            cfg.env.workload_ca = Some(paths.ca_cert.clone());
            cfg.env.workload_ca_key = Some(paths.ca_key.clone());
            cfg.env.workload_keys = Some(paths.registry.clone());
        } else {
            crate::relay_common::embedder_seeded(&mut cfg, None);
        }
        let addr = free_udp_port();
        let listen = IrohListen {
            discovery: Discovery::Local,
            bind: Some(addr),
            secret: Some(secret_path(root)),
            relays: Vec::new(),
        };
        let (stop, stopped) = oneshot::channel();
        let (listening, bound) = oneshot::channel();
        let task = tokio::task::spawn_local(async move {
            phux_server_testkit::terminal_server(cfg)
                .iroh(listen)
                .on_listening(move |report| {
                    let _ = listening.send(report.clone());
                })
                .run_async(async move {
                    let _ = stopped.await;
                })
                .await
        });
        let report = tokio::time::timeout(Duration::from_secs(20), bound)
            .await
            .expect("listening in time")
            .expect("listening");
        let row = report
            .listeners
            .iter()
            .find(|slot| slot.transport == RemoteListenerTransport::Iroh)
            .expect("an iroh row");
        assert!(row.bound, "the iroh endpoint bound: {row:?}");
        let endpoint = row.addr.clone().expect("its address");
        let id = endpoint_id(&secret_path(root)).expect("the key exists");
        assert_eq!(
            endpoint,
            phux_dial::iroh::address(&id),
            "the row names the key's id"
        );
        Self {
            _dir: dir,
            authority,
            bearer,
            paths,
            endpoint,
            addr,
            stop,
            task,
        }
    }

    /// A dial of this server pinning `ca`, presenting `identity`.
    fn plan(&self, ca: &str, token: Option<&[u8]>, identity: TlsClientIdentity) -> IrohDial {
        let token = token.map(hex::encode);
        let mut dial =
            IrohDial::plan(&self.endpoint, token.as_deref(), Some(ca), identity).expect("plan");
        dial.direct = vec![self.addr];
        dial.discovery = Discovery::Local;
        dial.timeout = Duration::from_secs(10);
        dial
    }

    async fn stop(self) {
        let _ = self.stop.send(());
        self.task.await.expect("server task").expect("shutdown");
    }
}

/// HELLO over `dial`; the server's first answer, or why the dial failed.
async fn iroh_hello(dial: &IrohDial) -> Result<FrameKind, DialError> {
    let (link, stream) = phux_dial::iroh::dial(dial).await?;
    let (mut reader, mut writer) = tokio::io::split(stream);
    let answer = tokio::time::timeout(WIRE_RECV_TIMEOUT, async {
        write_frame(&mut writer, &hello("iroh-e2e")).await?;
        read_frame(&mut reader).await
    })
    .await
    .map_err(|_| DialError::Connect("no answer".to_owned()))?
    .map_err(|err| DialError::Connect(err.to_string()));
    link.close();
    answer
}

/// The server's bearer is still checked over iroh, and the session inside
/// is pinned to the server's CA: someone holding only the endpoint id gets
/// nowhere.
#[test]
fn a_device_reaches_the_server_by_endpoint_id_and_only_with_its_credentials() {
    phux_server_testkit::run_local(async {
        let server = IrohServer::start(false).await;
        let ca = server.authority.clone();

        let ok = server.plan(&ca, Some(&server.bearer), TlsClientIdentity::None);
        let answer = iroh_hello(&ok).await.expect("admitted");
        assert!(matches!(answer, FrameKind::HelloOk { .. }), "{answer:?}");

        let bad_token = server.plan(&ca, Some(&[0x33; 32]), TlsClientIdentity::None);
        assert!(
            !matches!(iroh_hello(&bad_token).await, Ok(FrameKind::HelloOk { .. })),
            "a wrong bearer is refused"
        );

        let wrong_ca = server.plan(
            &"ab".repeat(32),
            Some(&server.bearer),
            TlsClientIdentity::None,
        );
        let refused = iroh_hello(&wrong_ca).await;
        assert!(
            matches!(refused, Err(DialError::AuthorityChanged(_))),
            "a client pinning another CA refuses the server: {refused:?}"
        );
        server.stop().await;
    });
}

/// Under `paired`: a certificate-less device is refused; it enrolls over
/// iroh with a ticket and is then admitted with that certificate; the
/// ticket does not enroll twice.
#[test]
fn under_paired_a_device_enrolls_over_iroh_and_is_then_admitted() {
    phux_server_testkit::run_local(async {
        let server = IrohServer::start(true).await;
        let ca = server.authority.clone();
        let bare = server.plan(&ca, Some(&server.bearer), TlsClientIdentity::None);
        assert!(
            !matches!(iroh_hello(&bare).await, Ok(FrameKind::HelloOk { .. })),
            "a session without a certificate is refused"
        );

        let key = rcgen::KeyPair::generate().expect("key");
        let csr = rcgen::CertificateParams::new(Vec::<String>::new())
            .expect("params")
            .serialize_request(&key)
            .expect("csr")
            .der()
            .to_vec();
        let minted = phux_server::workload::tickets::mint_ticket(
            &phux_server::workload::tickets::tickets_path(&server.paths.registry),
            vec![phux_server::workload::PAIRED_DEVICE_SCOPE.to_owned()],
            3600,
            600,
        )
        .expect("ticket");
        let request = phux_protocol::enroll::Request {
            ticket: hex::decode(minted.secret_hex).expect("hex"),
            csr,
        };
        let enroll = server.plan(&ca, None, TlsClientIdentity::None);
        let chain = phux_dial::iroh::enroll(&enroll, &request)
            .await
            .expect("enrolled over iroh");
        phux_dial::enroll::check_issued_chain(
            &chain,
            &rcgen::PublicKeyData::subject_public_key_info(&key),
            Some(&ca),
        )
        .expect("the reply passes the client checks");
        let replay = phux_dial::iroh::enroll(&enroll, &request).await;
        assert!(
            matches!(replay, Err(DialError::AuthRefused(_))),
            "{replay:?}"
        );

        let identity = enrolled_identity(&chain, &key);
        let admitted = server.plan(&ca, Some(&server.bearer), identity.identity());
        let answer = iroh_hello(&admitted).await.expect("admitted");
        assert!(matches!(answer, FrameKind::HelloOk { .. }), "{answer:?}");
        server.stop().await;
    });
}

/// The enrolled certificate and key on disk, owner-only.
struct Enrolled {
    dir: tempfile::TempDir,
}

impl Enrolled {
    fn identity(&self) -> TlsClientIdentity {
        TlsClientIdentity::PemFiles {
            certificate: self.dir.path().join("c.pem"),
            private_key: self.dir.path().join("c.key"),
        }
    }
}

fn enrolled_identity(chain: &str, key: &rcgen::KeyPair) -> Enrolled {
    let dir = tempfile::tempdir().expect("tempdir");
    write_cert(dir.path(), chain);
    write_private(&dir.path().join("c.key"), key.serialize_pem());
    Enrolled { dir }
}

fn write_cert(dir: &Path, chain: &str) {
    std::fs::write(dir.join("c.pem"), chain).expect("chain");
}
