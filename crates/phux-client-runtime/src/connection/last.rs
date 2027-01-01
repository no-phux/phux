//! Failures that no other try changes.

use super::ssh::{OLD_SERVER, host_key_remedy, sign_in_refused};
use crate::dial::Dial;
use crate::session::SessionError;

/// Why the same dial fails the same way every time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Final {
    /// The host refused the credentials, or is not the pinned one.
    Refused,
    /// ssh refused the host's key; carries the fix.
    HostKey(String),
    /// ssh refused the sign-in, or nobody gave the touch it waited for. Another
    /// try would only prompt again.
    SignIn,
}

impl Dial {
    /// What a failed connection says of the next one. `None`: that may do
    /// better.
    #[must_use]
    pub fn is_final(&self, error: &SessionError) -> Option<Final> {
        // ADR-0133: the runtime owns which refusals no retry can satisfy. A
        // 401/403 on the upgrade or a refused QUIC preamble is final;
        // everything else, an unanswered dial or a 503, may heal.
        if error.is_fatal_refusal() || is_changed_certificate(error) {
            return Some(Final::Refused);
        }
        let Self::Ssh { destination, .. } = self else {
            return None;
        };
        // A changed key or a refused sign-in does not heal by waiting, and saying
        // "it may have crashed" after a minute would hide the one thing to do.
        let said = error.to_string();
        host_key_remedy(&said, destination)
            .map(Final::HostKey)
            .or_else(|| sign_in_refused(&said).then_some(Final::SignIn))
    }
}

/// The host showed another certificate than the pinned one. The pin stays
/// what it is, so the same dial fails the same way every time.
fn is_changed_certificate(error: &SessionError) -> bool {
    matches!(error, SessionError::Connect(detail) if detail.contains("certificate fingerprint mismatch"))
}

/// Nobody answers on `computer`, by what the bridge said: `why`.
#[must_use]
pub fn none_runs(computer: &str, why: &str) -> String {
    if why.contains(OLD_SERVER) {
        return format!(
            "no phux server runs on '{computer}' but its 1.x one, whose programs go on in it"
        );
    }
    format!("no phux server runs on '{computer}'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dial::NoServer;

    /// A try that failed on a host key or a sign-in ends the wait; one that did
    /// not reach the host does not, so a network that is down heals by itself.
    #[test]
    fn an_ssh_refusal_is_final_and_a_network_is_waited_out() {
        let ssh = Dial::Ssh {
            destination: "box".to_owned(),
            remote_phux: "phux".to_owned(),
            no_server: NoServer::Start,
            askpass: None,
        };
        let connect = |said: &str| ssh.is_final(&SessionError::Connect(said.to_owned()));
        let denied = "me@box: Permission denied (publickey).";
        let declined = "sign_and_send_pubkey: signing failed for ED25519-SK \"me@mac\" from agent: \
                    agent refused operation";
        for sign_in in [denied, declined] {
            assert_eq!(connect(sign_in), Some(Final::SignIn));
        }
        assert!(matches!(
            connect("Host key verification failed."),
            Some(Final::HostKey(_))
        ));
        for down in [
            "ssh: connect to host box port 22: No route to host",
            "kex_exchange_identification: read: Connection reset by peer",
        ] {
            assert!(connect(down).is_none(), "{down}");
        }
        assert!(ssh.is_final(&SessionError::Disconnected).is_none());
    }
}
