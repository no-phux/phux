//! Every server of this person that runs from one installation. A 1.x server
//! and a 2.0 one may run side by side, and each profile has its own.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::explain::server_pid;
use phux_config::socket::{kept_sockets, same_socket};
use phux_resource::proc_query::process_argv;

use super::{Consent, LiveUpgrade, UpgradeAck, drive, resolve_socket};
use crate::commands::update::handoff::{Handoff, Served};
use crate::commands::update::source::{Probe, detect};

/// What a server that runs this phux says of itself.
const OURS: &str = env!("PHUX_VERSION_LABEL");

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
    pub(crate) consent: Consent,
    /// Say nothing on stderr.
    pub(crate) quiet: bool,
}

impl<'a> Asking<'a> {
    /// For the installation that this phux is of.
    fn here(named: Option<&'a Path>, consent: Consent, quiet: bool) -> Self {
        let install = Probe::from_process().ok().map(|probe| detect(&probe));
        Self {
            named,
            bin_dir: install.and_then(|install| install.bin_dir().map(Path::to_path_buf)),
            consent,
            quiet,
        }
    }

    /// What became of each server. The first is the one that `phux` finds by
    /// itself, or that was named; it is left out when it is not running and
    /// another one is.
    pub(crate) fn go(&self, which: Which) -> Vec<Served> {
        let (first, _) = resolve_socket(self.named.map(Path::to_path_buf));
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
                self.upgrade(socket, is_usual)
            } else {
                Handoff::NoServer
            };
        };
        if let Some(program) = self.elsewhere(pid) {
            return Handoff::Elsewhere(program);
        }
        if which != Which::Every {
            let version = LiveUpgrade::new(socket, true)
                .ok()
                .and_then(|env| env.server_version(Duration::ZERO));
            if version.as_deref() == Some(OURS) {
                return Handoff::Current;
            }
            if which == Which::Look {
                return Handoff::Behind(version.unwrap_or_else(|| "an older phux".to_owned()));
            }
        }
        self.upgrade(socket, is_usual)
    }

    /// The program of `pid`, when that is known to be of another installation.
    fn elsewhere(&self, pid: i32) -> Option<PathBuf> {
        let program = PathBuf::from(process_argv(pid)?.into_iter().next()?);
        let is_ours = is_from(
            &program,
            self.bin_dir.as_deref()?,
            phux_config::server_bundle::root().as_deref(),
        );
        (program.is_absolute() && !is_ours).then_some(program)
    }

    /// Ask the running server to re-exec, through `phux upgrade`'s own driver:
    /// transient refusals are retried, and an older server blocked by agent
    /// sessions gets them closed under [`Self::consent`].
    fn upgrade(&self, socket: &Path, is_usual: bool) -> Handoff {
        let to_name = (!is_usual).then_some(socket);
        let outcome = LiveUpgrade::new(socket, self.quiet)
            .and_then(|mut env| drive(&mut env, self.consent, to_name));
        match outcome {
            Ok(UpgradeAck::Upgrading) => Handoff::Upgrading,
            Ok(UpgradeAck::Refused(message) | UpgradeAck::Unexpected(message)) => {
                Handoff::Refused(message)
            }
            Err(err) if err.is_no_server() => Handoff::NoServer,
            Err(err) => Handoff::Failed(err.to_string()),
        }
    }
}

/// Whether `program` is one of those in `bin_dir`, or of the server that a Mac
/// has for them. Both may be reached by links.
fn is_from(program: &Path, bin_dir: &Path, bundle: Option<&Path>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let is_in = |dir: &Path| program.starts_with(dir) || real(program).starts_with(real(dir));
    let parent = program.parent().unwrap_or(program);
    real(parent) == real(bin_dir)
        || real(program).parent() == Some(&*real(bin_dir))
        || bundle.is_some_and(is_in)
}

/// The servers that do not run this phux, by the installation that this one is
/// of.
pub(crate) fn behind(named: Option<&Path>) -> Vec<Served> {
    let mut served = Asking::here(named, Consent::Advise, true).go(Which::Look);
    served.retain(|one| matches!(one.went, Handoff::Behind(_)));
    served
}

/// `phux upgrade --all`.
pub(crate) fn run(named: Option<&Path>, consent: Consent, json: bool) -> ExitCode {
    let served = Asking::here(named, consent, json).go(Which::Every);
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
    for line in served.iter().filter(|_| !json).filter_map(Served::line) {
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
    fn a_program_is_from_the_installation_that_a_link_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for name in ["lib", "other", "bundle/Versions/2"] {
            std::fs::create_dir_all(at(name)).unwrap();
        }
        for name in ["lib/phux", "other/phux", "bundle/Versions/2/phux"] {
            std::fs::write(at(name), "").unwrap();
        }
        std::os::unix::fs::symlink(at("lib"), at("bin")).unwrap();
        std::os::unix::fs::symlink("Versions/2", at("bundle/Current")).unwrap();
        std::os::unix::fs::symlink(at("lib/phux"), at("phux")).unwrap();
        let is_ours = |name: &str| is_from(&at(name), &at("bin"), Some(&at("bundle")));
        assert!(is_ours("bin/phux"));
        assert!(is_ours("lib/phux"));
        assert!(is_ours("phux"));
        assert!(is_ours("lib/gone"), "one that was replaced since");
        assert!(is_ours("bundle/Current/phux"));
        assert!(is_ours("bundle/Versions/1/phux"), "a version that went");
        assert!(!is_ours("other/phux"));
    }
}
