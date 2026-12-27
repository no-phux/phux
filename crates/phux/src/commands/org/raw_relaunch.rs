//! The raw-archive escape hatch is an interactive, exact owner decision.
use phux_client::org::OrgError;

/// Whether an ordinary relaunch was refused because no current trusted host
/// template admits the saved recipe: only an exact owner review clears it.
pub(super) fn needs_review(err: &OrgError) -> bool {
    matches!(
        err,
        OrgError::Refused(phux_protocol::wire::frame::Refusal::InvalidArgument { field, .. })
            if field == "archived_recipe"
    )
}

/// The command that reviews and approves `target`'s exact recipe.
pub(super) fn review_command(target: &str) -> String {
    format!("phux relaunch {target} --approve-raw")
}

/// `phux restore`'s lines for one refused pane: the refusal, then the review
/// command when only a review can admit it.
pub(super) fn refused_lines(key: &str, err: &OrgError) -> Vec<String> {
    let mut lines = vec![format!("  {key}  refused: {err}")];
    if needs_review(err) {
        lines.push(format!(
            "  {key}  review and approve it: {}",
            review_command(key)
        ));
    }
    lines
}
