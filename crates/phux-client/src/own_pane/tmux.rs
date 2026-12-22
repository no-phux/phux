//! A process inside tmux, inside the pane.
//!
//! A tmux server is a daemon, so nothing in it descends from the phux pane
//! it is used in, but the client drawing it does.

use phux_resource::proc_query::Ancestry;

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Whether the environment names a tmux pane.
pub(super) fn named() -> bool {
    set("TMUX").is_some() && set("TMUX_PANE").is_some()
}

/// The tmux clients showing the tmux pane this process is in, or why that
/// could not be learned. Empty outside tmux, and for a process that left it.
///
/// The caller bounds the wait; dropping this kills the `tmux` it runs.
pub(super) async fn clients(own: &Ancestry) -> Result<Vec<i32>, String> {
    let (Some(tmux), Some(pane)) = (set("TMUX"), set("TMUX_PANE")) else {
        return Ok(Vec::new());
    };
    // A daemon keeps these variables as it does phux's, so ask only from
    // under the tmux server they name.
    if server(&tmux).is_some_and(|pid| own.complete && !own.pids.contains(&pid)) {
        return Ok(Vec::new());
    }
    let listed = tokio::process::Command::new("tmux")
        .args(["display-message", "-p", "-t", &pane, "#{pane_pid}", ";"])
        .args(["list-clients", "-t", &pane, "-F", "#{client_pid}"])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|err| format!("tmux could not be asked who shows it: {err}"))?;
    if !listed.status.success() {
        let said = String::from_utf8_lossy(&listed.stderr);
        return Err(format!("tmux did not say who shows it: {}", said.trim()));
    }
    Ok(shown_by(&String::from_utf8_lossy(&listed.stdout), own))
}

/// The server pid in `$TMUX`, `socket,pid,session`.
pub(super) fn server(tmux: &str) -> Option<i32> {
    tmux.rsplit(',').nth(1)?.parse().ok()
}

/// The client pids after the pane pid in `listed`, when that pane pid is in
/// `own`.
pub(super) fn shown_by(listed: &str, own: &Ancestry) -> Vec<i32> {
    let mut pids = listed.lines().map(|line| line.trim().parse::<i32>().ok());
    let in_pane = pids
        .next()
        .flatten()
        .is_some_and(|pid| own.pids.contains(&pid));
    pids.flatten().filter(|_| in_pane).collect()
}
