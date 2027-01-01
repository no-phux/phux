//! What became of the servers when another phux was installed.

use std::path::{Path, PathBuf};

use phux_client::blocks::Runs;
use phux_server::upgrade::NO_LINE_ONE;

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
    /// A 1.x server, which goes on with its own program.
    LeftAlone,
    /// The new program could not take over, and the server went on with the one
    /// before.
    WentBack(String),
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
            Self::LeftAlone => "left_alone",
            Self::WentBack(_) => "went_back",
            Self::Refused(_) => "refused",
            Self::Skipped => "skipped",
            Self::Failed(_) => "failed",
        }
    }

    /// The human detail, when there is one.
    pub(crate) fn detail(&self) -> Option<String> {
        match self {
            Self::Refused(detail)
            | Self::WentBack(detail)
            | Self::Failed(detail)
            | Self::Behind(detail) => Some(detail.clone()),
            Self::Elsewhere(program) => Some(program.as_ref()?.display().to_string()),
            _ => None,
        }
    }

    /// Whether the server goes on with the phux that it had, though it was
    /// asked.
    pub(crate) const fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(_) | Self::Failed(_) | Self::WentBack(_))
    }
}

/// What goes for everything in a server that went back.
pub(crate) const NOTHING_LOST: &str = "nothing was lost: everything in the server runs on";

const LEFT_IN_TWO: &str = "what you made in phux 2.0 goes on in its own server; \
                           `phux update` brings you back to it. While it has the usual ports, your other \
                           devices reach it and not phux 1.x: to change that, `phux update`, then \
                           `phux server stop`, which ends what runs in it, and go back again";

pub(crate) const LEFT_IN_ONE: &str =
    "a phux 1.x server goes on with its own program, and everything in it too";

/// A server, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Served {
    pub(crate) socket: PathBuf,
    /// Whether `phux` finds it without `--socket`.
    pub(crate) is_usual: bool,
    pub(crate) went: Handoff,
}

impl Served {
    /// A 2.0 server, of whoever went back to phux 1.x, which cannot take it
    /// over.
    fn is_left_in_two(&self, is_now_one: bool) -> bool {
        let is_refused = matches!(self.went, Handoff::Refused(_));
        is_now_one && is_refused && Runs::at(&self.socket) == Runs::Two
    }

    /// A 1.x server, of whoever has a phux without one now.
    fn is_left_in_one(&self) -> bool {
        matches!(&self.went, Handoff::Refused(why) if why.contains(NO_LINE_ONE))
    }

    pub(crate) fn document(&self) -> serde_json::Value {
        serde_json::json!({
            "socket": self.socket.display().to_string(),
            "result": self.went.as_str(),
            "detail": self.went.detail(),
        })
    }

    /// What to tell a person of what became of it, if there is something. `is_now_one` is whether their phux is 1.x now.
    pub(crate) fn line(&self, is_now_one: bool) -> Option<String> {
        if self.is_left_in_two(is_now_one) {
            return Some(LEFT_IN_TWO.to_owned());
        }
        if self.is_left_in_one() {
            return Some(LEFT_IN_ONE.to_owned());
        }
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
            Handoff::LeftAlone => LEFT_IN_ONE.to_owned(),
            Handoff::Skipped => {
                format!("server left alone (--no-restart); run {upgrade} when ready")
            }
            Handoff::WentBack(told) => {
                format!("{told}\n  {NOTHING_LOST}; {upgrade} tries it again")
            }
            Handoff::Refused(message) => {
                let next = match classify(message) {
                    RefusalClass::Transient => format!("run {upgrade} to retry"),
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

/// `phux` with `words` for the server at `socket`, which is named unless
/// `is_usual`.
pub(crate) fn typed(socket: &Path, is_usual: bool, words: &str) -> String {
    if is_usual {
        return format!("phux {words}");
    }
    let socket = crate::commands::ssh_bootstrap::shell_quote(&socket.to_string_lossy());
    format!("phux --socket {socket} {words}")
}

/// The same for whoever knows only the socket.
pub(crate) fn command_at(socket: &Path) -> String {
    typed_at(socket, "upgrade")
}

/// `phux` with `words` for the server at `socket`. Without a name it takes the
/// usual one.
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
            served.line(false).unwrap_or_default()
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

    #[test]
    fn whoever_goes_back_to_1x_hears_where_2x_goes_on() {
        let refused = |socket: &str| Served {
            socket: PathBuf::from(socket),
            is_usual: true,
            went: Handoff::Refused("it cannot resume this server".to_owned()),
        };
        let two = refused("/run/phux/phux2.sock").line(true);
        assert_eq!(two.as_deref(), Some(LEFT_IN_TWO));
        let one = refused("/run/phux/phux.sock").line(true);
        assert!(one.is_some_and(|line| line.contains("refused the handoff")));
    }

    #[test]
    fn a_1x_server_that_no_program_can_take_over_is_no_fault() {
        let served = Served {
            socket: PathBuf::from("/run/phux/phux.sock"),
            is_usual: false,
            went: Handoff::Refused(format!("phux cannot resume this server: {NO_LINE_ONE}")),
        };
        assert_eq!(served.line(false).as_deref(), Some(LEFT_IN_ONE));
    }
}
