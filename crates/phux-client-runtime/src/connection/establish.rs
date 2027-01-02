//! From a planned [`Dial`] to an established [`Io`], once for every lane.
//!
//! A [`Way`](super::Way) plans its [`Target`] and establishes it here; a
//! [`crate::session::Session`] establishes the [`Dial`] it was handed. Failures stay typed ([`DialFailure`]) so each
//! words and classifies them in its own vocabulary.

use std::path::{Path, PathBuf};
use std::time::Duration;

use phux_dial::DialError;
use phux_dial::quic::QuicDial;
use phux_dial::ws::WsDial;

use super::io::Io;
use super::{ConnectionEnd, Target};
use crate::dial::{Dial, PlanError, dial_message};
use crate::reconnect::is_fatal_refusal;

/// Why a dial did not produce a link.
#[derive(Debug)]
pub(crate) enum DialFailure {
    /// The Unix socket at `path` did not accept.
    Uds {
        /// The socket dialed.
        path: PathBuf,
        /// What `connect(2)` said.
        error: std::io::Error,
    },
    /// The WSL stdio bridge could not be started.
    #[cfg(windows)]
    Wsl(std::io::Error),
    /// The ssh stdio bridge could not be started; `PermissionDenied` when
    /// ssh refused the sign-in or the host key.
    Ssh(std::io::Error),
    /// The server here did not pass the connection on, for this reason.
    #[cfg(unix)]
    Linked(String),
    /// The remote dial failed (reachability, TLS, pin, or token).
    Remote(DialError),
    /// The QUIC connection closed as it was established, for this reason.
    Closed(DialError),
}

/// How long a server may take on the port that is not its own.
const BESIDE: Duration = Duration::from_secs(3);

impl DialFailure {
    /// That nobody is there, and not that somebody refused.
    const fn is_unanswered(&self) -> bool {
        matches!(self, Self::Remote(DialError::Unreachable(_)))
    }

    /// What this failure is to a caller that dials again: a refusal no retry
    /// can satisfy, or a drop.
    pub(super) fn end(self, name: &str) -> ConnectionEnd {
        match self {
            Self::Uds { path, error } => ConnectionEnd::Dropped(Some(format!(
                "{name}: could not connect to {}: {error}",
                path.display()
            ))),
            #[cfg(windows)]
            Self::Wsl(error) => ConnectionEnd::Dropped(Some(format!(
                "{name}: could not start the WSL stdio bridge: {error}"
            ))),
            // Only a person changes the answer: retrying would prompt again.
            Self::Ssh(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                ConnectionEnd::Refused(format!("{name}: {error}"))
            }
            Self::Ssh(error) => ConnectionEnd::Dropped(Some(format!(
                "{name}: could not start the ssh stdio bridge: {error}"
            ))),
            #[cfg(unix)]
            Self::Linked(why) => ConnectionEnd::Dropped(Some(why)),
            Self::Remote(error) if is_fatal_refusal(&error) => {
                ConnectionEnd::Refused(dial_message(name, &error))
            }
            Self::Closed(error @ DialError::AuthRefused(_)) => {
                ConnectionEnd::Refused(dial_message(name, &error))
            }
            Self::Remote(error) | Self::Closed(error) => {
                ConnectionEnd::Dropped(Some(dial_message(name, &error)))
            }
        }
    }
}

/// Sign in for `dial` ahead of its deadline: a key that waits for a touch or an approval is not cut off. Only
/// an ssh lane has a sign-in.
pub(crate) async fn sign_in(dial: &Dial) -> Result<(), DialFailure> {
    let Dial::Ssh {
        destination,
        askpass,
        ..
    } = dial
    else {
        return Ok(());
    };
    super::ssh::sign_in_once(destination, askpass.as_deref())
        .await
        .map_err(DialFailure::Ssh)
}

/// [`establish`], and when nobody answers there also `beside`. A 2.0 server is
/// there from when the 1.x one ended until it has that one's port.
pub(crate) async fn establish_or_beside(
    dial: &Dial,
    beside: Option<&Target>,
) -> Result<Io, DialFailure> {
    let beside = beside.map(|target| async {
        super::trace::phase("beside_old");
        // Boxed: a dial is long.
        let made = Box::pin(async { establish(&target.plan_dial().await.ok()?).await.ok() });
        tokio::time::timeout(BESIDE, made).await.ok()?
    });
    phux_dial::hub::or_beside(establish(dial), beside, DialFailure::is_unanswered).await
}

/// Establish the link `dial` plans. Unbounded in time: callers wrap it in
/// their own dial timeout.
pub(crate) async fn establish(dial: &Dial) -> Result<Io, DialFailure> {
    match dial {
        Dial::Uds(path) => establish_uds(path).await,
        #[cfg(windows)]
        Dial::Wsl { socket, phux } => super::wsl::establish(socket, phux).map_err(DialFailure::Wsl),
        Dial::Ssh {
            destination,
            remote_phux,
            no_server,
            askpass,
        } => super::ssh::establish(destination, remote_phux, *no_server, askpass.as_deref())
            .await
            .map_err(DialFailure::Ssh),
        #[cfg(unix)]
        Dial::Linked { through, computer } => {
            let io = Box::pin(establish(through)).await?;
            super::linked::pass_on(io, computer).await
        }
        Dial::Quic(plan) => establish_quic(plan).await,
        Dial::Ws(plan) => establish_ws(plan).await,
        #[cfg(feature = "iroh")]
        // Boxed: an iroh dial's future would otherwise inflate every
        // connection attempt's.
        Dial::Iroh(plan) => Box::pin(establish_iroh(plan)).await,
    }
}

#[cfg(feature = "iroh")]
async fn establish_iroh(plan: &phux_dial::iroh::IrohDial) -> Result<Io, DialFailure> {
    let (link, stream) = phux_dial::iroh::dial(plan)
        .await
        .map_err(DialFailure::Remote)?;
    Ok(Io::iroh(link, stream))
}

#[cfg(unix)]
async fn establish_uds(path: &Path) -> Result<Io, DialFailure> {
    phux_dial::network::MachinePolicy::read()
        .transport("unix", None)
        .map_err(|error| DialFailure::Uds {
            path: path.to_path_buf(),
            error,
        })?;
    let uds = |error| DialFailure::Uds {
        path: path.to_path_buf(),
        error,
    };
    phux_config_core::socket::refuse_shared_tmp(path).map_err(uds)?;
    let stream = tokio::net::UnixStream::connect(path).await.map_err(uds)?;
    Ok(Io::from_unix_stream(stream))
}

#[cfg(not(unix))]
async fn establish_uds(path: &Path) -> Result<Io, DialFailure> {
    Err(DialFailure::Uds {
        path: path.to_path_buf(),
        error: std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "native Unix sockets are unavailable; use the explicit WSL transport for a Linux server",
        ),
    })
}

async fn establish_ws(plan: &WsDial) -> Result<Io, DialFailure> {
    // The plan names its TLS identity explicitly, so this never reads one
    // from the environment.
    let ws = phux_dial::ws::dial_observed(plan, super::trace::ws_phase)
        .await
        .map_err(DialFailure::Remote)?;
    Ok(Io::ws(ws))
}

async fn establish_quic(plan: &QuicDial) -> Result<Io, DialFailure> {
    let (endpoint, connection, stream) = phux_dial::quic::dial_stream(plan)
        .await
        .map_err(DialFailure::Remote)?;
    if let Some(reason) = connection.close_reason() {
        return Err(DialFailure::Closed(phux_dial::quic::close_error(&reason)));
    }
    Ok(Io::quic(endpoint, connection, stream, plan))
}

/// What to dial for `target`.
pub(super) async fn plan(target: &Target) -> Result<Dial, ConnectionEnd> {
    super::trace::phase("dial_plan_started");
    let plan = target.plan_dial().await.map_err(|error| match error {
        PlanError::Refused(message) => ConnectionEnd::Refused(message),
        PlanError::Unresolved(message) => ConnectionEnd::Dropped(Some(message)),
    })?;
    super::trace::phase("dial_plan_ready");
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn dial(target: &Target) -> Result<Io, ConnectionEnd> {
        let plan = plan(target).await?;
        establish(&plan)
            .await
            .map_err(|failure| failure.end(&target.name))
    }

    #[cfg(not(unix))]
    #[tokio::test]
    async fn native_unix_sockets_remain_explicitly_unsupported() {
        let Err(DialFailure::Uds { error, .. }) = establish_uds(Path::new("/linux.sock")).await
        else {
            panic!("a native non-Unix client must not reinterpret a Unix socket");
        };
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    }

    #[tokio::test]
    async fn a_loopback_dial_names_a_missing_captured_token_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let token = dir.path().join("captured-token-file");
        let mut target = Target::ws("ws://127.0.0.1:1");
        target.name = "mini".to_owned();
        target.token_file = Some(token);
        let Err(err) = dial(&target).await else {
            panic!("a missing token file must refuse the dial");
        };
        let text = match err {
            ConnectionEnd::Refused(text) | ConnectionEnd::Dropped(Some(text)) => text,
            other @ ConnectionEnd::Dropped(None) => panic!("unexpected end: {other:?}"),
        };
        assert!(
            text.contains("captured-token-file"),
            "dial must name the captured token file, got {text}"
        );
    }

    /// A name that does not resolve yet (`MagicDNS` still starting) walks
    /// the ladder; it is not configuration. `.invalid` never resolves.
    #[tokio::test]
    async fn an_unresolved_name_walks_the_ladder() {
        let mut target = Target::quic("mini.invalid:8788");
        target.name = "mini".to_owned();
        match dial(&target).await {
            Err(ConnectionEnd::Dropped(Some(text))) => {
                assert!(text.contains("could not resolve"), "{text}");
            }
            Err(other) => panic!("an unresolved name is retryable, got {other:?}"),
            Ok(_) => panic!("mini.invalid resolved"),
        }
    }

    #[tokio::test]
    async fn a_missing_socket_walks_the_ladder_naming_the_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("absent.sock");
        let Err(end) = dial(&Target::uds(&socket)).await else {
            panic!("nothing listens there");
        };
        match end {
            ConnectionEnd::Dropped(Some(text)) => {
                assert!(text.contains("absent.sock"), "{text}");
            }
            other => panic!("a missing socket is retryable, got {other:?}"),
        }
    }

    #[test]
    fn only_a_fatal_remote_refusal_ends_the_session() {
        let refused = DialFailure::Remote(DialError::AuthRefused("unauthorized".to_owned()));
        assert!(matches!(refused.end("mini"), ConnectionEnd::Refused(_)));
        let unreachable = DialFailure::Remote(DialError::Unreachable("no route".to_owned()));
        assert!(matches!(
            unreachable.end("mini"),
            ConnectionEnd::Dropped(Some(_))
        ));
        // A close as the link came up ends the session only when it refused
        // the token; any other close reason stays retryable.
        let refused = DialFailure::Closed(DialError::AuthRefused("unauthorized".to_owned()));
        assert!(matches!(refused.end("mini"), ConnectionEnd::Refused(_)));
        let closed = DialFailure::Closed(DialError::Connect("closed by peer".to_owned()));
        assert!(matches!(
            closed.end("mini"),
            ConnectionEnd::Dropped(Some(_))
        ));
    }
}
