//! Every server of this person that runs from one installation. A 1.x server
//! and a 2.0 one may run side by side, and each profile has its own.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use phux_client::blocks::Runs;
use phux_client::explain::server_pid;
use phux_config::socket::{default_socket_path, kept_sockets, same_socket};
use phux_resource::proc_query::{process_argv, process_executable};

use super::{LiveUpgrade, UpgradeAck, request_with_retry, version_of};
use crate::commands::update::apply::BACKUP_DIR;
use crate::commands::update::handoff::{Handoff, Served, command_at};
use crate::commands::update::server_bundle::version_of as release_of;
use crate::commands::update::source::{Probe, detect};

/// Which servers are upgraded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// None; those that run another phux than this one are only told of.
    Look,
    /// Those that run another phux than this one.
    Behind,
    /// All, as what is installed is not this phux.
    Every,
}

/// Whoever asks, and for which installation.
pub(crate) struct Asking<'a> {
    /// The `--socket` that was given.
    pub(crate) named: Option<&'a Path>,
    /// Where the installed programs are.
    pub(crate) bin_dir: Option<PathBuf>,
    /// Say nothing on stderr.
    pub(crate) quiet: bool,
}

impl<'a> Asking<'a> {
    /// For the installation that this phux is of.
    fn here(named: Option<&'a Path>, quiet: bool) -> Self {
        let install = Probe::from_process().ok().map(|probe| detect(&probe));
        Self {
            named,
            bin_dir: install.and_then(|install| install.bin_dir().map(Path::to_path_buf)),
            quiet,
        }
    }

    /// What became of each server. The first is the one that `phux` finds by
    /// itself, or that was named; it is left out when it is not running and
    /// another one is.
    pub(crate) fn go(&self, which: Which) -> Vec<Served> {
        let first = self
            .named
            .map_or_else(default_socket_path, Path::to_path_buf);
        let kept = kept_sockets().into_iter();
        let others = kept.filter(|socket| !same_socket(socket, &first));
        let sockets = std::iter::once(first.clone()).chain(others);
        let mut served: Vec<_> = sockets
            .map(|socket| {
                let is_usual = self.named.is_none() && socket == first;
                Served {
                    is_usual,
                    went: self.ask(&socket, is_usual, which),
                    socket,
                }
            })
            .collect();
        let is_running = |one: &Served| one.went != Handoff::NoServer;
        if which != Which::Every || served.iter().any(is_running) {
            served.retain(is_running);
        } else {
            served.truncate(1);
        }
        served
    }

    fn ask(&self, socket: &Path, is_usual: bool, which: Which) -> Handoff {
        let Some(pid) = server_pid(socket) else {
            return if which == Which::Every {
                self.upgrade(socket)
            } else {
                Handoff::NoServer
            };
        };
        if Runs::at(socket).is_other() {
            return Handoff::LeftAlone;
        }
        let is_asked_for = is_usual || self.named.is_some_and(|named| same_socket(named, socket));
        match self.is_ours(pid) {
            Ok(()) => {}
            // Before there were others it was asked, whatever it runs.
            Err(None) if is_asked_for => {}
            Err(program) => return Handoff::Elsewhere(program),
        }
        if which != Which::Every {
            let version = version_of(socket);
            if version.as_deref() == Some(phux_config::build_name::label()) {
                return Handoff::Current;
            }
            if which == Which::Look {
                let unknown = || "a phux of unknown version".to_owned();
                return Handoff::Behind(version.unwrap_or_else(unknown));
            }
        }
        self.upgrade(socket)
    }

    /// Whether `pid` is a server of this installation. If not, its program, or
    /// nothing when that is not known.
    fn is_ours(&self, pid: i32) -> Result<(), Option<PathBuf>> {
        let Some((program, bin_dir)) = program_of(pid).zip(self.bin_dir.as_deref()) else {
            return Err(None);
        };
        let bundle = phux_config::server_bundle::root();
        if is_from(&program, bin_dir, bundle.as_deref()) {
            Ok(())
        } else {
            Err(Some(program))
        }
    }

    /// Ask the running server to re-exec, through `phux upgrade`'s own driver:
    /// transient refusals are retried.
    fn upgrade(&self, socket: &Path) -> Handoff {
        let outcome =
            LiveUpgrade::new(socket, self.quiet).and_then(|mut env| request_with_retry(&mut env));
        match outcome {
            Ok(UpgradeAck::Upgrading) => Handoff::Upgrading,
            Ok(UpgradeAck::WentBack(told)) => Handoff::WentBack(told),
            Ok(UpgradeAck::Refused(message) | UpgradeAck::Unexpected(message)) => {
                Handoff::Refused(message)
            }
            Err(err) if err.is_no_server() => Handoff::NoServer,
            Err(err) => Handoff::Failed(err.to_string()),
        }
    }
}

/// What a server was started as, which it starts again when it is upgraded. For
/// one that somebody started by name alone, the system says which that is.
fn program_of(pid: i32) -> Option<PathBuf> {
    let argv = process_argv(pid).unwrap_or_default();
    let started = argv.into_iter().next().map(PathBuf::from);
    started.filter(|program| program.is_absolute()).or_else(|| {
        let program = process_executable(pid)?;
        Some(phux_config::instance::without_deleted_suffix(&program))
    })
}

/// Whether `program` is one of those in `bin_dir`, one that an update keeps
/// there, or in the server that a Mac has for them. Each may be reached by
/// links. What else is below `bin_dir` is not: that may be a home folder.
fn is_from(program: &Path, bin_dir: &Path, bundle: Option<&Path>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let folder = |program: &Path| program.parent().map(real);
    let is_of = |dir: &Path| {
        let dir = Some(real(dir));
        folder(program) == dir || folder(&real(program)) == dir
    };
    let is_in = |dir: &Path| program.starts_with(dir) || real(program).starts_with(real(dir));
    is_of(bin_dir) || is_of(&bin_dir.join(BACKUP_DIR)) || bundle.is_some_and(is_in)
}

/// What a person can do about the older server at `socket`. `and` follows what
/// `phux upgrade` does.
pub(crate) fn remedy_at(socket: &Path, and: &str) -> String {
    let upgrade = command_at(socket);
    stays_old(socket).map_or_else(
        || format!("`{upgrade}` takes it along{and}"),
        |program| {
            let program = program.display();
            format!("the server runs {program}, which `{upgrade}` starts again: update that one")
        },
    )
}

/// The program of the server, if an upgrade would only start the same again.
fn stays_old(socket: &Path) -> Option<PathBuf> {
    let pid = server_pid(socket)?;
    let (program, runs) = (program_of(pid)?, process_executable(pid)?);
    let asking = Asking::here(Some(socket), true);
    let bin_dir = asking.bin_dir.or_else(|| {
        let own = phux_config::instance::running_executable().ok()?;
        Some(own.parent()?.to_path_buf())
    })?;
    let bundle = phux_config::server_bundle::root();
    is_same_again(&program, &runs, &bin_dir, bundle.as_deref()).then_some(program)
}

/// Whether an upgrade finds no other program than the one that the server
/// `runs`, which was started as `program`. Whoever asks is from `bin_dir`, and
/// newer: so is what is there.
fn is_same_again(program: &Path, runs: &Path, bin_dir: &Path, bundle: Option<&Path>) -> bool {
    let named = phux_config::instance::without_deleted_suffix(runs);
    if named != runs && named.is_file() {
        return false;
    }
    bundle
        .and_then(|root| is_current(runs, root))
        .unwrap_or_else(|| !is_from(program, bin_dir, bundle))
}

/// Whether `program` is of the version of the server's app that an upgrade
/// starts. Nothing when it is of none.
fn is_current(program: &Path, root: &Path) -> Option<bool> {
    let release = release_of(root, program)?;
    let current = std::fs::read_link(root.join("Versions/Current")).ok()?;
    Some(release == current)
}

/// The servers that do not run this phux, by the installation that this one is
/// of.
pub(crate) fn behind(named: Option<&Path>) -> Vec<Served> {
    let mut served = Asking::here(named, true).go(Which::Look);
    served.retain(|one| matches!(one.went, Handoff::Behind(_)));
    served
}

/// `phux upgrade --all`.
pub(crate) fn run(named: Option<&Path>, json: bool) -> ExitCode {
    let served = Asking::here(named, json).go(Which::Every);
    let is_refused = served.iter().any(|one| one.went.is_refused());
    if json {
        let servers: Vec<_> = served.iter().map(Served::document).collect();
        let code = crate::output::json(&serde_json::json!({
            "schema_version": 1,
            "servers": servers,
        }));
        if code != ExitCode::SUCCESS {
            return code;
        }
    }
    // This program is phux 2.
    let shown = served.iter().filter(|_| !json);
    for line in shown.filter_map(|one| one.line(false)) {
        outln!("{line}");
    }
    if is_refused {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_program_is_from_the_installation_that_a_link_leads_to() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let at = |name: &str| dir.path().join(name);
        for name in [
            "lib/sub",
            "lib/.phux-update-backup",
            "other",
            "bundle/Versions/2",
        ] {
            std::fs::create_dir_all(at(name))?;
        }
        for name in ["lib/phux", "other/phux", "bundle/Versions/2/phux"] {
            std::fs::write(at(name), "")?;
        }
        std::os::unix::fs::symlink(at("lib"), at("bin"))?;
        std::os::unix::fs::symlink("Versions/2", at("bundle/Current"))?;
        std::os::unix::fs::symlink(at("lib/phux"), at("phux"))?;
        let is_ours = |name: &str| is_from(&at(name), &at("bin"), Some(&at("bundle")));
        assert!(is_ours("bin/phux"));
        assert!(is_ours("lib/phux"));
        assert!(is_ours("phux"));
        assert!(is_ours("lib/gone"), "one that was replaced since");
        assert!(is_ours("lib/.phux-update-backup/phux"), "and kept");
        assert!(is_ours("bundle/Current/phux"));
        assert!(is_ours("bundle/Versions/1/phux"), "a version that went");
        assert!(!is_ours("other/phux"));
        assert!(!is_ours("lib/sub/phux"));
        Ok(())
    }

    /// On a Mac the command is in `~/.local/bin` or of Homebrew, and the server
    /// runs from its own app.
    #[cfg(unix)]
    #[test]
    fn an_upgrade_takes_the_app_of_the_server_along_once_there_is_a_newer_one()
    -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path().canonicalize()?;
        let (root, app) = (home.join("Server"), "phux Server.app/Contents/MacOS/phux");
        let of = |release: &str| root.join("Versions").join(release).join(app);
        for program in [
            of("v1"),
            of("v2"),
            home.join("bin/phux"),
            home.join("Cellar/phux/2/bin/phux"),
        ] {
            std::fs::create_dir_all(program.parent().unwrap_or(&home))?;
            std::fs::write(program, "")?;
        }
        let current = root.join("Versions/Current");
        for bin_dir in ["bin", "Cellar/phux/2/bin"] {
            let same_again = |program: &Path, runs: &Path| {
                is_same_again(program, runs, &home.join(bin_dir), Some(&root))
            };
            // After an update, also one whose takeover went back.
            std::os::unix::fs::symlink("v2", &current)?;
            assert!(!same_again(&of("Current"), &of("v1")), "{bin_dir}");
            assert!(!same_again(&of("v1"), &of("v1")), "{bin_dir}");
            // Only the command is newer, and the app is as before.
            assert!(same_again(&of("Current"), &of("v2")), "{bin_dir}");
            std::fs::remove_file(&current)?;
        }
        // Without an app, Homebrew's link leads to the newer one.
        std::fs::create_dir(home.join("links"))?;
        let link = home.join("links/phux");
        let (old, new) = ("Cellar/phux/1/bin/phux", "Cellar/phux/2/bin/phux");
        std::os::unix::fs::symlink(home.join(new), &link)?;
        let bin_dir = home.join("Cellar/phux/2/bin");
        assert!(!is_same_again(
            &link,
            &home.join(old),
            &bin_dir,
            Some(&root)
        ));
        Ok(())
    }
}
