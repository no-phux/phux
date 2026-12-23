//! `phux share link`: a read-only browser link to one session
//! (`docs/remote.md#sharing-a-session-read-only`).
//!
//! The link is a pairing-store credential bound to the session's persistent
//! key, so a rename keeps it working. The server enforces the rest: whoever
//! holds it can watch that session until it expires or is revoked with
//! `phux pair revoke`, and cannot type, resize, or reach anything else.

use std::path::{Path, PathBuf};

use phux_client_runtime::pairing::CONNECT_URI_PREFIX;
use phux_config::machine_policy::Feature;
use phux_protocol::ids::SessionKey;

use super::super::duration::{DAY_MS, DurationArg, Secs};
use super::super::json_err::{CliError, codes};
use super::super::pair::{PairHost, advertised_wss_url};
use super::super::workload::Report;

/// A share link's lifetime: from one second through one day.
pub(crate) type LinkTtl = DurationArg<Secs, 1_000, DAY_MS>;

/// Mint a link to `session` that lives `ttl`, for the server on `socket`.
pub(super) fn run(
    session: &str,
    ttl: LinkTtl,
    host: Option<&PairHost>,
    socket: Option<PathBuf>,
) -> Result<Report, CliError> {
    if let Some(refused) = crate::commands::policy::locked(Feature::Pairing) {
        return Err(refused);
    }
    let socket = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let key = session_key(&socket, session)?;
    let url = advertised_wss_url(&socket, host)
        .map_err(|message| refused(message, "start the server in paired mode first"))?
        .ok_or_else(|| {
            refused(
                "no WebSocket listener another machine can reach".to_owned(),
                "pass --host with the wss:// address browsers dial",
            )
        })?;
    let tokens = std::env::var_os("PHUX_WS_TOKENS")
        .map_or_else(phux_server::auth::default_token_store_path, PathBuf::from);
    let expires_at = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(ttl.secs_i64());
    let minted = phux_server::auth::mint_share_link(&tokens, &key, expires_at)
        .map_err(|error| refused(format!("could not mint a share link: {error}"), ""))?;
    let cert_problem = browser_cert_problem();
    let link = browser_link(&url, minted.secret(), cert_problem.is_none());
    Ok(Report {
        document: serde_json::json!({
            "link": link,
            "credential_id": minted.id,
            "session": session,
            "session_key": key.to_string(),
            "expires_at": expires_at.to_string(),
        }),
        prose: [
            format!("Anyone with this link can watch {session} until {expires_at}, but not type."),
            format!("Revoke it with `phux pair revoke {}`.", minted.id),
        ]
        .into_iter()
        .chain(cert_problem.map(|problem| format!("Warning: {problem}.")))
        .collect(),
        payload: Some(format!("{link}\n")),
    })
}

/// Why a browser opening a share link would stop at a certificate warning,
/// or `None` when the WebSocket listener presents an operator-supplied,
/// CA-issued certificate (`docs/remote-reference.md#a-certificate-browsers-trust`).
///
/// ponytail: issuer-is-subject stands in for a public-root chain check; an
/// operator cert from a private CA passes. Verify against webpki roots if
/// that ever misleads.
pub(crate) fn browser_cert_problem() -> Option<String> {
    let (cert, key) = phux_server::transport::tls::operator_tls_paths(|var| std::env::var_os(var));
    let Some(cert) = cert.filter(|_| key.is_some()) else {
        return Some(
            "browsers do not trust the server's own certificate and will warn before the page \
             opens (docs/remote-reference.md#a-certificate-browsers-trust)"
                .to_owned(),
        );
    };
    match phux_server::transport::tls::is_self_issued(&cert) {
        Ok(false) => None,
        Ok(true) => Some(format!(
            "{} is self-signed, so browsers will warn before the page opens; use a \
             CA-issued certificate (`tailscale cert`)",
            cert.display()
        )),
        Err(error) => Some(format!("cannot read {}: {error}", cert.display())),
    }
}

/// The page that watches `url` with `secret`: the listener's own page when
/// this build embeds the web client and browsers trust the listener's
/// certificate (so no one learns to click through a warning on a URL that
/// carries the token), else phux.sh's.
fn browser_link(url: &str, secret: &str, trusted: bool) -> String {
    match url.strip_prefix("wss://") {
        Some(authority) if trusted && phux_server::transport::web_page::BUNDLED => {
            format!("https://{}/#token={secret}", authority.trim_end_matches('/'))
        }
        _ => format!("{CONNECT_URI_PREFIX}?url={url}#token={secret}"),
    }
}

/// The persistent key of the session named `session`.
fn session_key(socket: &Path, session: &str) -> Result<SessionKey, CliError> {
    let runtime = crate::commands::build_cli_runtime()
        .map_err(|error| refused(format!("could not start a runtime: {error}"), ""))?;
    let view = runtime
        .block_on(phux_client::state::get_state(socket))
        .map_err(|error| refused(format!("could not ask the server: {error}"), ""))?;
    view.snapshot()
        .sessions
        .iter()
        .find(|info| info.name == session)
        .and_then(|info| info.key)
        .ok_or_else(|| {
            CliError::new(
                codes::USAGE_ERROR,
                format!("no session named {session}"),
                "`phux ls` lists the sessions",
            )
        })
}

fn refused(message: String, hint: &str) -> CliError {
    CliError::new(codes::USAGE_ERROR, message, hint)
}
