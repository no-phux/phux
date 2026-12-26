//! What became of the servers when another phux was installed.

use std::path::{Path, PathBuf};

use crate::commands::upgrade::{RefusalClass, classify};

/// How the live-server handoff went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Handoff {
    /// The server acked and is re-execing; panes survive.
    Upgrading,
    /// It runs the installed phux already.
    Current,
    /// It runs another phux, which says that it is this one. Nothing was
    /// asked of it.
    Behind(String),
    /// It runs this program, which is not of this installation, or one that
    /// the system does not tell. Nothing was asked of it.
    Elsewhere(Option<PathBuf>),
    /// No server was running, so there was nothing to hand off.
    NoServer,
    /// The server refused.
    Refused(String),
    /// The handoff was not attempted (`--no-restart`).
    Skipped,
    /// The handoff failed for a transport reason.
    Failed(String),
}

impl Handoff {
    /// The stable `--json` token.
    pub(crate) const fn as_str(&self) -> &'static str {
        match self {
            Self::Upgrading => "upgrading",
            Self::Current => "current",
            Self::Behind(_) => "behind",
            Self::Elsewhere(_) => "other_installation",
            Self::NoServer => "no_server",
            Self::Refused(_) => "refused",
            Self::Skipped => "skipped",
            Self::Failed(_) => "failed",
        }
    }

    /// The human detail, when there is one.
    pub(crate) fn detail(&self) -> Option<String> {
        match self {
            Self::Refused(detail) | Self::Failed(detail) | Self::Behind(detail) => {
                Some(detail.clone())
            }
            Self::Elsewhere(program) => Some(program.as_ref()?.display().to_string()),
            _ => None,
        }
    }

    /// Whether the server goes on with the phux that it had, though it was
    /// asked.
    pub(crate) const fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(_) | Self::Failed(_))
    }
}

/// A server, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Served {
    pub(crate) socket: PathBuf,
    /// Whether `phux` finds it without `--socket`.
    pub(crate) is_usual: bool,
    pub(crate) went: Handoff,
}

impl Served {
    pub(crate) fn document(&self) -> serde_json::Value {
        serde_json::json!({
            "socket": self.socket.display().to_string(),
            "result": self.went.as_str(),
            "detail": self.went.detail(),
        })
    }

    /// What to tell a person, if there is something.
    pub(crate) fn line(&self) -> Option<String> {
        let upgrade = format!("`{}`", command(&self.socket, self.is_usual));
        let said = match &self.went {
            Handoff::Current => return None,
            Handoff::Upgrading => "server upgrading in place; sessions preserved".to_owned(),
            Handoff::Behind(version) => {
                format!("the server still runs {version}; {upgrade} takes it along")
            }
            Handoff::Elsewhere(None) => format!(
                "nobody can tell which installation the server is of, so it stays as it is; \
                 {upgrade} takes it along"
            ),
            Handoff::Elsewhere(Some(program)) => format!(
                "the server is of another installation and stays as it is; it runs {}",
                program.display()
            ),
            Handoff::NoServer => {
                "no server was running; the next `phux` starts the new binary".to_owned()
            }
            Handoff::Skipped => {
                format!("server left alone (--no-restart); run {upgrade} when ready")
            }
            Handoff::Refused(message) => {
                let next = match classify(message) {
                    RefusalClass::Transient => format!("run {upgrade} to retry"),
                    RefusalClass::LegacyAgentSessions => format!(
                        "`{} --close-agent-sessions` closes its agent sessions and retries",
                        command(&self.socket, self.is_usual)
                    ),
                    RefusalClass::Fatal => format!("fix the cause, then run {upgrade}"),
                };
                format!(
                    "the running server refused the handoff: {message}\n  \
                     it keeps serving the old image; {next}"
                )
            }
            Handoff::Failed(message) => format!(
                "the handoff could not be delivered: {message}\n  \
                 the new binary is installed; run {upgrade} to retry"
            ),
        };
        Some(if self.is_usual {
            said
        } else {
            format!("{}: {said}", self.socket.display())
        })
    }
}

/// The command that upgrades the server at `socket`.
pub(crate) fn command(socket: &Path, is_usual: bool) -> String {
    typed(socket, is_usual, "upgrade")
}

fn typed(socket: &Path, is_usual: bool, words: &str) -> String {
    if is_usual {
        return format!("phux {words}");
    }
    let socket = crate::commands::ssh_bootstrap::shell_quote(&socket.to_string_lossy());
    format!("phux --socket {socket} {words}")
}

/// The same for whoever knows only the socket.
#[cfg(feature = "line2")]
pub(crate) fn command_at(socket: &Path) -> String {
    typed_at(socket, "upgrade")
}

/// `phux` with `words` for the server at `socket`. Without a name it takes the
/// usual one.
#[cfg(feature = "line2")]
pub(crate) fn typed_at(socket: &Path, words: &str) -> String {
    use phux_config::socket::{default_socket_path, same_socket};
    typed(socket, same_socket(socket, &default_socket_path()), words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_with_a_socket_of_its_own_is_named_with_its_command() {
        let refused = |is_usual| {
            let served = Served {
                socket: PathBuf::from("/run/phux/phux2.sock"),
                is_usual,
                went: Handoff::Refused("it would end web".to_owned()),
            };
            served.line().unwrap_or_default()
        };
        let usual = refused(true);
        assert!(usual.starts_with("the running server refused"), "{usual}");
        assert!(usual.ends_with("then run `phux upgrade`"), "{usual}");
        let other = refused(false);
        assert!(
            other.starts_with("/run/phux/phux2.sock: the running server refused"),
            "{other}"
        );
        assert!(
            other.ends_with("run `phux --socket /run/phux/phux2.sock upgrade`"),
            "{other}"
        );
    }
}
