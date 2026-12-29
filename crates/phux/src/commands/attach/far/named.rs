//! What is on another computer, as it is named from here.

use super::asked;

/// `id` as the command line takes it here, with the computer that was asked.
pub(crate) fn address(id: &phux_protocol::ids::ResourceId) -> String {
    as_written(&id.to_string())
}

/// Number `id` where this process's target is, as it is named from here: one
/// on another computer has no number here.
pub(crate) fn from_here(id: u32) -> phux_protocol::ids::ResourceId {
    use phux_protocol::ids::ResourceId;
    asked().map_or_else(
        || ResourceId::local(id),
        |computer| ResourceId::satellite(computer, id),
    )
}

/// `target` as it was written here: a verb gets it without its computer, and
/// without that it means something on this one.
pub(crate) fn as_written(target: &str) -> String {
    asked().map_or_else(
        || target.to_owned(),
        |computer| format!("{computer}/{target}"),
    )
}

/// What an answer or a question about a pane says after it, when the pane is
/// on another computer.
pub(crate) fn on_there() -> String {
    asked().map_or_else(String::new, |computer| format!(" on '{computer}'"))
}
