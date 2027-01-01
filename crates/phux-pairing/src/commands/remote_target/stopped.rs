//! An added computer whose server does not answer, and may only be stopped.

use super::{RemoteEntry, RemoteTarget, find_entry, parse_target, with_port_override};
use crate::commands::enroll::{self, EnrollFailure};
use crate::commands::json_err::{Refusal, codes};
use crate::commands::remote::Endpoint;

/// What it takes to start the server there over ssh.
#[derive(Debug)]
pub struct Stopped {
    entry: RemoteEntry,
    /// The destination the entry was set up through; failing that, the
    /// `user@host` the operator typed (an ssh alias with a user survives),
    /// and only then the entry's own reading of itself.
    ssh_host: String,
}

impl Stopped {
    #[must_use]
    pub fn new(target: &RemoteTarget, entry: &RemoteEntry) -> Self {
        let ssh_host = entry.ssh.clone().unwrap_or_else(|| {
            if target.user.is_some() {
                target.registry_name()
            } else {
                entry.ssh_destination()
            }
        });
        Self {
            entry: entry.clone(),
            ssh_host,
        }
    }

    /// The added computer that `computer` names.
    #[must_use]
    pub fn named(computer: &str) -> Option<Self> {
        let target = parse_target(computer).ok()?;
        let entry = with_port_override(find_entry(&target)?, &target);
        Some(Self::new(&target, &entry))
    }

    /// Whether it is dialed at an address of its own. Over ssh the dial
    /// itself starts it, and one of iroh is not to be reached by ssh.
    #[must_use]
    pub fn is_at_an_address(&self) -> bool {
        matches!(
            Endpoint::parse(&self.entry.endpoint),
            Ok(Endpoint::Quic(_) | Endpoint::Ws(_))
        )
    }

    /// Start it as it is set up there. That is not for who only attaches
    /// to change: others have their way in through it.
    pub fn start_as_it_is(&self) -> Result<(), EnrollFailure> {
        let Self { entry, ssh_host } = self;
        info!(
            "{} is not answering at {}; starting its server over ssh ({ssh_host})...",
            entry.name, entry.endpoint
        );
        self.starts()
    }

    /// The same, and who asked says it.
    pub fn starts(&self) -> Result<(), EnrollFailure> {
        enroll::start_remote_server(&self.ssh_host, self.entry.remote_phux())
    }

    /// It was started, and still nobody answers.
    #[must_use]
    pub fn not_reached(&self, mut why: Refusal) -> Refusal {
        why.err.remedy = self.set_up_again();
        why
    }

    fn set_up_again(&self) -> String {
        let Self {
            entry, ssh_host, ..
        } = self;
        format!(
            "`phux host add {ssh_host} --name {}` sets it up again",
            entry.name
        )
    }

    /// Neither its address nor ssh leads there: `unanswered`, and why ssh
    /// did not.
    #[must_use]
    pub fn not_started(&self, unanswered: &Refusal, why: &EnrollFailure) -> Refusal {
        let message = format!(
            "{}; and its server could not be started over ssh: {}",
            unanswered.err.message,
            why.detail()
        );
        let hint = match why {
            EnrollFailure::SshUnreachable(_) => {
                format!("`ssh {}` shows whether it answers", self.ssh_host)
            }
            _ => format!("`phux update` there, or {}", self.set_up_again()),
        };
        Refusal::new(codes::TRANSPORT, message, hint, why.exit_code())
    }
}
