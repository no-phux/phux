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

use super::identity::DeviceKey;
use super::store::{Computer, Issued, host_of};
use crate::mobile::pairing_code;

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
    /// The request went out and no usable answer came: the computer may have
    /// paired this phone and used up the code.
    Unanswered,
    CodeRejected,
    DeviceKey,
    Other,
}

impl Failure {
    pub(crate) fn classify(error: &str) -> Self {
        let text = error.to_lowercase();
        let mentions = |phrases: &[&str]| phrases.iter().any(|p| text.contains(p));
        if mentions(&[crate::mobile::CODE_MAY_BE_USED]) {
            Self::Unanswered
        } else if mentions(&["key store", "device key", "enrollment key"]) {
            Self::DeviceKey
        } else if mentions(&[
            "refused this device's credential",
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
            Self::Unanswered => Problem::new(
                format!("Couldn't finish pairing with {name}"),
                format!(
                    "The connection failed after this phone sent the code, so the code may \
                     already be used. On the computer, run {PAIR_COMMAND} for a fresh code."
                ),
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
    /// Enrolling with this invite's ticket, showing the code the computer
    /// shows (`docs/remote.md#confirming-a-pairing`), spaced as there.
    Enrolling(Invite, Option<String>),
    /// Enrolled, but the save failed: retrying saves the same identity.
    Finish { issued: Arc<Issued>, name: String },
}

/// Work to run off the UI thread, started under `generation`.
#[derive(Debug)]
pub(crate) enum Job {
    Enroll {
        generation: u64,
        invite: Invite,
        /// The fresh key the shown code was made from.
        key: Arc<DeviceKey>,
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

    /// The person's consent: enroll a staged invite under a fresh device
    /// key, or retry saving an issued identity. None when there is nothing
    /// to confirm.
    pub(crate) fn confirm(&mut self) -> Option<Job> {
        if self.is_busy() {
            return None;
        }
        match &self.stage {
            Stage::Review(invite) => {
                let invite = invite.clone();
                let key = match DeviceKey::generate() {
                    Ok(key) => Arc::new(key),
                    Err(error) => {
                        self.problem = Some(Failure::classify(&error).problem(&invite.name));
                        return None;
                    }
                };
                let code = pairing_code(&invite.ticket, key.as_ref()).ok();
                let generation = self.bump();
                self.busy = Some(generation);
                self.problem = None;
                self.stage = Stage::Enrolling(invite.clone(), code.as_deref().map(spaced));
                Some(Job::Enroll {
                    generation,
                    invite,
                    key,
                })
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
            Stage::Welcome | Stage::Enrolling(..) => None,
        }
    }

    /// Back to the start. An enrollment in flight lands nowhere; an issued
    /// identity that was never saved is returned to discard. One whose save
    /// is in flight is kept: that save may still land, and its computer
    /// needs the key.
    pub(crate) fn cancel(&mut self) -> Option<Arc<Issued>> {
        let saving = self.busy.is_some();
        self.bump();
        self.busy = None;
        self.problem = None;
        match std::mem::replace(&mut self.stage, Stage::Welcome) {
            Stage::Finish { issued, .. } if !saving => Some(issued),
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
                let Stage::Enrolling(invite, _) =
                    std::mem::replace(&mut self.stage, Stage::Welcome)
                else {
                    return Effect::Nothing;
                };
                let failure = Failure::classify(&error);
                log_failure(&error);
                self.problem = Some(failure.problem(&invite.name));
                if failure.keeps_code() {
                    self.stage = Stage::Review(invite);
                }
                Effect::Nothing
            }
            Outcome::Unsaved(issued) => {
                let name = match &self.stage {
                    Stage::Enrolling(invite, _) => invite.name.clone(),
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

/// `123 456`, as `phux pair` prints it.
pub(crate) fn spaced(code: &str) -> String {
    code.split_at_checked(3)
        .map_or_else(|| code.to_owned(), |(head, tail)| format!("{head} {tail}"))
}

/// The redacted reason enrollment failed, on the app's log (logcat on
/// Android): the screen shows only its class, and a person diagnosing a
/// pairing needs the transport's own words.
#[expect(clippy::print_stderr, reason = "stderr is the app's log")]
fn log_failure(redacted: &str) {
    eprintln!("phux: pairing failed: {redacted}");
}

/// `error` without the ticket or token it may echo.
pub(crate) fn redact(mut error: String, secrets: &[&str]) -> String {
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        error = error.replace(secret, "[redacted]");
    }
    error
}

#[cfg(test)]
mod tests;
