//! `phux config reload`: ring the config-reload doorbell and report what
//! the server did with it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_protocol::v2::host::Reloaded;

/// What `phux config check` and `phux lua check` have against `path` and the
/// Lua file beside it: such a file is not handed to anybody.
fn reload_refusal(path: &Path) -> Option<String> {
    let text = match std::fs::read_to_string(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Some(format!("cannot read {}: {err}", path.display())),
        Ok(text) => text,
    };
    let mut findings = match phux_config::check::check(&text, path) {
        Ok(report) => report.findings,
        Err(err) => return Some(err.to_string()),
    };
    findings.retain(|finding| finding.severity == phux_config::Severity::Error);
    if !findings.is_empty() {
        return Some(super::finding_summary(&findings));
    }
    lua_refusal(path)
}

/// Why the Lua file of the `config.toml` at `config` does not load, if it has
/// one that does not.
fn lua_refusal(config: &Path) -> Option<String> {
    let cfg = match config_loader::load_from(config) {
        Ok(cfg) => cfg,
        Err(err) => return Some(err.to_string()),
    };
    let path = cfg.lua.init_path(config.parent()?)?;
    let loaded = phux_lua::worker::inspect_for_report(&path, true);
    let mut faults = loaded.diagnostics.iter();
    let fault = faults.find(|fault| fault.level == phux_lua::Level::Error);
    let why = loaded.error.or_else(|| fault.map(ToString::to_string))?;
    Some(format!("{}: {why}", path.display()))
}

/// `phux config reload`: validate the config locally (a broken file fails
/// here and signals nothing), then ask the server to read it
/// again; each client re-reads its own file.
pub(super) fn run_config_reload(socket: Option<PathBuf>, json: bool) -> ExitCode {
    // 1. Validate locally.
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
    let Reloaded {
        changed,
        waiting: not_applied,
    } = reloaded;
    let lines = reload_lines(&changed, &not_applied);
    if json {
        return crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "command": "config reload",
            "ok": true,
            "applied": not_applied.is_empty(),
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
fn reload_lines(changed: &[String], not_applied: &[String]) -> Vec<String> {
    let what = if changed.is_empty() {
        " (no section changed)".to_owned()
    } else {
        format!(" (changed: {})", changed.join(", "))
    };
    let except = if not_applied.is_empty() {
        ""
    } else {
        ", except as listed below"
    };
    let first = format!(
        "config OK; the server applied it{what}{except} and attached clients are reloading"
    );
    let kept = not_applied.iter().map(|why| format!("not applied: {why}"));
    std::iter::once(first).chain(kept).collect()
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

/// Ask the server at `socket_path` to read its config again. It answers for
/// itself alone.
pub(crate) async fn ring_config_reload(socket_path: &Path) -> Result<Reloaded, ReloadRingError> {
    use phux_client::blocks::{Link, LinkError};
    use phux_protocol::v2::host::RELOAD;

    let failed = |why| match why {
        LinkError::Unreached(why) | LinkError::Io(why) => {
            ReloadRingError::NoServer(phux_client::attach::AttachError::Io(why))
        }
        LinkError::Refused(no) => ReloadRingError::Refused(no.message),
        other => ReloadRingError::Unconfirmed(other.to_string()),
    };
    let mut link = Link::connect(socket_path, "phux").await.map_err(failed)?;
    let answer = link.call_host(RELOAD, &serde_json::json!({})).await;
    serde_json::from_value(answer.map_err(failed)?)
        .map_err(|why| ReloadRingError::Unconfirmed(why.to_string()))
}

#[cfg(test)]
mod tests {
    /// A binding to a misspelled action parses, and Lua is a file of its own.
    #[test]
    fn a_config_that_a_check_faults_is_not_signalled() {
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

        std::fs::write(dir.path().join("init.lua"), "error('no')").expect("write init.lua");
        let refusal = super::reload_refusal(&path).expect("broken Lua refused");
        assert!(refusal.contains("no"), "{refusal}");
    }

    /// The lines claim what the server said it did, and no more.
    #[test]
    fn the_lines_name_what_was_not_applied() {
        use super::reload_lines;
        let changed = ["producers".to_owned()];
        assert_eq!(
            reload_lines(&changed, &["producer-a: no".to_owned()]),
            [
                "config OK; the server applied it (changed: producers), except as listed below and attached clients are reloading",
                "not applied: producer-a: no",
            ]
        );
        assert_eq!(
            reload_lines(&[], &[]),
            [
                "config OK; the server applied it (no section changed) and attached clients are reloading"
            ]
        );
    }
}
