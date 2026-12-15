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

/// The init-system call `phux server restart` brings the unit back with once
/// its server has stopped, or `None` when the server starts the ordinary way:
/// no unit supervises it, or one is armed and that start hands over to it. A
/// loaded launchd job is kickstarted (`-k` stops one still running), one not
/// loaded is bootstrapped; systemd restarts either way.
pub(crate) fn restart_command(supervision: Supervision) -> Option<(&'static str, Vec<String>)> {
    let loaded = match supervision {
        Supervision::Running { .. } => true,
        Supervision::Stopped => false,
        Supervision::Unsupported | Supervision::Unsupervised | Supervision::Armed => return None,
    };
    Some(match Manager::host()? {
        Manager::Launchd if loaded => (
            "launchctl",
            vec!["kickstart".to_owned(), "-k".to_owned(), launchd_target()],
        ),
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
        Manager::Systemd => (
            "systemctl",
            vec!["--user".to_owned(), "restart".to_owned(), systemd_unit()],
        ),
    })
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
