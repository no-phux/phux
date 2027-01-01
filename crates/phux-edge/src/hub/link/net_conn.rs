//! Dialing the network transport and the connection's writer half.

use phux_dial::DialError;

use super::{
    AbortOnDrop, Arc, DialSpec, Mutex, NetLinkConn, NetLinkReader, NetLinkTransport, NetLinkWriter,
    QuicDial, SSH_STDERR_TAIL_MAX, SatelliteHost, WsDial, read_tail, ssh_argv,
};

/// Why a computer is not reached.
#[derive(Debug, thiserror::Error)]
#[error("{why}")]
pub struct NotReached {
    why: String,
    /// Nobody is there, and not that somebody refused.
    pub is_unanswered: bool,
}

impl From<String> for NotReached {
    fn from(why: String) -> Self {
        Self {
            why,
            is_unanswered: false,
        }
    }
}

impl From<DialError> for NotReached {
    fn from(why: DialError) -> Self {
        Self {
            is_unanswered: matches!(why, DialError::Unreachable(_)),
            why: why.to_string(),
        }
    }
}

impl NetLinkTransport {
    /// A connection on which nothing was said yet.
    pub(super) async fn dial(
        &self,
        host: &SatelliteHost,
        spec: &DialSpec,
        token: Option<String>,
    ) -> Result<NetLinkConn, NotReached> {
        match spec {
            DialSpec::Inbound => Ok(self.adopt_inbound(host).await?),
            DialSpec::Quic {
                host,
                port,
                trust,
                identity,
                ..
            } => {
                let bare = host.trim_matches(['[', ']']);
                let resolved = phux_dial::addrs::lookup(bare, *port)
                    .await
                    .map_err(|err| format!("resolve {host}:{port}: {err}"))?;
                let token = token
                    .as_deref()
                    .map(phux_dial::quic::parse_token_hex)
                    .transpose()
                    .map_err(|err| err.to_string())?;
                let dial = QuicDial {
                    addr: resolved.addr,
                    alternates: resolved.alternates,
                    server_name: bare.to_owned(),
                    token,
                    trust: trust.clone(),
                    identity: identity.as_ref().map(pem_identity),
                    inner: None,
                };
                let (endpoint, connection, send, recv) = phux_dial::quic::dial(&dial).await?;
                Ok(NetLinkConn::Quic {
                    _endpoint: endpoint,
                    ended: phux_dial::quic::Ended::of(&connection),
                    _connection: connection,
                    send,
                    recv,
                    buf: bytes::BytesMut::with_capacity(8192),
                })
            }
            DialSpec::Ws {
                url,
                trust,
                identity,
                ..
            } => {
                let dial = WsDial {
                    url: url.clone(),
                    token,
                    trust: trust.clone(),
                    tls_server_name: None,
                    identity: identity.as_ref().map(pem_identity),
                };
                let ws = phux_dial::ws::dial(&dial).await?;
                Ok(NetLinkConn::Ws {
                    ws: Box::new(ws),
                    last_inbound: std::time::Instant::now(),
                })
            }
            DialSpec::Ssh { user, host, port } => {
                // SSH authenticates the channel; there is no token.
                debug_assert!(token.is_none(), "ssh dials carry no bearer token");
                let args = ssh_argv(user.as_deref(), host, *port);
                Ok(ssh_link(&self.ssh_program, args)?)
            }
        }
    }
}

fn ssh_link(program: &std::ffi::OsStr, args: Vec<String>) -> Result<NetLinkConn, String> {
    phux_dial::network::ssh().map_err(|err| err.to_string())?;
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| format!("spawn {}: {err}", program.to_string_lossy()))?;
    // Missing pipes are a failed dial, not a panic.
    let stdin = child.stdin.take().ok_or("ssh child has no stdin pipe")?;
    let stdout = child.stdout.take().ok_or("ssh child has no stdout pipe")?;
    let mut stderr = child.stderr.take().ok_or("ssh child has no stderr pipe")?;
    // Drain fd 2 for the link's life (see `stderr_reader`).
    let stderr_reader = AbortOnDrop(tokio::task::spawn_local(async move {
        read_tail(&mut stderr, SSH_STDERR_TAIL_MAX).await
    }));
    Ok(NetLinkConn::Ssh {
        child,
        stdin,
        stdout,
        stderr_reader,
        buf: bytes::BytesMut::with_capacity(8192),
    })
}

impl NetLinkConn {
    pub(super) fn into_parts(self) -> (NetLinkReader, NetLinkWriter) {
        match self {
            Self::Quic {
                _endpoint: endpoint,
                _connection: connection,
                ended,
                send,
                recv,
                buf,
            } => (
                NetLinkReader::Quic {
                    _endpoint: endpoint,
                    ended,
                    recv,
                    buf,
                },
                NetLinkWriter::Quic {
                    _connection: connection,
                    send,
                },
            ),
            Self::Ws {
                ws, last_inbound, ..
            } => {
                let (sink, stream) = futures_util::StreamExt::split(*ws);
                let last_inbound = Arc::new(Mutex::new(last_inbound));
                (
                    NetLinkReader::Ws {
                        stream,
                        last_inbound: Arc::clone(&last_inbound),
                    },
                    NetLinkWriter::Ws { sink, last_inbound },
                )
            }
            Self::Ssh {
                child,
                stdin,
                stdout,
                stderr_reader,
                buf,
                ..
            } => (
                NetLinkReader::Ssh {
                    child,
                    stdout,
                    stderr_reader,
                    buf,
                },
                NetLinkWriter::Ssh { stdin },
            ),
        }
    }
}

/// The enrolled client certificate a `paired` satellite requires, as the
/// dialers take it.
fn pem_identity(
    (certificate, private_key): &(std::path::PathBuf, std::path::PathBuf),
) -> phux_dial::TlsClientIdentity {
    phux_dial::TlsClientIdentity::PemFiles {
        certificate: certificate.clone(),
        private_key: private_key.clone(),
    }
}
