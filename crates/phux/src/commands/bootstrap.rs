//! `phux bootstrap` — the far end of `phux attach --ssh`.
//!
//! `phux attach --ssh HOST` runs this on HOST through ssh. It makes sure the
//! user's server there is running (handing an older build to this one in
//! place, the way naked `phux` does), asks it for a listener that exists for
//! one attach (`host.open_listener`), and prints one
//! JSON line: the port to dial, the certificate fingerprint to pin, and the
//! token to present. ssh already authenticated whoever is on the other end,
//! and the three values travel back to them over that same channel.
//!
//! Hidden: a human never types it. stdout carries exactly the one JSON line;
//! every diagnostic goes to stderr, which ssh relays to the dialing terminal.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::blocks::Link;
use phux_config::socket::default_socket_path;
use phux_protocol::v2;
use phux_protocol::v2::host::one_attach::{Asked, OPEN};

use super::cli_runtime;
pub(crate) use super::meeting::UNSEEDED_ENV;
use super::meeting::{parse_port_range, protocol_version};

/// The version of the one-line document `phux bootstrap` prints. A reader
/// tolerates fields it does not know, so adding one does not bump it.
pub(crate) const SCHEMA_VERSION: u32 = 1;

/// Everything `phux bootstrap` was invoked with.
pub(crate) struct BootstrapArgs {
    /// The root `--socket`, when given.
    pub(crate) socket: Option<PathBuf>,
    /// The asking client's version, named when it differs from this one.
    pub(crate) client_version: Option<String>,
    /// `MIN-MAX` UDP port range, unparsed.
    pub(crate) port_range: Option<String>,
    /// Requested linger in seconds; `0` is the server default.
    pub(crate) linger: u32,
}

/// Run `phux bootstrap`.
pub(crate) fn run_request(args: &BootstrapArgs) -> ExitCode {
    let port_range = match args.port_range.as_deref().map(parse_port_range).transpose() {
        Ok(range) => range,
        Err(err) => {
            error!("bootstrap: --port-range: {err}");
            return ExitCode::from(2);
        }
    };
    if let Some(theirs) = args.client_version.as_deref()
        && theirs != env!("CARGO_PKG_VERSION")
    {
        info!(
            "bootstrap: this host runs phux {}, the attaching client is {theirs}",
            env!("CARGO_PKG_VERSION")
        );
    }

    let socket_path = args.socket.clone().unwrap_or_else(default_socket_path);
    if let Err(code) = super::ensure_socket_path_fits(&socket_path) {
        return code;
    }
    if let Err(err) = super::server::ensure_server_for_bootstrap(&socket_path) {
        error!(
            "bootstrap: could not start a phux server at {}: {err}",
            socket_path.display()
        );
        return ExitCode::FAILURE;
    }

    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    let asked = Asked {
        port_range,
        linger_secs: args.linger,
    };
    match rt.block_on(open_listener(&socket_path, asked)) {
        Ok(listener) => {
            outln!("{}", document(listener));
            ExitCode::SUCCESS
        }
        Err(message) => {
            error!("bootstrap: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Ask the server on `socket` for a listener, returning its reply.
async fn open_listener(socket: &Path, asked: Asked) -> Result<serde_json::Value, String> {
    let opened = async {
        let mut link = Link::connect(socket, "phux").await?;
        link.call_host(OPEN, &serde_json::json!(asked)).await
    };
    opened
        .await
        .map_err(|why| format!("the server opened no way in for one attach: {why}"))
}

/// The one line `phux bootstrap` prints: the server's listener reply plus
/// the versions the dialing side checks before it dials.
fn document(mut listener: serde_json::Value) -> String {
    if let Some(fields) = listener.as_object_mut() {
        fields.insert("schema_version".to_owned(), SCHEMA_VERSION.into());
        fields.insert(
            "phux_version".to_owned(),
            env!("CARGO_PKG_VERSION").to_owned().into(),
        );
        let protocol = protocol_version(v2::VERSION);
        fields.insert("protocol_version".to_owned(), protocol.into());
    }
    listener.to_string()
}

/// Run the hidden `phux bootstrap` as parsed.
pub(crate) fn run(args: crate::commands::BootstrapArgs, socket: Option<PathBuf>) -> ExitCode {
    let crate::commands::BootstrapArgs {
        client_version,
        port_range,
        linger,
    } = args;
    run_request(&BootstrapArgs {
        socket,
        client_version,
        port_range,
        linger: u32::try_from(linger.secs_ceil()).unwrap_or(u32::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::{document, protocol_version, v2};

    #[test]
    fn the_document_carries_the_listener_and_both_versions_on_one_line() {
        let line = document(serde_json::json!({
            "schema_version": 1,
            "port": 60123,
            "cert_fingerprint": "AB:CD",
            "token": "00ff",
        }));
        assert!(
            !line.contains('\n'),
            "one line, so the reader can pick it out"
        );
        let parsed: serde_json::Value = serde_json::from_str(&line).expect("json");
        assert_eq!(parsed["port"], 60123);
        assert_eq!(parsed["token"], "00ff");
        assert_eq!(parsed["phux_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(parsed["protocol_version"], protocol_version(v2::VERSION));
    }
}
