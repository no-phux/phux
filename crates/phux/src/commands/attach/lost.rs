//! Why a server that an attach or a pipe lost is of no more use, and what the
//! person is told of it.

use std::time::Duration;

use phux_client::attach::{AttachError, Dial};
use phux_client_runtime::connection::Final;

/// Why it does not come back. A gone socket is a clean shutdown, one that
/// never accepts is a crash or hang, and a refusal is a healthy server
/// rejecting these credentials.
#[derive(Debug)]
pub(super) enum Lost {
    /// The socket file is gone: the server shut down and is not restarting.
    SocketGone,
    /// Every try failed for as long as the client waits.
    TimedOut,
    /// The host refused the credentials, or is not the pinned one.
    Refused(AttachError),
    /// ssh refused the host's key; carries the fix.
    HostKey(String),
    /// ssh refused the sign-in, or nobody gave the touch it waited for;
    /// carries what ssh said. Another try would only prompt again.
    SignIn(String),
}

impl Lost {
    /// Why no other try does better, with what the last one failed of.
    pub(super) fn of(last: Final, err: AttachError) -> Self {
        match last {
            Final::Refused => Self::Refused(err),
            Final::HostKey(remedy) => Self::HostKey(remedy),
            Final::SignIn => Self::SignIn(err.to_string()),
        }
    }

    /// What the person is told, with the client's screen gone.
    pub(super) fn lines(&self, dial: &Dial) -> Vec<String> {
        let doctor = || "run `phux doctor` for a health check".to_owned();
        match self {
            Self::SocketGone => vec![
                "the server shut down (its socket is gone) and is not restarting".to_owned(),
                "start a new one with `phux` (attaches, auto-starting a server) or `phux server --ensure`"
                    .to_owned(),
                doctor(),
            ],
            Self::TimedOut => vec![
                format!(
                    "the server did not come back within {}s — it may have crashed",
                    waits(dial).as_secs()
                ),
                format!(
                    "server log: {}",
                    phux_config::instance::server_log_path().display()
                ),
                doctor(),
            ],
            Self::Refused(err) => vec![
                format!("the server refused the reconnect: {err}"),
                "the credentials this attach dialed with are no longer accepted;".to_owned(),
                "re-pair the host with `phux host add HOST` and attach again".to_owned(),
            ],
            Self::HostKey(remedy) => vec![
                "ssh refused the host's key, so phux cannot log in again".to_owned(),
                remedy.clone(),
            ],
            Self::SignIn(said) => vec![
                "the ssh sign-in was refused or cancelled, so phux stopped trying".to_owned(),
                said.clone(),
                "attach again to retry".to_owned(),
            ],
        }
    }
}

/// How long the client waits for a server to come back. One here re-execs in
/// under a second; one elsewhere is mostly gone with a network that changes.
const fn waits(dial: &Dial) -> Duration {
    Duration::from_secs(if matches!(dial, Dial::Uds(_)) { 10 } else { 60 })
}

#[cfg(test)]
mod tests;
