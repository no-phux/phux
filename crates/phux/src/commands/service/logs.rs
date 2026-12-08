//! `phux service logs` and `phux service prune-logs`.

use std::process::ExitCode;

/// `phux service logs` — tail the canonical server log (the same file the
/// unit and the auto-spawn path write), via the same code as
/// `phux logs --server`.
pub(crate) fn run_logs(follow: bool, lines: u32) -> ExitCode {
    let log = phux_config::instance::server_log_path();
    let missing = format!(
        "phux service: no log at {} yet.\n\
         A server writes it when it next starts; `phux logs` lists every log path.",
        log.display()
    );
    crate::commands::logs::tail_file(&log, follow, lines, &missing)
}

/// `phux service prune-logs` — delete the per-pid client logs. Explicit, never
/// a side effect of install.
pub(crate) fn run_prune_logs(dry_run: bool) -> ExitCode {
    let dir = phux_config::instance::state_dir();
    let entries = match crate::commands::logs::client_log_paths(&dir) {
        Ok(entries) => entries,
        // No state dir yet: nothing has ever written a client log.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => {
            error!("service: could not read {}: {err}", dir.display());
            return ExitCode::FAILURE;
        }
    };

    if entries.is_empty() {
        outln!("No client logs in {}.", dir.display());
        return ExitCode::SUCCESS;
    }

    if dry_run {
        outln!(
            "{} client logs in {} (not removed).",
            entries.len(),
            dir.display()
        );
        return ExitCode::SUCCESS;
    }

    let mut removed = 0_usize;
    let mut failed = 0_usize;
    for path in &entries {
        if std::fs::remove_file(path).is_ok() {
            removed += 1;
        } else {
            failed += 1;
        }
    }
    outln!("Removed {removed} client logs from {}.", dir.display());
    if failed > 0 {
        error!("service: {failed} could not be removed.");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// How many client logs are in the state dir (advisory, for the install report).
pub(super) fn count_client_logs() -> std::io::Result<usize> {
    crate::commands::logs::client_log_paths(&phux_config::instance::state_dir())
        .map(|paths| paths.len())
}
