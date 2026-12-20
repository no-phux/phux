mod actions;
pub(crate) mod bundled;
mod config_json;
mod distro;
pub(crate) mod import_tmux;
mod keys;
mod labs;
mod live_feed;
mod show;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_config::loader as config_loader;
use phux_config::plugin::{self, PluginManifest};
use phux_config::socket::default_socket_path;

use super::config_action::ConfigAction;
use config_json::{print_agents_json, print_plugins_json};
use live_feed::{
    AgentProjection, LiveAgentFeed, ManifestAgentRow, ProjectionSource, fetch_live_feed,
    merge_agents,
};

/// `phux config <action>`: mostly client-local. `config agents` best-effort
/// reads live `phux.agent/v1` state, and `reload` rings the server-relayed
/// reload doorbell.
pub(crate) fn run_config(action: &ConfigAction, socket: Option<std::path::PathBuf>) -> ExitCode {
    match action {
        ConfigAction::Distro { action } => distro::run(action),
        ConfigAction::ImportTmux {
            tmux_socket,
            output,
            apply,
            json,
        } => import_tmux::run(tmux_socket.as_deref(), output.as_deref(), *apply, *json),
        ConfigAction::ShellIntegration { shell } => super::shell_integration::run(*shell),
        ConfigAction::Path { json } => {
            let path = config_loader::config_path();
            if json.json {
                return crate::output::json(&serde_json::json!({
                    "schema_version": 1,
                    "path": path.display().to_string(),
                    "exists": path.exists(),
                }));
            }
            outln!("{}", path.display());
            ExitCode::SUCCESS
        }
        ConfigAction::Check { path, json } => run_config_check(path.as_deref(), *json),
        ConfigAction::Init {
            force,
            distro,
            json,
        } => crate::output::prose_as_json(json.json, "config init", || {
            run_config_init(*force, distro.as_deref())
        }),
        ConfigAction::Show {
            default,
            layers,
            json,
        } => show::run_config_show(*default, *layers, *json),
        ConfigAction::Keys { action, json } => keys::run_config_keys(action.as_deref(), *json),
        ConfigAction::Plugins { json } => run_config_plugins(*json),
        ConfigAction::Labs { action } => labs::run(action),
        ConfigAction::Agents { json } => run_config_agents(*json, socket),
        ConfigAction::Reload { json } => run_config_reload(socket, json.json),
        ConfigAction::Run {
            plugin,
            action,
            timeout,
            cwd,
            target_json,
            input_json,
            json,
        } => actions::run(
            plugin,
            action,
            timeout.map(super::duration::DurationArg::get),
            cwd.clone(),
            target_json.as_deref(),
            input_json.as_deref(),
            *json,
        ),
    }
}

/// `findings` as one line for an error message: `path: kind: message`
/// each, joined with `; `.
pub(crate) fn finding_summary(findings: &[phux_config::check::Finding]) -> String {
    findings
        .iter()
        .map(|finding| {
            format!(
                "{}: {}: {}",
                finding.path,
                finding.fault.label(),
                finding.message
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `phux config check [PATH] [--json]`: every unknown key and wrong value in
/// the layer stack with its dotted path and layer, then a semantic pass for
/// chords that do not parse, unknown actions (with a suggestion), and shadowed
/// bindings. Exit 0 clean, 1 findings, 2 the check could not run.
fn run_config_check(path: Option<&Path>, json: bool) -> ExitCode {
    let explicit = path.is_some();
    let path = path.map_or_else(config_loader::config_path, Path::to_path_buf);

    // A missing default file is clean, not an error: no config means no
    // overrides, exactly as the loader treats it. A PATH the caller named is
    // different: a typo there must not pass a CI gate as "clean".
    let mut missing = false;
    let body = match std::fs::read_to_string(&path) {
        Ok(body) => body,
        // A missing file is clean, but say so rather than printing "ok" for
        // a path that does not exist — the operator may have checked the
        // wrong file, and a bare "ok" would hide that.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && !explicit => {
            missing = true;
            String::new()
        }
        Err(err) => {
            return check_unrunnable(json, &format!("cannot read {}: {err}", path.display()));
        }
    };

    let report = match phux_config::check::check(&body, &path) {
        Ok(report) => report,
        Err(err) => {
            return check_unrunnable(json, &err.to_string());
        }
    };

    if json {
        return print_check_json(&path, &report, missing);
    }
    print_check_human(&path, &report, missing)
}

/// Exit-2 "the check could not run" (unreadable file, malformed TOML):
/// prose without `--json` (unchanged spelling), the shared JSON error
/// contract with it (code `invalid_config`, exit 2 both in the document and
/// the process — phux-i0e8.8.3).
fn check_unrunnable(json: bool, message: &str) -> ExitCode {
    if json {
        return crate::commands::json_err::Refusal::new(
            crate::commands::json_err::codes::INVALID_CONFIG,
            message,
            "fix the file at the reported path; `phux config path` names \
                 the active config",
            2,
        )
        .emit(true);
    }
    error!("{message}");
    ExitCode::from(2)
}

/// Human rendering: one line per finding, path first so the column scans.
fn print_check_human(path: &Path, report: &phux_config::CheckReport, missing: bool) -> ExitCode {
    if missing {
        outln!(
            "{}: no config file (shipped defaults apply)",
            path.display()
        );
        return ExitCode::SUCCESS;
    }
    if report.findings.is_empty() {
        outln!("{}: ok", path.display());
        return ExitCode::SUCCESS;
    }

    let errors = report
        .findings
        .iter()
        .filter(|finding| finding.severity == phux_config::Severity::Error)
        .count();
    for finding in &report.findings {
        let kind = if finding.severity == phux_config::Severity::Warning {
            "warning"
        } else {
            finding.fault.label()
        };
        outln!("{}: {kind}: {}", finding.path, finding.message);
        // Only worth a line when it is not the file the user just named;
        // repeating their own path on every finding is noise.
        let origin = finding.origin();
        if origin != path.display().to_string() {
            outln!("  from {origin}");
        }
    }

    let n = report.findings.len();
    if errors == 0 {
        let plural = if n == 1 { "warning" } else { "warnings" };
        outln!("{n} {plural}");
        return ExitCode::SUCCESS;
    }
    let plural = if errors == 1 { "problem" } else { "problems" };
    if report.truncated {
        outln!("{errors} {plural} (list truncated; fix these and re-run)");
    } else {
        outln!("{errors} {plural}");
    }
    ExitCode::FAILURE
}

/// JSON rendering for scripts and CI.
fn print_check_json(path: &Path, report: &phux_config::CheckReport, missing: bool) -> ExitCode {
    let findings: Vec<_> = report
        .findings
        .iter()
        .map(|finding| {
            serde_json::json!({
                "path": finding.path,
                "fault": finding.fault.label(),
                "severity": if finding.severity == phux_config::Severity::Warning {
                    "warning"
                } else {
                    "error"
                },
                "message": finding.message,
                "origin": finding.origin(),
            })
        })
        .collect();
    let doc = serde_json::json!({
        "schema_version": 1,
        "config": path,
        "exists": !missing,
        "ok": report.is_ok(),
        "truncated": report.truncated,
        "findings": findings,
    });
    match serde_json::to_string_pretty(&doc) {
        Ok(rendered) => {
            outln!("{rendered}");
            if report.is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        // A `--json` path, so the failure is the contract line, never prose.
        Err(err) => crate::commands::json_err::Refusal::new(
            crate::commands::json_err::codes::JSON_SERIALIZE,
            format!("could not render check JSON: {err}"),
            "this is a phux bug; run `phux doctor` and report it",
            2,
        )
        .emit(true),
    }
}

/// The source checkout's `distros/`, the last place a bundled distro name is
/// looked up (absent on installed builds). The `phux` binary records it at
/// startup; see [`crate::set_checkout_distros`].
pub(crate) static CHECKOUT_DISTROS: std::sync::OnceLock<&'static Path> = std::sync::OnceLock::new();

/// `phux config init [--distro <name-or-path>]`: scaffold the starter config,
/// validating the full merged stack before writing anything.
fn run_config_init(force: bool, distro: Option<&str>) -> ExitCode {
    let path = config_loader::config_path();
    let contents = match distro {
        None => phux_config::scaffold::reference_config(),
        Some(spec) => {
            let dirs = phux_config::distro::search_dirs(CHECKOUT_DISTROS.get().copied());
            if let Err(err) = bundled::ensure(&dirs) {
                error!("{err}");
                return ExitCode::FAILURE;
            }
            let layer = match phux_config::distro::resolve_distro_in(spec, &dirs) {
                Ok(layer) => layer,
                Err(err) => {
                    error!("{err}");
                    return ExitCode::FAILURE;
                }
            };
            let contents = phux_config::scaffold::distro_reference_config(&layer);
            if let Err(err) = phux_config::parse_with_defaults(&contents, &path) {
                error!(
                    "distro layer {} does not produce a valid config: {err}",
                    layer.display()
                );
                return ExitCode::FAILURE;
            }
            contents
        }
    };
    match phux_config::scaffold::write_scaffold(&path, &contents, force) {
        Ok(phux_config::scaffold::ScaffoldOutcome::Wrote(p)) => {
            outln!("wrote {}", p.display());
            ExitCode::SUCCESS
        }
        Ok(phux_config::scaffold::ScaffoldOutcome::Skipped(p)) => {
            error!(
                "{} already exists; refusing to overwrite (use --force)",
                p.display()
            );
            ExitCode::FAILURE
        }
        Err(err) => {
            error!("could not write config: {err}");
            ExitCode::FAILURE
        }
    }
}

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
fn run_config_reload(socket: Option<PathBuf>, json: bool) -> ExitCode {
    // 1. Validate locally with the build the clients run on reload.
    let config_path = config_loader::config_path();
    if let Some(err) = reload_refusal(&config_path) {
        error!("config invalid, not signalling reload: {err}");
        hint!("check TOML with `phux config check` and Lua with `phux lua check`");
        return ExitCode::FAILURE;
    }

    // 2. Ring the doorbell.
    let socket_path = socket.unwrap_or_else(phux_config::socket::default_socket_path);
    let rt = match super::cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match rt.block_on(ring_config_reload(&socket_path)) {
        Ok(applied) => print_reload_applied(applied, json),
        Err(ReloadRingError::NoServer(err)) => {
            super::report_no_server(&err, &socket_path, "config reload")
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

pub(super) struct LoadedPlugin {
    pub(super) enabled: bool,
    pub(super) manifest: PluginManifest,
}

fn load_configured_plugins() -> Result<Vec<LoadedPlugin>, String> {
    let path = config_loader::config_path();
    let cfg = match config_loader::load_from(&path) {
        Ok(cfg) => cfg,
        Err(err) => return Err(err.to_string()),
    };
    let mut loaded = Vec::new();
    for entry in cfg.plugins {
        let manifest_path = plugin::resolve_manifest_path(&entry.manifest, &path);
        let manifest = match plugin::load_plugin_manifest(&manifest_path) {
            Ok(manifest) => manifest,
            Err(err) => {
                return Err(format!("could not load {}: {err}", manifest_path.display()));
            }
        };
        loaded.push(LoadedPlugin {
            enabled: entry.enabled,
            manifest,
        });
    }
    Ok(loaded)
}

fn run_config_plugins(json: bool) -> ExitCode {
    let loaded = match load_configured_plugins() {
        Ok(loaded) => loaded,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        return print_plugins_json(&loaded);
    }
    for plugin in loaded {
        let state = if plugin.enabled {
            "enabled"
        } else {
            "disabled"
        };
        let manifest = plugin.manifest;
        outln!("{} {} ({state})", manifest.id, manifest.version);
    }
    ExitCode::SUCCESS
}

fn run_config_agents(json: bool, socket: Option<PathBuf>) -> ExitCode {
    let loaded = match load_configured_plugins() {
        Ok(loaded) => loaded,
        Err(err) => {
            error!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let rows = manifest_agent_rows(&loaded);
    // phux-r82.10: best-effort live feed. No server (or any transport
    // failure) means `feed` is `None` and the projection reports the
    // declared manifest values, exactly as before.
    let feed = fetch_feed_blocking(socket);
    let merged = merge_agents(&rows, feed.as_ref());
    if json {
        return print_agents_json(&merged, feed.is_some());
    }
    for row in &merged {
        let plugin_state = if row.plugin_enabled {
            "enabled"
        } else {
            "disabled"
        };
        outln!(
            "{}:{} {} {} {} ({plugin_state}, {})",
            row.plugin_id,
            row.id,
            row.label,
            row.state,
            row.attention,
            provenance_word(row)
        );
    }
    ExitCode::SUCCESS
}

/// Flatten the loaded manifests into the merge input rows.
fn manifest_agent_rows(loaded: &[LoadedPlugin]) -> Vec<ManifestAgentRow> {
    loaded
        .iter()
        .flat_map(|plugin| {
            plugin.manifest.agents.iter().map(|agent| ManifestAgentRow {
                plugin_id: plugin.manifest.id.clone(),
                plugin_enabled: plugin.enabled,
                agent: agent.clone(),
            })
        })
        .collect()
}

/// Fetch the live feed on a throwaway current-thread runtime; `None` when
/// no runtime can be built or no server answers.
fn fetch_feed_blocking(socket: Option<PathBuf>) -> Option<LiveAgentFeed> {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let rt = crate::commands::cli_runtime().ok()?;
    rt.block_on(fetch_live_feed(&socket_path))
}

/// Human-output provenance suffix: where the effective state came from.
fn provenance_word(row: &AgentProjection) -> String {
    match (&row.source, &row.runtime) {
        (ProjectionSource::Runtime, Some(binding)) => format!("live {}", binding.terminal),
        _ => "declared".to_owned(),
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
