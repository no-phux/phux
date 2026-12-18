//! One import, one explicit confirmation, one enrollment: the iOS host's
//! `PairingFlow` (`clients/rune/ios/Sources/PairingFlow.swift`) as a state
//! machine with no effects of its own.
//!
//! [`Flow::confirm`] hands back the [`Job`] to run off the UI thread
//! (enrollment blocks on the network); its [`Outcome`] comes back through
//! [`Flow::finished`] with the generation it was started under, and an
//! outcome from an earlier generation (a cancelled or superseded pairing)
//! changes nothing. A failed save keeps the issued identity to retry, never
//! the consumed enrollment ticket.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::store::{Computer, Issued, host_of};

/// The command a person runs on their computer, joined so it never wraps
/// mid-flag with "--" ending one line and "enroll" starting the next.
pub(crate) const PAIR_COMMAND: &str = "phux\u{a0}pair\u{a0}--\u{2060}enroll";

/// A pairing link, checked: its configuration, its single-use ticket and
/// what to show the person before they consent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Invite {
    pub(crate) configuration: Value,
    pub(crate) ticket: String,
    /// The computer's name, else its host: never an endpoint.
    pub(crate) name: String,
    /// The host alone, what a person can check.
    pub(crate) host: String,
}

impl Invite {
    pub(crate) fn parse(link: &str) -> Result<Self, String> {
        let value = crate::mobile::parse_pairing_invite(link.trim())?;
        let configuration = value["configuration"].clone();
        let ticket = value["ticket"].as_str().ok_or("no ticket")?.to_owned();
        let peer = value["peer"].as_str().unwrap_or_default();
        let host = configuration["endpoint"]
            .as_str()
            .map_or_else(|| peer.to_owned(), host_of);
        let named = value["name"].as_str().map_or_default(str::trim);
        let name = if named.is_empty() {
            host.clone()
        } else {
            named.to_owned()
        };
        Ok(Self {
            configuration,
            ticket,
            name,
            host,
        })
    }
}

/// Whether a link the system opened is a pairing link rather than one of
/// the app's own (an Inbox card, a pane).
pub(crate) fn is_pairing_link(url: &str) -> bool {
    let url = url.trim();
    [
        "phux://connect",
        "phux-rune://connect",
        "https://phux.sh/connect",
    ]
    .iter()
    .any(|prefix| {
        url.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(['?', '#']))
    })
}

/// Why enrollment failed, in the few classes a person can act on. The raw
/// error never reaches the screen: transport and key-store text can carry
/// an endpoint or a credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unreachable,
    CodeRejected,
    DeviceKey,
    Other,
}

impl Failure {
    pub(crate) fn classify(error: &str) -> Self {
        let text = error.to_lowercase();
        let mentions = |phrases: &[&str]| phrases.iter().any(|p| text.contains(p));
        if mentions(&["key store", "device key", "enrollment key"]) {
            Self::DeviceKey
        } else if mentions(&[
            "refused the pairing token",
            "enrollment refused",
            "enrollment ticket",
        ]) {
            Self::CodeRejected
        } else if mentions(&[
            "did not answer",
            "stopped answering",
            "could not resolve",
            "resolved to no addresses",
        ]) {
            Self::Unreachable
        } else {
            Self::Other
        }
    }

    /// Nothing was spent, so the same code can simply be tried again.
    pub(crate) const fn keeps_code(self) -> bool {
        matches!(self, Self::Unreachable | Self::DeviceKey)
    }

    pub(crate) fn problem(self, name: &str) -> Problem {
        match self {
            Self::Unreachable => Problem::new(
                format!("Couldn't reach {name}"),
                "Check that the computer is awake and running phux, and that this phone is on \
                 the same network or tailnet. Then try again.",
            ),
            Self::CodeRejected => Problem::new(
                "This pairing code can't be used",
                format!(
                    "It has expired or was already used. On the computer, run {PAIR_COMMAND} \
                     for a fresh code."
                ),
            ),
            Self::DeviceKey => Problem::new(
                "This phone couldn't create its key",
                "Unlock the phone and try again.",
            ),
            Self::Other => Problem::new(
                "Couldn't pair with this computer",
                format!("On the computer, run {PAIR_COMMAND} for a fresh code, then try again."),
            ),
        }
    }
}

/// What to tell the person: a title and one instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Problem {
    pub(crate) title: String,
    pub(crate) message: String,
}

impl Problem {
    pub(crate) fn new(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug)]
pub(crate) enum Stage {
    /// Nothing staged: the computers list or the welcome.
    Welcome,
    /// A checked link waits for the person's consent.
    Review(Invite),
    /// Enrolling with this invite's ticket.
    Enrolling(Invite),
    /// Enrolled, but the save failed: retrying saves the same identity.
    Finish { issued: Arc<Issued>, name: String },
}

/// Work to run off the UI thread, started under `generation`.
#[derive(Debug)]
pub(crate) enum Job {
    Enroll {
        generation: u64,
        invite: Invite,
    },
    Save {
        generation: u64,
        issued: Arc<Issued>,
        name: String,
    },
}

/// What a [`Job`] came to.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// Enrolled and saved.
    Saved(Computer),
    /// Enrollment failed; the words are already redacted.
    Failed(String),
    /// Enrolled, but the save failed.
    Unsaved(Arc<Issued>),
    /// The pairing was cancelled before anything was saved.
    Dropped,
}

/// What the shell does after an outcome lands.
#[derive(Debug)]
pub(crate) enum Effect {
    Nothing,
    /// Open the newly saved computer.
    Connect(Computer),
}

#[derive(Debug)]
pub(crate) struct Flow {
    pub(crate) stage: Stage,
    pub(crate) problem: Option<Problem>,
    /// Bumped by every start and cancel; shared with workers, which check
    /// it before saving what a cancelled pairing enrolled.
    generation: Arc<AtomicU64>,
    /// The generation of the job in flight.
    busy: Option<u64>,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            stage: Stage::Welcome,
            problem: None,
            generation: Arc::default(),
            busy: None,
        }
    }
}

impl Flow {
    /// The counter a worker checks before saving.
    pub(crate) fn generation(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.generation)
    }

    fn current(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn bump(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) const fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Stage a pairing link for review. False, with a problem to show, when
    /// one is already under way or the link is not a pairing link. Whatever
    /// was staged before is cancelled; the issued identity it held is
    /// returned to discard.
    pub(crate) fn receive(&mut self, link: &str) -> (bool, Option<Arc<Issued>>) {
        if self.is_busy() {
            self.problem = Some(Problem::new(
                "Pairing is already under way",
                "Wait for it to finish, or cancel it, before opening another code.",
            ));
            return (false, None);
        }
        let Ok(invite) = Invite::parse(link) else {
            // The parser's reasons name pins and tickets; a person needs one instruction.
            self.problem = Some(Problem::new(
                "That isn't a pairing link",
                format!("Use the whole link that {PAIR_COMMAND} shows on your computer."),
            ));
            return (false, None);
        };
        let discard = self.cancel();
        self.stage = Stage::Review(invite);
        (true, discard)
    }

    /// The person's consent: enroll a staged invite, or retry saving an
    /// issued identity. None when there is nothing to confirm.
    pub(crate) fn confirm(&mut self) -> Option<Job> {
        if self.is_busy() {
            return None;
        }
        match &self.stage {
            Stage::Review(invite) => {
                let invite = invite.clone();
                let generation = self.bump();
                self.busy = Some(generation);
                self.problem = None;
                self.stage = Stage::Enrolling(invite.clone());
                Some(Job::Enroll { generation, invite })
            }
            Stage::Finish { issued, name } => {
                let generation = self.current();
                self.busy = Some(generation);
                Some(Job::Save {
                    generation,
                    issued: Arc::clone(issued),
                    name: name.clone(),
                })
            }
            Stage::Welcome | Stage::Enrolling(_) => None,
        }
    }

    /// Back to the start. An enrollment in flight lands nowhere; an issued
    /// identity that was never saved is returned to discard.
    pub(crate) fn cancel(&mut self) -> Option<Arc<Issued>> {
        self.bump();
        self.busy = None;
        self.problem = None;
        match std::mem::replace(&mut self.stage, Stage::Welcome) {
            Stage::Finish { issued, .. } => Some(issued),
            _ => None,
        }
    }

    /// A job's outcome. One from an earlier generation changes nothing.
    pub(crate) fn finished(&mut self, generation: u64, outcome: Outcome) -> Effect {
        if self.busy != Some(generation) || generation != self.current() {
            return Effect::Nothing;
        }
        self.busy = None;
        match outcome {
            Outcome::Saved(computer) => {
                self.stage = Stage::Welcome;
                self.problem = None;
                Effect::Connect(computer)
            }
            Outcome::Failed(error) => {
                let Stage::Enrolling(invite) = std::mem::replace(&mut self.stage, Stage::Welcome)
                else {
                    return Effect::Nothing;
                };
                let failure = Failure::classify(&error);
                self.problem = Some(failure.problem(&invite.name));
                if failure.keeps_code() {
                    self.stage = Stage::Review(invite);
                }
                Effect::Nothing
            }
            Outcome::Unsaved(issued) => {
                let name = match &self.stage {
                    Stage::Enrolling(invite) => invite.name.clone(),
                    Stage::Finish { name, .. } => name.clone(),
                    _ => host_of(
                        issued.configuration["endpoint"]
                            .as_str()
                            .unwrap_or_default(),
                    ),
                };
                self.stage = Stage::Finish { issued, name };
                self.problem = Some(Problem::new(
                    "Couldn't save this pairing",
                    "This phone is paired, but couldn't save its key. Unlock the phone and try \
                     again; you don't need another code.",
                ));
                Effect::Nothing
            }
            Outcome::Dropped => Effect::Nothing,
        }
    }
}

/// `error` without the ticket or token it may echo.
pub(crate) fn redact(mut error: String, secrets: &[&str]) -> String {
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        error = error.replace(secret, "[redacted]");
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handset::store::tests::issued;

    fn link(name: &str) -> String {
        format!(
            "https://phux.sh/connect?quic=quic://mini.tailnet.ts.net:8788&name={name}&fp={}&ca=sha256:{}&token={}&enroll={}",
            "ab".repeat(32),
            "cd".repeat(32),
            "ef".repeat(32),
            "12".repeat(32)
        )
    }

    fn computer() -> Computer {
        serde_json::from_value(serde_json::json!({
            "endpoint": "quic://mini.tailnet.ts.net:8788", "key_id": "00"
        }))
        .unwrap()
    }

    fn enroll(flow: &mut Flow) -> u64 {
        assert!(flow.receive(&link("Studio%20mini")).0);
        match flow.confirm() {
            Some(Job::Enroll { generation, invite }) => {
                assert_eq!(invite.ticket, "12".repeat(32));
                generation
            }
            other => panic!("expected an enrollment, got {other:?}"),
        }
    }

    #[test]
    fn a_link_is_reviewed_then_enrolled_then_saved_and_opened() {
        let mut flow = Flow::default();
        assert!(matches!(flow.stage, Stage::Welcome));
        assert!(flow.confirm().is_none(), "nothing to confirm on welcome");
        assert!(flow.receive(&link("Studio%20mini")).0);
        let Stage::Review(invite) = &flow.stage else {
            panic!("review")
        };
        assert_eq!(invite.name, "Studio mini");
        assert_eq!(invite.host, "mini.tailnet.ts.net");
        let generation = match flow.confirm() {
            Some(Job::Enroll { generation, .. }) => generation,
            other => panic!("{other:?}"),
        };
        assert!(matches!(flow.stage, Stage::Enrolling(_)));
        assert!(flow.is_busy());
        assert!(flow.confirm().is_none(), "one enrollment at a time");
        let effect = flow.finished(generation, Outcome::Saved(computer()));
        assert!(matches!(effect, Effect::Connect(c) if c == computer()));
        assert!(matches!(flow.stage, Stage::Welcome));
        assert!(!flow.is_busy());
    }

    #[test]
    fn a_link_without_a_name_is_called_by_its_host() {
        let mut flow = Flow::default();
        assert!(flow.receive(&link("").replace("&name=", "&x=")).0);
        let Stage::Review(invite) = &flow.stage else {
            panic!("review")
        };
        assert_eq!(invite.name, "mini.tailnet.ts.net");
    }

    #[test]
    fn a_bad_link_or_one_during_enrollment_is_a_problem_not_a_stage() {
        let mut flow = Flow::default();
        assert!(!flow.receive("https://example.com").0);
        assert_eq!(
            flow.problem.as_ref().unwrap().title,
            "That isn't a pairing link"
        );
        assert!(
            !flow.problem.as_ref().unwrap().message.contains("enroll="),
            "the parser's reason is not shown"
        );
        assert!(matches!(flow.stage, Stage::Welcome));
        enroll(&mut flow);
        assert!(!flow.receive(&link("other")).0);
        assert_eq!(
            flow.problem.as_ref().unwrap().title,
            "Pairing is already under way"
        );
        assert!(matches!(flow.stage, Stage::Enrolling(_)));
    }

    #[test]
    fn failures_that_spent_nothing_keep_the_code_and_others_return_to_welcome() {
        for (error, failure, keeps) in [
            ("the server did not answer", Failure::Unreachable, true),
            (
                "Could not save the device key: the phone's key store is locked.",
                Failure::DeviceKey,
                true,
            ),
            (
                "the server refused the pairing token",
                Failure::CodeRejected,
                false,
            ),
            (
                "enrollment refused: ticket spent",
                Failure::CodeRejected,
                false,
            ),
            ("tls handshake failed", Failure::Other, false),
        ] {
            assert_eq!(Failure::classify(error), failure, "{error}");
            let mut flow = Flow::default();
            let generation = enroll(&mut flow);
            let _ = flow.finished(generation, Outcome::Failed(error.to_owned()));
            assert_eq!(flow.problem, Some(failure.problem("Studio mini")));
            assert_eq!(matches!(flow.stage, Stage::Review(_)), keeps, "{error}");
            assert_eq!(matches!(flow.stage, Stage::Welcome), !keeps, "{error}");
            assert!(!flow.is_busy());
            if keeps {
                assert!(matches!(flow.confirm(), Some(Job::Enroll { .. })), "retry");
            }
        }
    }

    #[test]
    fn a_failed_save_retries_the_issued_identity_and_cancel_discards_it() {
        let mut flow = Flow::default();
        let generation = enroll(&mut flow);
        let staged = Arc::new(issued("mini.tailnet.ts.net"));
        let _ = flow.finished(generation, Outcome::Unsaved(Arc::clone(&staged)));
        let Stage::Finish { name, .. } = &flow.stage else {
            panic!("finish")
        };
        assert_eq!(name, "Studio mini");
        assert_eq!(
            flow.problem.as_ref().unwrap().title,
            "Couldn't save this pairing"
        );
        let Some(Job::Save {
            generation, issued, ..
        }) = flow.confirm()
        else {
            panic!("a save retry")
        };
        assert!(
            Arc::ptr_eq(&issued, &staged),
            "the same identity, no new ticket"
        );
        let _ = flow.finished(generation, Outcome::Unsaved(issued));
        let discarded = flow.cancel().expect("the unsaved identity to discard");
        assert!(Arc::ptr_eq(&discarded, &staged));
        assert!(matches!(flow.stage, Stage::Welcome));
        assert!(flow.problem.is_none());
    }

    #[test]
    fn an_outcome_from_a_cancelled_or_superseded_pairing_lands_nowhere() {
        let mut flow = Flow::default();
        let stale = enroll(&mut flow);
        assert!(flow.cancel().is_none());
        assert!(matches!(
            flow.finished(stale, Outcome::Saved(computer())),
            Effect::Nothing
        ));
        assert!(matches!(flow.stage, Stage::Welcome));
        let _ = flow.finished(stale, Outcome::Failed("did not answer".into()));
        assert!(flow.problem.is_none(), "a stale failure says nothing");

        // A newer pairing started; the older answer still lands nowhere.
        let current = enroll(&mut flow);
        assert_ne!(stale, current);
        assert_eq!(flow.generation().load(Ordering::SeqCst), current);
        let _ = flow.finished(stale, Outcome::Failed("did not answer".into()));
        assert!(matches!(flow.stage, Stage::Enrolling(_)));
        assert!(flow.is_busy());
        assert!(matches!(
            flow.finished(current, Outcome::Saved(computer())),
            Effect::Connect(_)
        ));
    }

    #[test]
    fn redaction_removes_the_ticket_and_token() {
        let ticket = "12".repeat(32);
        let token = "ef".repeat(32);
        let error = format!("enrollment refused ticket {ticket} with token {token}");
        let redacted = redact(error, &[&ticket, &token, ""]);
        assert!(!redacted.contains(&ticket) && !redacted.contains(&token));
        assert_eq!(redacted.matches("[redacted]").count(), 2);
        assert_eq!(Failure::classify(&redacted), Failure::CodeRejected);
    }

    #[test]
    fn only_pairing_links_are_taken_from_the_system() {
        assert!(is_pairing_link(&link("x")));
        assert!(is_pairing_link("phux://connect?quic=x"));
        assert!(is_pairing_link("phux://connect#token=x"));
        assert!(!is_pairing_link("phux://inbox/1"));
        assert!(!is_pairing_link("phux://pane?id=1"));
        assert!(!is_pairing_link("https://phux.sh/connections"));
    }
}
