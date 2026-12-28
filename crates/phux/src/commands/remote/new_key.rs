//! How this computer gets another key where the one it has is refused, or runs
//! out.

use super::RemoteEntry;
use crate::commands::enroll::{admission_ends, renewal_due};
use crate::commands::remote_target::{DEFAULT_QUIC_PORT, endpoint_port};

impl RemoteEntry {
    /// What a person does to get one.
    pub(crate) fn new_key(&self) -> String {
        let command = self.new_key_command();
        if !self.is_by_ssh() {
            format!("ask there for a new link, then `{command}`")
        } else if self.runs_out() {
            format!("renew it with `{command}`")
        } else {
            format!("`{command}` adds this computer anew")
        }
    }

    /// The command of [`Self::new_key`]. Who came by a link has no ssh to do it
    /// over, and only a key that runs out is renewed: one that was taken back
    /// has nothing to pass on.
    pub(crate) fn new_key_command(&self) -> String {
        let name = &self.name;
        if !self.is_by_ssh() {
            format!("phux host add {name} --code LINK")
        } else if self.runs_out() {
            format!("phux host renew {name}")
        } else {
            self.add_command()
        }
    }

    /// The command that sets it up again over ssh.
    pub(crate) fn add_command(&self) -> String {
        let port = endpoint_port(&self.endpoint)
            .filter(|port| self.endpoint.starts_with("quic://") && *port != DEFAULT_QUIC_PORT)
            .map_or_else(String::new, |port| format!(" --quic-port {port}"));
        let (there, name) = (self.ssh_destination(), &self.name);
        format!("phux host add {there} --name {name}{port}")
    }

    /// Whether it was added over ssh, and not by a link.
    pub(crate) fn is_by_ssh(&self) -> bool {
        self.ssh.is_some() || self.endpoint.starts_with("ssh://")
    }

    fn runs_out(&self) -> bool {
        let now = jiff::Timestamp::now().as_second();
        let cert = self.client_cert.as_deref();
        cert.is_some_and(|cert| admission_ends(cert).is_some() && renewal_due(cert, now).is_some())
    }
}
