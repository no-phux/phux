//! A server's answer to a command, in words a person reads: the copy policy
//! (`tests/policy/copy.rs`) keeps Rust `Debug` text out of toasts, so an
//! outcome that did not finish says why here.

use phux_client_core::org_ops::OrgOutcome;
use phux_protocol::wire::frame::{CommandResult, Refusal};

/// Why an organization command did not finish, as the end of a sentence
/// ("did not finish: {why}").
pub(crate) fn outcome_words(outcome: &OrgOutcome) -> String {
    match outcome {
        OrgOutcome::Committed(_) => "it finished".to_owned(),
        OrgOutcome::Accepted | OrgOutcome::Value(_) => {
            "the server took it but hasn't confirmed it".to_owned()
        }
        OrgOutcome::Refused(refusal) => refusal_words(refusal),
        OrgOutcome::Error { message, .. } => said(message),
        OrgOutcome::Unknown { reason } | OrgOutcome::NotSent { reason } => said(reason),
    }
}

/// [`outcome_words`] for a plain command's result.
pub(crate) fn result_words(result: &CommandResult) -> String {
    outcome_words(&OrgOutcome::from_result(result))
}

/// A refusal as the reason a person can act on.
pub(crate) fn refusal_words(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Unauthorized { .. } => "this connection may not do that".to_owned(),
        Refusal::NotFound => "what it named is gone".to_owned(),
        Refusal::Conflict { .. } | Refusal::Stale { .. } => {
            "something else changed it first".to_owned()
        }
        Refusal::NotEmpty { members } => format!("it still holds {members}"),
        Refusal::Unsupported { .. } => "this server can't do that; update phux".to_owned(),
        Refusal::InvalidArgument { reason, .. } => said(reason),
        Refusal::NameTaken => "another session has that name".to_owned(),
        Refusal::ExecutionUncertain => {
            "a program's earlier run is still unaccounted for".to_owned()
        }
        Refusal::LeaseHeld { .. } => "someone else is typing there".to_owned(),
        Refusal::StoreFailure { .. } => "the server couldn't save it; try again".to_owned(),
        _ => "the server refused it".to_owned(),
    }
}

/// Why the runtime didn't send a pane or session create: its codes in
/// words, anything else as written.
pub(crate) fn not_queued_words(reason: &str) -> String {
    match reason {
        "session_unavailable" => "that session is gone".to_owned(),
        "invalid_session_name" => "that isn't a name a session can have".to_owned(),
        "organization_unavailable" | "ensure_session_unsupported" => {
            "this server can't do that yet; update phux".to_owned()
        }
        reason => said(reason.trim_end_matches('.')),
    }
}

/// A diagnostic the server or the connection wrote, or a plain fallback
/// when it wrote nothing.
fn said(reason: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        "the server didn't say why".to_owned()
    } else {
        reason.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outcome_says_why_without_debug_text() {
        let refused = OrgOutcome::Refused(Refusal::NotFound);
        assert_eq!(outcome_words(&refused), "what it named is gone");
        let lost = OrgOutcome::Unknown {
            reason: "the connection closed".to_owned(),
        };
        assert_eq!(outcome_words(&lost), "the connection closed");
        let empty = OrgOutcome::NotSent {
            reason: String::new(),
        };
        assert_eq!(outcome_words(&empty), "the server didn't say why");
    }

    #[test]
    fn a_create_that_was_never_sent_says_why_in_words() {
        assert_eq!(
            not_queued_words("session_unavailable"),
            "that session is gone"
        );
        assert_eq!(
            not_queued_words("the hub is not connected"),
            "the hub is not connected"
        );
    }
}
