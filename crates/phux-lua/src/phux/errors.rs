//! phux client errors in Rex's error codes.

use phux_client::attach::AttachError;
use phux_client::layout_ops::LayoutOpsError;
use phux_client::org::OrgError;
use phux_protocol::wire::frame::Refusal;

use crate::host::ApiError;

/// `internal`: the server could not be reached, or answered oddly.
pub(super) fn internal(message: impl Into<String>) -> ApiError {
    ApiError::new("internal", message)
}

/// A transport or request failure.
pub(super) fn attach(error: &AttachError) -> ApiError {
    match error {
        AttachError::Refused(message) | AttachError::WrongResourceKind(message) => {
            ApiError::bad_request(message.clone())
        }
        other => internal(format!("phux server: {other}")),
    }
}

/// Whether `error` leaves the connection unusable.
pub(super) const fn breaks_connection(error: &AttachError) -> bool {
    error.is_transport_loss() || matches!(error, AttachError::Protocol(_) | AttachError::Framing(_))
}

/// An organization request's failure.
pub(super) fn org(error: &OrgError) -> ApiError {
    match error {
        OrgError::Attach(error) => attach(error),
        OrgError::Unsupported => ApiError::unsupported("this request on this phux server"),
        OrgError::NotFound(_) => ApiError::not_found(error.to_string()),
        OrgError::Refused(refusal) => refusal_error(refusal, error.to_string()),
        OrgError::Ambiguous { .. } => ApiError::bad_request(error.to_string()),
        _ => internal(error.to_string()),
    }
}

/// A server refusal of an organization request.
pub(super) fn refusal_error(refusal: &Refusal, message: String) -> ApiError {
    let code = match refusal {
        Refusal::NotFound => "not_found",
        Refusal::NameTaken | Refusal::Conflict { .. } | Refusal::Stale { .. } => "conflict",
        Refusal::Unsupported { .. } => "unsupported",
        _ => "bad_request",
    };
    ApiError::new(code, message)
}

/// An arrangement edit's failure.
pub(super) fn layout(error: &LayoutOpsError) -> ApiError {
    match error {
        LayoutOpsError::Transport(error) => attach(error),
        LayoutOpsError::Org(error) => org(error),
        LayoutOpsError::ForeignTarget(_) | LayoutOpsError::MissingLayout => {
            ApiError::not_found(error.to_string())
        }
        LayoutOpsError::Conflict | LayoutOpsError::Overlap(_) | LayoutOpsError::Refused(_) => {
            ApiError::new("conflict", error.to_string())
        }
        LayoutOpsError::Wire(_) => internal(error.to_string()),
        _ => ApiError::bad_request(error.to_string()),
    }
}

/// The connection error inside an arrangement error, when there is one.
pub(super) const fn layout_attach(error: &LayoutOpsError) -> Option<&AttachError> {
    match error {
        LayoutOpsError::Transport(error) | LayoutOpsError::Org(OrgError::Attach(error)) => {
            Some(error)
        }
        _ => None,
    }
}

/// The connection error inside an organization error, when there is one.
pub(super) const fn org_attach(error: &OrgError) -> Option<&AttachError> {
    match error {
        OrgError::Attach(error) => Some(error),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use phux_client::layout::RebaseConflict;

    use super::*;

    /// Both ways an edit loses to another client are a script's cue to read
    /// again and retry.
    #[test]
    fn an_edit_lost_to_another_client_is_a_conflict() {
        let overlap = RebaseConflict::Tab("\"build\"".to_owned());
        for error in [LayoutOpsError::Overlap(overlap), LayoutOpsError::Conflict] {
            let error = layout(&error);
            assert!(error.to_string().contains("code=conflict"), "{error}");
        }
    }
}
