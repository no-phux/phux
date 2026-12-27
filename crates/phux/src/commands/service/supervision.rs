//! Whether the init system keeps a server alive across logout and reboot,
//! for `phux doctor`'s checklist, and how `phux server restart` goes through it.

use std::path::Path;

use super::{
    Manager, armed_adoption_unit, launchd_target, path_string, profile_suffix, run_tool,
    systemd_unit, uid, unit_is_running, unit_supervises,
};

/// Whether the init system keeps the server on `socket_path` running across
/// logout and reboot, for `phux doctor`'s checklist. Read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Supervision {
    /// No unit generator for this platform.
    Unsupported,
    /// No unit supervises this socket.
    Unsupervised,
    /// Installed with `--adopt`, waiting for the running server to exit.
    Armed,
    /// Installed, but the init system is not running it.
    Stopped,
    /// Running under the init system. `linger` is false only for a systemd
    /// user unit without lingering, which stops at logout.
    Running {
        /// `launchd` or `systemd`.
        manager: &'static str,
        /// Whether it outlives the login session.
        linger: bool,
    },
}

/// See [`Supervision`].
pub(crate) fn supervision(socket_path: &Path) -> Supervision {
    let Some(manager) = Manager::host() else {
        return Supervision::Unsupported;
    };
    if armed_adoption_unit(socket_path).is_some() {
        return Supervision::Armed;
    }
    let supervises = manager
        .unit_path(profile_suffix().as_deref())
        .and_then(|unit| std::fs::read_to_string(unit).map_err(|err| err.to_string()))
        .is_ok_and(|body| unit_supervises(manager, &body, socket_path));
    if !supervises {
        return Supervision::Unsupervised;
    }
    if !unit_is_running(manager) {
        return Supervision::Stopped;
    }
    match manager {
        Manager::Launchd => Supervision::Running {
            manager: "launchd",
            linger: true,
        },
        Manager::Systemd => Supervision::Running {
            manager: "systemd",
            linger: super::probe_linger(),
        },
    }
}

/// A running job may have been disabled since login. Check the persistent
/// setting separately; a runtime-only enablement won't survive a reboot.
pub(crate) fn automatic_start(socket: &Path) -> bool {
    let Supervision::Running {
        manager,
        linger: true,
    } = supervision(socket)
    else {
        return false;
    };
    match manager {
        "systemd" => std::process::Command::new("systemctl")
            .args(["--user", "is-enabled", &systemd_unit()])
            .output()
            .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"enabled"),
        "launchd" => launchd_automatic(),
        _ => false,
    }
}

fn launchd_automatic() -> bool {
    let Ok(unit) = Manager::Launchd.unit_path(profile_suffix().as_deref()) else {
        return false;
    };
    let runs_at_load = std::process::Command::new("plutil")
        .args(["-extract", "RunAtLoad", "raw"])
        .arg(unit)
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout.trim_ascii() == b"true");
    runs_at_load
        && std::process::Command::new("launchctl")
            .args(["print-disabled", &format!("gui/{}", uid())])
            .output()
            .is_ok_and(|out| {
                out.status.success()
                    && launchd_enabled(
                        &String::from_utf8_lossy(&out.stdout),
                        &super::launchd_label(),
                    )
            })
}

fn launchd_enabled(settings: &str, label: &str) -> bool {
    if !settings.contains("disabled services = {") {
        return false;
    }
    let key = format!("\"{label}\"");
    settings
        .lines()
        .find_map(|line| line.trim().strip_prefix(&key))
        .is_none_or(|value| value.trim() == "=> enabled")
}

/// A program of the init system and its arguments.
pub(crate) type UnitCommand = (&'static str, Vec<String>);

/// The init-system call `phux server restart` brings the unit back with once
/// its server has stopped, or `None` when the server starts the ordinary way:
/// no unit supervises it, or one is armed and that start hands over to it. A
/// loaded launchd job is kickstarted (`-k` stops one still running), one not
/// loaded is bootstrapped; systemd restarts either way.
pub(crate) fn restart_command(supervision: Supervision) -> Option<UnitCommand> {
    unit_command(supervision, true)
}

/// The same for a server that is not there. If it is after all, or on its way,
/// this changes nothing.
pub(crate) fn start_command(supervision: Supervision) -> Option<UnitCommand> {
    unit_command(supervision, false)
}

fn unit_command(supervision: Supervision, ends_first: bool) -> Option<UnitCommand> {
    let loaded = match supervision {
        Supervision::Running { .. } => true,
        Supervision::Stopped => false,
        Supervision::Unsupported | Supervision::Unsupervised | Supervision::Armed => return None,
    };
    Some(match Manager::host()? {
        Manager::Launchd if loaded => {
            let ends = ends_first.then(|| "-k".to_owned());
            let start = std::iter::once("kickstart".to_owned()).chain(ends);
            ("launchctl", start.chain([launchd_target()]).collect())
        }
        Manager::Launchd => (
            "launchctl",
            vec![
                "bootstrap".to_owned(),
                format!("gui/{}", uid()),
                path_string(
                    &Manager::Launchd
                        .unit_path(profile_suffix().as_deref())
                        .ok()?,
                ),
            ],
        ),
        Manager::Systemd => {
            let verb = if ends_first { "restart" } else { "start" };
            let args = ["--user".to_owned(), verb.to_owned(), systemd_unit()];
            ("systemctl", args.into())
        }
    })
}

/// The unit that starts the server on `socket_path` again by itself, now that
/// this has fallen. A unit that somebody stopped does not.
pub(crate) fn tends(socket_path: &Path) -> Option<Supervision> {
    let supervision = supervision(socket_path);
    let does = match supervision {
        Supervision::Running { .. } => true,
        // systemd waits a while before it does.
        Supervision::Stopped if Manager::host() == Some(Manager::Systemd) => {
            std::process::Command::new("systemctl")
                .args(["--user", "show", "--property=ActiveState", "--value"])
                .arg(systemd_unit())
                .output()
                .is_ok_and(|out| out.stdout.trim_ascii() == b"activating")
        }
        _ => false,
    };
    does.then_some(supervision)
}

/// Run a [`restart_command`], failing with what the tool said.
pub(crate) fn run_restart_command((program, args): (&str, Vec<String>)) -> Result<(), String> {
    run_tool(program, &args)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a unit the init system knows restarts through it; an armed one
    /// takes over at the ordinary start, and no unit means start by hand.
    #[test]
    fn disabled_job_and_unknown_launchctl_output_are_not_boot_evidence() {
        let settings =
            "disabled services = {\n  \"server\" => disabled\n  \"server.dev\" => enabled\n}";
        assert!(!launchd_enabled(settings, "server"));
        assert!(launchd_enabled(settings, "server.dev"));
        assert!(launchd_enabled(settings, "other"));
        assert!(!launchd_enabled("", "server"));
    }

    #[test]
    fn a_start_ends_no_server() {
        let running = Supervision::Running {
            manager: "launchd",
            linger: true,
        };
        for there in [running, Supervision::Stopped] {
            let args = start_command(there).map_or_default(|(_, args)| args);
            assert!(!args.iter().any(|arg| arg == "-k" || arg == "restart"));
        }
    }

    #[test]
    fn only_an_installed_unit_restarts_through_the_init_system() {
        for by_hand in [
            Supervision::Unsupported,
            Supervision::Unsupervised,
            Supervision::Armed,
        ] {
            assert_eq!(restart_command(by_hand), None, "{by_hand:?}");
        }
        let running = Supervision::Running {
            manager: "launchd",
            linger: true,
        };
        let (Some(running), Some(stopped)) = (
            restart_command(running),
            restart_command(Supervision::Stopped),
        ) else {
            assert!(Manager::host().is_none(), "a supported host has a command");
            return;
        };
        match Manager::host() {
            Some(Manager::Launchd) => {
                assert_eq!(
                    running,
                    (
                        "launchctl",
                        vec!["kickstart".to_owned(), "-k".to_owned(), launchd_target()]
                    )
                );
                assert_eq!(stopped.0, "launchctl");
                assert_eq!(stopped.1[0], "bootstrap");
            }
            Some(Manager::Systemd) => {
                let restart = (
                    "systemctl",
                    vec!["--user".to_owned(), "restart".to_owned(), systemd_unit()],
                );
                assert_eq!(running, restart);
                assert_eq!(stopped, restart);
            }
            None => {}
        }
    }
}
