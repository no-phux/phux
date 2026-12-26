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

fn print_reload_applied(reloaded: Reloaded, json: bool) -> ExitCode {
    let is_told = reloaded.is_told();
    let (applied, changed, not_applied) = match reloaded {
        Reloaded::Signalled => (None, None, Vec::new()),
        Reloaded::Applied {
            changed,
            not_applied,
            ..
        } => (Some(not_applied.is_empty()), changed, not_applied),
    };
    let lines = reload_lines(applied, changed.as_deref(), &not_applied, is_told);
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "command": "config reload",
            "ok": true,
            "applied": applied,
            "changed": changed,
            "not_applied": not_applied,
            "lines": lines,
        }));
    }
    for line in lines {
        outln!("{line}");
    }
    ExitCode::SUCCESS
}

/// What the server did with the config, never claiming more than it said.
fn reload_lines(
    applied: Option<bool>,
    changed: Option<&[String]>,
    not_applied: &[String],
    is_told: bool,
) -> Vec<String> {
    if applied.is_none() {
        return vec!["config OK; reload signalled to the server and attached clients".to_owned()];
    }
    let what = match changed {
        Some([]) => " (no section changed)".to_owned(),
        Some(changed) => format!(" (changed: {})", changed.join(", ")),
        None => String::new(),
    };
    let except = if not_applied.is_empty() {
        ""
    } else {
        ", except as listed below"
    };
    let clients = if is_told {
        " and attached clients are reloading"
    } else {
        "; clients take it up when they attach"
    };
    let first = format!("config OK; the server applied it{what}{except}{clients}");
    let kept = not_applied.iter().map(|why| format!("not applied: {why}"));
    std::iter::once(first).chain(kept).collect()
}

/// What a confirmed [`ring_config_reload`] learned.
#[derive(Debug)]
pub(crate) enum Reloaded {
    /// The server is too old to say whether it applied its re-read.
    Signalled,
    /// The server applied its re-read. `changed` names the top-level
    /// sections that differ from its last applied config, `None` from a
    /// server too old to say. `not_applied` says which standing entries do
    /// not run as configured.
    Applied {
        changed: Option<Vec<String>>,
        not_applied: Vec<String>,
        /// Whether clients that are attached read it again too.
        is_told: bool,
    },
}

impl Reloaded {
    /// Whether clients that are attached now read their config again.
    pub(crate) const fn is_told(&self) -> bool {
        match self {
            Self::Signalled => true,
            Self::Applied { is_told, .. } => *is_told,
        }
    }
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
/// re-read its `[[satellites]]`, and [`Reloaded`] says whether the server
/// reported applying it.
pub(crate) async fn ring_config_reload(socket_path: &Path) -> Result<Reloaded, ReloadRingError> {
    use phux_client::attach::connection::Connection;
    use phux_protocol::caps::ServerFeatureExt2;
    use phux_protocol::wire::frame::{CONFIG_RELOAD_KEY, FrameKind, Scope};

    #[cfg(feature = "line2")]
    if phux_config::socket::is_line_two(socket_path) {
        return reload_two(socket_path).await;
    }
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
        return Ok(Reloaded::Signalled);
    }
    reload_outcome(value.as_deref(), &nonce)
}

/// The same of a 2.0 server, which answers for itself alone.
#[cfg(feature = "line2")]
async fn reload_two(socket_path: &Path) -> Result<Reloaded, ReloadRingError> {
    use phux_client::blocks::{Link, LinkError};
    use phux_protocol::v2::host::{RELOAD, Reloaded as Answer};

    let failed = |why| match why {
        LinkError::Io(why) => ReloadRingError::NoServer(phux_client::attach::AttachError::Io(why)),
        LinkError::Refused(no) => ReloadRingError::Refused(no.message),
        other => ReloadRingError::Unconfirmed(other.to_string()),
    };
    let mut link = Link::connect(socket_path, "phux").await.map_err(failed)?;
    let answer = link.call_host(RELOAD, &serde_json::json!({})).await;
    let answer: Answer = serde_json::from_value(answer.map_err(failed)?)
        .map_err(|why| ReloadRingError::Unconfirmed(why.to_string()))?;
    Ok(Reloaded::Applied {
        changed: Some(answer.changed),
        not_applied: answer.waiting,
        is_told: false,
    })
}

/// Read a `CONFIG_RELOAD_OUTCOME` server's stored outcome. Another nonce
/// means the write was not stored yet (held for approval, or a later ring
/// won), so it says nothing about this one.
fn reload_outcome(value: Option<&[u8]>, nonce: &str) -> Result<Reloaded, ReloadRingError> {
    use phux_protocol::wire::frame::ConfigReloadOutcome;
    match value.and_then(|value| serde_json::from_slice::<ConfigReloadOutcome>(value).ok()) {
        Some(outcome) if outcome.nonce == nonce => match outcome.refused {
            Some(reason) => Err(ReloadRingError::Refused(reason)),
            None => Ok(Reloaded::Applied {
                changed: outcome.changed,
                not_applied: outcome.not_applied,
                is_told: true,
            }),
        },
        _ => Ok(Reloaded::Signalled),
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

    /// The lines claim what the server said it did, and no more.
    #[test]
    fn the_lines_name_what_was_not_applied() {
        use super::reload_lines;
        let changed = ["producers".to_owned()];
        assert_eq!(
            reload_lines(
                Some(false),
                Some(&changed),
                &["producer-a: no".to_owned()],
                true
            ),
            [
                "config OK; the server applied it (changed: producers), except as listed below and attached clients are reloading",
                "not applied: producer-a: no",
            ]
        );
        assert_eq!(
            reload_lines(Some(true), Some(&[]), &[], true),
            [
                "config OK; the server applied it (no section changed) and attached clients are reloading"
            ]
        );
        assert!(
            !reload_lines(None, None, &[], true)
                .concat()
                .contains("applied")
        );
    }

    /// The read-back of a server that reports its reload: applied, refused
    /// with the reason, or another ring's outcome (says nothing about ours).
    #[test]
    fn reload_outcome_reports_applied_or_refused_for_this_nonce() {
        use super::{ReloadRingError, Reloaded, reload_outcome};
        let applied = br#"{"nonce":"n1"}"#;
        let named = br#"{"nonce":"n1","changed":["theme"]}"#;
        let refused = br#"{"nonce":"n1","refused":"duplicate satellite `sat`"}"#;
        assert!(matches!(
            reload_outcome(Some(applied), "n1"),
            Ok(Reloaded::Applied { changed: None, .. })
        ));
        assert!(matches!(
            reload_outcome(Some(named), "n1"),
            Ok(Reloaded::Applied { changed: Some(changed), .. }) if changed == ["theme"]
        ));
        assert!(matches!(
            reload_outcome(Some(refused), "n1"),
            Err(ReloadRingError::Refused(reason)) if reason == "duplicate satellite `sat`"
        ));
        assert!(matches!(
            reload_outcome(Some(refused), "n2"),
            Ok(Reloaded::Signalled)
        ));
        assert!(matches!(
            reload_outcome(Some(b"n1"), "n1"),
            Ok(Reloaded::Signalled)
        ));
        assert!(matches!(
            reload_outcome(None, "n1"),
            Ok(Reloaded::Signalled)
        ));
    }
}
