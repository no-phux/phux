//! Give each pane its own systemd scope on Linux (#2006).
//!
//! systemd-oomd and the kernel memory controller kill whole cgroups. A pane
//! left in the server's cgroup shares its fate, so one runaway pane gets the
//! server and every other pane killed with it. Moving the pane into a
//! transient `app-phux-pane-<pid>.scope` makes it a leaf of its own, the way
//! Ghostty scopes each surface.
//!
//! When the user manager ends, at a logout or before a reboot, it stops all of
//! its units at once, and a program that is gone before the server is counts as
//! ended by itself. So each scope is ordered before the server's own unit:
//! units stop the other way round, the server first.
//!
//! A server outside of the user manager outlives it, unless the person
//! lingers. Its panes then stay with it, or a logout would end them alone.
//!
//! Best effort: with no user bus or no `busctl` the pane stays where it is.
//! The move runs off-thread after spawn, so anything the shell forks in its
//! first milliseconds stays behind in the server's cgroup.

use std::path::Path;
use std::process::{Command, Stdio};

/// Ask the user manager to move `pid` into its own scope, without waiting.
pub(super) fn detach(pid: u32) {
    if std::env::var_os("PHUX_NO_PANE_SCOPE").is_some() || !user_bus_present() {
        return;
    }
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let server = unit_of(&cgroup).map(str::to_owned);
    if server.is_none() && !lingers() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("pane-scope".into())
        .spawn(move || {
            let result = Command::new("busctl")
                .args(busctl_args(pid, server.as_deref()))
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            tracing::debug!(pid, ?result, "pane scope request");
        });
    if let Err(err) = spawned {
        tracing::debug!(pid, ?err, "pane scope thread failed to start");
    }
}

/// The user bus `busctl --user` dials: an explicit address, or the socket
/// systemd puts in the runtime dir.
fn user_bus_present() -> bool {
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
        || std::env::var_os("XDG_RUNTIME_DIR")
            .is_some_and(|dir| Path::new(&dir).join("bus").exists())
}

/// The unit of the user manager that `cgroup` is in.
fn unit_of(cgroup: &str) -> Option<&str> {
    let (_, within) = cgroup.lines().next()?.split_once("/user@")?;
    let (_, within) = within.split_once('/')?;
    let is_unit = |part: &&str| matches!(part.rsplit_once('.'), Some((_, "service" | "scope")));
    within.rsplit('/').find(is_unit)
}

/// Whether the user manager goes on when the person logs out.
fn lingers() -> bool {
    let user = nix::unistd::User::from_uid(nix::unistd::getuid());
    let marks = Path::new("/var/lib/systemd/linger");
    user.ok()
        .flatten()
        .is_some_and(|user| marks.join(user.name).exists())
}

/// `StartTransientUnit(name, mode, properties, aux)` for a scope holding `pid`,
/// which stops after `server`.
fn busctl_args(pid: u32, server: Option<&str>) -> Vec<String> {
    let scope = format!("app-phux-pane-{pid}.scope");
    let pid = pid.to_string();
    let its_own = ["PIDs", "au", "1", &pid];
    let mut properties: Vec<&[&str]> = vec![
        &its_own,
        &["CollectMode", "s", "inactive-or-failed"],
        &["Description", "s", "phux pane"],
    ];
    let before = server.map(|unit| ["Before", "as", "1", unit]);
    properties.extend(before.as_ref().map(<[_; 4]>::as_slice));
    let count = properties.len().to_string();
    let call = [
        "--user",
        "call",
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
        "StartTransientUnit",
        "ssa(sv)a(sa(sv))",
        &scope,
        "fail",
        &count,
    ];
    let words = call.iter().chain(properties.iter().copied().flatten());
    words.chain(&["0"]).map(ToString::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::{busctl_args, unit_of};

    #[test]
    fn scope_request_names_the_pane_and_the_server_that_stops_first() {
        let args = busctl_args(4242, Some("phux.service"));
        let tail = &args[7..];
        assert_eq!(tail[..3], ["app-phux-pane-4242.scope", "fail", "4"]);
        // The pane is its one process.
        assert_eq!(tail[3..7], ["PIDs", "au", "1", "4242"]);
        let before = ["Before", "as", "1", "phux.service", "0"];
        assert_eq!(args[args.len() - 5..], before);
        assert_eq!(busctl_args(4242, None)[9], "3");
    }

    #[test]
    fn the_servers_unit_is_one_of_the_user_manager() {
        let user = "0::/user.slice/user-1.slice";
        let of = |rest: &str| unit_of(&format!("{user}/{rest}\n")).map(str::to_owned);
        let service = of("user@1.service/app.slice/phux.service");
        assert_eq!(service.as_deref(), Some("phux.service"));
        let window = of("user@1.service/app.slice/app-x.slice/w.scope/sub");
        assert_eq!(window.as_deref(), Some("w.scope"));
        assert_eq!(of("session-4.scope"), None);
        assert_eq!(unit_of(""), None);
    }
}
