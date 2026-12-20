//! `phux config reload`: ring the config-reload doorbell and report what
//! the server did with it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;

/// Why an attached TUI would refuse to reload `path`, judged by the same
/// strict build it runs (layered loader, status-bar widgets, and every
/// binding), so the CLI never reports "config OK" for a file the clients
/// then reject.
fn reload_refusal(path: &Path) -> Option<String> {
    phux_tui::settings::TuiSettings::load_strict(path).err()
}

/// `phux config reload`: validate the config locally (a broken file fails
/// here and signals nothing), then ring the `phux.config.reload/v1` doorbell
/// with a fresh nonce; each client re-reads its own file, and a server that
/// can say so reports whether it applied its own re-read.
pub(super) fn run_config_reload(socket: Option<PathBuf>, json: bool) -> ExitCode {
    // 1. Validate locally with the build the clients run on reload.
    let config_path = config_loader::config_path();
    if let Some(err) = reload_refusal(&config_path) {
        error!("config invalid, not signalling reload: {err}");
        hint!("check TOML with `phux config check` and Lua with `phux lua check`");
        return ExitCode::FAILURE;
    }

    // 2. Ring the doorbell.
    let socket_path = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let rt = match crate::commands::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match rt.block_on(ring_config_reload(&socket_path)) {
        Ok(applied) => print_reload_applied(applied, json),
        Err(ReloadRingError::NoServer(err)) => {
            crate::commands::report_no_server(&err, &socket_path, "config reload")
        }
        Err(ReloadRingError::Unconfirmed(refusal)) => {
            error!("config reload could not be confirmed: {refusal}");
            ExitCode::FAILURE
        }
        Err(ReloadRingError::Refused(reason)) => {
            error!("the server refused the config and kept the running one: {reason}");
            ExitCode::FAILURE
        }
    }
}

/// `applied` is `false` only for a server too old to say.
fn print_reload_applied(applied: bool, json: bool) -> ExitCode {
    let line = if applied {
        "config OK; the server applied it and attached clients are reloading"
    } else {
        "config OK; reload signalled to the server and attached clients"
    };
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "command": "config reload",
            "ok": true,
            "applied": applied.then_some(true),
            "lines": [line],
        }));
    }
    outln!("{line}");
    ExitCode::SUCCESS
}

/// Why [`ring_config_reload`] did not confirm the doorbell.
#[derive(Debug)]
pub(crate) enum ReloadRingError {
    /// No server answered at the socket.
    NoServer(phux_client::attach::AttachError),
    /// The server answered the read-back with a refusal.
    Unconfirmed(String),
    /// The server re-read its config, refused it, and kept the running one.
    Refused(String),
}

/// Ring the `phux.config.reload/v1` doorbell on the server at `socket_path`
/// with a fresh nonce and wait for the read-back. The server handles a
/// connection's frames in order, so `Ok` also means a hub has already
/// re-read its `[[satellites]]`: `Ok(true)` when the server reports it
/// applied that re-read, `Ok(false)` when it predates the report.
pub(crate) async fn ring_config_reload(socket_path: &Path) -> Result<bool, ReloadRingError> {
    use phux_client::attach::connection::Connection;
    use phux_protocol::caps::ServerFeatureExt2;
    use phux_protocol::wire::frame::{CONFIG_RELOAD_KEY, FrameKind, Scope};

    let mut conn = Connection::connect(socket_path)
        .await
        .map_err(ReloadRingError::NoServer)?;
    // The nonce only has to differ from the previous value (the server
    // dedups equal-bytes SETs).
    let nonce = format!(
        "{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        std::process::id(),
    );
    conn.send(&FrameKind::SetMetadata {
        request_id: 1,
        scope: Scope::Global,
        key: CONFIG_RELOAD_KEY.to_owned(),
        value: nonce.clone().into_bytes(),
    })
    .await
    .map_err(ReloadRingError::NoServer)?;
    // Read-back as a flush barrier (`SET_METADATA` has no reply), via
    // `request_metadata` so a correlated ERROR cannot hang it.
    let reply = conn
        .request_metadata(2, Scope::Global, CONFIG_RELOAD_KEY.to_owned())
        .await
        .map_err(ReloadRingError::NoServer)?;
    let reports = conn
        .server_features_ext2()
        .contains(ServerFeatureExt2::ConfigReloadOutcome);
    drop(conn);
    // `handle_get_metadata` (`crates/phux-server/src/runtime/client.rs`)
    // answers with METADATA_VALUE and pushes nothing of its own, and this
    // connection is a fresh one-shot that never attached or subscribed —
    // nothing can fan out onto it. A non-empty discard is logged.
    let value = reply
        .into_result_ignoring_interleaved()
        .map_err(|refusal| ReloadRingError::Unconfirmed(refusal.to_string()))?;
    if !reports {
        return Ok(false);
    }
    reload_outcome(value.as_deref(), &nonce)
}

/// Read a `CONFIG_RELOAD_OUTCOME` server's stored outcome. Another nonce
/// means the write was not stored yet (held for approval, or a later ring
/// won), so it says nothing about this one.
fn reload_outcome(value: Option<&[u8]>, nonce: &str) -> Result<bool, ReloadRingError> {
    use phux_protocol::wire::frame::ConfigReloadOutcome;
    match value.and_then(|value| serde_json::from_slice::<ConfigReloadOutcome>(value).ok()) {
        Some(outcome) if outcome.nonce == nonce => outcome
            .refused
            .map_or(Ok(true), |reason| Err(ReloadRingError::Refused(reason))),
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    /// `config reload` judges the file the way the attached clients will: a
    /// binding to a misspelled action parses fine but is refused on reload,
    /// so the CLI must refuse it too instead of printing "config OK".
    #[test]
    fn reload_refusal_matches_the_clients_strict_build() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");

        std::fs::write(&path, "[keybindings.prefix-table]\nc = \"new-windoww\"\n")
            .expect("write config");
        let refusal = super::reload_refusal(&path).expect("unknown action refused");
        assert!(
            refusal.contains("unknown action `new-windoww`"),
            "{refusal}"
        );

        std::fs::write(&path, "[keybindings.prefix-table]\nc = \"new-window\"\n")
            .expect("write config");
        assert_eq!(super::reload_refusal(&path), None);
    }

    /// The read-back of a server that reports its reload: applied, refused
    /// with the reason, or another ring's outcome (says nothing about ours).
    #[test]
    fn reload_outcome_reports_applied_or_refused_for_this_nonce() {
        use super::{ReloadRingError, reload_outcome};
        let applied = br#"{"nonce":"n1"}"#;
        let refused = br#"{"nonce":"n1","refused":"duplicate satellite `sat`"}"#;
        assert!(matches!(reload_outcome(Some(applied), "n1"), Ok(true)));
        assert!(matches!(
            reload_outcome(Some(refused), "n1"),
            Err(ReloadRingError::Refused(reason)) if reason == "duplicate satellite `sat`"
        ));
        assert!(matches!(reload_outcome(Some(refused), "n2"), Ok(false)));
        assert!(matches!(reload_outcome(Some(b"n1"), "n1"), Ok(false)));
        assert!(matches!(reload_outcome(None, "n1"), Ok(false)));
    }
}
