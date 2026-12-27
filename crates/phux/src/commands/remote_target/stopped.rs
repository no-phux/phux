//! An added computer whose server does not answer, and may only be stopped.

use super::{DEFAULT_QUIC_PORT, RemoteEntry, RemoteTarget, endpoint_port};
use crate::commands::enroll::{self, EnrollFailure};

/// What it takes to start the server there over ssh.
pub(crate) struct Stopped {
    pub(super) target: RemoteTarget,
    entry: RemoteEntry,
    /// The destination the entry was set up through; failing that, the
    /// `user@host` the operator typed (an ssh alias with a user survives),
    /// and only then the entry's own reading of itself.
    pub(super) ssh_host: String,
}

impl Stopped {
    pub(super) fn new(target: &RemoteTarget, entry: &RemoteEntry) -> Self {
        let ssh_host = entry.ssh.clone().unwrap_or_else(|| {
            if target.user.is_some() {
                target.registry_name()
            } else {
                entry.ssh_destination()
            }
        });
        Self {
            target: target.clone(),
            entry: entry.clone(),
            ssh_host,
        }
    }

    /// Start it, and say so: the person waits meanwhile.
    pub(crate) fn start(&self) -> Result<(), EnrollFailure> {
        let Self {
            entry, ssh_host, ..
        } = self;
        let name = &entry.name;
        info!(
            "{name} is not answering at {}; starting its server over ssh ({ssh_host})...",
            entry.endpoint
        );
        // Only a `quic://` endpoint names the QUIC port; a `wss://` one names
        // the WebSocket listener's.
        let quic_port = Some(entry.endpoint.as_str())
            .filter(|endpoint| endpoint.starts_with("quic://"))
            .and_then(endpoint_port)
            .unwrap_or(DEFAULT_QUIC_PORT);
        let supervision = enroll::ensure_remote_server(
            ssh_host,
            entry.remote_phux(),
            quic_port,
            enroll::ServicePolicy::Install,
        )?;
        crate::output::diagnostic(
            supervision.severity(),
            format_args!("{name}: {}", supervision.describe()),
        );
        Ok(())
    }
}

#[cfg(feature = "line2")]
mod two {
    use super::Stopped;
    use crate::commands::json_err::{Refusal, codes};
    use crate::commands::remote::Endpoint;
    use crate::commands::remote_target::{
        find_entry, parse_target, register_over_ssh, with_port_override,
    };
    use crate::exit_codes::EXIT_FAILURE;

    impl Stopped {
        /// The added computer that `computer` names.
        pub(crate) fn named(computer: &str) -> Option<Self> {
            let target = parse_target(computer).ok()?;
            let entry = with_port_override(find_entry(&target)?, &target);
            Some(Self::new(&target, &entry))
        }

        /// Whether it is dialed at an address of its own. Over ssh the dial
        /// itself starts it, and one of iroh is not to be reached by ssh.
        pub(crate) fn is_at_an_address(&self) -> bool {
            matches!(
                Endpoint::parse(&self.entry.endpoint),
                Ok(Endpoint::Quic(_) | Endpoint::Ws(_))
            )
        }

        /// It was started and still nobody answers at its address: pair with
        /// it again, which finds another way. Not for a typed `:PORT`, which
        /// is for this dial only.
        pub(crate) fn pair_again(&self) -> Option<Result<(), Refusal>> {
            if self.target.port.is_some() {
                return None;
            }
            let name = &self.entry.name;
            info!(
                "{name} still does not answer with the saved credentials; re-pairing over ssh..."
            );
            let paired = register_over_ssh(&self.target, &self.ssh_host, Some(&self.entry));
            Some(paired.map(|_| ()).map_err(|why| {
                let message = format!("{name}: {}", why.message);
                Refusal::new(codes::TRANSPORT, message, why.remedy, EXIT_FAILURE)
            }))
        }

        /// Neither its address nor ssh leads there: `unanswered`, and why ssh
        /// did not.
        pub(crate) fn not_started(
            &self,
            unanswered: &Refusal,
            why: &super::EnrollFailure,
        ) -> Refusal {
            let message = format!(
                "{}; and its server could not be started over ssh: {}",
                unanswered.err.message,
                why.detail()
            );
            let hint = format!("`ssh {}` shows whether it answers", self.ssh_host);
            Refusal::new(codes::TRANSPORT, message, hint, why.exit_code())
        }
    }
}
